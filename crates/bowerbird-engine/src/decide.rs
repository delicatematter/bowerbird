//! The Decide stage: parse each Release, find the Parts it holds, place it in a Tier of the
//! Profile, run the rule chain, pick the best. A Release that holds a Part with a media
//! file on disk is accepted only as an upgrade over that file.

use std::collections::HashMap;

use bowerbird_core::id::{IndexerId, JobId, PartId, ProfileId};
use bowerbird_core::plugin::{Candidate, Parser, Verdict};
use bowerbird_core::{
    AbsoluteNumbers, BestMissed, MissCause, Missed, ParsedRelease, Part, PartState, Quality,
    Release, Title,
};
use bowerbird_rules::{ChainDecision, CompiledProfile, DecidedBy, Rank, RuleChain};

use crate::job::{RuledOut, StepOutcome};
use crate::plugins::Indexers;
use crate::refusal::Refused;

/// One Release after the rule chain.
#[derive(Debug, Clone)]
pub(crate) struct Judged {
    pub release: Release,
    /// `accepted`, `rejected`, or `failed` when a Rule errored.
    pub outcome: StepOutcome,
    pub reason: String,
    /// `None` when accepted.
    pub ruled_out: Option<RuledOut>,
    /// `None` when a Rule failed or the Release holds none of the Job's Parts.
    pub decision: Option<ChainDecision>,
    /// The Parts it would bring, which the Job keeps if it wins; empty when refused before
    /// the rule chain. A season pack's are the episodes it fills and those it upgrades.
    pub held: Vec<PartId>,
    /// The Profile's Tier it falls in, best being 0.
    pub tier: Option<usize>,
    /// From the name: 2 and up for a PROPER or REPACK.
    pub revision: u8,
    /// Size per Part it holds.
    pub quality: Quality,
}

impl Judged {
    fn rank(&self, priorities: &IndexerPriorities) -> Rank {
        Rank {
            parts: self.held.len(),
            tier: self.tier,
            revision: self.revision,
            seeders: self.release.seeders,
            indexer_priority: priorities.get(&self.release.indexer_id).copied(),
            size: self.quality.size,
            release_id: self.release.id.clone(),
        }
    }

    /// The first Rule that rejected it.
    fn rule(&self) -> Option<String> {
        if self.ruled_out != Some(RuledOut::Rules) {
            return None;
        }
        let decision = self.decision.as_ref()?;
        decision.rejections().next().map(|r| r.rule.clone())
    }

    fn same_release(&self, other: &Judged) -> bool {
        self.release.name.eq_ignore_ascii_case(&other.release.name)
    }
}

/// What a Job decides for: its Title and Parts, and every Part of the Title, which a
/// Release may hold too.
pub(crate) struct Wanted<'a> {
    pub title: &'a Title,
    pub job_parts: &'a [PartId],
    pub parts: &'a [Part],
    /// The Quality of the newest live media file of each `available` Part.
    pub on_disk: &'a HashMap<PartId, Quality>,
    /// For a Part in `on_disk` whose file is multi-episode, the other Parts it holds.
    pub sharing: &'a HashMap<PartId, Vec<PartId>>,
    /// Releases given up on for a Part: one refused for any Part it holds is rejected.
    pub refused: &'a HashMap<PartId, Vec<Refused>>,
    /// While shadow mode applies, the Quality of what a shadowed Job chose for a Part. It
    /// stands in for the Part's file, so the same choice is never decided twice.
    pub would_take: &'a HashMap<PartId, Quality>,
    /// A person named the Release (`want_search` with `release_name`): a season pack is
    /// taken even for one missing episode.
    pub by_hand: bool,
}

/// Each Indexer's `priority`, where it set one.
pub(crate) type IndexerPriorities = HashMap<IndexerId, u32>;

/// Read from the Indexers in Config even when a Feed offered the Releases, so a Feed's
/// pick and a search's agree.
pub(crate) fn priorities(indexers: &dyn Indexers) -> IndexerPriorities {
    let mut priorities = IndexerPriorities::new();
    for (id, indexer) in indexers.indexers() {
        if let Some(priority) = indexer.priority() {
            priorities.insert(id, priority);
        }
    }
    priorities
}

/// Judges every Release and returns the index of the best accepted by `Rank`, which does
/// not depend on the order the Releases came in.
pub(crate) fn decide(
    parser: &dyn Parser,
    profile: &CompiledProfile,
    chain: &RuleChain,
    wanted: &Wanted<'_>,
    priorities: &IndexerPriorities,
    releases: Vec<Release>,
) -> (Vec<Judged>, Option<usize>) {
    let mut judged = Vec::with_capacity(releases.len());
    for release in releases {
        judged.push(judge(parser, profile, chain, wanted, release));
    }
    let best = judged
        .iter()
        .enumerate()
        .filter(|(_, candidate)| candidate.outcome == StepOutcome::Accepted)
        .max_by_key(|(_, candidate)| candidate.rank(priorities))
        .map(|(index, _)| index);
    (judged, best)
}

/// The first rung on which `judged[best]` beat the next best accepted Release, and how
/// many distinct Releases were accepted. The same name from another Indexer is the same
/// Release, not a rival.
pub(crate) fn decided_by(
    judged: &[Judged],
    best: usize,
    priorities: &IndexerPriorities,
) -> (DecidedBy, usize) {
    let chosen = &judged[best];
    let mut rivals: Vec<&Judged> = Vec::new();
    for candidate in judged {
        if candidate.outcome == StepOutcome::Accepted
            && !candidate.same_release(chosen)
            && !rivals.iter().any(|rival| rival.same_release(candidate))
        {
            rivals.push(candidate);
        }
    }
    let Some(next) = rivals.iter().map(|rival| rival.rank(priorities)).max() else {
        return (DecidedBy::Only, 1);
    };
    (chosen.rank(priorities).decided_by(&next), rivals.len() + 1)
}

/// Releases by name: the same name from another Indexer is the same Release.
pub(crate) fn distinct(judged: &[Judged]) -> usize {
    let mut names: Vec<String> = judged
        .iter()
        .map(|judged| judged.release.name.to_ascii_lowercase())
        .collect();
    names.sort_unstable();
    names.dedup();
    names.len()
}

/// Why Decide took none of `judged`, each Release counted once by name.
pub(crate) fn missed(
    judged: &[Judged],
    job_id: &JobId,
    job_parts: &[PartId],
    profile: &CompiledProfile,
    unsearched: Vec<IndexerId>,
) -> Missed {
    let mut distinct: Vec<&Judged> = Vec::new();
    for candidate in judged {
        if !distinct.iter().any(|seen| seen.same_release(candidate)) {
            distinct.push(candidate);
        }
    }
    let mut causes: Vec<MissCause> = Vec::new();
    for candidate in &distinct {
        let ruled_out = candidate.ruled_out.unwrap_or(RuledOut::Rules);
        let rule = candidate.rule();
        match causes
            .iter_mut()
            .find(|cause| cause.ruled_out == ruled_out && cause.rule == rule)
        {
            Some(cause) => cause.releases += 1,
            None => causes.push(MissCause {
                ruled_out,
                rule,
                releases: 1,
            }),
        }
    }
    causes.sort_by_key(|cause| std::cmp::Reverse(cause.releases));
    let best = distinct
        .iter()
        .filter(|candidate| candidate.ruled_out != Some(RuledOut::Parts))
        .max_by_key(|candidate| {
            (
                // Another film is not a near miss, whatever its quality.
                !candidate.decision.as_ref().is_some_and(|decision| {
                    decision
                        .rejections()
                        .any(|rejection| rejection.rule == "title_match")
                }),
                candidate.tier.map(std::cmp::Reverse),
                candidate.quality.resolution,
                candidate.quality.size,
            )
        })
        .map(|candidate| BestMissed {
            release_name: candidate.release.name.clone(),
            quality: candidate.quality,
            ruled_out: candidate.ruled_out.unwrap_or(RuledOut::Rules),
            rule: candidate.rule(),
            reason: candidate.reason.clone(),
            lacked: (candidate.ruled_out == Some(RuledOut::NoTier))
                .then(|| profile.lacked(&candidate.quality))
                .flatten(),
        });
    Missed {
        job_id: job_id.clone(),
        part_ids: job_parts.to_vec(),
        profile_id: profile.id().clone(),
        releases: distinct.len(),
        causes,
        best,
        unsearched,
    }
}

/// `missed` in a sentence, for the step's reason; the UI's `missedWords` says the same.
pub(crate) fn missed_words(missed: &Missed) -> String {
    let releases = releases_words(missed.releases);
    let profile = &missed.profile_id;
    let holding: Vec<&MissCause> = (missed.causes.iter())
        .filter(|cause| cause.ruled_out != RuledOut::Parts)
        .collect();
    let mut words = match missed.causes.as_slice() {
        _ if missed.releases == 0 => "Nothing on offer".to_owned(),
        _ if matches!(holding.as_slice(), [only] if only.ruled_out == RuledOut::OneMissing) => {
            if holding[0].releases == 1 {
                "The only Release is a full season, and one episode is missing"
            } else {
                "The only Releases are full seasons, and one episode is missing"
            }
            .to_owned()
        }
        [only] if only.ruled_out == RuledOut::NoTier => {
            format!("{releases}, none in a Tier of {profile}")
        }
        [only] => format!(
            "{releases}, {}{}",
            if missed.releases == 1 { "" } else { "all " },
            cause_words(only.ruled_out, only.rule.as_deref(), profile)
        ),
        causes => {
            let groups: Vec<String> = causes
                .iter()
                .map(|cause| {
                    let why = cause_words(cause.ruled_out, cause.rule.as_deref(), profile);
                    format!("{} {why}", cause.releases)
                })
                .collect();
            format!("{releases}, none taken: {}", groups.join(", "))
        }
    };
    if let Some(best) = &missed.best {
        words.push_str(&format!("; the best was {}", best.quality));
        if let Some(lacked) = best.lacked.as_ref().and_then(|l| l.words.as_ref()) {
            words.push_str(&format!(", {lacked}"));
        }
    }
    if !missed.unsearched.is_empty() {
        let ids: Vec<&str> = missed.unsearched.iter().map(IndexerId::as_str).collect();
        let listed = match ids.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
            _ => ids.concat(),
        };
        words.push_str(&format!("; could not search {listed}"));
    }
    words
}

/// "1 Release", "5 Releases".
pub(crate) fn releases_words(n: usize) -> String {
    format!("{n} {}", if n == 1 { "Release" } else { "Releases" })
}

/// A group's reason; the UI's `RULED_OUT_WORDS` and `RULE_WORDS` say the same.
fn cause_words(ruled_out: RuledOut, rule: Option<&str>, profile: &ProfileId) -> String {
    match ruled_out {
        RuledOut::Parts => "for other episodes".to_owned(),
        RuledOut::Refused => "given up on before".to_owned(),
        RuledOut::NoTier => format!("in no Tier of {profile}"),
        RuledOut::NotUpgrade => "no better than the file already there".to_owned(),
        RuledOut::RuleFailed => "could not be judged".to_owned(),
        RuledOut::OneMissing => "for a season with one episode missing".to_owned(),
        RuledOut::Rules => match rule {
            Some("title_match") => "another title",
            Some("min_seeders") => "too few seeders",
            Some("reject_dub_only") => "dubbed only",
            Some("reject_hardcoded_subs") => "hardcoded subtitles",
            _ => "turned down by a Rule",
        }
        .to_owned(),
    }
}

fn judge(
    parser: &dyn Parser,
    profile: &CompiledProfile,
    chain: &RuleChain,
    wanted: &Wanted<'_>,
    release: Release,
) -> Judged {
    let parsed = parser.parse(&release.name);
    let mut held = match held(&parsed, wanted.job_parts, wanted.parts) {
        Ok(held) => held,
        Err(reason) => {
            return Judged {
                release,
                outcome: StepOutcome::Rejected,
                reason,
                ruled_out: Some(RuledOut::Parts),
                decision: None,
                held: Vec::new(),
                tier: None,
                revision: parsed.revision.version,
                quality: parsed.quality,
            };
        }
    };
    let parts = held.len().max(1) as u64;
    let quality = parsed
        .quality
        .with_size(release.bytes.map(|bytes| bytes / parts));
    let refusal = held.iter().find_map(|part_id| {
        let refused = wanted.refused.get(part_id)?;
        refused.iter().find(|refused| refused.is(&release.name))
    });
    if let Some(refusal) = refusal {
        return Judged {
            reason: format!("given up on before: {}", refusal.reason),
            release,
            outcome: StepOutcome::Rejected,
            ruled_out: Some(RuledOut::Refused),
            decision: None,
            held,
            tier: None,
            revision: parsed.revision.version,
            quality,
        };
    }
    let tier = profile.tier(&quality);
    let candidate = Candidate {
        release: &release,
        parsed: &parsed,
        title: wanted.title,
    };
    let revision = parsed.revision.version;
    let (outcome, reason, ruled_out, decision) = match chain.decide(&candidate) {
        Ok(decision) if tier.is_none() => (
            StepOutcome::Rejected,
            format!("in no Tier of {}: {quality}", profile.id()),
            Some(RuledOut::NoTier),
            Some(decision),
        ),
        Ok(decision) if decision.verdict == Verdict::Accept => {
            let mut reason = tier.map_or("", |tier| profile.tier_name(tier)).to_owned();
            if revision > 1 {
                reason.push_str(&format!(", revision {revision}"));
            }
            let pack = parsed
                .is_season_pack()
                .then(|| PackParts::of(wanted, &held));
            if let Some(pack) = &pack
                && !pack.missing.is_empty()
            {
                let filled = (pack.fills_season() || wanted.by_hand)
                    .then(|| fill(profile, wanted, &held, pack, &quality));
                let (outcome, reason, ruled_out) = match filled {
                    Some((taking, why)) => {
                        held = taking;
                        (StepOutcome::Accepted, format!("{reason}, {why}"), None)
                    }
                    None => (
                        StepOutcome::Rejected,
                        format!(
                            "a full season, and only {} is missing: its own Release is waited for",
                            labels(wanted, &pack.missing)
                        ),
                        Some(RuledOut::OneMissing),
                    ),
                };
                return Judged {
                    release,
                    outcome,
                    reason,
                    ruled_out,
                    decision: Some(decision),
                    held,
                    tier,
                    revision,
                    quality,
                };
            }
            if let Some(pack) = pack {
                held = pack.with_file;
            }
            match upgrades(profile, wanted, &held, &quality) {
                Err(refusal) => (
                    StepOutcome::Rejected,
                    refusal,
                    Some(RuledOut::NotUpgrade),
                    Some(decision),
                ),
                Ok(None) => (StepOutcome::Accepted, reason, None, Some(decision)),
                Ok(Some(upgrade)) => (
                    StepOutcome::Accepted,
                    format!("{reason}, upgrade: {upgrade}"),
                    None,
                    Some(decision),
                ),
            }
        }
        Ok(decision) => {
            let reasons: Vec<String> = decision
                .rejections()
                .map(|r| r.decision.reason.clone())
                .collect();
            (
                StepOutcome::Rejected,
                reasons.join("; "),
                Some(RuledOut::Rules),
                Some(decision),
            )
        }
        Err(error) => (
            StepOutcome::Failed,
            format!("a Rule failed: {error}"),
            Some(RuledOut::RuleFailed),
            None,
        ),
    };
    Judged {
        release,
        outcome,
        reason,
        ruled_out,
        decision,
        held,
        tier,
        revision,
        quality,
    }
}

/// A season pack's Parts but those held by another Job: the missing ones, and those with
/// a file (or, in shadow mode, a choice that stands for one).
struct PackParts {
    missing: Vec<PartId>,
    with_file: Vec<PartId>,
    /// Missing Parts another Job is still searching for: they count toward "more than one
    /// missing", as that Job has found nothing, but stay with it, as one Part has one Job.
    searched_elsewhere: usize,
}

impl PackParts {
    fn of(wanted: &Wanted<'_>, held: &[PartId]) -> Self {
        let mut pack = Self {
            missing: Vec::new(),
            with_file: Vec::new(),
            searched_elsewhere: 0,
        };
        for part in wanted.parts.iter().filter(|part| held.contains(&part.id)) {
            if part.state == PartState::Available || wanted.would_take.contains_key(&part.id) {
                pack.with_file.push(part.id.clone());
            } else if !elsewhere(part, wanted.job_parts) {
                pack.missing.push(part.id.clone());
            } else if part.state == PartState::Searching {
                pack.searched_elsewhere += 1;
            }
        }
        pack
    }

    /// More than one episode is missing, so a full season wins.
    fn fills_season(&self) -> bool {
        self.missing.len() + self.searched_elsewhere > 1
    }
}

/// Another Job holds the Part: it is searching, downloading or being placed.
fn elsewhere(part: &Part, job_parts: &[PartId]) -> bool {
    !job_parts.contains(&part.id)
        && matches!(
            part.state,
            PartState::Searching | PartState::Downloading | PartState::Processing
        )
}

/// A full season wins, so a pack takes every missing episode; of those with a file it
/// takes only what it upgrades, and the rest keep theirs. Returns the Parts and why.
fn fill(
    profile: &CompiledProfile,
    wanted: &Wanted<'_>,
    held: &[PartId],
    pack: &PackParts,
    quality: &Quality,
) -> (Vec<PartId>, String) {
    let mut taking = pack.missing.clone();
    let mut why = vec![format!("fills {}", labels(wanted, &pack.missing))];
    for part_id in &pack.with_file {
        if let Ok(Some(reason)) = upgrade(profile, wanted, held, part_id, quality) {
            taking.push(part_id.clone());
            why.push(format!("upgrade: {reason}"));
        }
    }
    taking.sort_unstable();
    (taking, why.join("; "))
}

/// "S10E04 and S10E05".
fn labels(wanted: &Wanted<'_>, part_ids: &[PartId]) -> String {
    let labels: Vec<String> = (wanted.parts.iter())
        .filter(|part| part_ids.contains(&part.id))
        .map(label)
        .collect();
    match labels.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => labels.concat(),
    }
}

/// Why each held Part with a file is upgraded, `None` when none has one, or the refusal
/// for the first that would not be: a pack must better every file it replaces, and must
/// hold every Part a multi-episode file it replaces holds, or the others lose their file.
fn upgrades(
    profile: &CompiledProfile,
    wanted: &Wanted<'_>,
    held: &[PartId],
    quality: &Quality,
) -> Result<Option<String>, String> {
    let mut reasons = Vec::new();
    for part_id in held {
        if let Some(reason) = upgrade(profile, wanted, held, part_id, quality)? {
            reasons.push(reason);
        }
    }
    Ok((!reasons.is_empty()).then(|| reasons.join("; ")))
}

/// Why the Part's file is upgraded, `None` when it has none, or why it is not.
fn upgrade(
    profile: &CompiledProfile,
    wanted: &Wanted<'_>,
    held: &[PartId],
    part_id: &PartId,
    quality: &Quality,
) -> Result<Option<String>, String> {
    let find = |part_id: &PartId| wanted.parts.iter().find(|p| p.id == *part_id);
    let shadowed = wanted.would_take.get(part_id);
    let Some(on_disk) = shadowed.or_else(|| wanted.on_disk.get(part_id)) else {
        return Ok(None);
    };
    let named = |reason: String| {
        let reason = if shadowed.is_some() {
            format!("{reason} (shadow mode: the Release it chose stands for the file)")
        } else {
            reason
        };
        match find(part_id) {
            Some(part) if held.len() > 1 => format!("{}: {reason}", label(part)),
            _ => reason,
        }
    };
    let sharing = wanted.sharing.get(part_id).map_or(&[][..], Vec::as_slice);
    if let Some(other) = sharing.iter().find(|other| !held.contains(other)) {
        let other = find(other).map_or_else(|| format!("part {other}"), label);
        return Err(named(format!("its file also holds {other}")));
    }
    let upgrade = profile.upgrade(on_disk, quality);
    if let Some(refusal) = upgrade.refusal() {
        return Err(named(refusal));
    }
    Ok(Some(named(upgrade.reason)))
}

/// The Parts a Release holds, at least one of the Job's among them, or why it is
/// refused. A film Release holds the film. Every Part it holds must be wanted or
/// available, and one outside the Job must not be another Job's, but a season pack leaves
/// those on their way to that Job: a file that also holds a skipped episode brings back
/// what the operator left out, so a pack over a season with skipped episodes loses to the
/// singles.
pub(crate) fn held(
    parsed: &ParsedRelease,
    job_parts: &[PartId],
    parts: &[Part],
) -> Result<Vec<PartId>, String> {
    let own: Vec<&Part> = parts.iter().filter(|p| job_parts.contains(&p.id)).collect();
    if own.iter().all(|part| part.season.is_none()) {
        return Ok(job_parts.to_vec());
    }
    if parsed.season_part.is_some() {
        return Err("part of a season, without naming which episodes".into());
    }
    let pack = parsed.is_season_pack();
    let named = pack
        || parsed.air_date.is_some()
        || !parsed.numbers.is_empty()
        || !parsed.absolute_numbers.is_empty();
    if !named {
        return Err("names no episode".into());
    }
    let absolutes = absolute_numbers(parts);
    let holds = |other: &&Part| -> bool {
        if pack {
            return other.season.is_some_and(|s| parsed.seasons.contains(&s));
        }
        if let Some(date) = &parsed.air_date {
            return other.release_dates.air.as_ref() == Some(date);
        }
        if !parsed.numbers.is_empty() {
            return other.season.is_some_and(|s| parsed.seasons.contains(&s))
                && other.number.is_some_and(|n| parsed.numbers.contains(&n));
        }
        absolutes
            .of(other.season, other.number)
            .is_some_and(|n| parsed.absolute_numbers.contains(&n))
    };
    let held: Vec<&Part> = parts.iter().filter(holds).collect();
    if !held.iter().any(|part| job_parts.contains(&part.id)) {
        return Err(match own.as_slice() {
            [part] => format!("does not hold {}", label(part)),
            own => format!("holds none of the Job's {} Parts", own.len()),
        });
    }
    for part in &held {
        let in_job = job_parts.contains(&part.id);
        let refused = match part.state {
            PartState::Skipped => true,
            PartState::Missing | PartState::Available => false,
            _ if pack && elsewhere(part, job_parts) => false,
            // The Job's own Parts are `searching`; anyone else's belong to another Job.
            _ => !in_job,
        };
        if refused {
            let also = if in_job { "" } else { "also " };
            return Err(format!(
                "{also}holds {}, which is {}",
                label(part),
                part.state
            ));
        }
    }
    Ok(held.iter().map(|part| part.id.clone()).collect())
}

fn absolute_numbers(parts: &[Part]) -> AbsoluteNumbers {
    AbsoluteNumbers::new(parts.iter().map(|p| (p.season, p.number)))
}

/// `part`'s Absolute number among `parts`.
pub(crate) fn absolute_number(part: &Part, parts: &[Part]) -> Option<u32> {
    absolute_numbers(parts).of(part.season, part.number)
}

pub(crate) fn label(part: &Part) -> String {
    match (part.season, part.number) {
        (Some(season), Some(number)) => format!("S{season:02}E{number:02}"),
        _ => "the film".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bowerbird_core::id::{IndexerId, ProfileId, ReleaseId, TitleId};
    use bowerbird_core::plugin::ReleaseDates;
    use bowerbird_core::{DownloadLink, ExternalIds, Kind, Profile};
    use bowerbird_parser::{FilmParser, ShowParser};
    use bowerbird_script::ScriptHost;
    use serde_json::json;

    use super::*;

    fn part_id(n: i64) -> PartId {
        format!("part_{n:017}").parse().unwrap()
    }

    fn job_id(n: u32) -> bowerbird_core::id::JobId {
        format!("job_{n:017}").parse().unwrap()
    }

    fn release(name: &str) -> Release {
        Release {
            id: ReleaseId::of(&IndexerId::new("fake"), name),
            indexer_id: IndexerId::new("fake"),
            name: name.into(),
            link: DownloadLink::marked("magnet:?", &bowerbird_core::Access::default()),
            bytes: None,
            seeders: None,
            peers: None,
            published_at: None,
            categories: Vec::new(),
            ids: ExternalIds::default(),
            info_url: None,
        }
    }

    fn title() -> Title {
        Title {
            id: TitleId::generate(),
            kind: Kind::Film,
            name: "Dune".into(),
            year: Some(2021),
            ids: ExternalIds::default(),
            poster: None,
            aliases: Vec::new(),
            profile_id: None,
            never_upgrade: false,
            follow: false,
            removed: false,
            needs_pick: false,
            tags: Vec::new(),
            show_type: None,
        }
    }

    /// Tiers best first, as `(name, expression)`.
    fn profile(tiers: &[(&str, &str)]) -> CompiledProfile {
        let tiers: Vec<serde_json::Value> = tiers
            .iter()
            .map(|(name, matches)| json!({ "name": name, "matches": matches }))
            .collect();
        let profile: Profile = serde_json::from_value(json!({ "tiers": tiers })).unwrap();
        let scripts = Arc::new(ScriptHost::new(Default::default()));
        CompiledProfile::new(&ProfileId::new("test"), &profile, &scripts).unwrap()
    }

    const BY_RESOLUTION: &[(&str, &str)] = &[
        ("1080p", r#"quality.resolution == "1080p""#),
        ("720p", r#"quality.resolution == "720p""#),
    ];

    fn run(tiers: &[(&str, &str)], names: &[&str]) -> (Vec<Judged>, Option<usize>) {
        run_refused(tiers, names, &HashMap::new())
    }

    /// As `run`, with the film's Refusals.
    fn run_refused(
        tiers: &[(&str, &str)],
        names: &[&str],
        refused: &HashMap<PartId, Vec<Refused>>,
    ) -> (Vec<Judged>, Option<usize>) {
        let releases = names.iter().map(|name| release(name)).collect();
        run_film(&profile(tiers), &HashMap::new(), refused, releases)
    }

    fn run_film(
        profile: &CompiledProfile,
        on_disk: &HashMap<PartId, Quality>,
        refused: &HashMap<PartId, Vec<Refused>>,
        releases: Vec<Release>,
    ) -> (Vec<Judged>, Option<usize>) {
        let state = if on_disk.is_empty() {
            PartState::Searching
        } else {
            PartState::Available
        };
        let film = part(1, None, None, state);
        let wanted = Wanted {
            title: &title(),
            job_parts: std::slice::from_ref(&film.id),
            parts: std::slice::from_ref(&film),
            on_disk,
            sharing: &HashMap::new(),
            refused,
            would_take: &HashMap::new(),
            by_hand: false,
        };
        decide(
            &FilmParser,
            profile,
            &RuleChain::new(),
            &wanted,
            &IndexerPriorities::new(),
            releases,
        )
    }

    /// Releases for the film on `BY_RESOLUTION`, nothing on disk.
    fn run_ranked(
        priorities: &IndexerPriorities,
        releases: Vec<Release>,
    ) -> (Vec<Judged>, Option<usize>) {
        let film = part(1, None, None, PartState::Searching);
        let wanted = Wanted {
            title: &title(),
            job_parts: std::slice::from_ref(&film.id),
            parts: std::slice::from_ref(&film),
            on_disk: &HashMap::new(),
            sharing: &HashMap::new(),
            refused: &HashMap::new(),
            would_take: &HashMap::new(),
            by_hand: false,
        };
        let profile = profile(BY_RESOLUTION);
        decide(
            &FilmParser,
            &profile,
            &RuleChain::new(),
            &wanted,
            priorities,
            releases,
        )
    }

    /// Season 4 of a show, both episodes the Job's; the best Release by `tiers` among `names`.
    fn run_show(
        tiers: &[(&str, &str)],
        on_disk: &HashMap<PartId, Quality>,
        sharing: &HashMap<PartId, Vec<PartId>>,
        names: &[&str],
    ) -> (Vec<Judged>, Option<usize>) {
        let releases = names.iter().map(|name| release(name)).collect();
        let state = |id| {
            if on_disk.contains_key(&part_id(id)) {
                PartState::Available
            } else {
                PartState::Searching
            }
        };
        let parts = [
            part(9, Some(4), Some(1), state(9)),
            part(10, Some(4), Some(2), state(10)),
        ];
        let show = Title {
            kind: Kind::Show,
            name: "Show".into(),
            year: None,
            ..title()
        };
        let wanted = Wanted {
            title: &show,
            job_parts: &[part_id(9), part_id(10)],
            parts: &parts,
            on_disk,
            sharing,
            refused: &HashMap::new(),
            would_take: &HashMap::new(),
            by_hand: false,
        };
        decide(
            &ShowParser,
            &profile(tiers),
            &RuleChain::new(),
            &wanted,
            &IndexerPriorities::new(),
            releases,
        )
    }

    fn part(id: i64, season: Option<u32>, number: Option<u32>, state: PartState) -> Part {
        Part {
            id: part_id(id),
            title_id: TitleId::generate(),
            state,
            season,
            number,
            name: None,
            release_dates: ReleaseDates::default(),
        }
    }

    #[test]
    fn a_release_holds_the_parts_it_names() {
        use PartState::{Available, Downloading, Missing, Searching, Skipped, Unreleased};
        let episode = |id, season, number, state| part(id, Some(season), Some(number), state);
        // S01E03 is outside the Scope, S02E01 has a file, S03E03 is another Job's.
        let parts = [
            episode(1, 1, 1, Searching),
            episode(2, 1, 2, Missing),
            episode(3, 1, 3, Skipped),
            episode(4, 2, 1, Available),
            episode(5, 2, 2, Missing),
            episode(6, 3, 1, Searching),
            episode(7, 3, 2, Searching),
            episode(8, 3, 3, Downloading),
            episode(9, 4, 1, Searching),
            episode(10, 4, 2, Searching),
            episode(12, 5, 1, Searching),
            episode(13, 5, 2, Unreleased),
        ];
        // Release name, the Job's Parts, the Parts it holds or why not.
        type Case<'a> = (&'a str, &'a [i64], Result<&'a [i64], &'a str>);
        let cases: &[Case<'_>] = &[
            ("Show.S01E01.1080p.WEB-DL-G", &[1], Ok(&[1])),
            ("Show.S01E01E02.1080p.WEB-DL-G", &[1], Ok(&[1, 2])),
            (
                "Show.S01E02.1080p.WEB-DL-G",
                &[1],
                Err("does not hold S01E01"),
            ),
            (
                "Show.S02E01.1080p.WEB-DL-G",
                &[1],
                Err("does not hold S01E01"),
            ),
            (
                "Show.S01E02E03.1080p.WEB-DL-G",
                &[2],
                Err("also holds S01E03, which is skipped"),
            ),
            ("Show.S04.1080p.WEB-DL-G", &[9, 10], Ok(&[9, 10])),
            (
                "Show.S01.1080p.WEB-DL-G",
                &[1],
                Err("also holds S01E03, which is skipped"),
            ),
            ("Show.S02.1080p.WEB-DL-G", &[5], Ok(&[4, 5])),
            // S03E03 is on its way: `judge` leaves it to its Job.
            ("Show.S03.1080p.WEB-DL-G", &[6, 7], Ok(&[6, 7, 8])),
            (
                "Show.S03E02E03.1080p.WEB-DL-G",
                &[6, 7],
                Err("also holds S03E03, which is downloading"),
            ),
            ("Show.S03E01E02.1080p.WEB-DL-G", &[6, 7], Ok(&[6, 7])),
            ("Show.S03E02.1080p.WEB-DL-G", &[6, 7], Ok(&[7])),
            (
                "Show.S02E02.1080p.WEB-DL-G",
                &[6, 7],
                Err("holds none of the Job's 2 Parts"),
            ),
            // #159 10.1: no pack while its season still airs.
            (
                "Show.S05.1080p.WEB-DL-G",
                &[12],
                Err("also holds S05E02, which is unreleased"),
            ),
            ("Show.1080p.WEB-DL-G", &[1], Err("names no episode")),
        ];
        for (name, job_parts, expected) in cases {
            let parsed = ShowParser.parse(name);
            let job_parts: Vec<PartId> = job_parts.iter().map(|id| part_id(*id)).collect();
            let held = held(&parsed, &job_parts, &parts);
            let expected = expected
                .map(|ids| ids.iter().map(|id| part_id(*id)).collect::<Vec<_>>())
                .map_err(str::to_owned);
            assert_eq!(held, expected, "{name}");
        }
        let parsed = FilmParser.parse("Dune.2021.1080p.WEB-DL-G");
        let film = [part(11, None, None, Missing)];
        assert_eq!(
            held(&parsed, &[film[0].id.clone()], &film),
            Ok(vec![part_id(11)])
        );
    }

    #[test]
    fn a_pack_beats_singles_only_when_the_profile_takes_it() {
        let tiers = &[
            ("1080p", r#"quality.resolution == "1080p""#),
            (
                "720p web",
                r#"quality.resolution == "720p" && quality.source == "web_dl""#,
            ),
        ];
        let names = [
            "Show.S04E01.1080p.WEB-DL-A",
            "Show.S04.720p.WEB-DL-B",
            "Show.S04E02.1080p.WEB-DL-C",
        ];
        let (judged, best) = run_show(tiers, &HashMap::new(), &HashMap::new(), &names);
        assert_eq!(best, Some(1), "a lower Tier, but both episodes: {judged:?}");
        assert_eq!(judged[1].held, [part_id(9), part_id(10)]);

        let names = ["Show.S04.720p.HDTV-B", "Show.S04E02.1080p.WEB-DL-C"];
        let (judged, best) = run_show(tiers, &HashMap::new(), &HashMap::new(), &names);
        assert_eq!(best, Some(1), "the pack fails the Profile: {judged:?}");
        assert_eq!(judged[1].held, [part_id(10)]);
    }

    #[test]
    fn a_pack_upgrades_only_if_it_betters_every_file() {
        let file = |name: &str| ShowParser.parse(name).quality;
        let both = |tag: &str| {
            HashMap::from([
                (part_id(9), file(&format!("Show.S04E01.{tag}.WEB-DL-A"))),
                (part_id(10), file(&format!("Show.S04E02.{tag}.WEB-DL-A"))),
            ])
        };
        let (judged, best) = run_show(
            BY_RESOLUTION,
            &both("720p"),
            &HashMap::new(),
            &["Show.S04.1080p.WEB-DL-B"],
        );
        assert_eq!(best, Some(0), "{judged:?}");
        assert!(
            judged[0].reason.contains("upgrade: S04E01: "),
            "{}",
            judged[0].reason
        );

        let mixed = HashMap::from([
            (part_id(9), file("Show.S04E01.720p.WEB-DL-A")),
            (part_id(10), file("Show.S04E02.1080p.WEB-DL-A")),
        ]);
        let (judged, best) = run_show(
            BY_RESOLUTION,
            &mixed,
            &HashMap::new(),
            &["Show.S04.1080p.WEB-DL-B"],
        );
        assert_eq!(best, None, "{judged:?}");
        assert!(
            judged[0].reason.starts_with("S04E02: not an upgrade: "),
            "{}",
            judged[0].reason
        );

        // Better than the one file, but only one episode missing: not taken (#325).
        let one_720p = HashMap::from([(part_id(9), file("Show.S04E01.720p.WEB-DL-A"))]);
        let (judged, best) = run_show(
            BY_RESOLUTION,
            &one_720p,
            &HashMap::new(),
            &["Show.S04.1080p.WEB-DL-B"],
        );
        assert_eq!(best, None, "{judged:?}");
        assert_eq!(judged[0].ruled_out, Some(RuledOut::OneMissing));

        // One S04E01E02 file holds both: a single would delete S04E02's file with it.
        let both_720p = HashMap::from([
            (part_id(9), file("Show.S04E01E02.720p.WEB-DL-A")),
            (part_id(10), file("Show.S04E01E02.720p.WEB-DL-A")),
        ]);
        let sharing = HashMap::from([
            (part_id(9), vec![part_id(10)]),
            (part_id(10), vec![part_id(9)]),
        ]);
        let names = [
            "Show.S04E01.1080p.WEB-DL-B",
            "Show.S04E01E02.1080p.WEB-DL-C",
        ];
        let (judged, best) = run_show(BY_RESOLUTION, &both_720p, &sharing, &names);
        assert_eq!(best, Some(1), "{judged:?}");
        assert_eq!(judged[0].reason, "its file also holds S04E02");
    }

    #[test]
    fn anime_absolute_numbers_count_across_seasons() {
        let episode = |id, season, number| part(id, Some(season), Some(number), PartState::Missing);
        let parts = [
            episode(1, 0, 1),
            episode(2, 1, 1),
            episode(3, 1, 2),
            episode(4, 2, 1),
        ];
        let parsed = ShowParser.parse("[SubsPlease] Frieren - 03 (1080p) [ABCD1234].mkv");
        assert_eq!(parsed.absolute_numbers, [3], "{parsed:?}");
        assert_eq!(
            held(&parsed, &[parts[3].id.clone()], &parts),
            Ok(vec![part_id(4)])
        );
    }

    #[test]
    fn the_highest_tier_wins_then_the_revision() {
        let (judged, best) = run(
            BY_RESOLUTION,
            &[
                "Dune.2021.720p.WEB-DL-A",
                "Dune.2021.1080p.WEB-DL-B",
                "Dune.2021.1080p.BluRay-C",
                "Dune.2021.2160p.WEB-DL-D",
                "Arrival.2016.1080p.WEB-DL-E",
                "Dune.2021.REPACK.720p.WEB-DL-F",
            ],
        );
        let best = best.unwrap();
        assert!([1, 2].contains(&best), "{judged:?}");
        assert_eq!(judged[1].reason, "1080p");
        let by = decided_by(&judged, best, &IndexerPriorities::new());
        assert_eq!(by, (DecidedBy::Tie, 4), "nothing else sets B and C apart");
        assert_eq!(judged[3].outcome, StepOutcome::Rejected);
        assert!(
            judged[3]
                .reason
                .starts_with("in no Tier of test: WEB-DL 2160p"),
            "{}",
            judged[3].reason
        );
        assert_eq!(judged[4].outcome, StepOutcome::Rejected);
        assert_eq!(
            judged[4].decision.as_ref().map(|d| d.rules.len()),
            Some(4),
            "every Rule runs after a reject"
        );
        assert_eq!(judged[5].reason, "720p, revision 2");
    }

    #[test]
    fn what_decided_names_the_first_ranking_that_differs() {
        let (judged, best) = run(
            BY_RESOLUTION,
            &["Dune.2021.720p.WEB-DL-A", "Dune.2021.REPACK.720p.WEB-DL-B"],
        );
        assert_eq!(best, Some(1), "{judged:?}");
        assert_eq!(
            decided_by(&judged, 1, &IndexerPriorities::new()),
            (DecidedBy::Revision, 2)
        );
        let (judged, best) = run(
            BY_RESOLUTION,
            &["Dune.2021.720p.WEB-DL-A", "Dune.2021.1080p.WEB-DL-B"],
        );
        assert_eq!(
            decided_by(&judged, best.unwrap(), &IndexerPriorities::new()),
            (DecidedBy::Tier, 2)
        );
        let (judged, best) = run(BY_RESOLUTION, &["Dune.2021.720p.WEB-DL-A"]);
        assert_eq!(
            decided_by(&judged, best.unwrap(), &IndexerPriorities::new()),
            (DecidedBy::Only, 1)
        );
    }

    #[test]
    fn a_refused_release_loses_to_the_next_best() {
        let names = [
            "Dune.2021.720p.WEB-DL-A",
            "Dune.2021.1080p.BluRay-B",
            "Dune.2021.1080p.WEB-DL-C",
        ];
        let refused = |names: &[&str]| {
            let refused = names.iter().map(|name| Refused {
                job_id: job_id(1),
                release_name: name.to_ascii_lowercase(),
                reason: "stalled: no data for 20 minutes".into(),
            });
            HashMap::from([(part_id(1), refused.collect())])
        };
        let (_, best) = run_refused(BY_RESOLUTION, &names, &HashMap::new());
        assert!(matches!(best, Some(1 | 2)), "the two 1080p tie");
        let (judged, best) = run_refused(BY_RESOLUTION, &names, &refused(&names[1..2]));
        assert_eq!(best, Some(2), "{judged:?}");
        assert_eq!(
            judged[1].reason,
            "given up on before: stalled: no data for 20 minutes"
        );
        let (_, best) = run_refused(BY_RESOLUTION, &names, &refused(&names[1..]));
        assert_eq!(best, Some(0), "the 720p is all that is left");
        let (_, best) = run_refused(BY_RESOLUTION, &names, &refused(&names));
        assert_eq!(best, None);
    }

    #[test]
    fn a_tier_that_fails_matches_nothing() {
        let tiers = &[("big", "quality.size > 1GB")];
        let (judged, best) = run(tiers, &["Dune.2021.1080p.WEB-DL-A"]);
        assert_eq!(best, None, "no size, so no Tier: {judged:?}");
        assert_eq!(judged[0].outcome, StepOutcome::Rejected);
    }

    /// #323: the best near miss says what it lacked, in words where it can be.
    #[test]
    fn a_miss_says_what_the_best_release_lacked() {
        let id = ProfileId::new("4k-bluray");
        let builtin = bowerbird_rules::builtin_profiles().remove(&id).unwrap();
        let scripts = Arc::new(ScriptHost::new(Default::default()));
        let profile = CompiledProfile::new(&id, &builtin, &scripts).unwrap();
        let sized = |name: &str, bytes: u64| Release {
            bytes: Some(bytes),
            ..release(name)
        };
        let releases = vec![
            sized(
                "Dune.2021.2160p.BluRay.REMUX.HEVC.HDR10.TrueHD-A",
                65_800_000_000,
            ),
            sized("Dune.2021.1080p.WEB-DL-B", 8_000_000_000),
        ];
        let (judged, best) = run_film(&profile, &HashMap::new(), &HashMap::new(), releases);
        assert_eq!(best, None, "{judged:?}");
        let miss = missed(&judged, &job_id(1), &[part_id(1)], &profile, Vec::new());
        let words = missed_words(&miss);
        assert!(
            words.ends_with("65.8 GB, over this Profile's 55 GB"),
            "{words}"
        );

        // Wordless: the expression is left for the UI's Details.
        let (judged, _) = run_film(
            &profile,
            &HashMap::new(),
            &HashMap::new(),
            vec![sized("Dune.2021.1080p.WEB-DL-B", 30_000_000_000)],
        );
        let miss = missed(&judged, &job_id(1), &[part_id(1)], &profile, Vec::new());
        let lacked = miss.best.and_then(|best| best.lacked).unwrap();
        assert_eq!(lacked.false_part, r#"quality.resolution == "2160p""#);
        assert_eq!(lacked.words, None);
    }

    /// #181: a film held in 1080p on `4k-preferred` is replaced
    /// when a 4K release appears, and that 4K file is not replaced by another of a size.
    #[test]
    fn a_4k_release_replaces_1080p_and_a_near_identical_one_does_not() {
        const GB: u64 = 1_000_000_000;
        let id = ProfileId::new("4k-preferred");
        let builtin = bowerbird_rules::builtin_profiles().remove(&id).unwrap();
        let scripts = Arc::new(ScriptHost::new(Default::default()));
        let profile = CompiledProfile::new(&id, &builtin, &scripts).unwrap();
        let sized = |name: &str, gb: u64| Release {
            bytes: Some(gb * GB),
            ..release(name)
        };
        let on_disk = |name: &str, gb: u64| {
            let quality = FilmParser.parse(name).quality.with_size(Some(gb * GB));
            HashMap::from([(part_id(1), quality)])
        };

        let hd = on_disk("Dune (2021) [Bluray-1080p].mkv", 12);
        assert!(profile.wants_upgrade(&hd[&part_id(1)]));
        let releases = vec![
            sized("Dune.2021.1080p.BluRay.REMUX-A", 30),
            sized("Dune.2021.2160p.UHD.BluRay.x265-B", 22),
        ];
        let (judged, best) = run_film(&profile, &hd, &HashMap::new(), releases);
        assert_eq!(best, Some(1), "{judged:?}");
        assert!(
            judged[1]
                .reason
                .contains("upgrade: 4K Blu-ray is above 1080p Blu-ray"),
            "{}",
            judged[1].reason
        );
        assert!(
            judged[0].reason.contains("near-identical"),
            "{}",
            judged[0].reason
        );

        let uhd = on_disk("Dune (2021) [Bluray-2160p].mkv", 22);
        assert!(!profile.wants_upgrade(&uhd[&part_id(1)]), "the top Tier");
        let releases = vec![sized("Dune.2021.2160p.UHD.BluRay.x265-C", 23)];
        let (judged, best) = run_film(&profile, &uhd, &HashMap::new(), releases);
        assert_eq!(best, None, "{judged:?}");
        assert!(
            judged[0].reason.contains("near-identical"),
            "{}",
            judged[0].reason
        );

        // A scan took this in under a plain name: no source, so in no Tier. It may be a
        // remux, so nothing replaces it.
        let plain = on_disk("Dune (2021) 2160p.mkv", 60);
        assert!(!profile.wants_upgrade(&plain[&part_id(1)]));
        let releases = vec![sized("Dune.2021.1080p.WEB-DL.x264-D", 8)];
        let (judged, best) = run_film(&profile, &plain, &HashMap::new(), releases);
        assert_eq!(best, None, "{judged:?}");
        assert!(
            judged[0].reason.contains("it is kept"),
            "{}",
            judged[0].reason
        );
    }

    fn offered(indexer: &str, name: &str, seeders: Option<u32>, gb: Option<u64>) -> Release {
        let indexer_id = IndexerId::new(indexer);
        Release {
            id: ReleaseId::of(&indexer_id, name),
            indexer_id,
            seeders,
            bytes: gb.map(|gb| gb * 1_000_000_000),
            ..release(name)
        }
    }

    #[test]
    fn among_equals_seeders_then_the_indexer_then_the_smaller_file_decide() {
        let priorities = IndexerPriorities::from([(IndexerId::new("first"), 1)]);
        let a = "Dune.2021.1080p.WEB-DL-A";
        let b = "Dune.2021.1080p.WEB-DL-B";
        // Two equal Releases but for the given; the one that wins and why.
        type Case = (Release, Release, usize, DecidedBy);
        let cases: Vec<Case> = vec![
            (
                offered("x", a, Some(40), Some(10)),
                offered("x", b, Some(400), Some(10)),
                1,
                DecidedBy::Seeders,
            ),
            (
                offered("x", a, None, Some(10)),
                offered("x", b, Some(1), Some(10)),
                1,
                DecidedBy::Seeders,
            ),
            (
                offered("x", a, Some(400), Some(12)),
                offered("first", b, Some(410), Some(12)),
                1,
                DecidedBy::Indexer,
            ),
            (
                offered("first", a, Some(400), Some(12)),
                offered("x", b, Some(4000), Some(8)),
                1,
                DecidedBy::Seeders,
            ),
            (
                offered("x", a, Some(51), Some(12)),
                offered("x", b, Some(50), Some(8)),
                1,
                DecidedBy::Size,
            ),
            (
                offered("x", a, Some(50), Some(8)),
                offered("x", b, Some(50), None),
                0,
                DecidedBy::Size,
            ),
            (
                offered("x", a, Some(500), Some(10)),
                offered("x", "Dune.2021.REPACK.1080p.WEB-DL-B", Some(5), Some(20)),
                1,
                DecidedBy::Revision,
            ),
        ];
        for (first, second, winner, by) in cases {
            let names = [first.name.clone(), second.name.clone()];
            let (judged, best) = run_ranked(&priorities, vec![first, second]);
            assert_eq!(best, Some(winner), "{names:?}: {judged:?}");
            assert_eq!(
                decided_by(&judged, winner, &priorities),
                (by, 2),
                "{names:?}"
            );
        }
    }

    #[test]
    fn the_same_releases_in_any_order_give_the_same_pick() {
        let releases = vec![
            offered("x", "Dune.2021.1080p.WEB-DL-A", Some(50), Some(10)),
            offered("y", "Dune.2021.1080p.WEB-DL-B", Some(60), Some(10)),
            offered("x", "Dune.2021.1080p.WEB-DL-C", Some(70), Some(10)),
            offered("y", "Dune.2021.1080p.BluRay-D", None, None),
            offered("x", "Dune.2021.720p.WEB-DL-E", Some(900), Some(4)),
        ];
        let pick = |releases: Vec<Release>| {
            let (judged, best) = run_ranked(&IndexerPriorities::new(), releases);
            let best = best.unwrap();
            let by = decided_by(&judged, best, &IndexerPriorities::new()).0;
            (judged[best].release.name.clone(), by)
        };
        let expected = pick(releases.clone());
        assert_eq!(
            expected.1,
            DecidedBy::Tie,
            "A, B and C are equal: {expected:?}"
        );
        let mut rotated = releases;
        for _ in 0..4 {
            rotated.rotate_left(1);
            assert_eq!(pick(rotated.clone()), expected);
            rotated.reverse();
            assert_eq!(pick(rotated.clone()), expected);
        }
    }

    /// #159 2.6: only a better Tier replaces a placed file. Seeders, the Indexer, the
    /// size and a REPACK only choose among Releases.
    #[test]
    fn a_release_that_wins_only_below_the_tier_is_no_upgrade() {
        let profile = profile(BY_RESOLUTION);
        let on_disk = HashMap::from([(
            part_id(1),
            FilmParser
                .parse("Dune.2021.1080p.WEB-DL-OLD")
                .quality
                .with_size(Some(20_000_000_000)),
        )]);
        let releases = vec![
            offered("x", "Dune.2021.REPACK.1080p.WEB-DL-A", Some(5000), Some(2)),
            offered("y", "Dune.2021.1080p.BluRay-B", Some(5000), Some(2)),
        ];
        let (judged, best) = run_film(&profile, &on_disk, &HashMap::new(), releases);
        assert_eq!(best, None, "{judged:?}");
        for judged in &judged {
            assert_eq!(judged.ruled_out, Some(RuledOut::NotUpgrade), "{judged:?}");
        }
        let releases = vec![offered("x", "Dune.2021.1080p.WEB-DL-C", Some(1), Some(20))];
        let on_720p = HashMap::from([(
            part_id(1),
            FilmParser.parse("Dune.2021.720p.WEB-DL-OLD").quality,
        )]);
        let (_, best) = run_film(&profile, &on_720p, &HashMap::new(), releases);
        assert_eq!(best, Some(0), "a better Tier is");
    }
}

//! The Decide stage: parse each Release, find the Parts it holds, run the Profile's rule
//! chain, pick the best. A Release that holds a Part with a media file on disk is
//! accepted only as an upgrade over that file.

use std::collections::HashMap;

use bowerbird_core::id::PartId;
use bowerbird_core::plugin::{Candidate, Parser, Verdict};
use bowerbird_core::{AbsoluteNumbers, ParsedRelease, Part, PartState, Profile, Release, Title};
use bowerbird_rules::{ChainDecision, OnDisk, RuleChain};

use crate::job::StepOutcome;
use crate::refusal::Refused;

/// One Release after the rule chain.
#[derive(Debug, Clone)]
pub(crate) struct Judged {
    pub release: Release,
    /// `accepted`, `rejected`, or `failed` when a Rule errored.
    pub outcome: StepOutcome,
    pub reason: String,
    /// `None` when a Rule failed or the Release holds none of the Job's Parts.
    pub decision: Option<ChainDecision>,
    /// The Parts it holds; empty when refused before the rule chain.
    pub held: Vec<PartId>,
}

impl Judged {
    pub fn score(&self) -> i32 {
        self.decision.as_ref().map_or(0, |d| d.score)
    }
}

/// What a Job decides for: its Title and Parts, and every Part of the Title, which a
/// Release may hold too.
pub(crate) struct Wanted<'a> {
    pub title: &'a Title,
    pub job_parts: &'a [PartId],
    pub parts: &'a [Part],
    /// The newest live media file of each `available` Part.
    pub on_disk: &'a HashMap<PartId, OnDisk>,
    /// For a Part in `on_disk` whose file is multi-episode, the other Parts it holds.
    pub sharing: &'a HashMap<PartId, Vec<PartId>>,
    /// Releases given up on for a Part: one refused for any Part it holds is rejected.
    pub refused: &'a HashMap<PartId, Vec<Refused>>,
}

/// Judges every Release and returns the index of the winner among the accepted: the one
/// holding the most Parts, so a pack beats the singles it covers, then the highest
/// score, then the first found.
pub(crate) fn decide(
    parser: &dyn Parser,
    profile: &Profile,
    chain: &RuleChain,
    wanted: &Wanted<'_>,
    releases: Vec<Release>,
) -> (Vec<Judged>, Option<usize>) {
    let mut judged = Vec::with_capacity(releases.len());
    for release in releases {
        judged.push(judge(parser, profile, chain, wanted, release));
    }
    let rank = |judged: &Judged| (judged.held.len(), judged.score());
    let mut best: Option<usize> = None;
    for (index, candidate) in judged.iter().enumerate() {
        if candidate.outcome != StepOutcome::Accepted {
            continue;
        }
        if best.is_none_or(|best| rank(candidate) > rank(&judged[best])) {
            best = Some(index);
        }
    }
    (judged, best)
}

fn judge(
    parser: &dyn Parser,
    profile: &Profile,
    chain: &RuleChain,
    wanted: &Wanted<'_>,
    release: Release,
) -> Judged {
    let parsed = parser.parse(&release.name);
    let held = match held(&parsed, wanted.job_parts, wanted.parts) {
        Ok(held) => held,
        Err(reason) => {
            return Judged {
                release,
                outcome: StepOutcome::Rejected,
                reason,
                decision: None,
                held: Vec::new(),
            };
        }
    };
    let refusal = held.iter().find_map(|part_id| {
        let refused = wanted.refused.get(part_id)?;
        refused.iter().find(|refused| refused.is(&release.name))
    });
    if let Some(refusal) = refusal {
        return Judged {
            reason: format!("refused before: {}", refusal.reason),
            release,
            outcome: StepOutcome::Rejected,
            decision: None,
            held,
        };
    }
    let candidate = Candidate {
        release: &release,
        parsed: &parsed,
        title: wanted.title,
        profile,
        part_count: u32::try_from(held.len()).unwrap_or(u32::MAX),
    };
    let (outcome, reason, decision) = match chain.decide(&candidate) {
        Ok(decision) if decision.verdict == Verdict::Accept => {
            match upgrades(profile, wanted, &held, &parsed) {
                Err(refusal) => (StepOutcome::Rejected, refusal, Some(decision)),
                Ok(None) => (
                    StepOutcome::Accepted,
                    format!("score {}", decision.score),
                    Some(decision),
                ),
                Ok(Some(upgrade)) => (
                    StepOutcome::Accepted,
                    format!("score {}, upgrade: {upgrade}", decision.score),
                    Some(decision),
                ),
            }
        }
        Ok(decision) => {
            let reasons: Vec<String> = decision
                .rejections()
                .map(|r| format!("{}: {}", r.rule, r.decision.reason))
                .collect();
            (StepOutcome::Rejected, reasons.join("; "), Some(decision))
        }
        Err(error) => (StepOutcome::Failed, format!("a Rule failed: {error}"), None),
    };
    Judged {
        release,
        outcome,
        reason,
        decision,
        held,
    }
}

/// Why each held Part with a file is upgraded, `None` when none has one, or the refusal
/// for the first that would not be: a pack must better every file it replaces, and must
/// hold every Part a multi-episode file it replaces holds, or the others lose their file.
fn upgrades(
    profile: &Profile,
    wanted: &Wanted<'_>,
    held: &[PartId],
    parsed: &ParsedRelease,
) -> Result<Option<String>, String> {
    let find = |part_id: &PartId| wanted.parts.iter().find(|p| p.id == *part_id);
    let mut reasons = Vec::new();
    for part_id in held {
        let Some(on_disk) = wanted.on_disk.get(part_id) else {
            continue;
        };
        let named = |reason: String| match find(part_id) {
            Some(part) if held.len() > 1 => format!("{}: {reason}", label(part)),
            _ => reason,
        };
        let sharing = wanted.sharing.get(part_id).map_or(&[][..], Vec::as_slice);
        if let Some(other) = sharing.iter().find(|other| !held.contains(other)) {
            let other = find(other).map_or_else(|| format!("part {other}"), label);
            return Err(named(format!("its file also holds {other}")));
        }
        let upgrade = bowerbird_rules::upgrade(profile, on_disk, parsed);
        if let Some(refusal) = upgrade.refusal() {
            return Err(named(refusal));
        }
        reasons.push(named(upgrade.reason));
    }
    Ok((!reasons.is_empty()).then(|| reasons.join("; ")))
}

/// The Parts a Release holds, at least one of the Job's among them, or why it is
/// refused. A film Release holds the film. Every Part it holds must be wanted or
/// available, and one outside the Job must not be another Job's: a file that also holds
/// a skipped episode brings back what the operator left out, so a pack over a season with
/// skipped episodes loses to the singles.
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
        _ => format!("part {}", part.id),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bowerbird_core::id::{IndexerId, ReleaseId, TitleId};
    use bowerbird_core::plugin::ReleaseDates;
    use bowerbird_core::{DownloadLink, ExternalIds, Kind};
    use bowerbird_parser::{FilmParser, SeriesParser};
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
            link: DownloadLink::new("magnet:?"),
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
            library_id: None,
            follow: false,
            removed: false,
        }
    }

    fn run(rules: serde_json::Value, names: &[&str]) -> (Vec<Judged>, Option<usize>) {
        run_refused(rules, names, &HashMap::new())
    }

    /// As `run`, with the film's Refusals.
    fn run_refused(
        rules: serde_json::Value,
        names: &[&str],
        refused: &HashMap<PartId, Vec<Refused>>,
    ) -> (Vec<Judged>, Option<usize>) {
        let profile: Profile = serde_json::from_value(json!({ "rules": rules })).unwrap();
        let scripts = Arc::new(ScriptHost::new(Default::default()));
        let chain = RuleChain::new(&profile, &scripts).unwrap();
        let releases = names.iter().map(|name| release(name)).collect();
        let film = part(1, None, None, PartState::Missing);
        let wanted = Wanted {
            title: &title(),
            job_parts: std::slice::from_ref(&film.id),
            parts: std::slice::from_ref(&film),
            on_disk: &HashMap::new(),
            sharing: &HashMap::new(),
            refused,
        };
        decide(&FilmParser, &profile, &chain, &wanted, releases)
    }

    /// Season 4 of a show, both episodes the Job's; the best Release by `rules` among `names`.
    fn run_show(
        rules: serde_json::Value,
        on_disk: &HashMap<PartId, OnDisk>,
        sharing: &HashMap<PartId, Vec<PartId>>,
        names: &[&str],
    ) -> (Vec<Judged>, Option<usize>) {
        let profile: Profile = serde_json::from_value(rules).unwrap();
        let scripts = Arc::new(ScriptHost::new(Default::default()));
        let chain = RuleChain::new(&profile, &scripts).unwrap();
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
            kind: Kind::Series,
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
        };
        decide(&SeriesParser, &profile, &chain, &wanted, releases)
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
        use PartState::{Available, Downloading, Missing, Searching, Skipped};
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
            (
                "Show.S03.1080p.WEB-DL-G",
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
            ("Show.1080p.WEB-DL-G", &[1], Err("names no episode")),
        ];
        for (name, job_parts, expected) in cases {
            let parsed = SeriesParser.parse(name);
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
        let rules = json!({ "rules": [
            { "rule": "resolution", "arguments": { "scores": { "1080p": 100, "720p": 50 } } },
            { "rule": "source", "arguments": { "scores": { "web_dl": 10 } } },
        ] });
        let names = [
            "Show.S04E01.1080p.WEB-DL-A",
            "Show.S04.720p.WEB-DL-B",
            "Show.S04E02.1080p.WEB-DL-C",
        ];
        let (judged, best) = run_show(rules.clone(), &HashMap::new(), &HashMap::new(), &names);
        assert_eq!(
            best,
            Some(1),
            "a lower score, but both episodes: {judged:?}"
        );
        assert_eq!(judged[1].held, [part_id(9), part_id(10)]);

        let names = ["Show.S04.720p.HDTV-B", "Show.S04E02.1080p.WEB-DL-C"];
        let (judged, best) = run_show(rules, &HashMap::new(), &HashMap::new(), &names);
        assert_eq!(best, Some(1), "the pack fails the Profile: {judged:?}");
        assert_eq!(judged[1].held, [part_id(10)]);
    }

    #[test]
    fn a_pack_upgrades_only_if_it_betters_every_file() {
        let rules = json!({
            "rules": [{ "rule": "resolution", "arguments": { "scores": { "720p": 1, "1080p": 100 } } }],
            "upgrade": { "allowed": true, "cutoff": { "resolution": "1080p" } },
        });
        let file = |name: &str| {
            let parsed = SeriesParser.parse(name);
            OnDisk {
                quality: parsed.quality,
                revision: parsed.revision,
            }
        };
        let one_720p = HashMap::from([(part_id(9), file("Show.S04E01.720p.WEB-DL-A"))]);
        let (judged, best) = run_show(
            rules.clone(),
            &one_720p,
            &HashMap::new(),
            &["Show.S04.1080p.WEB-DL-B"],
        );
        assert_eq!(best, Some(0), "{judged:?}");
        assert!(
            judged[0].reason.contains("upgrade: S04E01: "),
            "{}",
            judged[0].reason
        );

        let one_1080p = HashMap::from([(part_id(9), file("Show.S04E01.1080p.WEB-DL-A"))]);
        let (judged, best) = run_show(
            rules.clone(),
            &one_1080p,
            &HashMap::new(),
            &["Show.S04.1080p.WEB-DL-B"],
        );
        assert_eq!(best, None, "{judged:?}");
        assert!(
            judged[0].reason.starts_with("S04E01: not an upgrade: "),
            "{}",
            judged[0].reason
        );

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
        let (judged, best) = run_show(rules, &both_720p, &sharing, &names);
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
        let parsed = SeriesParser.parse("[SubsPlease] Frieren - 03 (1080p) [ABCD1234].mkv");
        assert_eq!(parsed.absolute_numbers, [3], "{parsed:?}");
        assert_eq!(
            held(&parsed, &[parts[3].id.clone()], &parts),
            Ok(vec![part_id(4)])
        );
    }

    #[test]
    fn highest_accepted_score_wins_and_ties_keep_the_first() {
        let rules = json!([
            { "rule": "title_match" },
            { "rule": "resolution", "arguments": { "scores": { "1080p": 100, "720p": 50 } } },
        ]);
        let (judged, best) = run(
            rules,
            &[
                "Dune.2021.720p.WEB-DL-A",
                "Dune.2021.1080p.WEB-DL-B",
                "Dune.2021.1080p.BluRay-C",
                "Dune.2021.2160p.WEB-DL-D",
                "Arrival.2016.1080p.WEB-DL-E",
            ],
        );
        assert_eq!(best, Some(1), "{judged:?}");
        assert_eq!(judged[3].outcome, StepOutcome::Rejected);
        assert!(
            judged[3].reason.starts_with("resolution: "),
            "{}",
            judged[3].reason
        );
        assert_eq!(judged[4].outcome, StepOutcome::Rejected);
        assert_eq!(
            judged[4].decision.as_ref().map(|d| d.rules.len()),
            Some(2),
            "every Rule runs after a reject"
        );
    }

    #[test]
    fn a_refused_release_loses_to_the_next_best() {
        let rules = json!([
            { "rule": "resolution", "arguments": { "scores": { "1080p": 100, "720p": 50 } } },
        ]);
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
        let (_, best) = run_refused(rules.clone(), &names, &HashMap::new());
        assert_eq!(best, Some(1));
        let (judged, best) = run_refused(rules.clone(), &names, &refused(&names[1..2]));
        assert_eq!(best, Some(2), "{judged:?}");
        assert_eq!(
            judged[1].reason,
            "refused before: stalled: no data for 20 minutes"
        );
        let (_, best) = run_refused(rules.clone(), &names, &refused(&names[1..]));
        assert_eq!(best, Some(0), "the 720p is all that is left");
        let (_, best) = run_refused(rules, &names, &refused(&names));
        assert_eq!(best, None);
    }

    #[test]
    fn a_failing_rule_drops_the_release_with_its_error() {
        let rules = json!([{ "rule": "script", "arguments": {
            "source": "fn decide(c) { throw \"script threw\" }"
        } }]);
        let (judged, best) = run(rules, &["Dune.2021.1080p"]);
        assert_eq!(best, None);
        assert_eq!(judged[0].outcome, StepOutcome::Failed);
        assert!(
            judged[0].reason.contains("script threw"),
            "{}",
            judged[0].reason
        );
    }
}

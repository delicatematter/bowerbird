//! The Decide stage: parse each Release, find the Parts it holds, find the Level of the
//! Profile it meets, run the rule chain, pick the best. A Release that holds a Part with a
//! media file on disk is accepted only when it is better than that file.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bowerbird_core::id::{IndexerId, JobId, PartId, TitleId};
use bowerbird_core::plugin::{Candidate, EpisodeOrder, NameChecks, Parser, Verdict};
use bowerbird_core::reading::{Evidence, Named, Orders, PackReading, Reading};
use bowerbird_core::store::StoreError;
use bowerbird_core::want::PartActivity;
use bowerbird_core::{
    AbsoluteNumbers, BestMissed, Kind, Language, Languages, MissCause, Missed, ParsedRelease, Part,
    PartState, Quality, Release, SearchTerms, Spoken, Title, language_words,
};
use bowerbird_core::{Comparison, ComparisonReason, DecidedBy, Fact, Facts, Score, words};
use bowerbird_profiles::{
    ChainDecision, CompiledProfile, Fit, Measured, OnDisk, Provenance, Rank, Running, Scored,
    TrackerOrder, Unmet,
};
use bowerbird_titles::want::{self, TrackerOrderOf};
use rusqlite::Connection;

use crate::job::{Collect, Collected, Ranking, RuledOut, StepOutcome};
use crate::plugins::Indexers;
use crate::refusal::Refused;
use crate::same_file::{self, FileLists, HeldAs, PlacedFrom, SameParts};

/// One Release after the rule chain.
#[derive(Debug, Clone)]
pub(crate) struct Judged {
    pub release: Release,
    /// `accepted` or `rejected`.
    pub outcome: StepOutcome,
    pub reason: String,
    /// `None` when accepted.
    pub ruled_out: Option<RuledOut>,
    /// `Some` for every Release of another title; `None` when ruled out by its Parts or a
    /// Refusal, which `title_match` passed.
    pub decision: Option<ChainDecision>,
    /// The Parts it would bring, which the Job keeps if it wins; empty for another Title,
    /// and when its Parts rule it out. A season pack's are the episodes it fills and those it betters.
    pub held: Vec<PartId>,
    /// An Unsure one's Job Parts its readings name; empty for any other.
    pub readings: Vec<PartId>,
    /// The Level it meets.
    pub fit: Option<Fit>,
    /// Why it meets no Level; `None` when it meets one or was refused before the Profile
    /// judged it.
    pub unmet: Option<Unmet>,
    /// `unmet` in words, read after its Quality.
    pub lacked: Option<String>,
    /// From the name: 2 and up for a PROPER or REPACK.
    pub revision: u8,
    /// Its language standing on `engine.languages`.
    pub spoken: Spoken,
    /// Every language it holds, `spoken.language` among them.
    pub audio: Vec<Language>,
    /// Size per Part it is measured over; with none, the whole Release.
    pub quality: Quality,
    /// How many Parts `quality`'s size is each one's of.
    pub sized_over: usize,
    /// Its whole size against the running time of every Part it holds.
    pub measured: Measured,
    /// Against each held file it would replace, Parts that share a verdict as one.
    pub compared: Vec<Comparison>,
    /// Every row's, ruled out or not; one that meets no Level gets no `on_target` or HDR
    /// rows (the Tuner shows it).
    pub score: Score,
    /// A season pack.
    pub full_season: bool,
    /// A pack of more than one season, the last choice (4.5).
    pub several_seasons: bool,
    /// Passed over as such a pack while it would bring episodes of a season whose own
    /// search has not run: the Job waits for that search before it chooses.
    pub waits: bool,
    /// It is, or may be, the file of every Part it holds.
    pub same: SameParts,
}

impl Judged {
    /// It is the file held.
    pub(crate) fn held_file(&self) -> bool {
        matches!(
            self.same.whole(),
            Some(HeldAs::Kept | HeldAs::Recognized(_))
        )
    }

    /// It may be the file held: its file list is not read.
    pub(crate) fn maybe_held(&self) -> bool {
        self.same.whole() == Some(HeldAs::Maybe)
    }

    /// The Level it was judged against: the one it meets, else the one it missed.
    pub(crate) fn level(&self) -> Option<usize> {
        self.fit
            .map(|fit| fit.level)
            .or_else(|| self.unmet.and_then(Unmet::level))
    }

    /// Read only for an accepted one, which meets a Level and has a score.
    pub(crate) fn rank(&self) -> Rank {
        Rank {
            level: self.fit.map_or(usize::MAX, |fit| fit.level),
            score: self.score.clone(),
            bytes_per_hour: self.fit.and_then(|fit| fit.bytes_per_hour),
            revision: self.revision,
            seeders: self.release.seeders,
            release_id: self.release.id.clone(),
        }
    }

    /// The comparison that decided.
    pub(crate) fn against(&self) -> Option<&Comparison> {
        let refused = self.ruled_out == Some(RuledOut::NotUpgrade);
        (self.compared.iter())
            .find(|compared| compared.better != refused)
            .or(self.compared.first())
    }

    /// Its facts, those of [`Self::against`] when a file was held, so that a row never shows two
    /// scores (4.54). `None` when it meets no Level.
    pub(crate) fn facts(&self, profile: &CompiledProfile) -> Option<Facts> {
        if let Some(compared) = self.against() {
            return Some(compared.release.clone());
        }
        let fit = self.fit.as_ref()?;
        Some(profile.offered_facts(
            (&self.quality, fit, self.spoken),
            Some(self.release.indexer_id.clone()),
            self.score.clone(),
        ))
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

/// A Part's file.
#[derive(Debug, Clone)]
pub(crate) struct Held {
    /// Size per Part.
    pub quality: Quality,
    pub measured: Measured,
    /// A person picked its Release: no Release betters it until they ask again.
    pub picked: bool,
    /// The languages its Release's name, else its own name, states.
    pub stated: Vec<Language>,
    /// Its name says `MULTi` or the like.
    pub several_tracks: bool,
    /// The Tracker its Release came from; `None` for an adopted file not recognized as one.
    pub indexer_id: Option<IndexerId>,
    /// `None` for an adopted file.
    pub placed_from: Option<PlacedFrom>,
    /// The Release an adopted file was recognized as, or that Radarr or Sonarr grabbed it as.
    pub recognized_as: Option<PlacedFrom>,
    /// How long the file is; a film's pieces together.
    pub bytes: u64,
}

impl Held {
    /// Its language, where the Title's list puts it.
    pub fn spoken(&self, languages: &Languages) -> Spoken {
        languages.spoken_of(&self.stated, self.several_tracks)
    }

    /// The held file as an `OnDisk`.
    pub fn on_disk(&self) -> OnDisk {
        OnDisk {
            stated: self.stated.clone(),
            several_tracks: self.several_tracks,
            quality: self.quality,
            measured: self.measured,
            incomplete: false,
        }
    }
}

/// A Release as it is held against a file it would replace.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Offered<'a> {
    /// Size per Part.
    pub quality: &'a Quality,
    pub fit: &'a Fit,
    pub spoken: Spoken,
    /// `None` for `release_explain`'s, which no Tracker listed.
    pub tracker: Option<&'a IndexerId>,
    /// Whose order reads each side's Tracker number.
    pub order: &'a TrackerOrder,
    /// The Title's, whose upgrade threshold applies.
    pub kind: Kind,
}

impl Offered<'_> {
    /// A held file of no known Tracker is compared with Tracker points left out on both
    /// sides: a preference alone never replaces a file nothing is known about.
    fn provenance(&self, held: &Held) -> Provenance {
        Provenance {
            held: held.indexer_id.clone(),
            held_tracker: self.order.points(held.indexer_id.as_ref()),
            offered: self.tracker.cloned(),
            offered_tracker: match held.indexer_id {
                Some(_) => self.order.points(self.tracker),
                None => 0,
            },
        }
    }
}

/// What a Job decides for: its Title and Parts, and every Part of the Title, which a
/// Release may hold too.
pub(crate) struct Wanted<'a> {
    pub title: &'a Title,
    pub languages: &'a Languages,
    /// `storage.allow_unchecked_files`, which placement also reads.
    pub allow_unchecked_files: bool,
    pub names: NameChecks,
    pub job_parts: &'a [PartId],
    /// A pick's Parts a season pack is read for (`pack_parts`, 4.47). `None` for a Job: its
    /// season is the one holding a Part of `job_parts`, read for every Part the Want covers.
    pub pack_for: Option<&'a [PartId]>,
    pub parts: &'a [Part],
    /// The Title's other Episode orders, over `parts`.
    pub orders: &'a Orders<'a>,
    /// The newest live media file of each `available` Part.
    pub on_disk: &'a HashMap<PartId, Held>,
    /// A Part's file that is incomplete, so not in `on_disk`: shown in the comparison as
    /// `held_incomplete`, never judged but for whether the Release is its own (5.8).
    pub incomplete: &'a HashMap<PartId, Held>,
    /// For a Part in `on_disk` whose file is multi-episode, the other Parts it holds.
    pub sharing: &'a HashMap<PartId, Vec<PartId>>,
    /// Releases refused for a Part: one refused for any Part it holds is rejected.
    pub refused: &'a HashMap<PartId, Vec<Refused>>,
    /// Each Part's running time, where the metadata source gave one.
    pub running: &'a HashMap<PartId, u32>,
    /// The Parts running Jobs hold; the Job's own are in `job_parts`.
    pub holders: &'a HashMap<PartId, Holder>,
    /// Parts that do not count toward done (`counts_toward_done`): a Release that holds
    /// one leaves it alone.
    pub uncounted: &'a HashSet<PartId>,
    pub left_out: &'a HashMap<PartId, LeftOut>,
    /// What each Release's torrent holds, where it was read.
    pub file_lists: &'a FileLists,
    /// The Releases whose finished Download the client still has for the Title.
    pub in_client: &'a [PlacedFrom],
    /// The other known Titles a Release under its name may be (`want::same_named`).
    pub same_named: &'a [Title],
}

/// Who left a `skipped` Part out of its Want's Scope (4.4). A Part skipped because its file
/// is gone is in the Scope, so it has neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LeftOut {
    ByHand,
    /// Outside a Scope made from what the Title held (`want::is_held_scope`).
    ByNobody,
}

/// How a running Job holds a Part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Holder {
    /// At Search, its search not yet run: as `Unchosen`, and a Job passing over a pack of
    /// several seasons that holds the Part waits for it.
    Unsearched,
    /// At Search or Decide: a season pack another Job chooses takes the Part from it.
    Unchosen,
    /// Its Release is chosen, a Shadow choice too: the Part stays with it.
    Chosen,
}

impl Wanted<'_> {
    /// The running time of `parts` together, each unknown one assumed.
    pub fn running_of(&self, parts: &[PartId]) -> Running {
        running_of(self.title.kind, self.running, parts)
    }
}

/// How a running Job other than the deciding one holds `part`, if one does.
pub(crate) fn elsewhere(
    part: &PartId,
    job_parts: &[PartId],
    holders: &HashMap<PartId, Holder>,
) -> Option<Holder> {
    if job_parts.contains(part) {
        return None;
    }
    holders.get(part).copied()
}

/// The running time of `parts` together, each unknown one assumed for its Kind.
pub(crate) fn running_of(kind: Kind, running: &HashMap<PartId, u32>, parts: &[PartId]) -> Running {
    Running::of(kind, parts.iter().map(|part| running.get(part).copied()))
}

/// A file's running-time share of its Release's bytes.
pub(crate) fn share(bytes: Option<u64>, release: Running, file: Running) -> Option<u64> {
    bytes.map(|b| b * u64::from(file.minutes()) / u64::from(release.minutes()))
}

/// A Release refused for its Parts measured over the episodes it names, so it reads the
/// same size per hour in every Job. With a running time unknown, it has a size and no size
/// per hour: an assumed length would make up a rate.
fn own_measure(parsed: &ParsedRelease, wanted: &Wanted<'_>, bytes: Option<u64>) -> Measured {
    let named: Vec<PartId> = (episodes_named(parsed, wanted.parts).into_iter())
        .map(|part| part.id.clone())
        .collect();
    let running = wanted.running_of(&named);
    Measured {
        bytes: bytes.filter(|_| !running.assumed),
        running,
        hdr_unread: false,
    }
}

/// Read from the Trackers in Config even when a Feed offered the Releases, so a Feed's
/// pick and a search's agree.
pub(crate) fn tracker_order(indexers: &Indexers, title: &Title) -> TrackerOrder {
    let mut order = TrackerOrder::default();
    for (id, indexer) in indexers() {
        let points = indexer.points(title.kind);
        if points != 0 {
            order.points.insert(id, points);
        }
    }
    order
}

/// [`tracker_order`] for the store's Want reads, read from Config on each call.
pub fn tracker_order_of(indexers: Arc<Indexers>) -> TrackerOrderOf {
    Arc::new(move |title| tracker_order(indexers.as_ref(), title))
}

/// The Trackers a Release may be chosen from for the Title: in Config and used for it.
/// Read at each choice: a Tracker may be switched off or narrowed after it listed a Release.
pub(crate) fn used(indexers: &Indexers, title: &Title) -> HashSet<IndexerId> {
    (indexers().into_iter())
        .filter(|(_, indexer)| indexer.used_for(title))
        .map(|(id, _)| id)
        .collect()
}

/// Judges every Release from a Tracker in `used` and returns the index of the best accepted
/// by `Rank`, which does not depend on the order the Releases came in, with the Level it
/// meets. The rest are left out, not refused, so a Tracker switched on again counts.
pub(crate) fn decide(
    parser: &dyn Parser,
    profile: &CompiledProfile,
    wanted: &Wanted<'_>,
    order: &TrackerOrder,
    used: &HashSet<IndexerId>,
    releases: Vec<Release>,
) -> (Vec<Judged>, Option<(usize, Fit)>) {
    let mut judged = Vec::with_capacity(releases.len());
    for release in releases {
        if !used.contains(&release.indexer_id) {
            continue;
        }
        judged.push(judge(parser, profile, wanted, order, release));
    }
    narrower_first(&mut judged, wanted);
    let best = judged
        .iter()
        .enumerate()
        .filter(|(_, candidate)| candidate.outcome == StepOutcome::Accepted)
        .filter(|(_, candidate)| !served_by_a_needed_pack(candidate, &judged))
        .filter(|(_, candidate)| !served_by_a_needed_double(candidate, &judged, wanted))
        .filter_map(|(index, candidate)| Some((index, candidate.fit?, candidate)))
        .max_by_key(|(_, _, candidate)| candidate.rank())
        .map(|(index, fit, _)| (index, fit));
    (judged, best)
}

/// A pack of several seasons is the last choice (4.5): taken only when some season of
/// the Job's own that it brings has no narrower Release at its Level or above holding every
/// episode it would bring there. It then serves every season it holds. A pack that brings
/// none of the Job's own waits for those seasons' own searches.
fn narrower_first(judged: &mut [Judged], wanted: &Wanted<'_>) {
    let accepted = |j: &Judged| j.outcome == StepOutcome::Accepted && j.fit.is_some();
    let season_of = |id: &PartId| {
        (wanted.parts.iter())
            .find(|part| &part.id == id)
            .map(|part| part.season)
    };
    let mut passed_over = Vec::new();
    for (index, pack) in judged.iter().enumerate() {
        let Some(level) = pack.fit.map(|fit| fit.level) else {
            continue;
        };
        if !pack.several_seasons || !accepted(pack) {
            continue;
        }
        let narrower: HashSet<&PartId> = (judged.iter())
            .filter(|j| accepted(j) && !j.several_seasons)
            .filter(|j| j.fit.is_some_and(|fit| fit.level <= level))
            .flat_map(|j| &j.held)
            .collect();
        let own: Vec<Option<u32>> = (pack.held.iter())
            .filter(|id| wanted.job_parts.contains(id))
            .filter_map(season_of)
            .collect();
        let needed = own.iter().any(|season| {
            (pack.held.iter())
                .filter(|id| season_of(id).as_ref() == Some(season))
                .any(|id| !narrower.contains(id))
        });
        if needed {
            continue;
        }
        let why = if own.is_empty() {
            format!(
                "a pack of several seasons that would only bring {}: their own seasons' searches come first",
                labels(wanted, &pack.held)
            )
        } else {
            "a pack of several seasons, and a narrower release holds what it would bring".to_owned()
        };
        let waits =
            (pack.held.iter()).any(|id| wanted.holders.get(id) == Some(&Holder::Unsearched));
        passed_over.push((index, why, waits));
    }
    for (index, why, waits) in passed_over {
        let pack = &mut judged[index];
        pack.waits = waits;
        pack.outcome = StepOutcome::Rejected;
        pack.ruled_out = Some(RuledOut::Narrower);
        pack.reason = why;
        pack.held.clear();
        pack.compared.clear();
    }
}

/// Whether an accepted pack of several seasons that is needed (it passed [`narrower_first`])
/// at `candidate`'s Level or above holds every episode `candidate` would bring: the pack is
/// fetched once for them all, not beside it (4.5).
fn served_by_a_needed_pack(candidate: &Judged, judged: &[Judged]) -> bool {
    let Some(level) = candidate.fit.map(|fit| fit.level) else {
        return false;
    };
    !candidate.several_seasons
        && !candidate.held.is_empty()
        && judged.iter().any(|pack| {
            pack.several_seasons
                && pack.outcome == StepOutcome::Accepted
                && pack.fit.is_some_and(|fit| fit.level <= level)
                && candidate.held.iter().all(|id| pack.held.contains(id))
        })
}

/// Whether an accepted file of several episodes at `candidate`'s Level or above holds every episode
/// `candidate` would bring and another of the Job's own that nothing else would bring beside
/// `candidate`: the double is then the only way to have both (4.5).
fn served_by_a_needed_double(candidate: &Judged, judged: &[Judged], wanted: &Wanted<'_>) -> bool {
    let Some(level) = candidate.fit.map(|fit| fit.level) else {
        return false;
    };
    let accepted = || judged.iter().filter(|j| j.outcome == StepOutcome::Accepted);
    let beside = |id: &PartId| {
        accepted().any(|other| {
            other.held.contains(id) && !other.held.iter().any(|part| candidate.held.contains(part))
        })
    };
    !candidate.full_season
        && !candidate.held.is_empty()
        && accepted().any(|double| {
            !double.full_season
                && double.fit.is_some_and(|fit| fit.level <= level)
                && candidate.held.iter().all(|id| double.held.contains(id))
                && (double.held.iter())
                    .filter(|id| !candidate.held.contains(id) && wanted.job_parts.contains(id))
                    .any(|id| !beside(id))
        })
}

/// The Jobs accepted Releases start, one Part in one Job: the best Release's Parts
/// get a Job with every Release that holds any of them, and the rest go round again. A
/// pack and the singles it covers so share one Job, whichever ranks first.
pub(crate) fn jobs(accepted: Vec<Judged>) -> Vec<(Vec<PartId>, Vec<Judged>)> {
    let mut left = accepted;
    let mut jobs = Vec::new();
    while let Some(best) = left.iter().max_by_key(|judged| judged.rank()) {
        let parts = best.held.clone();
        let (holding, rest): (Vec<_>, Vec<_>) = left
            .into_iter()
            .partition(|judged| judged.held.iter().any(|part| parts.contains(part)));
        jobs.push((parts, holding));
        left = rest;
    }
    jobs
}

/// The accepted of `judged`, best first by `Rank`.
pub(crate) fn best_first(judged: Vec<Judged>) -> Vec<Judged> {
    let mut accepted: Vec<(Rank, Judged)> = judged
        .into_iter()
        .filter(|judged| judged.outcome == StepOutcome::Accepted && judged.fit.is_some())
        .map(|judged| (judged.rank(), judged))
        .collect();
    accepted.sort_by(|a, b| b.0.cmp(&a.0));
    accepted.into_iter().map(|(_, judged)| judged).collect()
}

/// What a choosing Job keeps of `accepted`: each with when it came out, by `published`,
/// and the choice `wait_for_better` seconds after the first of them.
pub(crate) fn collect<'a>(
    accepted: impl IntoIterator<Item = &'a Judged>,
    published: impl Fn(&Judged) -> i64,
    wait_for_better: i64,
    now: i64,
    ranking: Ranking,
) -> Collect {
    let releases: Vec<Collected> = accepted
        .into_iter()
        .filter_map(|judged| {
            let fit = judged.fit?;
            Some(Collected {
                release: judged.release.clone(),
                published_at: published(judged),
                level: fit.level,
                on_target: fit.on_target,
                bytes_per_hour: fit.bytes_per_hour,
                hdr_preferred: fit.hdr_preferred,
                quality: judged.quality,
            })
        })
        .collect();
    let first = releases.iter().map(|kept| kept.published_at).min();
    Collect {
        choose_at: first.unwrap_or(now).saturating_add(wait_for_better),
        releases,
        ranking,
    }
}

/// The first rung on which `judged[best]` beat the next best accepted Release, and how
/// many distinct Releases were accepted. The same name from another Indexer is the same
/// Release, not a rival.
#[cfg(test)]
pub(crate) fn decided_by(judged: &[Judged], best: usize) -> (DecidedBy, usize) {
    let (by, acceptable, _) = decided(judged, best);
    (by, acceptable)
}

/// [`decided_by`], with the next best's score.
pub(crate) fn decided(judged: &[Judged], best: usize) -> (DecidedBy, usize, Option<Score>) {
    let chosen = &judged[best];
    let mut rivals: Vec<&Judged> = Vec::new();
    for candidate in judged {
        if candidate.outcome == StepOutcome::Accepted
            && !candidate.same_release(chosen)
            && !served_by_a_needed_pack(candidate, judged)
            && !rivals.iter().any(|rival| rival.same_release(candidate))
        {
            rivals.push(candidate);
        }
    }
    let Some(next) = rivals.iter().map(|rival| rival.rank()).max() else {
        return (DecidedBy::Only, 1, None);
    };
    let by = chosen.rank().decided_by(&next);
    (by, rivals.len() + 1, Some(next.score))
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

/// How many of `judged` each rule turned down, as `no_level=3 rules=1`: for a DEBUG line.
pub(crate) fn ruled_out_counts(judged: &[Judged]) -> String {
    let mut counts = std::collections::BTreeMap::<&str, usize>::new();
    for ruled_out in judged.iter().filter_map(|judged| judged.ruled_out) {
        *counts.entry(ruled_out.as_str()).or_default() += 1;
    }
    let counts: Vec<String> = (counts.iter())
        .map(|(rule, count)| format!("{rule}={count}"))
        .collect();
    counts.join(" ")
}

/// Why Decide took none of `judged`, each Release counted once by name.
pub(crate) fn missed(
    judged: &[Judged],
    job_id: &JobId,
    job_parts: &[PartId],
    profile: &CompiledProfile,
    asked: usize,
    unsearched: Vec<IndexerId>,
    terms: Vec<SearchTerms>,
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
    let (unsure, sure): (Vec<&Judged>, Vec<&Judged>) =
        (distinct.iter()).partition(|candidate| candidate.ruled_out == Some(RuledOut::Unsure));
    let unsure: Vec<PartId> = (job_parts.iter())
        .filter(|part| {
            unsure
                .iter()
                .any(|candidate| candidate.readings.contains(part))
        })
        .filter(|part| !sure.iter().any(|candidate| candidate.held.contains(part)))
        .cloned()
        .collect();
    let best = distinct
        .iter()
        .filter(|candidate| {
            !matches!(
                candidate.ruled_out,
                Some(RuledOut::Parts | RuledOut::LeftOut)
            )
        })
        .filter(|candidate| (candidate.decision.as_ref()).is_none_or(|d| !d.rejects_whole()))
        .max_by_key(|candidate| {
            (
                candidate.fit.map(|fit| std::cmp::Reverse(fit.level)),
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
            lacked: candidate.lacked.clone(),
            held: false,
        });
    let mut missed = Missed {
        job_id: job_id.clone(),
        part_ids: job_parts.to_vec(),
        profile_id: profile.id().clone(),
        releases: distinct.len(),
        asked,
        causes,
        best,
        unsearched,
        unsure,
        lead: String::new(),
        terms,
        outcome: None,
    };
    missed.write_words();
    missed
}

/// Marks the closest Release `held` when a file the Title holds came from it, by the name
/// the Import stored.
pub(crate) fn mark_held(missed: &mut Missed, held_from: &[String]) {
    if let Some(best) = &mut missed.best {
        best.held = (held_from.iter()).any(|name| name.eq_ignore_ascii_case(&best.release_name));
    }
}

/// "1 release", "5 releases".
pub(crate) fn releases_words(n: usize) -> String {
    format!("{n} {}", if n == 1 { "release" } else { "releases" })
}

/// [`CompiledProfile::fit_words`], then the Release's language when the list holds several.
pub(crate) fn chosen_words(
    profile: &CompiledProfile,
    fit: &Fit,
    languages: &Languages,
    language: Language,
) -> String {
    let mut words = profile.fit_words(fit);
    if languages.several() {
        words.push_str(&format!(", {}", language_words(language)));
    }
    words
}

fn judge(
    parser: &dyn Parser,
    profile: &CompiledProfile,
    wanted: &Wanted<'_>,
    order: &TrackerOrder,
    release: Release,
) -> Judged {
    judge_offered(parser, profile, wanted, order, release, ListedBy::Tracker)
}

/// Who listed a Release that Decide judges.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ListedBy {
    /// Its own Tracker, whose number the Title's [`TrackerOrder`] holds.
    Tracker,
    /// Nobody (`release_explain`'s): its comparisons name no Tracker for it.
    Nobody,
}

/// [`judge`] of a Release `listed` by whom.
pub(crate) fn judge_offered(
    parser: &dyn Parser,
    profile: &CompiledProfile,
    wanted: &Wanted<'_>,
    order: &TrackerOrder,
    release: Release,
    listed: ListedBy,
) -> Judged {
    let parsed = parser.parse_release(&release);
    let spoken = wanted
        .languages
        .spoken_of(&parsed.languages, parsed.several_tracks);
    let audio = wanted.languages.audio(&parsed.languages);
    let tracker = match listed {
        ListedBy::Tracker => Some(&release.indexer_id),
        ListedBy::Nobody => None,
    }
    .cloned();
    let full_season = parsed.is_season_pack();
    let several_seasons = full_season && parsed.seasons.iter().any(|s| *s != parsed.seasons[0]);
    let score_of = |quality: &Quality, fit: Result<Fit, Unmet>, measured: Measured| {
        let fit = fit.unwrap_or(Fit {
            level: profile.level_count(),
            on_target: false,
            bytes_per_hour: measured.bytes_per_hour(),
            hdr_preferred: false,
        });
        profile.score(Scored {
            quality,
            fit: &fit,
            spoken,
            full_season,
            tracker: order.points(tracker.as_ref()),
        })
    };
    let refused = |release: Release, reason: String, ruled_out, held, sized| {
        let (quality, sized_over, measured): (Quality, usize, Measured) = sized;
        Judged {
            release,
            outcome: StepOutcome::Rejected,
            reason,
            ruled_out: Some(ruled_out),
            decision: None,
            held,
            readings: Vec::new(),
            fit: None,
            unmet: None,
            lacked: None,
            revision: parsed.revision.version,
            spoken,
            audio: audio.clone(),
            quality,
            sized_over,
            measured,
            compared: Vec::new(),
            score: score_of(&quality, profile.fit(&quality, measured), measured),
            full_season,
            several_seasons,
            waits: false,
            same: SameParts::default(),
        }
    };
    let decision = ChainDecision::of(&Candidate {
        release: &release,
        parsed: &parsed,
        title: wanted.title,
        same_named: wanted.same_named,
        languages: wanted.languages,
        allow_unchecked_files: wanted.allow_unchecked_files,
        names: wanted.names,
    });
    // Another title or extras first: its episodes, a Refusal and its Level are not this
    // Title's to read.
    if decision.rejects_whole() {
        let quality = parsed.quality.with_size(release.bytes);
        let measured = own_measure(&parsed, wanted, release.bytes);
        let reason = rejection_reasons(&decision);
        let mut judged = refused(
            release,
            reason,
            RuledOut::Rules,
            Vec::new(),
            (quality, 1, measured),
        );
        judged.decision = Some(decision);
        return judged;
    }
    let named = named(
        &parsed,
        release.published_at.as_deref(),
        wanted.parts,
        wanted.orders,
        &[],
    );
    let HeldParts {
        mut held,
        measured: over,
    } = match held(
        &parsed,
        &named,
        wanted.job_parts,
        wanted.pack_for,
        wanted.parts,
        wanted.holders,
        wanted.uncounted,
        wanted.left_out,
    ) {
        Ok(held) => held,
        Err((ruled_out, reason)) => {
            let quality = parsed.quality.with_size(release.bytes);
            let measured = own_measure(&parsed, wanted, release.bytes);
            let mut judged = refused(
                release,
                reason,
                ruled_out,
                Vec::new(),
                (quality, 1, measured),
            );
            if let (Named::Unsure(readings), Some(RuledOut::Unsure)) = (&named, judged.ruled_out) {
                judged.readings = (wanted.job_parts.iter())
                    .filter(|id| (readings.iter()).any(|r| r.part().is_some_and(|p| &p.id == *id)))
                    .cloned()
                    .collect();
            }
            return judged;
        }
    };
    let sized_over = over.len().max(1);
    let quality = parsed
        .quality
        .with_size(release.bytes.map(|bytes| bytes / sized_over as u64));
    let measured = Measured {
        bytes: release.bytes,
        running: wanted.running_of(&over),
        hdr_unread: false,
    };
    let same = same_file::parts(wanted, &held, &over, (&release, &parsed), |name| {
        parser.parse(name)
    });
    let refusal = held.iter().find_map(|part_id| {
        let refused = wanted.refused.get(part_id)?;
        refused.iter().find(|refused| refused.is(&release))
    });
    if let Some(refusal) = refusal {
        let sized = (quality, sized_over, measured);
        // A pack's file list read Unsure at Fetch: held as Decide holds an Unsure name.
        if refusal.unsure {
            let reason = refusal.reason.clone();
            return refused(release, reason, RuledOut::Unsure, held, sized);
        }
        let reason = format!("refused before: {}", refusal.reason);
        return Judged {
            same: same.clone(),
            ..refused(release, reason, RuledOut::Refused, held, sized)
        };
    }
    let fit = profile.fit(&quality, measured);
    let revision = parsed.revision.version;
    let score = score_of(&quality, fit, measured);
    let judged = |outcome, reason, ruled_out, decision, held| Judged {
        release: release.clone(),
        outcome,
        reason,
        ruled_out,
        decision,
        held,
        readings: Vec::new(),
        fit: fit.ok(),
        unmet: fit.err(),
        lacked: fit
            .err()
            .map(|unmet: Unmet| profile.unmet_words(unmet, measured)),
        revision,
        spoken,
        audio: audio.clone(),
        quality,
        sized_over,
        measured,
        compared: Vec::new(),
        score: score.clone(),
        full_season,
        several_seasons,
        waits: false,
        same: same.clone(),
    };
    // Only a fitting Release is accepted: `decide` and `collect` skip a Judged without a fit.
    // A name more than one Title fits, or a disc image, reads so at every size.
    let fit = match fit {
        Err(unmet) if !decision.rejects_at_any_size() => {
            let reason = format!(
                "meets no level of {}: {quality}, {}",
                profile.id(),
                profile.unmet_words(unmet, measured)
            );
            return judged(
                StepOutcome::Rejected,
                reason,
                Some(RuledOut::NoLevel),
                Some(decision),
                held,
            );
        }
        Ok(fit) if decision.verdict == Verdict::Accept => fit,
        _ => {
            return judged(
                StepOutcome::Rejected,
                rejection_reasons(&decision),
                Some(RuledOut::Rules),
                Some(decision),
                held,
            );
        }
    };
    let mut reason = chosen_words(profile, &fit, wanted.languages, spoken.language);
    if revision > 1 {
        reason.push_str(&format!(", revision {revision}"));
    }
    let offered = Offered {
        quality: &quality,
        fit: &fit,
        spoken,
        tracker: tracker.as_ref(),
        order,
        kind: wanted.title.kind,
    };
    if full_season {
        let pack = PackParts::of(wanted, &held, &same);
        let in_client = wanted.in_client.iter().any(|from| from.is(&release));
        let (outcome, why, ruled_out, taking, compared) =
            pack.judge(profile, wanted, (&held, &same), offered, in_client);
        let reason = match (outcome, why) {
            (StepOutcome::Accepted, Some(why)) => format!("{reason}, {why}"),
            (StepOutcome::Accepted, None) => reason,
            (_, why) => why.unwrap_or_default(),
        };
        let mut judged = judged(outcome, reason, ruled_out, Some(decision), taking);
        judged.compared = compared;
        return judged;
    }
    match upgrades(profile, wanted, (&held, &same), offered) {
        Err(refusal) => {
            let mut judged = judged(
                StepOutcome::Rejected,
                words::comparison_line(&refusal),
                Some(RuledOut::NotUpgrade),
                Some(decision),
                std::mem::take(&mut held),
            );
            judged.compared = vec![*refusal];
            judged
        }
        Ok(compared) => {
            let mut judged = judged(
                StepOutcome::Accepted,
                reason,
                None,
                Some(decision),
                std::mem::take(&mut held),
            );
            judged.compared = compared;
            judged
        }
    }
}

fn rejection_reasons(decision: &ChainDecision) -> String {
    let reasons: Vec<&str> = decision
        .rejections()
        .map(|rejection| rejection.decision.reason.as_str())
        .collect();
    reasons.join("; ")
}

/// A season pack's Parts but those another Job has chosen a Release for: the missing ones,
/// and those with a file. Those of a Job that has not chosen are the pack's to take, whichever
/// Job found it.
struct PackParts {
    missing: Vec<PartId>,
    with_file: Vec<PartId>,
    /// Left out by nobody ([`held`]): never taken.
    outside: Vec<PartId>,
}

impl PackParts {
    fn of(wanted: &Wanted<'_>, held: &[PartId], same: &SameParts) -> Self {
        let mut pack = Self {
            missing: Vec::new(),
            with_file: Vec::new(),
            outside: Vec::new(),
        };
        for part in wanted.parts.iter().filter(|part| held.contains(&part.id)) {
            if elsewhere(&part.id, wanted.job_parts, wanted.holders) == Some(Holder::Chosen) {
                continue;
            }
            if part.state == PartState::Skipped {
                pack.outside.push(part.id.clone());
            } else if wanted.on_disk.contains_key(&part.id) || same.of(&part.id).is_some() {
                // A file too short is not in `on_disk`: no copy to better, so it reads missing
                // unless it is the pack's own.
                pack.with_file.push(part.id.clone());
            } else {
                pack.missing.push(part.id.clone());
            }
        }
        pack
    }

    /// Judged per episode, for every episode it would serve, not the Job's alone: a pack
    /// is taken when some season has more than one episode it would fill or better, and it
    /// brings every such episode, of any season; the rest keep their files. One `in_client`
    /// is also taken for a single one: that costs no download. `why` is the refusal, or what
    /// it fills.
    /// Its Comparisons name only its Job's Parts: taken, those it takes; refused, the
    /// Job's own. A Part outside the Job is never the why.
    fn judge(
        &self,
        profile: &CompiledProfile,
        wanted: &Wanted<'_>,
        held: (&[PartId], &SameParts),
        offered: Offered<'_>,
        in_client: bool,
    ) -> (
        StepOutcome,
        Option<String>,
        Option<RuledOut>,
        Vec<PartId>,
        Vec<Comparison>,
    ) {
        let mut better = Vec::new();
        let mut compared: Vec<(PartId, Comparison)> = (self.missing.iter())
            .filter_map(|part_id| {
                let comparison = incomplete(profile, wanted, part_id, offered)?;
                Some((part_id.clone(), comparison))
            })
            .collect();
        let mut first_refusal = None;
        for part_id in &self.with_file {
            match upgrade(profile, wanted, held, part_id, offered) {
                Ok(Some(comparison)) => {
                    better.push(part_id.clone());
                    compared.push((part_id.clone(), comparison));
                }
                Ok(None) => {}
                Err(refusal) => {
                    if wanted.job_parts.contains(part_id) {
                        first_refusal.get_or_insert_with(|| words::comparison_line(&refusal));
                    }
                    compared.push((part_id.clone(), *refusal));
                }
            }
        }
        let shown_for = |parts: &[PartId]| {
            let shown = (compared.iter()).filter(|(part_id, _)| parts.contains(part_id));
            grouped(wanted, shown.cloned().collect())
        };
        let mut taking: Vec<PartId> = self.missing.iter().chain(&better).cloned().collect();
        taking.sort_unstable();
        let count = taking.len();
        // Only a refusal by comparison shows comparisons: a pack refused for its Parts may
        // still better some, and that line would read as its why.
        let rejected = |why: String, ruled_out| {
            let shown = if ruled_out == RuledOut::NotUpgrade {
                shown_for(wanted.job_parts)
            } else {
                Vec::new()
            };
            (
                StepOutcome::Rejected,
                Some(why),
                Some(ruled_out),
                Vec::new(),
                shown,
            )
        };
        if taking.is_empty() {
            let why = first_refusal.unwrap_or_else(|| "nothing it holds is wanted".into());
            return rejected(why, RuledOut::NotUpgrade);
        }
        // Held episodes upgrade from a pack beside one left out by nobody; missing ones wait
        // for a pack that holds nothing outside the Want (4.4).
        if better.is_empty() && !self.outside.is_empty() {
            let why = format!(
                "also holds {}, which is skipped",
                labels(wanted, &self.outside)
            );
            return rejected(why, RuledOut::Parts);
        }
        if !in_client && !any_season_takes_two(wanted, &taking) {
            let parts = labels(wanted, &taking);
            let why = match (count < 2, better.is_empty()) {
                (true, true) => format!(
                    "a full season, and only {parts} is missing: its own release is waited for"
                ),
                (true, false) => format!(
                    "a full season that would only bring {parts}: its own release is waited for"
                ),
                (false, true) => format!(
                    "only {parts} are missing, one per season: their own releases are waited for"
                ),
                (false, false) => format!(
                    "a pack that would only bring {parts}, one per season: their own releases are waited for"
                ),
            };
            return rejected(why, RuledOut::OneMissing);
        }
        let fills =
            (!self.missing.is_empty()).then(|| format!("fills {}", labels(wanted, &self.missing)));
        let compared = shown_for(&taking);
        (StepOutcome::Accepted, fills, None, taking, compared)
    }
}

/// Whether one season holds two of `taking` (4.5). Parts with no season count as one season.
fn any_season_takes_two(wanted: &Wanted<'_>, taking: &[PartId]) -> bool {
    let mut seasons: HashMap<Option<u32>, usize> = HashMap::new();
    for part in (wanted.parts.iter()).filter(|part| taking.contains(&part.id)) {
        *seasons.entry(part.season).or_default() += 1;
    }
    seasons.values().any(|&count| count >= 2)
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

/// Parts whose comparisons share the reason and every held and candidate fact read as one,
/// labeled `S03E07–E09`. Held sizes differ file to file: unless size decided, they are read as
/// one range.
fn grouped(wanted: &Wanted<'_>, compared: Vec<(PartId, Comparison)>) -> Vec<Comparison> {
    let key = |comparison: &Comparison| {
        let mut key = comparison.clone();
        // A shared file's line names its own episodes: two such files stay two lines.
        if key.reason != ComparisonReason::FileShared {
            key.parts = None;
        }
        if key.decided != Some(Fact::Size) {
            key.held.bytes_per_hour = None;
            key.held.bytes_per_hour_up_to = None;
        }
        key
    };
    let mut groups: Vec<(Comparison, Vec<PartId>, Vec<Comparison>)> = Vec::new();
    for (part_id, comparison) in compared {
        let keyed = key(&comparison);
        match groups.iter_mut().find(|(group, ..)| *group == keyed) {
            Some((_, parts, members)) => {
                parts.push(part_id);
                members.push(comparison);
            }
            None => groups.push((keyed, vec![part_id], vec![comparison])),
        }
    }
    (groups.into_iter())
        .filter_map(|(_, parts, members)| {
            let mut merged = members.first()?.clone();
            let sizes: Vec<u64> = (members.iter())
                .filter_map(|member| member.held.bytes_per_hour)
                .collect();
            if sizes.len() == members.len() {
                let (low, high) = (sizes.iter().min().copied(), sizes.iter().max().copied());
                merged.held.bytes_per_hour = low;
                merged.held.bytes_per_hour_up_to = high.filter(|high| Some(*high) != low);
            } else {
                merged.held.bytes_per_hour = None;
            }
            if merged.reason != ComparisonReason::FileShared {
                merged.parts = runs(wanted, &parts);
            }
            Some(merged)
        })
        .collect()
}

/// `S03E07–E09, S03E11`; none for a film.
fn runs(wanted: &Wanted<'_>, part_ids: &[PartId]) -> Option<String> {
    bowerbird_core::comparison::episode_runs(
        (wanted.parts.iter())
            .filter(|part| part_ids.contains(&part.id))
            .filter_map(|part| Some((part.season?, part.number?)))
            .collect(),
    )
}

/// Against each held Part's file, Parts that share a verdict as one; or the refusal for the
/// first that would not be bettered: a Release must better every file it replaces, and must
/// hold every Part a multi-episode file it replaces holds, or the others lose their file.
/// `same` is the Parts whose file the Release is, or may be.
fn upgrades(
    profile: &CompiledProfile,
    wanted: &Wanted<'_>,
    (held, same): (&[PartId], &SameParts),
    offered: Offered<'_>,
) -> Result<Vec<Comparison>, Box<Comparison>> {
    let mut compared = Vec::new();
    for part_id in held {
        if let Some(comparison) = upgrade(profile, wanted, (held, same), part_id, offered)? {
            compared.push((part_id.clone(), comparison));
        }
    }
    Ok(grouped(wanted, compared))
}

/// The Part's file against `offered`: `None` when it has none, `Err` when not bettered, or when
/// an incomplete file is `offered`'s own.
fn upgrade(
    profile: &CompiledProfile,
    wanted: &Wanted<'_>,
    (held, same): (&[PartId], &SameParts),
    part_id: &PartId,
    offered: Offered<'_>,
) -> Result<Option<Comparison>, Box<Comparison>> {
    let Some(on_disk) = wanted.on_disk.get(part_id) else {
        return match incomplete(profile, wanted, part_id, offered) {
            Some(comparison) if same.of(part_id).is_some() => {
                Err(Box::new(comparison.with_reason(ComparisonReason::SameFile)))
            }
            comparison => Ok(comparison),
        };
    };
    let mut comparison = betters(profile, (on_disk, wanted.languages), offered);
    comparison.parts = runs(wanted, std::slice::from_ref(part_id));
    let sharing = wanted.sharing.get(part_id).map_or(&[][..], Vec::as_slice);
    let refused = if let Some(held_as) = same.of(part_id) {
        Some(match held_as {
            HeldAs::Maybe => ComparisonReason::MaybeSameFile,
            HeldAs::Kept | HeldAs::Recognized(_) => ComparisonReason::SameFile,
        })
    } else if sharing.iter().any(|other| !held.contains(other)) {
        let mut file: Vec<PartId> = sharing.to_vec();
        file.push(part_id.clone());
        comparison.parts = runs(wanted, &file);
        Some(ComparisonReason::FileShared)
    } else if on_disk.picked {
        Some(ComparisonReason::Picked)
    } else if wanted.title.locked {
        Some(ComparisonReason::Locked)
    } else {
        None
    };
    if let Some(reason) = refused {
        comparison = comparison.with_reason(reason);
    }
    if comparison.better {
        Ok(Some(comparison))
    } else {
        Err(Box::new(comparison))
    }
}

/// The Part's incomplete file against `offered`, which fills the Part whatever the file's
/// facts: shown, never judged.
fn incomplete(
    profile: &CompiledProfile,
    wanted: &Wanted<'_>,
    part_id: &PartId,
    offered: Offered<'_>,
) -> Option<Comparison> {
    let file = wanted.incomplete.get(part_id)?;
    let mut comparison = betters(profile, (file, wanted.languages), offered)
        .with_reason(ComparisonReason::HeldIncomplete);
    comparison.held.incomplete = true;
    comparison.parts = runs(wanted, std::slice::from_ref(part_id));
    Some(comparison)
}

/// Whether `fit` betters the file held. Placement asks this too, so a file is let in only
/// as Decide would have taken it.
pub(crate) fn betters(
    profile: &CompiledProfile,
    (held, languages): (&Held, &Languages),
    offered: Offered<'_>,
) -> Comparison {
    let provenance = offered.provenance(held);
    let on_disk = (&held.quality, held.measured, held.spoken(languages));
    let candidate = (offered.quality, offered.fit, offered.spoken);
    profile.upgrade(on_disk, candidate, &provenance, offered.kind)
}

/// The Parts a Release holds, at least one of the Job's among them, or why it is
/// refused. A film Release holds the film; a pack of extras holds nothing (4.53). Every
/// Part it holds must be wanted or available, and one outside the Job must not be another
/// Job's, but a season pack leaves those to [`PackParts`]. A file that also holds a
/// skipped episode brings back what a person left out, so it loses to the singles. A season pack may hold one [`LeftOut::ByNobody`]
/// (4.4); [`PackParts`] leaves it untaken. A Part in `uncounted` is neither held nor refused: an
/// ended show's episode that never aired does not keep the pack from its season. `named` is
/// [`named`]'s answer for the name: Unsure when one of its readings is the Job's. A season
/// pack is read as [`Wanted::pack_for`] says.
#[allow(
    clippy::too_many_arguments,
    reason = "each is a separate fact about the title's parts that `decide`, a pick and a search read"
)]
pub(crate) fn held(
    parsed: &ParsedRelease,
    named: &Named<'_>,
    job_parts: &[PartId],
    pack_for: Option<&[PartId]>,
    parts: &[Part],
    holders: &HashMap<PartId, Holder>,
    uncounted: &HashSet<PartId>,
    left_out: &HashMap<PartId, LeftOut>,
) -> Result<HeldParts, (RuledOut, String)> {
    let not_held = |reason: String| (RuledOut::Parts, reason);
    if parsed.extras {
        return Err(not_held(bowerbird_profiles::EXTRAS_REFUSED.into()));
    }
    let own: Vec<&Part> = parts.iter().filter(|p| job_parts.contains(&p.id)).collect();
    if own.iter().all(|part| part.season.is_none()) {
        return Ok(HeldParts {
            held: job_parts.to_vec(),
            measured: job_parts.to_vec(),
        });
    }
    if parsed.season_part.is_some() {
        return Err(not_held(
            "part of a season, without naming which episodes".into(),
        ));
    }
    let pack = parsed.is_season_pack();
    let names_some = pack
        || parsed.air_date.is_some()
        || !parsed.numbers.is_empty()
        || !parsed.matchable_absolutes().is_empty();
    if !names_some {
        return Err(not_held("names no episode".into()));
    }
    match named {
        Named::NoPart => return Err(not_held("names no part: no aired season has it".into())),
        Named::Unsure(readings) => {
            let own =
                (readings.iter().filter_map(Reading::part)).any(|p| job_parts.contains(&p.id));
            if own {
                let reason = format!("unsure: {}", unsure_words(readings));
                return Err((RuledOut::Unsure, reason));
            }
        }
        Named::Parts(_) | Named::Pack { .. } => {}
    }
    let (held, measured) = reads(named, job_parts, pack_for, uncounted);
    if !held.iter().any(|part| job_parts.contains(&part.id)) {
        return Err(not_held(match own.as_slice() {
            [part] => format!("does not hold {}", label(part)),
            own => format!("holds none of the job's {} parts", own.len()),
        }));
    }
    for part in &held {
        let in_job = job_parts.contains(&part.id);
        let by = left_out.get(&part.id).copied();
        let refused = match part.state {
            PartState::Skipped => !(pack && by == Some(LeftOut::ByNobody)),
            _ if elsewhere(&part.id, job_parts, holders).is_some() => !pack,
            PartState::Missing | PartState::Available => false,
            // The Job's own Parts are `searching`; anyone else's belong to another Job.
            _ => !in_job,
        };
        if refused {
            let also = if in_job { "" } else { "also " };
            let left_out = part.state == PartState::Skipped && by == Some(LeftOut::ByHand);
            let state = match part.state {
                _ if left_out => "left out by hand".to_owned(),
                PartState::Available => "which is being upgraded".to_owned(),
                state => format!("which is {state}"),
            };
            let reason = format!("{also}holds {}, {state}", label(part));
            if left_out && pack {
                return Err((RuledOut::LeftOut, reason));
            }
            return Err(not_held(reason));
        }
    }
    let ids = |parts: Vec<&Part>| parts.into_iter().map(|part| part.id.clone()).collect();
    Ok(HeldParts {
        held: ids(held),
        measured: ids(measured),
    })
}

/// What [`held`] finds a Release holds.
pub(crate) struct HeldParts {
    pub held: Vec<PartId>,
    /// The Parts its size per hour is over: a season pack's every episode.
    pub measured: Vec<PartId>,
}

/// The Parts `named` holds, a season pack read as [`Wanted::pack_for`] says, and those its
/// size per hour is over ([`HeldParts`]). Neither has a Part of `uncounted`; a name of no
/// Part or an unsure one gives neither.
pub(crate) fn reads<'a>(
    named: &Named<'a>,
    job_parts: &[PartId],
    pack_for: Option<&[PartId]>,
    uncounted: &HashSet<PartId>,
) -> (Vec<&'a Part>, Vec<&'a Part>) {
    let (mut held, mut measured) = match named {
        Named::Parts(held) => (held.clone(), held.clone()),
        Named::Pack { aired, other } => {
            let own = pack_for.unwrap_or(job_parts);
            let own = |part: &Part| own.contains(&part.id);
            // As a pick by name reads it (4.45), so every reader compares the same held files.
            let covered = |part: &Part| pack_for.is_none() && part.state != PartState::Skipped;
            let pack = pack_parts(aired, other, own, covered);
            (pack.read_for, pack.season)
        }
        Named::NoPart | Named::Unsure(_) => (Vec::new(), Vec::new()),
    };
    held.retain(|part| !uncounted.contains(&part.id));
    measured.retain(|part| !uncounted.contains(&part.id));
    (held, measured)
}

/// The Parts Decide measured a Release over ([`HeldParts::measured`]); `job_parts` when the
/// name measures none of them (a film).
pub(crate) fn measured_over(
    named: &Named<'_>,
    job_parts: &[PartId],
    uncounted: &HashSet<PartId>,
) -> Vec<PartId> {
    let (_, measured) = reads(named, job_parts, None, uncounted);
    if !measured.iter().any(|part| job_parts.contains(&part.id)) {
        return job_parts.to_vec();
    }
    measured.into_iter().map(|part| part.id.clone()).collect()
}

/// The Parts a Release's size is not measured over: those that do not count.
pub(crate) fn uncounted(activity: &HashMap<PartId, PartActivity>) -> HashSet<PartId> {
    (activity.iter())
        .filter(|(_, activity)| !activity.counts)
        .map(|(part_id, _)| part_id.clone())
        .collect()
}

/// Measures a Title's Releases by name alone, over the Parts Decide does: for Compare, of one no
/// Job judged.
pub struct ReleaseMeasure {
    kind: Kind,
    parts: Vec<Part>,
    orders: Vec<EpisodeOrder>,
    running: HashMap<PartId, u32>,
    uncounted: HashSet<PartId>,
}

impl ReleaseMeasure {
    pub fn read(connection: &Connection, title_id: &TitleId) -> Result<Self, StoreError> {
        let (title, orders) = want::title_and_orders(connection, title_id)?;
        Ok(Self {
            kind: title.kind,
            parts: want::parts(connection, title_id)?,
            orders,
            running: want::running_minutes(connection, title_id)?,
            uncounted: uncounted(&want::activity(connection, title_id)?),
        })
    }

    /// How many Parts `release_name` is measured over when `held` came of it, and their running
    /// time together.
    pub fn of(&self, release_name: &str, held: &[PartId]) -> (usize, Running) {
        let parsed = bowerbird_profiles::parser::for_kind(self.kind).parse(release_name);
        let orders = Orders::new(&self.orders, &self.parts);
        let named = named(&parsed, None, &self.parts, &orders, &[]);
        let over = measured_over(&named, held, &self.uncounted);
        (over.len(), running_of(self.kind, &self.running, &over))
    }
}

/// A season pack's Parts (`Named::Pack`): its aired season's first, else the first other
/// order's season that holds one of `own`. Fetch then places it by its file list alone
/// (`Engine::file_list`).
pub(crate) fn pack_parts<'a>(
    aired: &[&'a Part],
    other: &[Vec<&'a Part>],
    own: impl Fn(&Part) -> bool,
    also: impl Fn(&Part) -> bool,
) -> SeasonPack<'a> {
    if aired.iter().any(|part| own(part)) {
        return SeasonPack {
            season: aired.to_vec(),
            read_for: aired.to_vec(),
        };
    }
    let found = other
        .iter()
        .find(|season| season.iter().any(|part| own(part)));
    let season = found.cloned().unwrap_or_default();
    let read_for = (season.iter().copied())
        .filter(|part| own(part) || also(part))
        .collect();
    SeasonPack { season, read_for }
}

pub(crate) struct SeasonPack<'a> {
    /// Every episode of the season it is read as.
    pub season: Vec<&'a Part>,
    /// Under another order's season, only those of `own` or `also`.
    pub read_for: Vec<&'a Part>,
}

/// The episodes among `parts` that `parsed` names, its season and numbers read in every one
/// of `orders` (`reading`). `published_at` is the Release's. `settle`: see
/// [`Orders::read_numbers`].
pub(crate) fn named<'a>(
    parsed: &ParsedRelease,
    published_at: Option<&str>,
    parts: &'a [Part],
    orders: &Orders<'a>,
    settle: &[PartId],
) -> Named<'a> {
    if parsed.is_season_pack() {
        return Named::Pack {
            aired: episodes_named(parsed, parts),
            other: orders.season_parts(&parsed.seasons),
        };
    }
    let evidence = Evidence::of(parsed, published_at);
    (orders.read_name(parts, parsed, evidence, settle))
        .unwrap_or_else(|| Named::Parts(episodes_named(parsed, parts)))
}

/// The episodes among `parts` that `parsed` names in the aired order: a season pack's
/// season, an air date, episode numbers or Absolute numbers.
pub(crate) fn episodes_named<'a>(parsed: &ParsedRelease, parts: &'a [Part]) -> Vec<&'a Part> {
    let pack = parsed.is_season_pack();
    let absolutes = AbsoluteNumbers::from_parts(parts);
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
            .is_some_and(|n| parsed.matchable_absolutes().contains(&n))
    };
    parts.iter().filter(holds).collect()
}

/// `part`'s Absolute number among `parts`.
pub(crate) fn absolute_number(part: &Part, parts: &[Part]) -> Option<u32> {
    AbsoluteNumbers::from_parts(parts).of(part.season, part.number)
}

/// "S03E01 or S00E01", each reading once.
fn unsure_words(readings: &[Reading<'_>]) -> String {
    let mut labels: Vec<String> = Vec::new();
    for reading in readings {
        let label = reading_label(reading);
        if !labels.contains(&label) {
            labels.push(label);
        }
    }
    match labels.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => labels.concat(),
    }
}

/// "S03E01 to S03E10": the first and last of `labels`.
pub(crate) fn span_words(labels: impl IntoIterator<Item = String>) -> String {
    let labels: Vec<String> = labels.into_iter().collect();
    match labels.as_slice() {
        [first, .., last] => format!("{first} to {last}"),
        labels => labels.concat(),
    }
}

/// A pack's Unsure readings: "S06E01 to S06E16 or alternate S06E01 to alternate S06E16".
pub(crate) fn unsure_pack_words(readings: &[PackReading<'_>]) -> String {
    if readings.is_empty() {
        return "no episode order has every file".to_owned();
    }
    let words: Vec<String> = (readings.iter())
        .map(|reading| span_words(reading.episodes.iter().map(|(_, one)| reading_label(one))))
        .collect();
    words.join(" or ")
}

fn reading_label(reading: &Reading<'_>) -> String {
    match reading {
        Reading::Part(part) => label(part),
        Reading::Orphan {
            order,
            season,
            number,
            ..
        } => format!("{order} S{season:02}E{number:02}"),
    }
}

pub(crate) fn label(part: &Part) -> String {
    match (part.season, part.number) {
        (Some(season), Some(number)) => format!("S{season:02}E{number:02}"),
        _ => "the film".to_owned(),
    }
}

#[cfg(test)]
mod choice;

#[cfg(test)]
mod tests {

    use bowerbird_core::id::{IndexerId, ProfileId, ReleaseId, TitleId};
    use bowerbird_core::plugin::ReleaseDates;
    use bowerbird_core::{DownloadLink, ExternalIds, Kind, Profile};
    use bowerbird_profiles::parser::{FilmParser, ShowParser};
    use serde_json::{Value, json};

    use bowerbird_core::plugin::DownloadFile;
    use bowerbird_library::media_file::RecognizedBy;

    use super::*;

    const GB: u64 = 1_000_000_000;

    /// [`held`] for a show with no Episode orders.
    #[allow(
        clippy::too_many_arguments,
        reason = "the arguments of `held` it passes on"
    )]
    fn held_aired(
        parsed: &ParsedRelease,
        job_parts: &[PartId],
        parts: &[Part],
        holders: &HashMap<PartId, Holder>,
        uncounted: &HashSet<PartId>,
        left_out: &HashMap<PartId, LeftOut>,
    ) -> Result<Vec<PartId>, String> {
        let named = named(parsed, None, parts, &Orders::default(), &[]);
        held(
            parsed, &named, job_parts, None, parts, holders, uncounted, left_out,
        )
        .map(|holding| holding.held)
        .map_err(|(_, reason)| reason)
    }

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
            ids: ExternalIds::default(),
            info_url: None,
            info_hash: None,
            category_language: None,
            added_dub: None,
            category: None,
            site_id: None,
        }
    }

    fn sized(name: &str, gb: u64) -> Release {
        Release {
            bytes: Some(gb * GB),
            ..release(name)
        }
    }

    fn title() -> Title {
        Title {
            id: TitleId::generate(),
            ..Title::new(Kind::Film, "Dune", Some(2021))
        }
    }

    fn profile(levels: Value) -> CompiledProfile {
        let profile: Profile = serde_json::from_value(json!({ "levels": levels })).unwrap();
        let compiled = CompiledProfile::new(&ProfileId::new("test"), &profile).unwrap();
        // choosing.md's examples.
        compiled.with_scoring(bowerbird_core::Scoring {
            films_upgrade_threshold: 100,
            shows_upgrade_threshold: 100,
            ..bowerbird_core::Scoring::default()
        })
    }

    fn older(id: &str) -> CompiledProfile {
        let id = ProfileId::new(id);
        let older = bowerbird_profiles::testing::examples().remove(&id).unwrap();
        CompiledProfile::new(&id, &older).unwrap()
    }

    /// 1080p then 720p, any size.
    fn by_resolution() -> CompiledProfile {
        profile(json!([{ "resolution": "1080p" }, { "resolution": "720p" }]))
    }

    /// choosing.md's: 2160p 10 to 30 GB/h around 20, 1080p 2.5 to 10 around 5.
    fn four_k() -> CompiledProfile {
        profile(json!([
            { "resolution": "2160p", "min": "10GB/h", "max": "30GB/h",
              "target": "20GB/h" },
            { "resolution": "1080p", "min": "2.5GB/h", "max": "10GB/h",
              "target": "5GB/h" },
        ]))
    }

    fn on_disk(name: &str, gb: u64) -> HashMap<PartId, Held> {
        let quality = FilmParser.parse(name).quality.with_size(Some(gb * GB));
        let measured = Measured {
            bytes: Some(gb * GB),
            running: Running::known(120),
            hdr_unread: false,
        };
        HashMap::from([(
            part_id(1),
            Held {
                quality,
                measured,
                picked: false,
                stated: Vec::new(),
                several_tracks: false,
                indexer_id: None,
                placed_from: None,
                recognized_as: None,
                bytes: gb * GB,
            },
        )])
    }

    fn run(profile: &CompiledProfile, names: &[&str]) -> (Vec<Judged>, Option<usize>) {
        let releases = names.iter().map(|name| release(name)).collect();
        run_film(profile, &HashMap::new(), &HashMap::new(), releases)
    }

    /// A two-hour film.
    fn run_film(
        profile: &CompiledProfile,
        on_disk: &HashMap<PartId, Held>,
        refused: &HashMap<PartId, Vec<Refused>>,
        releases: Vec<Release>,
    ) -> (Vec<Judged>, Option<usize>) {
        run_with(
            profile,
            on_disk,
            refused,
            &TrackerOrder::default(),
            releases,
        )
    }

    fn run_with(
        profile: &CompiledProfile,
        on_disk: &HashMap<PartId, Held>,
        refused: &HashMap<PartId, Vec<Refused>>,
        order: &TrackerOrder,
        releases: Vec<Release>,
    ) -> (Vec<Judged>, Option<usize>) {
        let known = (refused, &FileLists::new());
        run_listed(&title(), profile, on_disk, known, order, releases)
    }

    fn run_listed(
        title: &Title,
        profile: &CompiledProfile,
        on_disk: &HashMap<PartId, Held>,
        (refused, file_lists): (&HashMap<PartId, Vec<Refused>>, &FileLists),
        order: &TrackerOrder,
        releases: Vec<Release>,
    ) -> (Vec<Judged>, Option<usize>) {
        let state = if on_disk.is_empty() {
            PartState::Searching
        } else {
            PartState::Available
        };
        let film = part(1, None, None, state);
        let running = HashMap::from([(film.id.clone(), 120)]);
        let wanted = Wanted {
            title,
            languages: &Languages::default(),
            allow_unchecked_files: false,
            names: NameChecks::default(),
            job_parts: std::slice::from_ref(&film.id),
            pack_for: None,
            parts: std::slice::from_ref(&film),
            on_disk,
            incomplete: &HashMap::new(),
            sharing: &HashMap::new(),
            refused,
            running: &running,
            holders: &HashMap::new(),
            uncounted: &HashSet::new(),
            left_out: &HashMap::new(),
            same_named: &[],
            file_lists,
            in_client: &[],
            orders: &Orders::default(),
        };
        let used = trackers_of(&releases);
        let (judged, best) = decide(&FilmParser, profile, &wanted, order, &used, releases);
        (judged, best.map(|(index, _)| index))
    }

    /// Every Tracker that lists one of `releases`, each used.
    fn trackers_of(releases: &[Release]) -> HashSet<IndexerId> {
        (releases.iter())
            .map(|release| release.indexer_id.clone())
            .collect()
    }

    /// Season 4 of a show, both episodes the Job's; the best Release among `names`.
    fn run_show(
        on_disk: &HashMap<PartId, Held>,
        sharing: &HashMap<PartId, Vec<PartId>>,
        names: &[&str],
    ) -> (Vec<Judged>, Option<usize>) {
        run_season(&by_resolution(), 2, on_disk, sharing, names)
    }

    /// S04E01 to S04E0`episodes`, parts 9 on.
    fn run_season(
        profile: &CompiledProfile,
        episodes: i64,
        on_disk: &HashMap<PartId, Held>,
        sharing: &HashMap<PartId, Vec<PartId>>,
        names: &[&str],
    ) -> (Vec<Judged>, Option<usize>) {
        run_season_with(
            profile,
            episodes,
            (on_disk, &HashMap::new()),
            (sharing, &FileLists::new(), &[]),
            names,
        )
    }

    fn run_season_listed(
        profile: &CompiledProfile,
        episodes: i64,
        on_disk: &HashMap<PartId, Held>,
        file_lists: &FileLists,
        name: &str,
    ) -> (Vec<Judged>, Option<usize>) {
        run_season_with(
            profile,
            episodes,
            (on_disk, &HashMap::new()),
            (&HashMap::new(), file_lists, &[]),
            &[name],
        )
    }

    fn run_season_with(
        profile: &CompiledProfile,
        episodes: i64,
        (on_disk, incomplete): (&HashMap<PartId, Held>, &HashMap<PartId, Held>),
        (sharing, file_lists, in_client): (
            &HashMap<PartId, Vec<PartId>>,
            &FileLists,
            &[PlacedFrom],
        ),
        names: &[&str],
    ) -> (Vec<Judged>, Option<usize>) {
        let releases: Vec<Release> = names.iter().map(|name| release(name)).collect();
        let state = |id| {
            if on_disk.contains_key(&part_id(id)) {
                PartState::Available
            } else {
                PartState::Searching
            }
        };
        let parts: Vec<Part> = (9..9 + episodes)
            .map(|id| part(id, Some(4), u32::try_from(id - 8).ok(), state(id)))
            .collect();
        let part_ids: Vec<PartId> = parts.iter().map(|part| part.id.clone()).collect();
        let show = Title {
            kind: Kind::Show,
            name: "Show".into(),
            year: None,
            ..title()
        };
        let wanted = Wanted {
            title: &show,
            languages: &Languages::default(),
            allow_unchecked_files: false,
            names: NameChecks::default(),
            job_parts: &part_ids,
            pack_for: None,
            parts: &parts,
            on_disk,
            incomplete,
            sharing,
            refused: &HashMap::new(),
            running: &HashMap::new(),
            holders: &HashMap::new(),
            uncounted: &HashSet::new(),
            left_out: &HashMap::new(),
            same_named: &[],
            file_lists,
            in_client,
            orders: &Orders::default(),
        };
        let (order, used) = (TrackerOrder::default(), trackers_of(&releases));
        let (judged, best) = decide(&ShowParser, profile, &wanted, &order, &used, releases);
        (judged, best.map(|(index, _)| index))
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
            absolute: None,
            tvdb_id: None,
        }
    }

    /// An episode another Job chose a Release for, a Shadow choice too, is found: one missing
    /// episode alone takes no pack. One whose Job has not chosen is the pack's to
    /// take.
    #[test]
    fn a_pack_takes_an_undecided_jobs_episode_and_leaves_a_chosen_one() {
        let parts = [
            part(9, Some(4), Some(1), PartState::Searching),
            part(10, Some(4), Some(2), PartState::Searching),
        ];
        let show = Title {
            kind: Kind::Show,
            name: "Show".into(),
            year: None,
            ..title()
        };
        let judge_pack = |holder: Holder| {
            let wanted = Wanted {
                title: &show,
                languages: &Languages::default(),
                allow_unchecked_files: false,
                names: NameChecks::default(),
                job_parts: &[part_id(9)],
                pack_for: None,
                parts: &parts,
                on_disk: &HashMap::new(),
                incomplete: &HashMap::new(),
                sharing: &HashMap::new(),
                refused: &HashMap::new(),
                running: &HashMap::new(),
                holders: &HashMap::from([(part_id(10), holder)]),
                uncounted: &HashSet::new(),
                left_out: &HashMap::new(),
                same_named: &[],
                file_lists: &FileLists::new(),
                in_client: &[],
                orders: &Orders::default(),
            };
            let pack = vec![release("Show.S04.1080p.WEB-DL-G")];
            let (order, used) = (TrackerOrder::default(), trackers_of(&pack));
            let (mut judged, _) =
                decide(&ShowParser, &by_resolution(), &wanted, &order, &used, pack);
            judged.remove(0)
        };
        let choosing = judge_pack(Holder::Unchosen);
        assert_eq!(choosing.outcome, StepOutcome::Accepted);
        assert_eq!(choosing.held, [part_id(9), part_id(10)]);
        let chosen = judge_pack(Holder::Chosen);
        assert_eq!(chosen.outcome, StepOutcome::Rejected);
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
            episode(14, 6, 1, Searching),
            episode(15, 6, 2, Unreleased),
        ];
        // S06E02 never airs: an ended show's episode with no date.
        let uncounted = HashSet::from([part_id(15)]);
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
            // S02E01's file is another Job's to upgrade.
            (
                "Show.S02E01E02.1080p.WEB-DL-G",
                &[5],
                Err("also holds S02E01, which is being upgraded"),
            ),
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
                Err("holds none of the job's 2 parts"),
            ),
            // BEHAVIORS.md 10.1: no pack while its season still airs.
            (
                "Show.S05.1080p.WEB-DL-G",
                &[12],
                Err("also holds S05E02, which is unreleased"),
            ),
            // BEHAVIORS.md 1.6: an episode that does not count leaves the pack alone.
            ("Show.S06.1080p.WEB-DL-G", &[14], Ok(&[14])),
            (
                "Show.S06E02.1080p.WEB-DL-G",
                &[14],
                Err("does not hold S06E01"),
            ),
            ("Show.1080p.WEB-DL-G", &[1], Err("names no episode")),
        ];
        let holders = HashMap::from([(part_id(4), Holder::Unchosen), (part_id(8), Holder::Chosen)]);
        for (name, job_parts, expected) in cases {
            let parsed = ShowParser.parse(name);
            let job_parts: Vec<PartId> = job_parts.iter().map(|id| part_id(*id)).collect();
            let left_out = HashMap::new();
            let held = held_aired(&parsed, &job_parts, &parts, &holders, &uncounted, &left_out);
            let expected = expected
                .map(|ids| ids.iter().map(|id| part_id(*id)).collect::<Vec<_>>())
                .map_err(str::to_owned);
            assert_eq!(held, expected, "{name}");
        }
        let parsed = FilmParser.parse("Dune.2021.1080p.WEB-DL-G");
        let film = [part(11, None, None, Missing)];
        assert_eq!(
            held_aired(
                &parsed,
                &[film[0].id.clone()],
                &film,
                &HashMap::new(),
                &uncounted,
                &HashMap::new()
            ),
            Ok(vec![part_id(11)])
        );
    }

    /// Who left a skipped episode out decides whether a season pack may hold it. A
    /// file of several episodes is placed whole, so it never may.
    #[test]
    fn a_pack_may_hold_an_episode_left_out_by_nobody_and_never_one_left_out_by_hand() {
        let parts = [
            part(1, Some(1), Some(1), PartState::Searching),
            part(2, Some(1), Some(2), PartState::Skipped),
        ];
        let job_parts = [part_id(1)];
        let holds = |name: &str, by: Option<LeftOut>| {
            let left_out = by.map(|by| (part_id(2), by)).into_iter().collect();
            held_aired(
                &ShowParser.parse(name),
                &job_parts,
                &parts,
                &HashMap::new(),
                &HashSet::new(),
                &left_out,
            )
        };
        let (pack, both) = ("Show.S01.1080p.WEB-DL-G", "Show.S01E01E02.1080p.WEB-DL-G");
        let by_hand = Err("also holds S01E02, left out by hand".to_owned());
        let skipped = Err("also holds S01E02, which is skipped".to_owned());
        assert_eq!(holds(pack, Some(LeftOut::ByHand)), by_hand);
        assert_eq!(holds(both, Some(LeftOut::ByHand)), by_hand);
        let all = Ok(vec![part_id(1), part_id(2)]);
        assert_eq!(holds(pack, Some(LeftOut::ByNobody)), all);
        assert_eq!(holds(both, Some(LeftOut::ByNobody)), skipped);
        assert_eq!(holds(pack, None), skipped, "skipped as its file is gone");
    }

    /// A pack beside an episode left out by nobody upgrades held episodes, and leaves
    /// that one untaken. One that would only fill missing episodes waits, as 4.4 says.
    #[test]
    fn a_pack_beside_an_episode_left_out_by_nobody_upgrades_and_never_only_fills() {
        let held_720p = || Held {
            quality: FilmParser
                .parse("Show.S04E01.720p.WEB-DL-G")
                .quality
                .with_size(Some(GB)),
            measured: Measured {
                bytes: Some(GB),
                running: Running::known(60),
                hdr_unread: false,
            },
            picked: false,
            stated: Vec::new(),
            several_tracks: false,
            indexer_id: None,
            placed_from: None,
            recognized_as: None,
            bytes: 0,
        };
        let show = Title {
            kind: Kind::Show,
            name: "Show".into(),
            year: None,
            ..title()
        };
        let judge_pack = |state: PartState| {
            let parts = [
                part(9, Some(4), Some(1), state),
                part(10, Some(4), Some(2), state),
                part(11, Some(4), Some(3), PartState::Skipped),
            ];
            let on_disk: HashMap<PartId, Held> = (state == PartState::Available)
                .then(|| [(part_id(9), held_720p()), (part_id(10), held_720p())])
                .into_iter()
                .flatten()
                .collect();
            let wanted = Wanted {
                title: &show,
                languages: &Languages::default(),
                allow_unchecked_files: false,
                names: NameChecks::default(),
                job_parts: &[part_id(9), part_id(10)],
                pack_for: None,
                parts: &parts,
                on_disk: &on_disk,
                incomplete: &HashMap::new(),
                sharing: &HashMap::new(),
                refused: &HashMap::new(),
                running: &HashMap::new(),
                holders: &HashMap::new(),
                uncounted: &HashSet::new(),
                left_out: &HashMap::from([(part_id(11), LeftOut::ByNobody)]),
                same_named: &[],
                file_lists: &FileLists::new(),
                in_client: &[],
                orders: &Orders::default(),
            };
            let pack = vec![release("Show.S04.1080p.WEB-DL-G")];
            let (order, used) = (TrackerOrder::default(), trackers_of(&pack));
            let (mut judged, _) =
                decide(&ShowParser, &by_resolution(), &wanted, &order, &used, pack);
            let judged = judged.remove(0);
            (judged.outcome, judged.reason, judged.held)
        };
        let (outcome, _, held) = judge_pack(PartState::Available);
        assert_eq!(
            (outcome, held),
            (StepOutcome::Accepted, vec![part_id(9), part_id(10)])
        );
        let (outcome, reason, _) = judge_pack(PartState::Searching);
        assert_eq!(outcome, StepOutcome::Rejected);
        assert_eq!(reason, "also holds S04E03, which is skipped");
    }

    #[test]
    fn a_single_of_a_higher_level_beats_a_pack() {
        let names = [
            "Show.S04E01.1080p.WEB-DL-A",
            "Show.S04.720p.WEB-DL-B",
            "Show.S04E02.1080p.WEB-DL-C",
        ];
        let (judged, best) = run_show(&HashMap::new(), &HashMap::new(), &names);
        assert!(
            matches!(best, Some(0 | 2)),
            "a pack of a lower level loses: {judged:?}"
        );
        assert_eq!(judged[1].held, [part_id(9), part_id(10)]);

        let names = ["Show.S04.480p.HDTV-B", "Show.S04E02.1080p.WEB-DL-C"];
        let (judged, best) = run_show(&HashMap::new(), &HashMap::new(), &names);
        assert_eq!(best, Some(1), "the pack meets no level: {judged:?}");
        assert_eq!(judged[1].held, [part_id(10)]);
    }

    /// Two Hollows: aired S1 of 2 (Parts 1 and 2), aired S2 of 10 (Parts 3 to 12), each an
    /// hour. `alternate` swaps the seasons; `dvd`, when given, numbers aired S1 as its S1
    /// too. The Job is aired S2E09 and S2E10. Judges a 40 GB `name` on [`four_k`].
    fn two_hollows_pack(name: &str, dvd: bool) -> Judged {
        use bowerbird_core::plugin::{EpisodeOrder, EpisodeOrderName, OrderedEpisode};
        let parts: Vec<Part> = (1..=12)
            .map(|id| {
                let (season, number) = if id <= 2 { (1, id) } else { (2, id - 2) };
                let state = if id >= 11 {
                    PartState::Searching
                } else {
                    PartState::Missing
                };
                let number = u32::try_from(number).unwrap();
                let tvdb_id = Some(u64::try_from(100 + id).unwrap());
                Part {
                    tvdb_id,
                    ..part(id, Some(season), Some(number), state)
                }
            })
            .collect();
        let numbered = |order, season_of: fn(u32) -> u32| EpisodeOrder {
            order,
            episodes: (parts.iter())
                .map(|part| OrderedEpisode {
                    tvdb_id: part.tvdb_id.unwrap(),
                    season: season_of(part.season.unwrap()),
                    number: part.number.unwrap(),
                })
                .collect(),
        };
        let mut orders = Vec::new();
        if dvd {
            orders.push(numbered(EpisodeOrderName::Dvd, |season| season));
        }
        orders.push(numbered(EpisodeOrderName::Alternate, |season| 3 - season));
        let orders = Orders::new(&orders, &parts);
        let show = Title {
            kind: Kind::Show,
            name: "Two Hollows".into(),
            year: None,
            ..title()
        };
        let running: HashMap<PartId, u32> = parts.iter().map(|p| (p.id.clone(), 60)).collect();
        let job = [part_id(11), part_id(12)];
        let wanted = Wanted {
            title: &show,
            languages: &Languages::default(),
            allow_unchecked_files: false,
            names: NameChecks::default(),
            job_parts: &job,
            pack_for: None,
            parts: &parts,
            on_disk: &HashMap::new(),
            incomplete: &HashMap::new(),
            sharing: &HashMap::new(),
            refused: &HashMap::new(),
            running: &running,
            holders: &HashMap::new(),
            uncounted: &HashSet::new(),
            left_out: &HashMap::new(),
            same_named: &[],
            file_lists: &FileLists::new(),
            in_client: &[],
            orders: &orders,
        };
        let pack = vec![sized(name, 40)];
        let (order, used) = (TrackerOrder::default(), trackers_of(&pack));
        let (mut judged, _) = decide(&ShowParser, &four_k(), &wanted, &order, &used, pack);
        judged.remove(0)
    }

    /// A pack read under another order's season is measured over every episode it
    /// holds, as one read in the aired order is: 40 GB over ten hours, 4 GB/h, meets 1080p.
    /// It takes the season, as the aired reading does. Once it was measured
    /// over the Job's two: 20 GB/h, no Level.
    #[test]
    fn a_pack_under_another_orders_season_is_measured_over_every_episode_it_holds() {
        let other = two_hollows_pack("Two.Hollows.S01.1080p.WEB-DL-G", false);
        let aired = two_hollows_pack("Two.Hollows.S02.1080p.WEB-DL-G", false);
        assert_eq!(other.measured.bytes_per_hour(), Some(4 * GB));
        assert_eq!(other.measured, aired.measured);
        assert_eq!(other.quality, aired.quality);
        let whole = |judged: &Judged| {
            judged
                .quality
                .size
                .map(|size| size * judged.sized_over as u64)
        };
        assert_eq!((whole(&other), other.sized_over), (Some(40 * GB), 10));
        assert_eq!(other.fit.map(|fit| fit.level), Some(1));
        assert_eq!(other.outcome, StepOutcome::Accepted);
        assert_eq!(other.held, aired.held);
    }

    /// A pack is one order's season. `dvd`'s S1 is aired S1, none of the Job's, so the
    /// pack is `alternate`'s S1 alone: ten episodes, not twelve.
    #[test]
    fn a_pack_under_another_order_is_measured_over_that_orders_season_alone() {
        let judged = two_hollows_pack("Two.Hollows.S01.1080p.WEB-DL-G", true);
        assert_eq!(judged.measured.bytes_per_hour(), Some(4 * GB));
        assert_eq!(judged.held, (3..=12).map(part_id).collect::<Vec<_>>());
    }

    /// A name of no Part, a film's, is measured over the Job's Parts.
    #[test]
    fn a_name_of_no_part_is_measured_over_the_jobs_parts() {
        let job = [part_id(1)];
        assert_eq!(measured_over(&Named::NoPart, &job, &HashSet::new()), job);
    }

    /// A pack is judged per episode, taken when it brings more than one, and brings
    /// only those.
    #[test]
    fn a_pack_brings_only_the_episodes_it_betters() {
        let file = |name: &str| Held {
            quality: ShowParser.parse(name).quality,
            measured: Measured {
                bytes: None,
                running: Running::assumed_for(Kind::Show, 1),
                hdr_unread: false,
            },
            picked: false,
            stated: Vec::new(),
            several_tracks: false,
            indexer_id: None,
            placed_from: None,
            recognized_as: None,
            bytes: 0,
        };
        let both = |tag: &str| {
            HashMap::from([
                (part_id(9), file(&format!("Show.S04E01.{tag}.WEB-DL-A"))),
                (part_id(10), file(&format!("Show.S04E02.{tag}.WEB-DL-A"))),
            ])
        };
        let (judged, best) = run_show(&both("720p"), &HashMap::new(), &["Show.S04.1080p.WEB-DL-B"]);
        assert_eq!(best, Some(0), "{judged:?}");
        let lines: Vec<String> = judged[0]
            .compared
            .iter()
            .map(words::comparison_line)
            .collect();
        assert_eq!(
            lines,
            ["level_up · Level 2, 720p → Level 1, 1080p · S04E01–E02"]
        );

        // It betters one file only: one episode is no reason for a pack.
        let mixed = HashMap::from([
            (part_id(9), file("Show.S04E01.720p.WEB-DL-A")),
            (part_id(10), file("Show.S04E02.1080p.WEB-DL-A")),
        ]);
        let (judged, best) = run_show(&mixed, &HashMap::new(), &["Show.S04.1080p.WEB-DL-B"]);
        assert_eq!(best, None, "{judged:?}");
        assert_eq!(judged[0].ruled_out, Some(RuledOut::OneMissing));
        // The one episode it betters must not read as its why.
        assert!(judged[0].compared.is_empty(), "{judged:?}");

        // One missing and one bettered: two, so it is taken for both.
        let one_720p = HashMap::from([(part_id(9), file("Show.S04E01.720p.WEB-DL-A"))]);
        let (judged, best) = run_show(&one_720p, &HashMap::new(), &["Show.S04.1080p.WEB-DL-B"]);
        assert_eq!(best, Some(0), "{judged:?}");
        assert_eq!(judged[0].held, [part_id(9), part_id(10)]);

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
        let (judged, best) = run_show(&both_720p, &sharing, &names);
        assert_eq!(best, Some(1), "{judged:?}");
        assert_eq!(judged[0].reason, "file_shared · S04E01–E02");
    }

    fn placed_from(release: Release) -> PlacedFrom {
        PlacedFrom {
            name: release.name,
            indexer_id: Some(release.indexer_id),
            site_id: release.site_id,
            info_hash: release.info_hash,
            bytes: release.bytes,
        }
    }

    /// A Tracker that gives neither a hash nor an id: its name and size tell the torrent.
    #[test]
    fn a_torrent_with_no_hash_or_id_is_told_by_its_name_and_size() {
        let sized = |bytes| Release {
            bytes,
            ..release("Show.S04.1080p.WEB-DL-B")
        };
        let kept = placed_from(sized(Some(3)));
        for (listed, same) in [(Some(3), true), (Some(4), false), (None, true)] {
            assert_eq!(kept.is(&sized(listed)), same, "listed at {listed:?}");
        }
    }

    /// A pack in the client is placed from for any episode it fills or betters (4.5), never for
    /// one whose damaged file is its own (5.8).
    #[test]
    fn a_pack_in_the_client_is_taken_for_any_episode_it_fills_or_betters() {
        const PACK: &str = "Show.S04.1080p.WEB-DL-B";
        let from = |name: &str| [placed_from(release(name))];
        let file = |name: &str| Held {
            quality: ShowParser.parse(name).quality,
            measured: Measured {
                bytes: None,
                running: Running::assumed_for(Kind::Show, 1),
                hdr_unread: false,
            },
            picked: false,
            stated: Vec::new(),
            several_tracks: false,
            indexer_id: None,
            placed_from: None,
            recognized_as: None,
            bytes: 0,
        };
        let one = |tag: &str| (part_id(9), file(&format!("Show.S04E01.{tag}.WEB-DL-B")));
        let two = |tag: &str| (part_id(10), file(&format!("Show.S04E02.{tag}.WEB-DL-B")));
        let damaged = |from: &str| {
            let (part, file) = two("1080p");
            let placed_from = Some(placed_from(release(from)));
            HashMap::from([(
                part,
                Held {
                    placed_from,
                    ..file
                },
            )])
        };
        let (own, others) = (damaged(PACK), damaged("Show.S04E02.1080p.WEB-DL-A"));
        let whole = HashMap::new();
        let last_missing = HashMap::from([one("1080p")]);
        let one_to_better = HashMap::from([one("1080p"), two("720p")]);
        let none_to_better = HashMap::from([one("1080p"), two("1080p")]);
        let held = from(PACK);
        let (one_missing, not_better) = (Some(RuledOut::OneMissing), Some(RuledOut::NotUpgrade));
        let cases: [(&str, _, _, &[PlacedFrom], _); 8] = [
            ("in the client", &last_missing, &whole, &held, None),
            ("not in the client", &last_missing, &whole, &[], one_missing),
            ("one to better", &one_to_better, &whole, &held, None),
            ("not in it", &one_to_better, &whole, &[], one_missing),
            ("none to better", &none_to_better, &whole, &held, not_better),
            (
                "its own file damaged",
                &last_missing,
                &own,
                &held,
                not_better,
            ),
            (
                "its own, not in the client",
                &last_missing,
                &own,
                &[],
                one_missing,
            ),
            ("another's damaged", &last_missing, &others, &held, None),
        ];
        for (case, on_disk, incomplete, in_client, ruled_out) in cases {
            let (judged, best) = run_season_with(
                &by_resolution(),
                2,
                (on_disk, incomplete),
                (&HashMap::new(), &FileLists::new(), in_client),
                &[PACK],
            );
            assert_eq!(judged[0].ruled_out, ruled_out, "{case}: {judged:?}");
            if best.is_some() {
                assert_eq!(judged[0].held, [part_id(10)], "{case}");
            }
        }

        let (judged, _) = run_season_with(
            &by_resolution(),
            2,
            (&HashMap::new(), &own),
            (&HashMap::new(), &FileLists::new(), &held),
            &[PACK],
        );
        assert_eq!(judged[0].held, [part_id(9)], "one missing, one damaged");

        let in_client = from(FIVE_SEASONS);
        let two_seasons = [(7, 9), (9, 9)];
        let judged = run_hid_lantern(false, &two_seasons, &[FIVE_SEASONS], &in_client);
        let filled = [hid_lantern_part(7, 9), hid_lantern_part(9, 9)];
        assert_eq!(judged[0].held, filled, "one missing in each of two seasons");
    }

    /// "Who Hid the Lantern?" seasons 6 to 11, nine episodes each, every one held at 1080p but
    /// `missing`; the Job is the missing ones. Each Release of `names`, judged.
    fn run_hid_lantern(
        locked: bool,
        missing: &[(u32, u32)],
        names: &[&str],
        in_client: &[PlacedFrom],
    ) -> Vec<Judged> {
        let parts: Vec<Part> = (6..=11)
            .flat_map(|season| (1..=9).map(move |number| (season, number)))
            .zip(1..)
            .map(|((season, number), id)| {
                let state = if missing.contains(&(season, number)) {
                    PartState::Searching
                } else {
                    PartState::Available
                };
                part(id, Some(season), Some(number), state)
            })
            .collect();
        let file = |part: &Part| Held {
            quality: (ShowParser.parse(&format!(
                "Who.Hid.the.Lantern.{}.1080p.WEB-DL-NTb",
                label(part)
            )))
            .quality,
            measured: Measured {
                bytes: None,
                running: Running::assumed_for(Kind::Show, 1),
                hdr_unread: false,
            },
            picked: false,
            stated: Vec::new(),
            several_tracks: false,
            indexer_id: None,
            placed_from: None,
            recognized_as: None,
            bytes: 0,
        };
        let on_disk: HashMap<PartId, Held> = (parts.iter())
            .filter(|part| part.state == PartState::Available)
            .map(|part| (part.id.clone(), file(part)))
            .collect();
        let job_parts: Vec<PartId> = (parts.iter())
            .filter(|part| part.state == PartState::Searching)
            .map(|part| part.id.clone())
            .collect();
        let show = Title {
            kind: Kind::Show,
            name: "Who Hid the Lantern?".into(),
            year: Some(2011),
            locked,
            ..title()
        };
        let wanted = Wanted {
            title: &show,
            languages: &Languages::default(),
            allow_unchecked_files: false,
            names: NameChecks::default(),
            job_parts: &job_parts,
            pack_for: None,
            parts: &parts,
            on_disk: &on_disk,
            incomplete: &HashMap::new(),
            sharing: &HashMap::new(),
            refused: &HashMap::new(),
            running: &HashMap::new(),
            holders: &HashMap::new(),
            uncounted: &HashSet::new(),
            left_out: &HashMap::new(),
            same_named: &[],
            file_lists: &FileLists::new(),
            in_client,
            orders: &Orders::default(),
        };
        let releases: Vec<Release> = names.iter().map(|name| release(name)).collect();
        let (order, used) = (TrackerOrder::default(), trackers_of(&releases));
        let (judged, _) = decide(
            &ShowParser,
            &by_resolution(),
            &wanted,
            &order,
            &used,
            releases,
        );
        judged
    }

    /// The part id of `run_hid_lantern`'s SxxEyy.
    fn hid_lantern_part(season: u32, number: u32) -> PartId {
        part_id(i64::from((season - 6) * 9 + number))
    }

    const FIVE_SEASONS: &str = "Who Hid The Lantern S07-S11 720p HDTV WEBRip,x264-Mixed";
    const SEASON_SIX: &str = "Who.Hid.the.Lantern.S06.720p.HDTV.x264-NTb";

    /// The S07-S11 pack would fill S07E09 and S09E09 alone, one per
    /// season, so it is refused as the S06 pack is for S06E09.
    #[test]
    fn a_pack_of_several_seasons_filling_one_episode_in_each_is_refused() {
        let judged = run_hid_lantern(
            false,
            &[(6, 9), (7, 9), (9, 9)],
            &[FIVE_SEASONS, SEASON_SIX],
            &[],
        );
        assert_eq!(judged[0].outcome, StepOutcome::Rejected, "{judged:?}");
        assert_eq!(judged[0].ruled_out, Some(RuledOut::OneMissing));
        assert_eq!(
            judged[0].reason,
            "only S07E09 and S09E09 are missing, one per season: their own releases are waited for"
        );
        assert_eq!(judged[1].outcome, StepOutcome::Rejected, "{judged:?}");
        assert_eq!(judged[1].ruled_out, Some(RuledOut::OneMissing));
    }

    /// Season 8 lacks two, so the pack is taken, and fills the season 7 and 9 episodes
    /// too.
    #[test]
    fn a_pack_of_several_seasons_is_taken_when_one_season_lacks_two() {
        let judged = run_hid_lantern(
            false,
            &[(7, 9), (8, 8), (8, 9), (9, 9)],
            &[FIVE_SEASONS],
            &[],
        );
        assert_eq!(judged[0].outcome, StepOutcome::Accepted, "{judged:?}");
        assert_eq!(
            judged[0].held,
            [
                hid_lantern_part(7, 9),
                hid_lantern_part(8, 8),
                hid_lantern_part(8, 9),
                hid_lantern_part(9, 9),
            ]
        );
    }

    /// 2.10: a Locked Title's held files stay; its missing episodes are filled by a pack that
    /// passes 4.5.
    #[test]
    fn a_locked_titles_missing_episodes_are_filled_by_a_pack_of_several_seasons() {
        let judged = run_hid_lantern(
            true,
            &[(7, 9), (8, 8), (8, 9), (9, 9)],
            &[FIVE_SEASONS],
            &[],
        );
        assert_eq!(judged[0].outcome, StepOutcome::Accepted, "{judged:?}");
        assert_eq!(judged[0].held.len(), 4, "{judged:?}");
        let locked_refused = run_hid_lantern(true, &[(7, 9), (9, 9)], &[FIVE_SEASONS], &[]);
        assert_eq!(locked_refused[0].ruled_out, Some(RuledOut::OneMissing));
    }

    const TEN_SEASONS: &str = "Tinker.Comet.S01-S10.COMPLETE.1080p.BluRay.x264.HUN.ENG-GRP";
    const SEASON_FIVE: &str = "Tinker.Comet.S05.1080p.BluRay.DD2.0.x264-DEiMOS";

    /// "Tinker Comet" seasons 1 to 10, four episodes each, every one held at 1080p Blu-ray
    /// but `missing`. One Job's search, for the episodes of `seasons`: what it judged and
    /// the index of its best.
    fn run_tinker_comet(
        seasons: &[u32],
        missing: &[(u32, u32)],
        found: &[(&str, u64)],
    ) -> (Vec<Judged>, Option<usize>) {
        let parts: Vec<Part> = (1..=10)
            .flat_map(|season| (1..=4).map(move |number| (season, number)))
            .zip(1..)
            .map(|((season, number), id)| {
                let state = if missing.contains(&(season, number)) {
                    PartState::Searching
                } else {
                    PartState::Available
                };
                part(id, Some(season), Some(number), state)
            })
            .collect();
        let file = |part: &Part| Held {
            quality: (ShowParser.parse(&format!(
                "Tinker.Comet.{}.1080p.BluRay.x264-DEiMOS",
                label(part)
            )))
            .quality,
            measured: Measured {
                bytes: None,
                running: Running::assumed_for(Kind::Show, 1),
                hdr_unread: false,
            },
            picked: false,
            stated: Vec::new(),
            several_tracks: false,
            indexer_id: None,
            placed_from: None,
            recognized_as: None,
            bytes: 0,
        };
        let on_disk: HashMap<PartId, Held> = (parts.iter())
            .filter(|part| part.state == PartState::Available)
            .map(|part| (part.id.clone(), file(part)))
            .collect();
        let job_parts: Vec<PartId> = (parts.iter())
            .filter(|part| part.season.is_some_and(|season| seasons.contains(&season)))
            .map(|part| part.id.clone())
            .collect();
        let show = Title {
            kind: Kind::Show,
            name: "Tinker Comet".into(),
            year: Some(2012),
            tags: vec![bowerbird_core::Tag::new("english").unwrap()],
            ..title()
        };
        // Another season's missing episodes are its own Job's, which has not chosen.
        let holders: HashMap<PartId, Holder> = (parts.iter())
            .filter(|part| part.state == PartState::Searching && !job_parts.contains(&part.id))
            .map(|part| (part.id.clone(), Holder::Unchosen))
            .collect();
        let languages = Languages::new(&[bowerbird_core::Language::Original.into()], &show);
        let wanted = Wanted {
            title: &show,
            languages: &languages,
            allow_unchecked_files: false,
            names: NameChecks::default(),
            job_parts: &job_parts,
            pack_for: None,
            parts: &parts,
            on_disk: &on_disk,
            incomplete: &HashMap::new(),
            sharing: &HashMap::new(),
            refused: &HashMap::new(),
            running: &HashMap::new(),
            holders: &holders,
            uncounted: &HashSet::new(),
            left_out: &HashMap::new(),
            same_named: &[],
            file_lists: &FileLists::new(),
            in_client: &[],
            orders: &Orders::default(),
        };
        let releases: Vec<Release> = found.iter().map(|(name, gb)| sized(name, *gb)).collect();
        let (order, used) = (TrackerOrder::default(), trackers_of(&releases));
        let (judged, best) = decide(
            &ShowParser,
            &by_resolution(),
            &wanted,
            &order,
            &used,
            releases,
        );
        (judged, best.map(|(index, _)| index))
    }

    fn name_of(judged: &[Judged], best: Option<usize>) -> Option<&str> {
        best.map(|index| judged[index].release.name.as_str())
    }

    /// Two season 5 episodes want better. Season 1's search finds the
    /// ten-season pack first and passes it over, as it would bring season 5 alone; season
    /// 5's search then takes its own pack.
    #[test]
    fn tinker_comet_takes_the_season_5_pack_and_not_the_ten_season_pack() {
        let missing = [(5, 1), (5, 2)];
        let (judged, best) = run_tinker_comet(&[1], &missing, &[(TEN_SEASONS, 78)]);
        assert_eq!(best, None, "{judged:?}");
        assert_eq!(judged[0].ruled_out, Some(RuledOut::Narrower));
        assert_eq!(
            judged[0].reason,
            "a pack of several seasons that would only bring S05E01 and S05E02: their own seasons' searches come first"
        );
        let found = [(TEN_SEASONS, 78), (SEASON_FIVE, 30)];
        let (judged, best) = run_tinker_comet(&[5], &missing, &found);
        assert_eq!(name_of(&judged, best), Some(SEASON_FIVE), "{judged:?}");
        assert_eq!(judged[0].ruled_out, Some(RuledOut::Narrower));
    }

    /// A file of two episodes is taken over a single of one of them only when nothing else brings
    /// the other, and never from a lower Level.
    #[test]
    fn a_double_episode_is_taken_when_only_it_holds_the_other_one() {
        const SINGLE: &str = "Show.S04E01.PROPER.1080p.WEB-DL.H.264-A";
        const DOUBLE: &str = "Show.S04E01E02.1080p.WEB-DL.H.264-B";
        for (names, best) in [
            (&[SINGLE, DOUBLE][..], DOUBLE),
            (
                &[SINGLE, DOUBLE, "Show.S04E02.1080p.WEB-DL.H.264-C"],
                SINGLE,
            ),
            (
                &[SINGLE, DOUBLE, "Show.S04E02E03.1080p.WEB-DL.H.264-C"],
                SINGLE,
            ),
            (&[SINGLE, "Show.S04E01E02.720p.WEB-DL.H.264-B"], SINGLE),
        ] {
            let none = HashMap::new();
            let (judged, found) = run_season(&by_resolution(), 3, &none, &HashMap::new(), names);
            assert_eq!(name_of(&judged, found), Some(best), "{names:?}");
        }
    }

    /// The ten-season pack outranks the season 5 pack on size alone, and is still
    /// passed over while the narrower one holds what it would bring.
    #[test]
    fn a_larger_pack_of_several_seasons_loses_to_a_narrower_one_at_its_level() {
        let ten = "Tinker.Comet.S01-S10.COMPLETE.1080p.BluRay.x264-GRP";
        let found = [(ten, 78), (SEASON_FIVE, 30)];
        let (judged, best) = run_tinker_comet(&[5], &[(5, 1), (5, 2)], &found);
        assert_eq!(name_of(&judged, best), Some(SEASON_FIVE), "{judged:?}");
        assert_eq!(
            judged[0].reason,
            "a pack of several seasons, and a narrower release holds what it would bring"
        );
    }

    /// With nothing narrower out, the complete pack is taken, and serves every season
    /// it fills.
    #[test]
    fn a_show_out_only_as_a_complete_pack_is_fetched_as_that_pack() {
        let missing = [(5, 1), (5, 2), (7, 3), (7, 4)];
        let (judged, best) = run_tinker_comet(&[5], &missing, &[(TEN_SEASONS, 78)]);
        assert_eq!(name_of(&judged, best), Some(TEN_SEASONS), "{judged:?}");
        assert_eq!(judged[0].held.len(), 4, "{judged:?}");
    }

    /// Level comes first: a 1080p pack of several seasons over a 720p season pack.
    #[test]
    fn a_pack_of_several_seasons_a_level_above_every_narrower_one_is_taken() {
        let found = [
            (TEN_SEASONS, 78),
            ("Tinker.Comet.S05.720p.BluRay.DD2.0.x264-DEiMOS", 15),
        ];
        let (judged, best) = run_tinker_comet(&[5], &[(5, 1), (5, 2)], &found);
        assert_eq!(name_of(&judged, best), Some(TEN_SEASONS), "{judged:?}");
    }

    /// One Job for seasons 4 and 5; season 4 has its own pack, season 5 has none. The
    /// pack of several seasons is needed for season 5 and taken alone, for both.
    #[test]
    fn a_pack_of_several_seasons_needed_for_one_season_is_taken_alone_for_both() {
        let missing = [(4, 1), (4, 2), (5, 1), (5, 2)];
        let found = [
            (TEN_SEASONS, 78),
            ("Tinker.Comet.S04.1080p.BluRay.DD2.0.x264-DEiMOS", 30),
        ];
        let (judged, best) = run_tinker_comet(&[4, 5], &missing, &found);
        assert_eq!(name_of(&judged, best), Some(TEN_SEASONS), "{judged:?}");
        assert_eq!(judged[0].held.len(), 4, "{judged:?}");
    }

    /// Three held episodes a pack betters for one reason, from like files, read as one
    /// line, their sizes as one range.
    #[test]
    fn three_parts_of_a_pack_with_one_verdict_read_as_one_line() {
        let hdr = profile(json!([{ "resolution": "2160p", "prefer_hdr": true }]));
        let file = |number: u32, gb: u64| Held {
            quality: ShowParser
                .parse(&format!("Show.S04E0{number}.2160p.WEB-DL-A"))
                .quality,
            measured: Measured {
                bytes: Some(gb * GB / 10),
                running: Running::known(60),
                hdr_unread: false,
            },
            picked: false,
            stated: Vec::new(),
            several_tracks: false,
            indexer_id: None,
            placed_from: None,
            recognized_as: None,
            bytes: 0,
        };
        let held = HashMap::from([
            (part_id(9), file(1, 61)),
            (part_id(10), file(2, 64)),
            (part_id(11), file(3, 62)),
        ]);
        let pack = "Show.S04.2160p.WEB-DL.DV.HDR10.H.265-B";
        let (judged, best) = run_season(&hdr, 3, &held, &HashMap::new(), &[pack]);
        assert_eq!(best, Some(0), "{judged:?}");
        let [one] = judged[0].compared.as_slice() else {
            panic!("{:?}", judged[0].compared);
        };
        assert_eq!(
            words::comparison_line(one),
            "score_up · 100 → 350 · S04E01–E03"
        );
        assert_eq!(one.decided, Some(Fact::Score));
        assert_eq!(
            (one.held.bytes_per_hour, one.held.bytes_per_hour_up_to),
            (Some(61 * GB / 10), Some(64 * GB / 10))
        );
    }

    /// A file picked by hand is not replaced, whatever betters it: `picked`, no fact.
    #[test]
    fn a_picked_file_reads_picked() {
        let mut held = on_disk("Dune.2021.1080p.WEB-DL-A", 10);
        held.values_mut().for_each(|file| file.picked = true);
        let offered = sized("Dune.2021.2160p.WEB-DL-B", 40);
        let (judged, best) = run_film(&four_k(), &held, &HashMap::new(), vec![offered]);
        assert_eq!(best, None, "{judged:?}");
        assert_eq!(judged[0].reason, "picked");
        assert_eq!(judged[0].compared[0].decided, None);
        assert_eq!(
            judged[0].compared[0].held.level,
            Some(2),
            "the held facts stay"
        );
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
            held_aired(
                &parsed,
                &[parts[3].id.clone()],
                &parts,
                &HashMap::new(),
                &HashSet::new(),
                &HashMap::new()
            ),
            Ok(vec![part_id(4)])
        );
    }

    /// BEHAVIORS 4.53.
    #[test]
    fn an_ova_is_never_a_numbered_episode() {
        let episode = |id, season, number| part(id, Some(season), Some(number), PartState::Missing);
        let mut parts = vec![episode(1, 0, 1), episode(2, 0, 3)];
        parts.extend((1..=3).map(|n| episode(i64::from(n) + 2, 1, n)));
        let first = part_id(3);
        let cases = [
            ("[Grp] Harbor - 01 - OVA [1080p]", &first, false),
            ("[Grp] Harbor - 01 - OAD [1080p]", &first, false),
            ("[Grp] Harbor OVA - 01 [1080p]", &first, false),
            ("[Grp] Harbor EP01 OVA [1080p]", &first, false),
            ("Harbor.E01.OVA.1080p.WEB-GRP", &first, false),
            ("[Grp] Harbor - 01-03 - OVA [1080p]", &first, false),
            ("[Grp] Harbor S1 OVA - 01 [1080p]", &first, false),
            // No number is guessed for a special either.
            ("[Grp] Harbor - 01 - OVA [1080p]", &part_id(1), false),
            ("Harbor.S00E03.OVA.1080p.WEB-GRP", &part_id(2), true),
            ("Harbor.S01E01.OVA.1080p.WEB-GRP", &first, true),
            ("[Grp] Harbor S1 + OVA [1080p]", &first, true),
            ("[Grp] Harbor - 01-03 + OVAs [1080p]", &first, true),
            ("[Grp] Harbor - 01 - Nova [1080p]", &first, true),
        ];
        for (name, wanted, taken) in cases {
            let parsed = ShowParser.parse(name);
            // A pick by name asks this alone.
            assert_eq!(!episodes_named(&parsed, &parts).is_empty(), taken, "{name}");
            let held = held_aired(
                &parsed,
                std::slice::from_ref(wanted),
                &parts,
                &HashMap::new(),
                &HashSet::new(),
                &HashMap::new(),
            );
            match held {
                Ok(_) => assert!(taken, "{name}"),
                Err(reason) => {
                    assert!(!taken, "{name}: {reason}");
                    assert!(reason.ends_with("names no episode"), "{name}: {reason}");
                }
            }
        }
    }

    #[test]
    fn the_highest_level_wins_then_the_revision() {
        let (judged, best) = run(
            &by_resolution(),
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
        assert_eq!(judged[1].reason, "Level 1, 1080p");
        let by = decided_by(&judged, best);
        assert_eq!(by, (DecidedBy::Tie, 4), "nothing else sets B and C apart");
        assert_eq!(judged[3].outcome, StepOutcome::Rejected);
        assert_eq!(
            judged[3].reason,
            "meets no level of test: WEB-DL 2160p, no level for 2160p"
        );
        assert_eq!(judged[4].outcome, StepOutcome::Rejected);
        assert_eq!(
            judged[4].decision.as_ref().map(|d| d.rules.len()),
            Some(bowerbird_profiles::RULE_CHAIN.len()),
            "every rule runs after a reject"
        );
        assert_eq!(judged[5].reason, "Level 2, 720p, revision 2");
    }

    #[test]
    fn what_decided_names_the_first_ranking_that_differs() {
        let profile = four_k();
        let pick = |releases: Vec<Release>| {
            let (judged, best) = run_film(&profile, &HashMap::new(), &HashMap::new(), releases);
            let best = best.unwrap();
            let (by, _) = decided_by(&judged, best);
            (judged[best].release.name.clone(), by)
        };
        let a = "Dune.2021.2160p.WEB-DL-A";
        let b = "Dune.2021.2160p.WEB-DL-B";
        // choosing.md's rows: 30 and 50 GB, the larger at equal distance; 32 on target.
        assert_eq!(
            pick(vec![sized(a, 30), sized(b, 50)]),
            (b.to_owned(), DecidedBy::Size)
        );
        assert_eq!(
            pick(vec![sized(a, 32), sized(b, 50)]),
            (a.to_owned(), DecidedBy::Score)
        );
        assert_eq!(
            pick(vec![sized(a, 26), sized(b, 56)]),
            (a.to_owned(), DecidedBy::Score)
        );
        assert_eq!(
            pick(vec![sized(a, 40), sized("Dune.2021.1080p.WEB-DL-C", 10)]),
            (a.to_owned(), DecidedBy::Level)
        );
        assert_eq!(
            pick(vec![
                sized(a, 40),
                sized("Dune.2021.REPACK.2160p.WEB-DL-B", 40)
            ]),
            (
                "Dune.2021.REPACK.2160p.WEB-DL-B".to_owned(),
                DecidedBy::Revision
            )
        );
        assert_eq!(pick(vec![sized(a, 40)]), (a.to_owned(), DecidedBy::Only));
    }

    #[test]
    fn nothing_outside_every_levels_range_is_taken() {
        let profile = four_k();
        // 120 GB is 60 GB/h for two hours: over the max, so it waits.
        let (judged, best) = run_film(
            &profile,
            &HashMap::new(),
            &HashMap::new(),
            vec![sized("Dune.2021.2160p.WEB-DL-A", 120)],
        );
        assert_eq!(best, None, "{judged:?}");
        assert_eq!(judged[0].ruled_out, Some(RuledOut::NoLevel));
        for gb in 1..=150 {
            for resolution in ["2160p", "1080p", "720p"] {
                let name = format!("Dune.2021.{resolution}.WEB-DL-A");
                let (judged, best) = run_film(
                    &profile,
                    &HashMap::new(),
                    &HashMap::new(),
                    vec![sized(&name, gb)],
                );
                let per_hour = gb as f64 / 2.0;
                let in_range = match resolution {
                    "2160p" => (10.0..=30.0).contains(&per_hour),
                    "1080p" => (2.5..=10.0).contains(&per_hour),
                    _ => false,
                };
                assert_eq!(best.is_some(), in_range, "{name} at {gb} GB: {judged:?}");
            }
        }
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
                release_name: name.to_ascii_lowercase(),
                reason: "stalled: no data for 20 minutes".into(),
                cause: bowerbird_core::RefusalCause::Stalled,
                blocked: false,
                unsure: false,
                link_of: None,
            });
            HashMap::from([(part_id(1), refused.collect())])
        };
        let releases = || names.iter().map(|name| release(name)).collect::<Vec<_>>();
        let profile = by_resolution();
        let (_, best) = run_film(&profile, &HashMap::new(), &HashMap::new(), releases());
        assert!(matches!(best, Some(1 | 2)), "the two 1080p tie");
        let (judged, best) = run_film(
            &profile,
            &HashMap::new(),
            &refused(&names[1..2]),
            releases(),
        );
        assert_eq!(best, Some(2), "{judged:?}");
        assert_eq!(
            judged[1].reason,
            "refused before: stalled: no data for 20 minutes"
        );
        let (_, best) = run_film(&profile, &HashMap::new(), &refused(&names[1..]), releases());
        assert_eq!(best, Some(0), "the 720p is all that is left");
        let (_, best) = run_film(&profile, &HashMap::new(), &refused(&names), releases());
        assert_eq!(best, None);
    }

    /// The best near miss says what it lacked, with the numbers for the film.
    #[test]
    fn a_miss_says_what_the_best_release_lacked() {
        let profile = older("uhd-bluray");
        let releases = vec![
            sized("Dune.2021.2160p.BluRay.REMUX.HEVC.HDR10.TrueHD-A", 100),
            sized("Dune.2021.1080p.WEB-DL-B", 30),
        ];
        let (judged, best) = run_film(&profile, &HashMap::new(), &HashMap::new(), releases);
        assert_eq!(best, None, "{judged:?}");
        let miss = missed(
            &judged,
            &job_id(1),
            &[part_id(1)],
            &profile,
            1,
            Vec::new(),
            Vec::new(),
        );
        let best = miss.best.expect("a closest release");
        assert_eq!(best.lacked.as_deref(), Some("50GB/h, max 45GB/h"));
        let (judged, _) = run_film(
            &profile,
            &HashMap::new(),
            &HashMap::new(),
            vec![sized("Dune.2021.720p.WEB-DL-B", 4)],
        );
        let miss = missed(
            &judged,
            &job_id(1),
            &[part_id(1)],
            &profile,
            1,
            Vec::new(),
            Vec::new(),
        );
        assert_eq!(
            miss.best.and_then(|best| best.lacked).as_deref(),
            Some("no level for 720p")
        );
    }

    /// The closest Release is `held` when a file the Title holds came from it, by the
    /// name the Import stored, whatever the file is called now.
    #[test]
    fn the_closest_release_says_a_held_file_came_from_it() {
        let profile = older("uhd-bluray");
        let name = "Dune.2021.1080p.WEB-DL-B";
        let (judged, _) = run_film(
            &profile,
            &HashMap::new(),
            &HashMap::new(),
            vec![sized(name, 30)],
        );
        let held = |from: &[String]| {
            let mut miss = missed(
                &judged,
                &job_id(1),
                &[part_id(1)],
                &profile,
                1,
                Vec::new(),
                Vec::new(),
            );
            mark_held(&mut miss, from);
            miss.best.expect("a closest release").held
        };
        assert!(held(&["dune.2021.1080p.web-dl-b".to_owned()]));
        assert!(!held(&["Dune.2021.2160p.REMUX-A".to_owned()]));
        assert!(!held(&[]));
    }

    /// A Release over its Level's max reads the same figure in the Job's GB/h column
    /// as in what it lacked.
    #[test]
    fn a_judged_step_over_a_level_reads_its_per_hour_as_lacked_does() {
        let profile = older("uhd-bluray");
        let over = Release {
            bytes: Some(90_080_000_000),
            ..release("Dune.2021.2160p.BluRay.REMUX.HEVC.HDR10.TrueHD-A")
        };
        let (judged, _) = run_film(&profile, &HashMap::new(), &HashMap::new(), vec![over]);
        let step = crate::engine::judged_step(&judged[0], &profile);
        let Some(crate::job::StepDetail::Judged { per_hour, .. }) = step.detail.as_deref() else {
            panic!("not a judged step");
        };
        assert_eq!(per_hour.as_deref(), Some("45.1GB/h"));
        let lacked = judged[0].lacked.as_deref().unwrap_or_default();
        assert!(lacked.starts_with("45.1GB/h, max 45GB/h"), "{lacked}");
    }

    /// Compare sets a choice beside their Release by the facts the Job kept of each.
    #[test]
    fn a_judged_step_keeps_the_facts_of_a_release_that_meets_a_level() {
        let profile = older("uhd-bluray");
        let good = sized("Dune.2021.2160p.BluRay.REMUX.HEVC.HDR10.TrueHD-A", 50);
        let none = sized("Dune.2021.1080p.WEB-DL-B", 30);
        let (judged, _) = run_film(&profile, &HashMap::new(), &HashMap::new(), vec![good, none]);
        for judged in &judged {
            let step = crate::engine::judged_step(judged, &profile);
            let Some(crate::job::StepDetail::Judged { facts, unmet, .. }) = step.detail.as_deref()
            else {
                panic!("not a judged step");
            };
            let level = facts.as_ref().and_then(|facts| facts.level);
            assert_eq!(level.is_some(), judged.release.name.contains("REMUX"));
            assert_eq!(level.is_none(), unmet.is_some());
        }
    }

    /// When every Indexer asked failed, the miss names them, not "Nothing found".
    #[test]
    fn a_miss_with_no_indexer_answering_names_them() {
        let profile = older("uhd-bluray");
        let unsearched = vec![IndexerId::new("x")];
        let miss = missed(
            &[],
            &job_id(1),
            &[part_id(1)],
            &profile,
            0,
            unsearched,
            Vec::new(),
        );
        assert_eq!(miss.lead, "Not searched: x");
    }

    /// A search that found nothing says what each Tracker was asked.
    #[test]
    fn nothing_on_offer_says_what_each_tracker_was_asked() {
        let profile = older("uhd-bluray");
        let terms = |indexer: &str| SearchTerms {
            indexer_id: IndexerId::new(indexer),
            terms: Some("Made Up Show S01E07".to_owned()),
            releases: 0,
            failed: None,
        };
        let both = vec![terms("a"), terms("b")];
        let miss = missed(
            &[],
            &job_id(1),
            &[part_id(1)],
            &profile,
            2,
            Vec::new(),
            both,
        );
        assert_eq!(miss.lead, "Nothing found");
        assert_eq!(miss.terms.len(), 2);
    }

    /// A file stands for its running time's share of the Release, so it measures per hour
    /// exactly as the Release did.
    #[test]
    fn a_file_is_its_share_of_the_release_by_running_time() {
        let pack = Running::known(90);
        assert_eq!(share(Some(9 * GB), pack, Running::known(50)), Some(5 * GB));
        assert_eq!(share(Some(9 * GB), pack, pack), Some(9 * GB));
        assert_eq!(share(None, pack, pack), None, "unsized: the file's own");
    }

    /// choosing.md's held rows: a higher Level, or a score higher by the upgrade threshold.
    #[test]
    fn better_is_a_higher_level_or_a_score_higher_by_the_margin() {
        let profile = four_k();
        let uhd = "Dune.2021.2160p.WEB-DL-A";
        // Held, offered, whether it is taken.
        let cases = [
            (
                on_disk(uhd, 42),
                sized("Dune.2021.2160p.WEB-DL-B", 41),
                false,
            ),
            (
                on_disk(uhd, 26),
                sized("Dune.2021.2160p.WEB-DL-B", 39),
                true,
            ),
            (
                on_disk(uhd, 26),
                sized("Dune.2021.2160p.WEB-DL-B", 30),
                true,
            ),
            (
                on_disk(uhd, 22),
                sized("Dune.2021.2160p.WEB-DL-B", 23),
                false,
            ),
            (
                on_disk("Dune.2021.1080p.WEB-DL-A", 10),
                sized("Dune.2021.2160p.WEB-DL-B", 30),
                true,
            ),
        ];
        for (on_disk, offered, taken) in cases {
            let name = offered.name.clone();
            let (judged, best) = run_film(&profile, &on_disk, &HashMap::new(), vec![offered]);
            assert_eq!(best.is_some(), taken, "{name}: {judged:?}");
            if !taken {
                assert_eq!(judged[0].ruled_out, Some(RuledOut::NotUpgrade));
            }
        }
        // A plain name meets no Level, so any Level replaces it.
        let plain = on_disk("Dune (2021).mkv", 60);
        let (judged, best) = run_film(
            &profile,
            &plain,
            &HashMap::new(),
            vec![sized("Dune.2021.2160p.WEB-DL-B", 40)],
        );
        assert!(best.is_some(), "{judged:?}");
        assert_eq!(judged[0].compared[0].reason, ComparisonReason::HeldNoLevel);
    }

    #[test]
    fn among_equals_a_trackers_points_a_proper_then_seeders_decide() {
        let order = TrackerOrder {
            points: HashMap::from([(IndexerId::new("liked"), 100)]),
        };
        let offered = |indexer: &str, name: &str, seeders| {
            let indexer_id = IndexerId::new(indexer);
            Release {
                id: ReleaseId::of(&indexer_id, name),
                indexer_id,
                seeders,
                bytes: Some(40 * GB),
                ..release(name)
            }
        };
        let a = "Dune.2021.2160p.WEB-DL-A";
        let b = "Dune.2021.2160p.WEB-DL-B";
        type Case = (Release, Release, usize, DecidedBy);
        let cases: Vec<Case> = vec![
            (
                offered("x", a, Some(40)),
                offered("x", b, Some(400)),
                1,
                DecidedBy::Seeders,
            ),
            (
                offered("x", a, Some(5000)),
                offered("x", "Dune.2021.REPACK.2160p.WEB-DL-B", Some(5)),
                1,
                DecidedBy::Revision,
            ),
            (
                offered("first", "Dune.2021.REPACK.2160p.WEB-DL-A", Some(5000)),
                offered("liked", b, Some(5)),
                1,
                DecidedBy::Score,
            ),
        ];
        let profile = four_k();
        for (first, second, winner, by) in cases {
            let names = [first.name.clone(), second.name.clone()];
            let (judged, best) = run_with(
                &profile,
                &HashMap::new(),
                &HashMap::new(),
                &order,
                vec![first, second],
            );
            assert_eq!(best, Some(winner), "{names:?}: {judged:?}");
            assert_eq!(decided_by(&judged, winner), (by, 2), "{names:?}");
        }
    }

    /// A held film file and a Tracker's listing of it, a little larger. Sizes made up.
    const HELD_BYTES: u64 = 4_900_000_000;
    const LISTED_BYTES: u64 = 4_900_136_000;
    const LISTED_NAME: &str = "Brasswick 2009 1080p BluRay x264-GRP";

    /// Any size at 1080p, and `liked` 200 points above another Tracker.
    fn liking() -> (CompiledProfile, TrackerOrder) {
        let order = TrackerOrder {
            points: HashMap::from([(IndexerId::new("liked"), 200)]),
        };
        (by_resolution(), order)
    }

    fn held_file(name: &str, bytes: u64) -> HashMap<PartId, Held> {
        let mut held = on_disk(name, 1);
        let file = held.get_mut(&part_id(1)).unwrap();
        file.bytes = bytes;
        file.quality.size = Some(bytes);
        file.measured.bytes = Some(bytes);
        held
    }

    /// The file a Job placed from `tracker`'s Release of that name and size.
    fn placed_file(tracker: &str, name: &str, bytes: u64) -> HashMap<PartId, Held> {
        let mut held = held_file(name, bytes);
        let file = held.get_mut(&part_id(1)).unwrap();
        file.indexer_id = Some(IndexerId::new(tracker));
        file.placed_from = Some(PlacedFrom {
            name: name.into(),
            indexer_id: Some(IndexerId::new(tracker)),
            site_id: None,
            info_hash: None,
            bytes: Some(bytes),
        });
        held
    }

    fn listed(tracker: &str, name: &str, bytes: u64) -> Release {
        let indexer_id = IndexerId::new(tracker);
        Release {
            id: ReleaseId::of(&indexer_id, name),
            indexer_id,
            bytes: Some(bytes),
            ..release(name)
        }
    }

    /// `one` judged against `held`: whether it is taken, its Comparison's reason and what it is
    /// held as.
    fn against(
        held: &HashMap<PartId, Held>,
        lists: &FileLists,
        one: Release,
    ) -> (bool, Option<ComparisonReason>, Option<HeldAs>) {
        let (profile, order) = liking();
        let none = HashMap::new();
        let named = FilmParser.parse(&one.name);
        let film = Title {
            name: named.titles[0].clone(),
            year: named.year,
            ..title()
        };
        let (judged, best) = run_listed(&film, &profile, held, (&none, lists), &order, vec![one]);
        let reason = (judged[0].compared.first()).map(|one| one.reason);
        (best.is_some(), reason, judged[0].same.whole())
    }

    fn file_list(one: &Release, videos: &[u64]) -> FileLists {
        let file = |name: String, bytes| DownloadFile {
            path: name.into(),
            bytes,
        };
        let mut files: Vec<DownloadFile> = (videos.iter().enumerate())
            .map(|(n, bytes)| file(format!("Film/{n}.mkv"), *bytes))
            .collect();
        files.push(file("Film/film.nfo".into(), HELD_BYTES));
        FileLists::from([(one.id.clone(), files)])
    }

    /// An adopted file against a Tracker's Release of that same file.
    #[test]
    fn the_release_that_is_the_held_file_never_replaces_it() {
        let held = held_file("Brasswick 1080p", HELD_BYTES);
        let one = || listed("liked", LISTED_NAME, LISTED_BYTES);
        assert_eq!(
            against(&held, &FileLists::new(), one()),
            (
                false,
                Some(ComparisonReason::MaybeSameFile),
                Some(HeldAs::Maybe)
            ),
            "its file list not read yet"
        );
        assert_eq!(
            against(&held, &file_list(&one(), &[HELD_BYTES]), one()),
            (
                false,
                Some(ComparisonReason::SameFile),
                Some(HeldAs::Recognized(RecognizedBy::FileList))
            )
        );
        assert_eq!(
            against(
                &held,
                &FileLists::new(),
                listed("liked", LISTED_NAME, HELD_BYTES)
            ),
            (
                false,
                Some(ComparisonReason::SameFile),
                Some(HeldAs::Recognized(RecognizedBy::Size))
            ),
            "one file, as long as the held one"
        );
    }

    #[test]
    fn a_video_one_byte_longer_than_the_held_file_is_another_file() {
        let held = held_file("Brasswick 1080p", HELD_BYTES);
        let one = listed("liked", LISTED_NAME, LISTED_BYTES);
        let (_, _, same) = against(&held, &file_list(&one, &[HELD_BYTES + 1]), one.clone());
        assert_eq!(same, None);
        let (_, _, same) = against(&held, &file_list(&one, &[]), one);
        assert_eq!(same, None, "a magnet or archives: its score decides");
    }

    #[test]
    fn a_release_past_the_size_or_against_the_facts_cannot_be_the_held_file() {
        let mut held = held_file("Brasswick 1080p WEB-DL", HELD_BYTES);
        held.get_mut(&part_id(1)).unwrap().stated = vec![Language::Original];
        for (name, bytes) in [
            (
                "Brasswick 2009 1080p WEB-DL x264-GRP",
                HELD_BYTES + HELD_BYTES / 900,
            ),
            ("Brasswick 2009 1080p BluRay x264-GRP", LISTED_BYTES),
            ("Brasswick 2009 720p WEB-DL x264-GRP", LISTED_BYTES),
            ("Brasswick 2009 1080p WEB-DL HDR x264-GRP", LISTED_BYTES),
            ("Brasswick 2009 1080p WEB-DL HUN x264-GRP", LISTED_BYTES),
        ] {
            let (_, _, same) = against(&held, &FileLists::new(), listed("liked", name, bytes));
            assert_eq!(same, None, "{name} {bytes}");
        }
    }

    /// A file came from one Tracker, then a preferred Tracker lists the same Release: the exact
    /// same file is not downloaded again.
    #[test]
    fn the_same_release_on_a_preferred_tracker_does_not_replace() {
        let held = placed_file("other", "Dune.2021.1080p.WEB-DL.DDP5.1.H.264-GRP", 6 * GB);
        for bytes in [6 * GB, 6 * GB + 25_000_000] {
            let same = listed("liked", "Dune 2021 1080p WEB-DL DDP5 1 H 264-GRP", bytes);
            assert_eq!(
                against(&held, &FileLists::new(), same),
                (false, Some(ComparisonReason::SameFile), Some(HeldAs::Kept)),
                "{bytes}: spaces for dots, a size to three digits"
            );
        }
    }

    /// The list of a magnet or of archives names no video: the name an import stored tells the
    /// same Release, and another name replaces as before.
    #[test]
    fn a_stored_release_name_tells_the_same_file_when_no_list_can() {
        const NAME: &str = "Dune.2021.1080p.WEB.H.264-GRP";
        const SPACED: &str = "Dune 2021 1080p WEB H 264-GRP";
        const ELSE: &str = "Dune.2021.1080p.WEB.H.264-ELSE";
        const MB: u64 = 1_000_000;
        let bytes = 6_000 * MB;
        let grabbed_from = |tracker: Option<&str>| {
            let mut held = held_file("Dune 1080p", bytes);
            let file = held.get_mut(&part_id(1)).unwrap();
            file.indexer_id = Some(IndexerId::new("other"));
            file.recognized_as = Some(PlacedFrom {
                name: NAME.into(),
                indexer_id: tracker.map(IndexerId::new),
                site_id: None,
                info_hash: None,
                bytes: None,
            });
            held
        };
        let (known, unknown) = (grabbed_from(Some("other")), grabbed_from(None));
        let none: &[u64] = &[];
        for (case, held, name, listed_bytes, videos, same) in [
            ("its name", &unknown, SPACED, bytes + 29 * MB, none, true),
            ("a new size", &unknown, SPACED, bytes + 31 * MB, none, false),
            ("repacked", &known, SPACED, bytes + 180 * MB, none, true),
            ("too large", &known, SPACED, bytes + 300 * MB, none, false),
            ("another name", &known, ELSE, bytes + MB, none, false),
            ("a video", &known, SPACED, bytes + MB, &[bytes + 1], false),
        ] {
            let one = listed("liked", name, listed_bytes);
            let (taken, reason, held_as) = against(held, &file_list(&one, videos), one);
            assert_eq!(held_as, same.then_some(HeldAs::Kept), "{case}");
            assert_eq!(reason == Some(ComparisonReason::SameFile), same, "{case}");
            assert_eq!(taken, !same, "{case}");
        }
        let one = listed("other", NAME, bytes + 180 * MB);
        let (_, _, held_as) = against(&known, &file_list(&one, none), one);
        assert_eq!(held_as, None, "its own tracker, at another size");
        let mut one = listed("other", NAME, bytes);
        one.bytes = None;
        let (_, _, held_as) = against(&known, &file_list(&one, none), one);
        assert_eq!(held_as, Some(HeldAs::Kept), "its own tracker, no size");
    }

    /// Trackers pack one upload with or without its sample, so its listed sizes differ.
    #[test]
    fn a_release_packed_another_way_on_another_tracker_is_the_same_file() {
        const HELD: &str = "Dune.2021.1080p.WEB.H.264-GRP";
        const MB: u64 = 1_000_000;
        let bytes = 6_000 * MB;
        let held = placed_file("other", HELD, bytes);
        let spaced = "Dune 2021 1080p WEB H 264-GRP";
        for (case, tracker, name, listed_bytes, same) in [
            ("no sample", "liked", spaced, bytes - 180 * MB, true),
            ("a sample", "liked", spaced, bytes + 180 * MB, true),
            ("too large", "liked", spaced, bytes + 300 * MB, false),
            ("one tracker", "other", spaced, bytes + 180 * MB, false),
            (
                "words moved",
                "liked",
                "Dune 2021 WEB 1080p H 264-GRP",
                bytes + 180 * MB,
                false,
            ),
        ] {
            let one = listed(tracker, name, listed_bytes);
            let (_, _, held_as) = against(&held, &FileLists::new(), one);
            assert_eq!(held_as == Some(HeldAs::Kept), same, "{case}");
        }
    }

    /// A Tracker may list a new encode under the name of the old one: only its size tells.
    #[test]
    fn one_name_on_one_tracker_is_the_same_file_only_near_its_size() {
        const NAME: &str = "Dune.2021.1080p.WEB.H.264-GRP";
        const MB: u64 = 1_000_000;
        let bytes = 6_000 * MB;
        let held = placed_file("other", NAME, bytes);
        for (listed_bytes, same) in [
            (bytes, true),
            (bytes + 29 * MB, true),
            (bytes - 29 * MB, true),
            (bytes + 31 * MB, false),
            (bytes - 31 * MB, false),
        ] {
            let one = listed("other", NAME, listed_bytes);
            let (_, reason, held_as) = against(&held, &FileLists::new(), one);
            assert_eq!(held_as == Some(HeldAs::Kept), same, "{listed_bytes}");
            assert_eq!(
                reason == Some(ComparisonReason::SameFile),
                same,
                "{listed_bytes}"
            );
        }
        let mut unlisted = listed("other", NAME, bytes);
        unlisted.bytes = None;
        let (_, _, held_as) = against(&held, &FileLists::new(), unlisted);
        assert_eq!(held_as, Some(HeldAs::Kept), "no size: its name decides");
    }

    /// A new encode under the held file's name, on its own Tracker, is judged as any other.
    #[test]
    fn a_new_encode_under_the_same_name_on_the_same_tracker_can_replace() {
        const NAME: &str = "Dune.2021.1080p.WEB.H.264-GRP";
        let held = placed_file("other", NAME, 6 * GB);
        let one = listed("other", NAME, 10 * GB);
        let (judged, best) = run_film(&four_k(), &held, &HashMap::new(), vec![one]);
        assert_eq!(
            (best, judged[0].same.whole()),
            (Some(0), None),
            "{judged:?}"
        );
    }

    /// A preferred Tracker's points count toward replacing a file.
    #[test]
    fn another_release_on_a_preferred_tracker_still_replaces() {
        let held = placed_file("other", "Dune.2021.1080p.WEB-DL.H.264-GRP", 6 * GB);
        for name in [
            "Dune.2021.1080p.WEB-DL.H.264-ELSE",
            "Dune.2021.PROPER.1080p.WEB-DL.H.264-GRP",
        ] {
            let (taken, reason, _) =
                against(&held, &FileLists::new(), listed("liked", name, 6 * GB));
            assert_eq!(
                (taken, reason),
                (true, Some(ComparisonReason::ScoreUp)),
                "{name}"
            );
        }
    }

    /// A file nothing is known about: the points of the Release's Tracker count on neither side.
    #[test]
    fn a_tracker_preference_alone_never_replaces_an_adopted_file() {
        let name = "Dune.2021.1080p.WEB-DL.H.264-GRP";
        let (taken, reason, _) = against(
            &held_file("Dune 1080p WEB-DL", 5 * GB),
            &FileLists::new(),
            listed("liked", name, 6 * GB),
        );
        assert_eq!((taken, reason), (false, Some(ComparisonReason::ScoreShort)));
        let (taken, ..) = against(
            &placed_file("other", "Dune.2021.1080p.WEB-DL.H.264-ELSE", 5 * GB),
            &FileLists::new(),
            listed("liked", name, 6 * GB),
        );
        assert!(taken, "a file of a known tracker");
    }

    /// Each episode against the pack's list: the pack is the file only of those in it.
    #[test]
    fn a_pack_is_the_held_files_when_its_list_holds_each_of_them() {
        let file = |bytes: u64| Held {
            bytes,
            ..on_disk("Show 1080p", 1).remove(&part_id(1)).unwrap()
        };
        let held = HashMap::from([(part_id(9), file(GB + 7)), (part_id(10), file(GB + 9))]);
        let name = "Show.S04.1080p.WEB-DL-GRP";
        let run = |videos: &[u64]| {
            let lists = file_list(&release(name), videos);
            let (judged, _) = run_season_listed(&by_resolution(), 2, &held, &lists, name);
            judged[0].same.whole()
        };
        assert_eq!(
            run(&[GB + 7, GB + 9]),
            Some(HeldAs::Recognized(RecognizedBy::FileList))
        );
        assert_eq!(run(&[GB + 7, GB + 8]), None);
    }

    /// A PROPER is never by itself a reason to download again.
    #[test]
    fn a_proper_of_what_is_held_is_not_better() {
        let profile = four_k();
        let (judged, best) = run_film(
            &profile,
            &on_disk("Dune.2021.2160p.WEB-DL-A", 40),
            &HashMap::new(),
            vec![sized("Dune.2021.PROPER.2160p.WEB-DL-A", 40)],
        );
        assert_eq!(best, None, "{judged:?}");
        assert_eq!(judged[0].ruled_out, Some(RuledOut::NotUpgrade));
    }

    #[test]
    fn the_same_releases_in_any_order_give_the_same_pick() {
        let offered = |indexer: &str, name: &str, seeders: Option<u32>, gb: u64| {
            let indexer_id = IndexerId::new(indexer);
            Release {
                id: ReleaseId::of(&indexer_id, name),
                indexer_id,
                seeders,
                bytes: Some(gb * GB),
                ..release(name)
            }
        };
        let releases = vec![
            offered("x", "Dune.2021.2160p.WEB-DL-A", Some(50), 40),
            offered("y", "Dune.2021.2160p.WEB-DL-B", Some(60), 40),
            offered("x", "Dune.2021.2160p.WEB-DL-C", Some(70), 40),
            offered("y", "Dune.2021.2160p.BluRay-D", None, 55),
            offered("x", "Dune.2021.1080p.WEB-DL-E", Some(900), 10),
        ];
        let profile = four_k();
        let pick = |releases: Vec<Release>| {
            let (judged, best) = run_film(&profile, &HashMap::new(), &HashMap::new(), releases);
            let best = best.unwrap();
            let by = decided_by(&judged, best).0;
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
}

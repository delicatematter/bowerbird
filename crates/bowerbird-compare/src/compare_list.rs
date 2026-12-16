//! `compare_list`: Bowerbird's Shadow choices beside Sonarr's and Radarr's records, one row
//! per film or episode, joined by the ids both sides hold.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};

use bowerbird_core::id::{IndexerId, JobId, PartId, ProfileId, TitleId};
use bowerbird_core::plugin::Verdict;
use bowerbird_core::want::{Announced, Scope};
use bowerbird_core::{
    CallContext, ErrorKind, Event, Kind, Language, Languages, Limit, Offset, Operation,
    OperationError, Page, PartState, Span, Title, date,
};
use bowerbird_import::ImportSource;
use bowerbird_library::media_file;
use bowerbird_rules::{
    CompiledProfile, OnDisk, Profiles, ReleaseExplain, ReleaseExplainInput, ReleaseInput,
};
use bowerbird_settings::Live;
use bowerbird_store::feed_reject::{self, FeedReject};
use bowerbird_store::{Store, StoreError, record};
use bowerbird_wants::want;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::compare_record;
use crate::compare_search::{self, CompareSearch};
use crate::their_cutoff::{self, TheirCutoff};
use crate::{CompareRecord, CompareSettings, ComparedPart, POLL_EVERY, RecordKind};

const WEEK: i64 = 7 * 86_400;

/// Lines are read from this long before `since`, so a choice just before the window still
/// counts against the other side's choice inside it. A Compare search's no-choice window
/// shares it.
pub(crate) const LOOKBACK: i64 = 86_400;

/// One missed poll can be a slow answer; two is a reader that stopped.
const LATE_AFTER: i64 = 2 * POLL_EVERY.as_secs().cast_signed();

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CompareListInput {
    /// UTC, like `2026-12-07T00:00:00Z`. Default: 7 days ago.
    #[serde(default)]
    pub since: Option<String>,
    /// Only rows with this word.
    #[serde(default)]
    pub outcome: Option<CompareOutcome>,
    #[serde(default)]
    pub offset: Offset,
    #[serde(default)]
    pub limit: Limit,
}

bowerbird_core::text_enum! {
    /// How the two sides' choices compare.
    pub enum CompareOutcome ("outcome") {
        /// The latest choices have the same name, case aside.
        Same = "same",
        /// The latest choices differ.
        Different = "different",
        /// Only they grabbed.
        Missed = "missed",
        /// Only Bowerbird chose.
        Ours = "ours",
    }
}

bowerbird_core::text_enum! {
    pub enum CompareSide ("side") {
        Bowerbird = "bowerbird",
        Sonarr = "sonarr",
        Radarr = "radarr",
    }
}

/// Why Bowerbird chose nothing where they grabbed: the first that holds, read now, but
/// for the file held at their grab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(tag = "cause", rename_all = "snake_case")]
pub enum CompareMissCause {
    /// No Title has the id, its Want is canceled, the Part is outside the Want's Scope, or
    /// the Want looked for nothing better than the file held at their grab.
    NotWanted,
    /// Its Want waits for a metadata match.
    NotMatched,
    /// No Part has the episode yet, and the Want's Scope takes it once a refresh lists it.
    NotListed,
    /// A Refusal names their Release.
    Refused,
    /// A Job or a Feed judged their Release and took another or none.
    RuledOut {
        by: RuledOutBy,
        /// When it was judged, RFC 3339. A Feed's is judged now, by today's Rules; one its
        /// Tracker was not used for, when the Feed showed it.
        judged_at: String,
        /// Why it lost: a Job's Rule, `release_explain`'s answer for a Feed's, or that its
        /// Tracker is not used for the Title. Absent when a Job accepted it, today's Rules
        /// take it, or the Title's Profile is gone.
        reason: Option<String>,
        /// The Release the Job took instead.
        beaten_by: Option<String>,
    },
    /// A Job judged their Release and is still choosing.
    Choosing { job_id: JobId },
    /// No Release Bowerbird stores has their name.
    NotSeen {
        /// Absent with no grab of theirs, or no Profile to judge by.
        verdict: Option<CompareVerdict>,
    },
}

/// Bowerbird's verdict on their Release, judged now as `release_explain` judges a name, with
/// the Title's aliases and Tags and the file held at their grab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum CompareVerdict {
    /// Taken, over the file held at their grab when there was one.
    Takes {
        /// `level 1, 1080p, on target`.
        level: String,
    },
    /// Turned down by a Rule, the Profile's Levels or the file held at their grab.
    TurnedDown {
        /// The Rule's name, `level` when it meets no Level, or `upgrade` when it is not
        /// better than the file held at their grab.
        by: String,
        /// The Level it meets; absent when it meets none.
        level: Option<String>,
        reason: String,
    },
    /// Its name reads to another Title (the Rule `title_match`).
    OtherTitle { reason: String },
    /// Its name's season and episode are none of the row's.
    OtherPart { named: String },
}

/// Where their Release was ruled out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuledOutBy {
    Job {
        job_id: JobId,
    },
    /// A kept Feed reject.
    Feed {
        indexer_id: IndexerId,
        /// When the Feed showed it, RFC 3339.
        seen_at: String,
    },
    /// Compare's own search for their grab, which would have taken nothing.
    Search,
}

#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct CompareCounts {
    pub same: u32,
    pub different: u32,
    pub missed: u32,
    pub ours: u32,
    /// `missed` by cause.
    pub missed_by: CompareMissCounts,
    /// `ours` by kind and by their cutoff.
    pub ours_by: CompareOursCounts,
}

/// Each Ours row counted once by the kind of its latest choice, and once by their cutoff.
#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct CompareOursCounts {
    pub missing: u32,
    pub higher_level: u32,
    pub same_level: u32,
    pub met: u32,
    pub not_met: u32,
    pub no_file: u32,
    /// The bytes of each Release chosen in the window on an Ours row, each once; a
    /// Release of unknown size adds none.
    pub bytes: u64,
}

bowerbird_core::text_enum! {
    /// What a Shadow choice does for one Part: fill it, or replace the file it held.
    pub enum OursKind ("ours kind") {
        /// The Part held no file.
        Missing = "missing",
        /// Its Level is above the held file's, or the file meets none.
        HigherLevel = "higher_level",
        /// The chosen Level is at or below the held file's.
        SameLevel = "same_level",
    }
}

#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct CompareMissCounts {
    pub not_wanted: u32,
    pub not_matched: u32,
    pub not_listed: u32,
    pub refused: u32,
    pub ruled_out: u32,
    pub choosing: u32,
    pub not_seen: u32,
    /// `not_seen` by verdict.
    pub not_seen_by: CompareVerdictCounts,
}

#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct CompareVerdictCounts {
    pub takes: u32,
    pub turned_down: u32,
    pub other_title: u32,
    pub other_part: u32,
    /// `turned_down` by what turned it down, as `by` names it.
    pub turned_down_by: BTreeMap<String, u32>,
}

/// Each source, true when its connection is stored.
#[derive(Debug, Serialize, JsonSchema)]
pub struct CompareConnected {
    pub sonarr: bool,
    pub radarr: bool,
}

/// Each stored source's read of its history; null for one not stored.
#[derive(Debug, Serialize, JsonSchema)]
pub struct CompareReads {
    pub sonarr: Option<CompareRead>,
    pub radarr: Option<CompareRead>,
}

#[derive(Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct CompareRead {
    /// When its history last answered, RFC 3339; absent until it first does.
    pub read_at: Option<String>,
    /// Its newest record kept, or when reading began, RFC 3339; absent until a poll reaches it.
    pub read_to: Option<String>,
    /// Not read for over two polls: it does not answer or refuses the key.
    pub late: bool,
}

impl CompareRead {
    fn of((read_at, read_to): (Option<i64>, Option<i64>), now: i64) -> Self {
        // `read_to` alone is when the first poll began: it has not answered since.
        let since = read_at.or(read_to);
        Self {
            read_at: read_at.map(date::timestamp),
            read_to: read_to.map(date::timestamp),
            late: since.is_some_and(|at| now - at > LATE_AFTER),
        }
    }
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CompareFirst {
    pub side: CompareSide,
    /// How long before the other side's first choice.
    pub by: Span,
}

/// One Shadow choice of Bowerbird's, from its `release_shadowed`, or what Compare's own
/// search for their grab would have taken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct OurLine {
    pub release: String,
    /// `level 1, 2160p`; absent when no step of the Job judged it.
    pub level: Option<String>,
    /// RFC 3339. A search's is their grab's.
    pub at: String,
    /// Absent for a search's.
    pub job_id: Option<JobId>,
    /// Absent when it cannot be judged: the Part is gone, its Title has no Profile, or no
    /// step gives the chosen Level, and for a search's.
    pub kind: Option<OursKind>,
    /// The Level the file held at the choice meets under the Title's Profile today; absent
    /// when it held none or the file meets none.
    pub held_level: Option<String>,
    /// Decide's words for it, from the Job's `rule chain` step; absent when none judged it.
    pub reason: Option<String>,
    /// The Release's size; absent when the Tracker did not say.
    pub bytes: Option<u64>,
}

/// One record of their history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct TheirLine {
    pub source: ImportSource,
    pub event: RecordKind,
    pub release: String,
    /// What its name numbers, `S03E01`, a pack `S03`, `episode 149` or an air date; absent
    /// for a film and a name that numbers nothing.
    pub named: Option<String>,
    /// Its name's season and episode cover none of the row's episodes.
    pub named_differs: bool,
    /// Their Quality's name, e.g. `WEBDL-1080p`.
    pub quality: Option<String>,
    /// Their indexer's name.
    pub indexer: Option<String>,
    /// RFC 3339.
    pub at: String,
    /// Compare's search for this grab saw their Release on Bowerbird's Trackers; absent
    /// when it did not search, or no Tracker answered.
    pub seen: Option<bool>,
    /// The site's links (`guid`, info URL) a Feed reject is matched by.
    #[serde(skip)]
    links: Vec<String>,
    #[serde(skip)]
    bytes: Option<u64>,
    #[serde(skip)]
    numbers: NamedNumbers,
}

/// The season and episode numbers a Release name carries; none for a film.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct NamedNumbers {
    seasons: Vec<u32>,
    numbers: Vec<u32>,
}

impl NamedNumbers {
    /// `named` and the numbers `named_differs` reads.
    fn read(kind: Kind, release: &str) -> (Option<String>, Self) {
        let parsed = bowerbird_parser::for_kind(kind).parse(release);
        let span = |values: &[u32]| Some((*values.iter().min()?, *values.iter().max()?));
        let named = match (span(&parsed.seasons), span(&parsed.numbers)) {
            (Some((season, _)), Some((first, last))) => Some(episode_span(season, first, last)),
            (Some((first, last)), None) if first == last => Some(format!("S{first:02}")),
            (Some((first, last)), None) => Some(format!("S{first:02}–S{last:02}")),
            (None, _) => match span(&parsed.absolute_numbers) {
                Some((first, last)) if first == last => Some(format!("episode {first}")),
                Some((first, last)) => Some(format!("episodes {first}–{last}")),
                None => parsed.air_date.clone(),
            },
        };
        let numbers = Self {
            seasons: parsed.seasons,
            numbers: parsed.numbers,
        };
        (named, numbers)
    }

    /// The name gives a season and none of the episodes `first` to `last`. An Absolute
    /// number or an air date is never judged: a row knows only season and episode.
    fn differs(&self, first: &Key, last: &Key) -> bool {
        let (&Key::Episode { season, number, .. }, &Key::Episode { number: end, .. }) =
            (first, last)
        else {
            return false;
        };
        let covered = self.seasons.contains(&season)
            && (self.numbers.is_empty()
                || (self.numbers.iter()).any(|n| (number..=end).contains(n)));
        !self.seasons.is_empty() && !covered
    }
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CompareRow {
    /// Bowerbird's Title; absent when it has none with these ids.
    pub title_id: Option<TitleId>,
    /// Bowerbird's name for it; absent when it has no Title.
    pub name: Option<String>,
    pub year: Option<u16>,
    /// The episodes it covers, `S02E01–E10`; absent for a film.
    pub parts: Option<String>,
    /// The film's or first episode's ids; absent for a Title Bowerbird has no such ids for.
    pub ids: Option<ComparedPart>,
    pub outcome: CompareOutcome,
    /// Only for `missed`.
    pub missed: Option<CompareMissCause>,
    /// Only for `ours`, when the source that holds its Kind is stored.
    pub their_cutoff: Option<TheirCutoff>,
    /// Who chose first and by how long; only when both chose.
    pub first: Option<CompareFirst>,
    /// Bowerbird's choices, oldest first.
    pub ours: Vec<OurLine>,
    /// Their records, oldest first.
    pub theirs: Vec<TheirLine>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CompareListOutput {
    /// Rows in the window by word, before `outcome` filters them.
    pub counts: CompareCounts,
    /// Open Warnings now.
    pub warnings: u32,
    pub connected: CompareConnected,
    pub reads: CompareReads,
    /// Newest first.
    #[serde(flatten)]
    pub page: Page<CompareRow>,
}

pub(crate) struct CompareList {
    pub(crate) settings: Live<CompareSettings>,
    pub(crate) store: Store,
    pub(crate) explain: ReleaseExplain,
}

impl Operation for CompareList {
    const NAME: &'static str = "compare_list";
    const DESCRIPTION: &'static str = "Shadow's comparison: Bowerbird's choices beside Sonarr's \
        and Radarr's grabs, by film or episode. `job_get` takes a row's `job_id`.";
    const READ_ONLY: bool = true;
    type Input = CompareListInput;
    type Output = CompareListOutput;

    async fn call(
        &self,
        context: CallContext,
        input: CompareListInput,
    ) -> Result<CompareListOutput, OperationError> {
        let since = match &input.since {
            None => date::now_seconds() - WEEK,
            Some(since) => date::seconds(since).ok_or_else(|| {
                OperationError::new(
                    ErrorKind::InvalidInput,
                    "since: give a time like 2026-12-07T00:00:00Z",
                )
            })?,
        };
        let settings = self.settings.get();
        let connected = CompareConnected {
            sonarr: settings.sonarr.given().is_some(),
            radarr: settings.radarr.given().is_some(),
        };
        let sources: Vec<ImportSource> = [
            (connected.sonarr, ImportSource::Sonarr),
            (connected.radarr, ImportSource::Radarr),
        ]
        .into_iter()
        .filter_map(|(on, source)| on.then_some(source))
        .collect();
        let (profiles, languages) = (self.explain.profiles(), self.explain.languages());
        let (store_profiles, store_languages) = (profiles.clone(), languages.clone());
        let (found, warnings, reads) = self
            .store
            .call(move |connection| {
                let read = |source| -> Result<_, StoreError> {
                    if !sources.contains(&source) {
                        return Ok(None);
                    }
                    let last = compare_record::last_read(connection, source)?;
                    Ok(Some(CompareRead::of(last, date::now_seconds())))
                };
                let reads = CompareReads {
                    sonarr: read(ImportSource::Sonarr)?,
                    radarr: read(ImportSource::Radarr)?,
                };
                let found = compare(
                    connection,
                    &store_profiles,
                    &store_languages,
                    since,
                    &sources,
                )?;
                let warnings: u32 =
                    connection.query_row("SELECT count(*) FROM warning", [], |row| row.get(0))?;
                Ok((found, warnings, reads))
            })
            .await?;
        // Parses and judges every Not seen row, for the counts: CPU work, off the store.
        let profiles = profiles.clone();
        let found = tokio::task::spawn_blocking(move || judge_unseen(&profiles, &languages, found))
            .await
            .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))?;
        let mut counts = CompareCounts::default();
        for (row, _) in &found {
            *match row.outcome {
                CompareOutcome::Same => &mut counts.same,
                CompareOutcome::Different => &mut counts.different,
                CompareOutcome::Missed => &mut counts.missed,
                CompareOutcome::Ours => &mut counts.ours,
            } += 1;
            let by = &mut counts.missed_by;
            if let Some(why) = &row.missed {
                *match why {
                    CompareMissCause::NotWanted => &mut by.not_wanted,
                    CompareMissCause::NotMatched => &mut by.not_matched,
                    CompareMissCause::NotListed => &mut by.not_listed,
                    CompareMissCause::Refused => &mut by.refused,
                    CompareMissCause::RuledOut { .. } => &mut by.ruled_out,
                    CompareMissCause::Choosing { .. } => &mut by.choosing,
                    CompareMissCause::NotSeen { .. } => &mut by.not_seen,
                } += 1;
            }
            if let Some(CompareMissCause::NotSeen {
                verdict: Some(verdict),
            }) = &row.missed
            {
                let by = &mut counts.missed_by.not_seen_by;
                *match verdict {
                    CompareVerdict::Takes { .. } => &mut by.takes,
                    CompareVerdict::TurnedDown { by: rule, .. } => {
                        *by.turned_down_by.entry(rule.clone()).or_default() += 1;
                        &mut by.turned_down
                    }
                    CompareVerdict::OtherTitle { .. } => &mut by.other_title,
                    CompareVerdict::OtherPart { .. } => &mut by.other_part,
                } += 1;
            }
        }
        counts.ours_by = ours_counts(found.iter().map(|(row, _)| row), since);
        let rows: Vec<_> = found
            .into_iter()
            .filter(|(row, _)| input.outcome.is_none_or(|outcome| row.outcome == outcome))
            .collect();
        let total = u32::try_from(rows.len()).unwrap_or(u32::MAX);
        let start = usize::try_from(input.offset.get()).unwrap_or(usize::MAX);
        let limit = usize::try_from(input.limit.get()).unwrap_or(usize::MAX);
        let mut items = Vec::new();
        for (mut row, pending) in rows.into_iter().skip(start).take(limit) {
            if let Pending::Feed(explain) = pending
                && let Some(CompareMissCause::RuledOut { reason, .. }) = &mut row.missed
            {
                *reason = self.feed_reason(&context, explain).await;
            }
            items.push(row);
        }
        Ok(CompareListOutput {
            counts,
            warnings,
            connected,
            reads,
            page: Page::new(items, total, input.offset),
        })
    }
}

/// [`CompareOursCounts`] of `rows`, the bytes of choices made since `since`.
fn ours_counts<'a>(rows: impl Iterator<Item = &'a CompareRow>, since: i64) -> CompareOursCounts {
    let mut counts = CompareOursCounts::default();
    let mut fetched: HashSet<(&Option<JobId>, &str)> = HashSet::new();
    for row in rows.filter(|row| row.outcome == CompareOutcome::Ours) {
        if let Some(kind) = row.ours.last().and_then(|latest| latest.kind) {
            *match kind {
                OursKind::Missing => &mut counts.missing,
                OursKind::HigherLevel => &mut counts.higher_level,
                OursKind::SameLevel => &mut counts.same_level,
            } += 1;
        }
        if let Some(cutoff) = row.their_cutoff {
            *match cutoff {
                TheirCutoff::Met => &mut counts.met,
                TheirCutoff::NotMet => &mut counts.not_met,
                TheirCutoff::NoFile => &mut counts.no_file,
            } += 1;
        }
        for line in &row.ours {
            let chosen = date::seconds(&line.at).is_some_and(|at| at >= since);
            if chosen && fetched.insert((&line.job_id, &line.release)) {
                counts.bytes = counts.bytes.saturating_add(line.bytes.unwrap_or(0));
            }
        }
    }
    counts
}

impl CompareList {
    /// Why today's Rules turn the Feed reject down. None when they would take it: Decide may
    /// have turned it down for what this call cannot see, such as the file on disk or an
    /// alias, and a winner's words must not read as a loss.
    async fn feed_reason(
        &self,
        context: &CallContext,
        input: ReleaseExplainInput,
    ) -> Option<String> {
        match self.explain.call(context.clone(), input).await {
            Ok(answer) => (answer.releases.into_iter().next())
                .filter(|r| r.level.is_none() || r.decision.verdict == Verdict::Reject)
                .map(|r| r.why),
            // A Profile removed or broken since the Want chose it, or a failed judging task.
            Err(error) => {
                tracing::debug!(error = %error, "feed reject not judged");
                None
            }
        }
    }
}

/// What a row joins on. A Title with no shared id is never joined: its rows are Bowerbird's
/// alone.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Key {
    Film(u64),
    Episode {
        tvdb_id: u64,
        season: u32,
        number: u32,
    },
    Part(String),
}

impl Key {
    fn of(part: &ComparedPart) -> Self {
        match *part {
            ComparedPart::Film { tmdb_id } => Self::Film(tmdb_id),
            ComparedPart::Episode {
                tvdb_id,
                season,
                number,
            } => Self::Episode {
                tvdb_id,
                season,
                number,
            },
        }
    }

    fn ids(&self) -> Option<ComparedPart> {
        match *self {
            Self::Film(tmdb_id) => Some(ComparedPart::Film { tmdb_id }),
            Self::Episode {
                tvdb_id,
                season,
                number,
            } => Some(ComparedPart::Episode {
                tvdb_id,
                season,
                number,
            }),
            Self::Part(_) => None,
        }
    }
}

/// One film or episode before folding: its lines with their Unix times.
#[derive(Debug, Default)]
struct Joined {
    ours: Vec<(i64, OurLine)>,
    theirs: Vec<(i64, TheirLine)>,
    /// From a choice's Event, for a Title found by no id.
    title: Option<Title>,
    /// Compare's searches for their grabs, by the grab's time.
    searched: Vec<(i64, CompareSearch)>,
}

impl Joined {
    fn choices(&self) -> impl Iterator<Item = (i64, &str)> {
        self.ours
            .iter()
            .map(|(at, line)| (*at, line.release.as_str()))
    }

    fn grabs(&self) -> impl Iterator<Item = (i64, &TheirLine)> {
        (self.theirs.iter())
            .filter(|(_, line)| line.event == RecordKind::Grabbed)
            .map(|(at, line)| (*at, line))
    }

    fn outcome(&self) -> Option<CompareOutcome> {
        let ours = self.choices().max_by_key(|(at, _)| *at);
        let theirs = self.grabs().max_by_key(|(at, _)| *at);
        Some(match (ours, theirs) {
            (Some((_, ours)), Some((_, theirs))) if ours.eq_ignore_ascii_case(&theirs.release) => {
                CompareOutcome::Same
            }
            (Some(_), Some(_)) => CompareOutcome::Different,
            (None, Some(_)) => CompareOutcome::Missed,
            (Some(_), None) => CompareOutcome::Ours,
            (None, None) => return None,
        })
    }

    /// The cause a search for their latest grab gives when it would have taken nothing;
    /// none when no Tracker answered it.
    fn searched_none(&self) -> Option<CompareMissCause> {
        let (_, search) = self.searched.iter().max_by_key(|(at, _)| *at)?;
        if search.took.is_some() {
            return None;
        }
        match search.seen? {
            false => Some(CompareMissCause::NotSeen { verdict: None }),
            true => Some(CompareMissCause::RuledOut {
                by: RuledOutBy::Search,
                judged_at: date::timestamp(search.at),
                reason: search.their_ruled_out.clone(),
                beaten_by: None,
            }),
        }
    }

    /// A search's line came after their grab, so it never says who chose first.
    fn first(&self) -> Option<CompareFirst> {
        let ours = (self.ours.iter())
            .filter(|(_, line)| line.job_id.is_some())
            .map(|(at, _)| *at)
            .min()?;
        let (theirs, line) = self.grabs().min_by_key(|(at, _)| *at)?;
        let side = if ours <= theirs {
            CompareSide::Bowerbird
        } else {
            match line.source {
                ImportSource::Sonarr => CompareSide::Sonarr,
                ImportSource::Radarr => CompareSide::Radarr,
            }
        };
        Some(CompareFirst {
            side,
            by: Span::from_seconds(ours.abs_diff(theirs)),
        })
    }

    /// The newest choice on either side.
    fn latest(&self) -> i64 {
        let grabs = self.grabs().map(|(at, _)| at);
        self.choices()
            .map(|(at, _)| at)
            .chain(grabs)
            .max()
            .unwrap_or(0)
    }

    fn chose_since(&self, since: i64) -> bool {
        self.choices().any(|(at, _)| at >= since) || self.grabs().any(|(at, _)| at >= since)
    }

    /// Adds `other`'s lines, each once: a season pack is one line on every episode.
    fn merge(&mut self, other: Self) {
        for line in other.ours {
            if !self.ours.contains(&line) {
                self.ours.push(line);
            }
        }
        for line in other.theirs {
            if !self.theirs.contains(&line) {
                self.theirs.push(line);
            }
        }
        for search in other.searched {
            if !self.searched.contains(&search) {
                self.searched.push(search);
            }
        }
        self.ours.sort_by_key(|(at, _)| *at);
        self.theirs.sort_by_key(|(at, _)| *at);
    }

    /// The names each side's lines carry, case aside: what folding compares.
    fn names(&self) -> (Vec<String>, Vec<String>) {
        let names = |lines: &mut dyn Iterator<Item = &str>| {
            let mut names: Vec<String> = lines.map(str::to_lowercase).collect();
            names.sort();
            names.dedup();
            names
        };
        (
            names(&mut self.ours.iter().map(|(_, line)| line.release.as_str())),
            names(&mut self.theirs.iter().map(|(_, line)| line.release.as_str())),
        )
    }
}

/// Every row whose film or episode either side chose since `since`, newest first, from
/// the records of `sources`.
fn compare(
    connection: &Connection,
    profiles: &Profiles,
    languages: &[Language],
    since: i64,
    sources: &[ImportSource],
) -> Result<Vec<(CompareRow, Pending)>, StoreError> {
    let from = date::timestamp(since - LOOKBACK);
    let mut joined: BTreeMap<Key, Joined> = BTreeMap::new();
    let choices = shadow_choices(connection, &from)?;
    let job_ids: Vec<&JobId> = (choices.iter())
        .filter_map(|(_, event)| match event {
            Event::ReleaseShadowed { job_id, .. } => Some(job_id),
            _ => None,
        })
        .collect();
    let chosen = chosen_steps(connection, &serde_json::to_string(&job_ids)?)?;
    for (at, event) in choices {
        let Event::ReleaseShadowed {
            job_id,
            title,
            parts,
            release_name,
            level_name,
            size,
            ..
        } = event
        else {
            continue;
        };
        let step = chosen.get(&(job_id.clone(), release_name.clone()));
        for part in parts {
            let (kind, held_level) = replacing(
                connection,
                profiles,
                &part.id,
                at,
                step.and_then(|s| s.level),
            )?;
            let key = match (title.kind, title.ids.tmdb_id, title.ids.tvdb_id) {
                (Kind::Film, Some(tmdb_id), _) => Key::Film(tmdb_id),
                (Kind::Show, _, Some(tvdb_id)) => match (part.season, part.number) {
                    (Some(season), Some(number)) => Key::Episode {
                        tvdb_id,
                        season,
                        number,
                    },
                    _ => Key::Part(part.id.to_string()),
                },
                _ => Key::Part(part.id.to_string()),
            };
            let entry = joined.entry(key).or_default();
            entry.title.get_or_insert_with(|| title.clone());
            entry.ours.push((
                at,
                OurLine {
                    release: release_name.clone(),
                    level: level_name.clone(),
                    at: date::timestamp(at),
                    job_id: Some(job_id.clone()),
                    kind,
                    held_level,
                    reason: step.map(|step| step.reason.clone()),
                    bytes: size,
                },
            ));
        }
    }
    let searches = compare_search::kept(connection, &from)?;
    for (source, id, record) in their_records(connection, &from, sources)? {
        let kind = match record.part {
            ComparedPart::Episode { .. } => Kind::Show,
            ComparedPart::Film { .. } => Kind::Film,
        };
        let (named, numbers) = NamedNumbers::read(kind, &record.release_name);
        let entry = joined.entry(Key::of(&record.part)).or_default();
        let search = searches.get(&(source, id));
        if let Some(search) = search {
            if let Some(took) = &search.took {
                entry.ours.push((
                    record.at,
                    OurLine {
                        release: took.clone(),
                        level: None,
                        at: date::timestamp(record.at),
                        job_id: None,
                        kind: None,
                        held_level: None,
                        reason: None,
                        bytes: None,
                    },
                ));
            }
            entry.searched.push((record.at, search.clone()));
        }
        entry.theirs.push((
            record.at,
            TheirLine {
                source,
                event: record.kind,
                release: record.release_name,
                named,
                named_differs: false,
                quality: record.quality,
                indexer: record.indexer,
                at: date::timestamp(record.at),
                seen: search.and_then(|search| search.seen),
                links: [record.guid, record.info_url]
                    .into_iter()
                    .flatten()
                    .collect(),
                bytes: record.bytes,
                numbers,
            },
        ));
    }
    joined.retain(|_, entry| entry.chose_since(since));
    let titles = titles(connection, joined.keys())?;
    for (key, entry) in &mut joined {
        let found = match key {
            Key::Film(id) => titles.films.get(id),
            Key::Episode { tvdb_id, .. } => titles.shows.get(tvdb_id),
            Key::Part(_) => None,
        };
        if let Some(found) = found {
            entry.title = Some(found.clone());
        }
        entry.ours.sort_by_key(|(at, _)| *at);
        entry.theirs.sort_by_key(|(at, _)| *at);
    }
    let missed: Vec<(&Key, &Joined)> = (joined.iter())
        .filter(|(_, entry)| entry.outcome() == Some(CompareOutcome::Missed))
        .collect();
    let mut why = why_missed(connection, profiles, languages, &missed)?;
    // A search that would have taken nothing says why itself. A row already Not seen keeps
    // its verdict.
    for (key, entry) in &missed {
        let Some(cause) = entry.searched_none() else {
            continue;
        };
        let known = why.get(*key);
        if matches!(cause, CompareMissCause::NotSeen { .. })
            && matches!(known, Some((Missed::Unseen(_), _)))
        {
            continue;
        }
        let running = known.and_then(|(_, running)| *running);
        why.insert((*key).clone(), (Missed::Known(cause), running));
    }
    // Consecutive episodes whose sides name the same Releases fold into one row.
    let mut groups: Vec<Group> = Vec::new();
    for (key, entry) in joined {
        let Some(outcome) = entry.outcome() else {
            continue;
        };
        let (missed, running_minutes) = why.remove(&key).unzip();
        let their_cutoff = match key.ids() {
            Some(part)
                if outcome == CompareOutcome::Ours
                    && sources.contains(&their_cutoff::source_of(&part)) =>
            {
                their_cutoff::of(connection, &part)?
            }
            _ => None,
        };
        let names = entry.names();
        // A pack's choice is one line on each episode, which differs where the files do.
        if let Some(group) = groups.last_mut()
            && follows(&group.last, &key)
            && group.names == names
            && group.outcome == outcome
            && group.missed == missed
            && group.their_cutoff == their_cutoff
            && group.joined.ours == entry.ours
        {
            group.last = key;
            group.joined.merge(entry);
            continue;
        }
        groups.push(Group {
            first: key.clone(),
            last: key,
            names,
            outcome,
            missed,
            their_cutoff,
            running_minutes: running_minutes.flatten(),
            joined: entry,
        });
    }
    groups.sort_by_key(|group| std::cmp::Reverse(group.joined.latest()));
    Ok(groups.into_iter().map(Group::row).collect())
}

/// The reason of a Feed reject whose Tracker's `used_for` leaves the Title out.
const NOT_USED_FOR: &str = "Tracker not used for it";

/// One row before it is served: one film, or a run of episodes.
struct Group {
    first: Key,
    last: Key,
    names: (Vec<String>, Vec<String>),
    outcome: CompareOutcome,
    missed: Option<Missed>,
    their_cutoff: Option<TheirCutoff>,
    /// The first Part's.
    running_minutes: Option<u32>,
    joined: Joined,
}

/// What is judged off the store once a row is made.
enum Pending {
    Nothing,
    /// A Feed reject's reason, by `release_explain`, for the rows served only.
    Feed(ReleaseExplainInput),
    /// A Not seen row's verdict, for every row: the counts read it.
    Unseen(Box<Judging>),
}

/// Their Release as a Not seen row judges it.
struct Judging {
    title: Title,
    running: Option<Span>,
    release: ReleaseInput,
    held: Option<OnDisk>,
    /// What their name numbers when that is none of the row's episodes.
    other_part: Option<String>,
}

impl Group {
    fn row(self) -> (CompareRow, Pending) {
        let title = self.joined.title.as_ref();
        let part_count = self.part_count();
        let first = self.joined.first();
        let theirs: Vec<TheirLine> = (self.joined.theirs.into_iter())
            .map(|(_, line)| TheirLine {
                named_differs: line.numbers.differs(&self.first, &self.last),
                ..line
            })
            .collect();
        let (missed, pending) = match self.missed {
            Some(Missed::Known(cause)) => (Some(cause), Pending::Nothing),
            Some(Missed::Unseen(unseen)) => {
                let latest = (theirs.iter().rev()).find(|line| line.event == RecordKind::Grabbed);
                let pending = title.map_or(Pending::Nothing, |title| {
                    Pending::Unseen(Box::new(Judging {
                        title: title.clone(),
                        running: self.running_minutes.map(Span::minutes),
                        release: ReleaseInput {
                            name: unseen.name,
                            bytes: unseen.bytes,
                            seeders: None,
                            part_count: Some(part_count),
                            preferred: false,
                            // Their history names no Category of ours.
                            category_language: None,
                        },
                        held: unseen.held,
                        other_part: latest
                            .filter(|line| line.named_differs)
                            .and_then(|line| line.named.clone()),
                    }))
                });
                (Some(CompareMissCause::NotSeen { verdict: None }), pending)
            }
            Some(Missed::Feed(reject)) if reject.passed_over => {
                let cause = CompareMissCause::RuledOut {
                    by: RuledOutBy::Feed {
                        indexer_id: reject.indexer_id,
                        seen_at: date::timestamp(reject.seen_at),
                    },
                    judged_at: date::timestamp(reject.seen_at),
                    reason: Some(NOT_USED_FOR.to_owned()),
                    beaten_by: None,
                };
                (Some(cause), Pending::Nothing)
            }
            Some(Missed::Feed(reject)) => {
                let explain = title.and_then(|title| {
                    Some(ReleaseExplainInput {
                        profile_id: title.profile_id.clone()?,
                        name: title.name.clone(),
                        year: title.year,
                        kind: Some(match self.first {
                            Key::Film(_) => Kind::Film,
                            _ => Kind::Show,
                        }),
                        running: self.running_minutes.map(Span::minutes),
                        releases: vec![ReleaseInput {
                            name: reject.name.clone(),
                            bytes: reject.bytes,
                            seeders: reject.seeders,
                            // A pack's name lists no episodes: count the ones it covers.
                            part_count: Some(part_count),
                            preferred: false,
                            category_language: reject.category_language,
                        }],
                        on_disk_name: None,
                        on_disk: None,
                        own_languages: Languages::own(&title.tags),
                    })
                });
                let cause = CompareMissCause::RuledOut {
                    by: RuledOutBy::Feed {
                        indexer_id: reject.indexer_id,
                        seen_at: date::timestamp(reject.seen_at),
                    },
                    judged_at: date::timestamp(date::now_seconds()),
                    reason: None,
                    beaten_by: None,
                };
                (Some(cause), explain.map_or(Pending::Nothing, Pending::Feed))
            }
            None => (None, Pending::Nothing),
        };
        let row = CompareRow {
            title_id: title.map(|title| title.id.clone()),
            name: title.map(|title| title.name.clone()),
            year: title.and_then(|title| title.year),
            parts: episodes(&self.first, &self.last),
            ids: self.first.ids(),
            outcome: self.outcome,
            missed,
            their_cutoff: self.their_cutoff,
            first,
            ours: self.joined.ours.into_iter().map(|(_, line)| line).collect(),
            theirs,
        };
        (row, pending)
    }

    fn part_count(&self) -> u32 {
        match (&self.first, &self.last) {
            (Key::Episode { number: a, .. }, Key::Episode { number: b, .. }) => {
                b.saturating_sub(*a) + 1
            }
            _ => 1,
        }
    }
}

/// `next` is the episode after `before` in the same season.
fn follows(before: &Key, next: &Key) -> bool {
    matches!(
        (before, next),
        (
            Key::Episode { tvdb_id: a, season: s, number: n },
            Key::Episode { tvdb_id: b, season: t, number: m },
        ) if a == b && s == t && n.checked_add(1) == Some(*m)
    )
}

/// `S02E01–E10`, or `S02E01` for one episode; none for a film.
fn episodes(first: &Key, last: &Key) -> Option<String> {
    let Key::Episode { season, number, .. } = first else {
        return None;
    };
    let end = match last {
        Key::Episode { number: end, .. } => *end,
        _ => *number,
    };
    Some(episode_span(*season, *number, end))
}

/// `S02E01–E10`, or `S02E01` when `first` is `last`.
fn episode_span(season: u32, first: u32, last: u32) -> String {
    if first == last {
        format!("S{season:02}E{first:02}")
    } else {
        format!("S{season:02}E{first:02}–E{last:02}")
    }
}

/// What a Shadow choice made at `at` does for `part_id`, and the held file's Level, judged
/// against `chosen`, the choice's Level from its step.
fn replacing(
    connection: &Connection,
    profiles: &Profiles,
    part_id: &PartId,
    at: i64,
    chosen: Option<usize>,
) -> Result<(Option<OursKind>, Option<String>), StoreError> {
    let Some(file) = media_file::on_disk_at(connection, part_id, &date::timestamp(at))? else {
        return Ok((Some(OursKind::Missing), None));
    };
    let held = match bowerbird_engine::held_level(connection, profiles, part_id, &file) {
        // A Part removed since, or a Title with no Profile: nothing to judge by.
        Err(StoreError::NotFound(_)) => return Ok((None, None)),
        held => held?,
    };
    let kind = match (&held, chosen) {
        (_, None) => None,
        (None, Some(_)) => Some(OursKind::HigherLevel),
        (Some((held, _)), Some(chosen)) if chosen < *held => Some(OursKind::HigherLevel),
        (Some(_), Some(_)) => Some(OursKind::SameLevel),
    };
    Ok((kind, held.map(|(_, name)| name)))
}

/// What a Job's latest accepted `rule chain` step says of a Release it chose.
struct ChosenStep {
    /// 1 being best.
    level: Option<usize>,
    reason: String,
}

/// Each (Job, Release name)'s latest accepted `rule chain` step, for the Jobs in `job_ids`.
fn chosen_steps(
    connection: &Connection,
    job_ids: &str,
) -> Result<HashMap<(JobId, String), ChosenStep>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT job_id, json_extract(body, '$.release_name'), json_extract(body, '$.detail.level'),
             json_extract(body, '$.reason')
         FROM step_result
         WHERE job_id IN (SELECT value FROM json_each(?1))
             AND json_extract(body, '$.step') = 'rule chain'
             AND json_extract(body, '$.outcome') = 'accepted'
         ORDER BY id",
    )?;
    let mut rows = statement.query([job_ids])?;
    let mut chosen = HashMap::new();
    while let Some(row) = rows.next()? {
        let Some(name) = row.get::<_, Option<String>>(1)? else {
            continue;
        };
        // Later rows replace earlier: the latest judgment wins.
        chosen.insert(
            (row.get(0)?, name),
            ChosenStep {
                level: (row.get::<_, Option<u32>>(2)?)
                    .and_then(|level| usize::try_from(level).ok()),
                reason: row.get(3)?,
            },
        );
    }
    Ok(chosen)
}

/// Every `release_shadowed` from `from` on, with its time.
pub(crate) fn shadow_choices(
    connection: &Connection,
    from: &str,
) -> Result<Vec<(i64, Event)>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, happened_at, payload FROM event
         WHERE name = 'release_shadowed' AND happened_at >= ?1 ORDER BY seq",
    )?;
    let rows = statement
        .query_map([from], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(id, at, payload)| {
            let event = record::decode("event", &id, &payload)?;
            Ok((date::seconds(&at).unwrap_or(0), event))
        })
        .collect()
}

/// Every record of `sources` from `from` on. The sources are left out here, not in SQL:
/// SQLite would then read all of a source's history by its key instead of the time index.
fn their_records(
    connection: &Connection,
    from: &str,
    sources: &[ImportSource],
) -> Result<Vec<(ImportSource, i64, CompareRecord)>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT source, id, body FROM compare_record WHERE json_extract(body, '$.at') >= ?1",
    )?;
    let rows = statement
        .query_map([from], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut records = Vec::new();
    for (source, id, body) in rows {
        let Some(source) = source
            .parse()
            .ok()
            .filter(|source| sources.contains(source))
        else {
            continue;
        };
        let record = record::decode("compare_record", &id.to_string(), &body)?;
        records.push((source, id, record));
    }
    Ok(records)
}

#[derive(Default)]
struct Titles {
    films: HashMap<u64, Title>,
    shows: HashMap<u64, Title>,
}

/// The Titles the keys' ids name; a removed Title is left out.
fn titles<'a>(
    connection: &Connection,
    keys: impl Iterator<Item = &'a Key>,
) -> Result<Titles, StoreError> {
    let (mut films, mut shows) = (HashSet::new(), HashSet::new());
    for key in keys {
        match key {
            Key::Film(id) => films.insert(*id),
            Key::Episode { tvdb_id, .. } => shows.insert(*tvdb_id),
            Key::Part(_) => false,
        };
    }
    let mut titles = Titles::default();
    let mut statement = connection.prepare(
        "SELECT id FROM title
         WHERE json_extract(body, '$.removed_at') IS NULL
             AND (json_extract(body, '$.ids.tmdb_id') IN (SELECT value FROM json_each(?1))
                 OR json_extract(body, '$.ids.tvdb_id') IN (SELECT value FROM json_each(?2)))",
    )?;
    let films = serde_json::to_string(&films)?;
    let shows = serde_json::to_string(&shows)?;
    let mut rows = statement.query((films, shows))?;
    while let Some(row) = rows.next()? {
        let title = want::title(connection, &row.get(0)?)?;
        let (map, id) = if title.kind == Kind::Film {
            (&mut titles.films, title.ids.tmdb_id)
        } else {
            (&mut titles.shows, title.ids.tvdb_id)
        };
        if let Some(id) = id {
            map.insert(id, title);
        }
    }
    Ok(titles)
}

/// Parts by Title and episode; a film's has no episode.
type Parts = HashMap<(TitleId, Option<(u32, u32)>), Wanted>;

/// A Part as the cause reads it.
struct Wanted {
    part_id: PartId,
    state: PartState,
    running_minutes: Option<u32>,
}

/// A Missed key's cause, or the Feed reject that names their Release, or what judges a Not
/// seen one. A season pack's episodes share one reject or grab, so they fold on it.
#[derive(Debug, Clone, PartialEq)]
enum Missed {
    Known(CompareMissCause),
    Feed(Box<FeedReject>),
    Unseen(Box<Unseen>),
}

/// Their latest grab of a Not seen key, and the file held then.
#[derive(Debug, Clone)]
struct Unseen {
    name: String,
    bytes: Option<u64>,
    held: Option<OnDisk>,
}

/// A season pack's episodes each hold their own file, so `held` is left out: they fold on
/// the grab, and the group keeps its first episode's file.
impl PartialEq for Unseen {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.bytes == other.bytes
    }
}

/// One Missed key still to look up: its Part, and their latest grab.
struct LookedUp<'a> {
    key: Key,
    part: &'a Wanted,
    title: &'a Title,
    /// Lowercased.
    name: String,
    grab: &'a TheirLine,
    at: i64,
    held: Option<OnDisk>,
}

/// Each Missed key's cause: one read of Wants, Parts, Refusals and the Jobs' judgments
/// each, for all keys together, then one of Feed rejects for each Title still unexplained.
/// The file held at each grab is read per key.
/// A Feed's cause comes with its Part's running time, which folding does not compare.
fn why_missed(
    connection: &Connection,
    profiles: &Profiles,
    languages: &[Language],
    missed: &[(&Key, &Joined)],
) -> Result<HashMap<Key, (Missed, Option<u32>)>, StoreError> {
    let title_ids: Vec<&TitleId> = (missed.iter())
        .filter_map(|(_, entry)| entry.title.as_ref().map(|title| &title.id))
        .collect();
    let title_ids = serde_json::to_string(&title_ids)?;
    let wants = wants(connection, &title_ids)?;
    let parts = parts(connection, &title_ids)?;
    let listing: HashSet<&TitleId> = parts.keys().map(|(id, _)| id).collect();
    let mut why = HashMap::new();
    let mut known = |key: &Key, cause| why.insert(key.clone(), (Missed::Known(cause), None));
    let mut looked_up: Vec<LookedUp> = Vec::new();
    for (key, entry) in missed {
        let Some(title) = &entry.title else {
            known(key, CompareMissCause::NotWanted);
            continue;
        };
        let part = match key {
            Key::Film(_) => parts.get(&(title.id.clone(), None)),
            Key::Episode { season, number, .. } => {
                parts.get(&(title.id.clone(), Some((*season, *number))))
            }
            Key::Part(_) => None,
        };
        // A cancel leaves held Parts `available`, so the Scope says it, not the Part.
        let cause = match wants.get(&title.id) {
            None | Some(WantRead::Canceled) => Some(CompareMissCause::NotWanted),
            Some(WantRead::NotMatched) => Some(CompareMissCause::NotMatched),
            Some(WantRead::Matched(scope)) => match (part, key) {
                (Some(part), _) if part.state == PartState::Skipped => {
                    Some(CompareMissCause::NotWanted)
                }
                (Some(_), _) => None,
                // As a refresh would add it.
                (None, Key::Episode { season, number, .. })
                    if scope.includes_at(
                        Some(*season),
                        Some(*number),
                        Announced::Later.given(Kind::Show, !listing.contains(&title.id)),
                    ) =>
                {
                    Some(CompareMissCause::NotListed)
                }
                (None, _) => Some(CompareMissCause::NotWanted),
            },
        };
        let grab = entry.grabs().max_by_key(|(at, _)| *at);
        let mut held = None;
        let cause = match (cause, part, grab) {
            (None, Some(part), Some((at, _))) => {
                let file = media_file::on_disk_at(connection, &part.part_id, &date::timestamp(at))?;
                match file {
                    Some(file)
                        if !bowerbird_engine::looks_for_better(
                            connection,
                            profiles,
                            languages,
                            &part.part_id,
                            &file,
                        )? =>
                    {
                        Some(CompareMissCause::NotWanted)
                    }
                    file => {
                        held = (file.as_ref())
                            .map(|file| {
                                bowerbird_engine::held_measured(connection, &part.part_id, file)
                            })
                            .transpose()?;
                        None
                    }
                }
            }
            (cause, _, _) => cause,
        };
        match (cause, part, grab) {
            (Some(cause), _, _) => {
                known(key, cause);
            }
            (None, Some(part), Some((at, grab))) => looked_up.push(LookedUp {
                key: (*key).clone(),
                part,
                title,
                name: grab.release.to_lowercase(),
                grab,
                at,
                held,
            }),
            (None, _, _) => {
                known(key, CompareMissCause::NotSeen { verdict: None });
            }
        }
    }
    let part_ids: Vec<&PartId> = looked_up.iter().map(|it| &it.part.part_id).collect();
    let names: Vec<&String> = looked_up.iter().map(|it| &it.name).collect();
    let part_ids = serde_json::to_string(&part_ids)?;
    let names = serde_json::to_string(&names)?;
    let refused = refused(connection, &part_ids)?;
    let judged = judged(connection, &part_ids, &names)?;
    // Read once per Title, not per key: a missed season is one read.
    let mut rejects: HashMap<&TitleId, Vec<FeedReject>> = HashMap::new();
    for it in looked_up {
        let found = (it.part.part_id.clone(), it.name.clone());
        let cause = if refused.contains(&found) {
            (Missed::Known(CompareMissCause::Refused), None)
        } else if let Some(judged) = judged.get(&found) {
            (Missed::Known(judged.why(&it.name)), None)
        } else {
            let rejects = match rejects.entry(&it.title.id) {
                Entry::Occupied(kept) => kept.into_mut(),
                Entry::Vacant(slot) => {
                    slot.insert(feed_reject::for_title(connection, &it.title.id)?)
                }
            };
            match feed_match(rejects, &it.name, &it.grab.links) {
                Some(reject) => (
                    Missed::Feed(Box::new(reject.clone())),
                    it.part.running_minutes,
                ),
                None if listed_after(it.title, &it.part.part_id, it.at) => {
                    (Missed::Known(CompareMissCause::NotListed), None)
                }
                None => (
                    Missed::Unseen(Box::new(Unseen {
                        name: it.grab.release.clone(),
                        bytes: it.grab.bytes,
                        held: it.held,
                    })),
                    it.part.running_minutes,
                ),
            }
        };
        why.insert(it.key, cause);
    }
    Ok(why)
}

/// Bowerbird had the Title at their grab `at` but listed the Part only after: ids sort by
/// when they were made. A Title made after their grab, as one their history is read back
/// for, is judged instead.
fn listed_after(title: &Title, part_id: &PartId, at: i64) -> bool {
    title.id.made_at().is_some_and(|made| made <= at)
        && part_id.made_at().is_some_and(|made| made > at)
}

/// Fills each Not seen row's verdict: one compile of each Profile.
fn judge_unseen(
    profiles: &Profiles,
    languages: &[Language],
    rows: Vec<(CompareRow, Pending)>,
) -> Vec<(CompareRow, Pending)> {
    let mut compiled: HashMap<ProfileId, Option<CompiledProfile>> = HashMap::new();
    rows.into_iter()
        .map(|(mut row, pending)| {
            let Pending::Unseen(judging) = pending else {
                return (row, pending);
            };
            let profile = (judging.title.profile_id.as_ref()).and_then(|id| {
                compiled
                    .entry(id.clone())
                    .or_insert_with(|| profiles.compiled(id).ok())
                    .as_ref()
            });
            let verdict = profile.and_then(|profile| verdict(profile, languages, &judging));
            row.missed = Some(CompareMissCause::NotSeen { verdict });
            (row, Pending::Nothing)
        })
        .collect()
}

/// The first that holds: their name numbers another episode, it reads to another Title,
/// it meets no Level, a Rule turns it down, it is not better than the file held, else taken.
fn verdict(
    profile: &CompiledProfile,
    languages: &[Language],
    judging: &Judging,
) -> Option<CompareVerdict> {
    if let Some(named) = &judging.other_part {
        return Some(CompareVerdict::OtherPart {
            named: named.clone(),
        });
    }
    let judged = bowerbird_rules::judge(
        profile,
        languages,
        &judging.title,
        judging.running,
        std::slice::from_ref(&judging.release),
        judging.held.as_ref(),
    );
    let release = judged.into_iter().next()?;
    let rejections: Vec<_> = release.decision.rejections().collect();
    if let Some(other) = rejections.iter().find(|r| r.rule == "title_match") {
        return Some(CompareVerdict::OtherTitle {
            reason: other.decision.reason.clone(),
        });
    }
    let by = if release.level.is_none() {
        "level"
    } else if let Some(rejected) = rejections.first() {
        &rejected.rule
    } else if (release.upgrade.as_ref()).is_some_and(|upgrade| !upgrade.is_upgrade) {
        "upgrade"
    } else {
        return Some(CompareVerdict::Takes {
            level: release.level_name().to_owned(),
        });
    };
    let level = Some(release.level_name().to_owned()).filter(|words| !words.is_empty());
    Some(CompareVerdict::TurnedDown {
        by: by.to_owned(),
        level,
        reason: release.why.clone(),
    })
}

/// The newest Feed reject with one of their site links, else the newest with their name,
/// case aside. A link names the Tracker too; their indexer's name does not name ours. Only
/// our info URL is compared: their Torznab `guid` is mostly the info URL, and our `link`
/// is the download, with its key hidden.
fn feed_match<'a>(
    rejects: &'a [FeedReject],
    name: &str,
    links: &[String],
) -> Option<&'a FeedReject> {
    let linked =
        |reject: &&FeedReject| (reject.info_url.as_ref()).is_some_and(|url| links.contains(url));
    (rejects.iter().find(linked)).or_else(|| {
        rejects
            .iter()
            .find(|reject| reject.name.eq_ignore_ascii_case(name))
    })
}

/// Compare's three-way view of a Want for a Missed cause; not a `WantState`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum WantRead {
    /// Its Scope is empty.
    Canceled,
    NotMatched,
    Matched(Scope),
}

/// Each Title's Want; a Title with no Want is absent.
fn wants(
    connection: &Connection,
    title_ids: &str,
) -> Result<HashMap<TitleId, WantRead>, StoreError> {
    // The empty-Scope test is `open_want!`'s in bowerbird-wants (pub(crate) there): change
    // both together.
    let mut statement = connection.prepare(
        "SELECT title_id,
             coalesce(json_extract(body, '$.future'), 0) = 0
             AND coalesce(json_array_length(body, '$.selection.seasons'), 1) = 0
             AND coalesce(json_array_length(body, '$.selection.parts'), 1) = 0
             AND coalesce(json_extract(body, '$.selection.seasonless'), 0) = 0,
             json_extract(body, '$.matched_at') IS NOT NULL,
             -- The patch drops absent fields, so the Scope's defaults fill them. `->`, not
             -- json_extract: its JSON subtype keeps a chosen selection an object.
             -- An absent `future` reads false, as in the wants crate.
             json_patch('{}', json_object(
                 'selection', body -> '$.selection',
                 'future', coalesce(body -> '$.future', json('false')),
                 'specials', body -> '$.specials'
             ))
         FROM want WHERE title_id IN (SELECT value FROM json_each(?1))",
    )?;
    let mut rows = statement.query([title_ids])?;
    let mut wants = HashMap::new();
    while let Some(row) = rows.next()? {
        let read = match (row.get(1)?, row.get(2)?) {
            (true, _) => WantRead::Canceled,
            (false, true) => WantRead::Matched(serde_json::from_str(&row.get::<_, String>(3)?)?),
            (false, false) => WantRead::NotMatched,
        };
        wants.insert(row.get(0)?, read);
    }
    Ok(wants)
}

fn parts(connection: &Connection, title_ids: &str) -> Result<Parts, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, title_id, json_extract(body, '$.season'), json_extract(body, '$.number'),
             json_extract(body, '$.state'), json_extract(body, '$.running_minutes')
         FROM part WHERE title_id IN (SELECT value FROM json_each(?1))",
    )?;
    let mut rows = statement.query([title_ids])?;
    let mut parts = HashMap::new();
    while let Some(row) = rows.next()? {
        let season: Option<u32> = row.get(2)?;
        let number: Option<u32> = row.get(3)?;
        let state: String = row.get(4)?;
        let Ok(state) = state.parse() else { continue };
        let episode = season.zip(number);
        parts.insert(
            (row.get(1)?, episode),
            Wanted {
                part_id: row.get(0)?,
                state,
                running_minutes: row.get::<_, Option<u32>>(5)?.filter(|minutes| *minutes > 0),
            },
        );
    }
    Ok(parts)
}

/// Each (Part, Release name lowercased) a Refusal names.
fn refused(
    connection: &Connection,
    part_ids: &str,
) -> Result<HashSet<(PartId, String)>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT part_id, lower(json_extract(body, '$.release_name')) FROM refusal
         WHERE part_id IN (SELECT value FROM json_each(?1))",
    )?;
    let rows = statement
        .query_map([part_ids], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

/// A Job's latest `rule chain` step about one Release.
struct Judged {
    job_id: JobId,
    choosing: bool,
    took: Option<String>,
    rejected: bool,
    reason: String,
    judged_at: String,
}

impl Judged {
    fn why(&self, name: &str) -> CompareMissCause {
        if self.choosing {
            return CompareMissCause::Choosing {
                job_id: self.job_id.clone(),
            };
        }
        CompareMissCause::RuledOut {
            by: RuledOutBy::Job {
                job_id: self.job_id.clone(),
            },
            judged_at: self.judged_at.clone(),
            reason: self.rejected.then(|| self.reason.clone()),
            beaten_by: (self.took.clone()).filter(|took| !took.eq_ignore_ascii_case(name)),
        }
    }
}

/// The latest judgment of each (Part, name lowercased), through the Parts' Jobs.
fn judged(
    connection: &Connection,
    part_ids: &str,
    names: &str,
) -> Result<HashMap<(PartId, String), Judged>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT job_part.part_id, lower(json_extract(step_result.body, '$.release_name')),
             job.id, json_extract(job.body, '$.state') = 'running'
                 AND json_extract(job.body, '$.choose_at') IS NOT NULL
                 AND json_extract(job.body, '$.stage') IN ('search', 'decide'),
             json_extract(job.body, '$.release.name'),
             json_extract(step_result.body, '$.outcome') = 'rejected',
             json_extract(step_result.body, '$.reason'),
             json_extract(step_result.body, '$.happened_at')
         FROM job_part
             JOIN job ON job.id = job_part.job_id
             JOIN step_result ON step_result.job_id = job_part.job_id
         WHERE job_part.part_id IN (SELECT value FROM json_each(?1))
             AND json_extract(step_result.body, '$.step') = 'rule chain'
             AND lower(json_extract(step_result.body, '$.release_name'))
                 IN (SELECT value FROM json_each(?2))
         ORDER BY step_result.id",
    )?;
    let mut rows = statement.query((part_ids, names))?;
    let mut judged = HashMap::new();
    while let Some(row) = rows.next()? {
        // Later rows replace earlier: the latest judgment wins.
        judged.insert(
            (row.get(0)?, row.get(1)?),
            Judged {
                job_id: row.get(2)?,
                choosing: row.get(3)?,
                took: row.get(4)?,
                rejected: row.get(5)?,
                reason: row.get(6)?,
                judged_at: row.get(7)?,
            },
        );
    }
    Ok(judged)
}

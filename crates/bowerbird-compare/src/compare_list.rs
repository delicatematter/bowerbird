//! `compare_list`: Bowerbird's Shadow choices beside Sonarr's and Radarr's records, one row
//! per film or episode, joined by the ids both sides hold.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use crate::import::ImportSource;
use bowerbird_config::Live;
use bowerbird_core::comparison::{episode_runs, episode_span};
use bowerbird_core::id::{JobId, PartId, ProfileId, TitleId, TrackerId};
use bowerbird_core::store::feed_reject::{self, FeedReject};
use bowerbird_core::store::{Store, StoreError, record};
use bowerbird_core::title::comparable;
use bowerbird_core::want::{Announced, Scope};
use bowerbird_core::{
    CallContext, ChosenWhy, Comparison, ComparisonReason, ErrorKind, Event, Facts, Hdr, JobStep,
    Kind, LanguagePoints, Limit, Offset, Operation, OperationError, Page, Part, PartState, Point,
    Quality, RuledOut, Score, ScorePart, SearchFailure, SearchTerms, TRACKER_STEP, Title, date,
};
use bowerbird_engine::ReleaseMeasure;
use bowerbird_library::media_file::{self, WasOnDisk};
use bowerbird_profiles::{
    ChainSettings, CompiledProfile, ExplainedRelease, HeldFiles, OnDisk, Profiles, ReleaseExplain,
    ReleaseInput, Running, TITLE_MATCH, Unmet,
};
use bowerbird_titles::want::{self, TrackerOrderOf};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::compare_record::{self, LinkHash};
use crate::compare_search::{self, CompareSearch};
use crate::their_nothing::{self, TheirNothing};
use crate::{CompareRecord, CompareSettings, ComparedPart, GrabbedFrom, POLL_EVERY, RecordKind};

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
    /// `differed`: only rows with that outcome. `matched`: only those of films and shows with no
    /// differed row.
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
        /// The two sides' scores are closer than the kind's upgrade threshold. A side that chose
        /// nothing has the score of the file held.
        Matched = "matched",
        /// The scores are further apart, or a side has none.
        Differed = "differed",
    }
}

/// Why Bowerbird did not choose their latest release: the first that holds, read now, but
/// for the file held at their grab.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(tag = "cause", rename_all = "snake_case")]
pub enum BowerbirdNothing {
    /// No title has the id, its want is canceled, the part is outside the want's scope, or
    /// the want looked for nothing better than the file held at their grab.
    NotWanted,
    /// Its want waits for a metadata match.
    NotMatched,
    /// No part has the episode yet, and the want's scope takes it once a refresh lists it.
    NotListed,
    /// A refusal names their release.
    Refused,
    /// A job or a feed judged their release and took another or none.
    RuledOut {
        by: RuledOutBy,
        /// When it was judged, RFC 3339. A feed's is judged now, by today's rules; one its
        /// tracker was not used for, or naming an episode the source did not list, when the
        /// feed showed it.
        #[schemars(with = "bowerbird_core::Timestamp")]
        judged_at: String,
        /// Why it lost: a job's rule, `release_explain`'s answer for a feed's, that its
        /// tracker is not used for the title, or that the source did not list its episode.
        /// Absent when a job accepted it, today's rules take it, or the title's profile is
        /// gone.
        reason: Option<String>,
        /// The release the job took instead.
        beaten_by: Option<String>,
    },
    /// Bowerbird is still at it: a job of the film or episode searches or chooses, or Compare's own
    /// search for their grab has not run yet.
    Choosing {
        /// Absent for Compare's own search.
        job_id: Option<JobId>,
    },
    /// Their release is no better than the existing file.
    SameAsTheirFile {
        /// Absent for a feed's release and Compare's own search.
        job_id: Option<JobId>,
    },
    /// No release Bowerbird stores has their name.
    NotSeen {
        /// Absent with no grab of theirs, or no profile to judge by.
        verdict: Option<Box<CompareVerdict>>,
        /// Trackers that failed in the last search for it: the one that lists their release
        /// alone, when it is one of Bowerbird's.
        failed: Vec<FailedTracker>,
    },
}

/// A tracker whose every search failed, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct FailedTracker {
    pub tracker_id: TrackerId,
    pub failed: SearchFailure,
}

/// Bowerbird's verdict on their release, judged now as `release_explain` judges a name, with
/// the title's aliases and tags and the file held at their grab.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum CompareVerdict {
    /// Taken, over the file held at their grab when there was one.
    Takes {
        /// `Level 1, 1080p, on target`.
        level: String,
        /// Against the file held at their grab; absent when none was held.
        #[serde(skip_serializing_if = "Option::is_none")]
        compared: Option<Comparison>,
    },
    /// Turned down by a rule, the profile's levels or the file held at their grab.
    TurnedDown {
        by: TurnedDownBy,
        /// The level it meets; absent when it meets none.
        level: Option<String>,
        reason: String,
        /// Against the file held at their grab; absent when none was held.
        #[serde(skip_serializing_if = "Option::is_none")]
        compared: Option<Comparison>,
    },
    /// Its name reads to another title (the rule `title_match`).
    OtherTitle { reason: String },
    /// Its name's season and episode are none of the row's.
    OtherPart { named: String },
    /// Its levels have a size range and its size per hour is unknown (`Unmet::Unsized`).
    SizeUnknown,
}

/// What turned their release down.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TurnedDownBy {
    /// It meets no level.
    Level,
    /// It is not better than the file held at their grab.
    Upgrade,
    /// The rule's name.
    #[serde(untagged)]
    Rule(String),
}

/// Where their release was ruled out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuledOutBy {
    Job {
        job_id: JobId,
    },
    /// A kept feed reject.
    Feed {
        tracker_id: TrackerId,
        /// When the feed showed it, RFC 3339.
        #[schemars(with = "bowerbird_core::Timestamp")]
        seen_at: String,
    },
    /// Compare's own search for their grab, which would have taken nothing.
    Search,
}

/// Films and shows in the window, before `outcome` leaves rows out. One with a differed row
/// counts as differed alone.
#[derive(Debug, Serialize, JsonSchema)]
pub struct CompareCounts {
    pub matched: u32,
    pub differed: u32,
}

bowerbird_core::text_enum! {
    /// What a shadow choice does for one part: fill it, or replace the file it held.
    pub enum ChoiceKind ("choice kind") {
        /// The Part held no file, or an incomplete one.
        Missing = "missing",
        /// Its Level is above the held file's, or the file meets none.
        HigherLevel = "higher_level",
        /// The chosen Level is at or below the held file's.
        SameLevel = "same_level",
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct UpgradeThreshold {
    pub films: i64,
    pub shows: i64,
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
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
    pub read_at: Option<String>,
    /// Its newest record kept, or when reading began, RFC 3339; absent until a poll reaches it.
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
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

/// One shadow choice of Bowerbird's, from its `title.shadow_matched`, or what Compare's own
/// search for their grab would have taken.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct BowerbirdLine {
    pub release: String,
    /// `Level 1, 2160p`; absent when no step of the job judged it.
    pub level: Option<String>,
    /// What its name reads to: `WEB-DL 2160p`.
    pub quality: String,
    /// The HDR its name reads to; absent when it reads none.
    pub hdr: Option<Hdr>,
    pub tracker_id: Option<TrackerId>,
    /// RFC 3339.
    #[schemars(with = "bowerbird_core::Timestamp")]
    pub at: String,
    /// Absent for a search's.
    pub job_id: Option<JobId>,
    /// Read off the comparison in `compared` that covers the part. Absent when a held file
    /// has no such comparison, when the row's episodes differ in it, and for a search's.
    pub kind: Option<ChoiceKind>,
    /// Against each file held, from the job's `rule chain` step, the held level among its
    /// facts; empty when none judged it or it replaces nothing.
    pub compared: Vec<Comparison>,
    /// Its own facts, held against a file or not.
    pub facts: Option<Facts>,
    /// What set it above the next best; absent when a feed's release took an earlier choice's
    /// place.
    pub why: Option<ChosenWhy>,
    /// The release's size; absent when the tracker did not say.
    pub bytes: Option<u64>,
    /// Their latest grab as the same job or search judged it; only on the latest choice, when
    /// the two names differ.
    #[serde(skip)]
    theirs: Option<JudgedTheirs>,
}

/// Their Release, judged in the same Job or search as Bowerbird's choice.
#[derive(Debug, Clone, PartialEq)]
struct JudgedTheirs {
    /// Why it was ruled out. None when it passed, and when only a held file stood in its way:
    /// then the scores tell.
    ruled_out: Option<String>,
    /// RFC 3339.
    judged_at: String,
    /// None when it meets no Level.
    facts: Option<Facts>,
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
    /// Their quality's name, e.g. `WEBDL-1080p`.
    pub quality: Option<String>,
    /// The HDR its name reads to, by Bowerbird's parser; absent when it reads none.
    pub hdr: Option<Hdr>,
    /// Their indexer's name.
    pub indexer: Option<String>,
    /// What found a grab's release; absent when they did not say.
    pub grabbed_from: Option<GrabbedFrom>,
    /// The custom format score their history gives a grab or an import.
    pub score: Option<i64>,
    /// A grab's release size, or the file imported or deleted.
    pub bytes: Option<u64>,
    /// RFC 3339.
    #[schemars(with = "bowerbird_core::Timestamp")]
    pub at: String,
    /// Compare's search for this grab saw their release on Bowerbird's trackers; absent
    /// when it did not search, or no tracker answered.
    pub seen: Option<bool>,
    /// The site's links (`guid`, info URL) a feed reject is matched by.
    #[serde(skip)]
    links: Vec<LinkHash>,
    /// Joins a grab to the files it imported.
    #[serde(skip)]
    download_id: Option<String>,
    #[serde(skip)]
    numbers: NamedNumbers,
}

/// The season and episode numbers a Release name carries; none for a film.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct NamedNumbers {
    seasons: Vec<u32>,
    numbers: Vec<u32>,
}

/// What [`NamedNumbers::read`] gives.
type NameRead = (Option<String>, NamedNumbers, Quality);

/// Each Release name read, for the next call: a week's names are mostly the same ones, and
/// reading them is half of a call. Emptied at [`MOST_NAMES`].
#[derive(Debug, Clone, Default)]
pub(crate) struct NameReads(Arc<Mutex<HashMap<(Kind, String), NameRead>>>);

const MOST_NAMES: usize = 10_000;

impl NameReads {
    fn read(&self, kind: Kind, release: &str) -> NameRead {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.len() >= MOST_NAMES {
            kept.clear();
        }
        kept.entry((kind, release.to_owned()))
            .or_insert_with(|| NamedNumbers::read(kind, release))
            .clone()
    }
}

impl NamedNumbers {
    /// `named`, the numbers `named_differs` reads, and the quality the name reads to.
    fn read(kind: Kind, release: &str) -> (Option<String>, Self, Quality) {
        let parsed = bowerbird_profiles::parser::for_kind(kind).parse(release);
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
        (named, numbers, parsed.quality)
    }

    /// The name gives a season and none of the row's `episodes`. An Absolute number or an air
    /// date is never judged: a row knows only season and episode.
    fn differs(&self, episodes: &[(u32, u32)]) -> bool {
        let covered = (episodes.iter()).any(|(season, number)| {
            self.seasons.contains(season)
                && (self.numbers.is_empty() || self.numbers.contains(number))
        });
        !episodes.is_empty() && !self.seasons.is_empty() && !covered
    }
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CompareRow {
    /// Bowerbird's title; absent when it has none with these ids.
    pub title_id: Option<TitleId>,
    /// Bowerbird's name for it; absent when it has no title.
    pub name: Option<String>,
    pub year: Option<u16>,
    /// The episodes it covers, `S02E01–E03, S02E05`; absent for a film.
    pub parts: Option<String>,
    /// The film's or first episode's ids; absent for a title Bowerbird has no such ids for.
    pub ids: Option<ComparedPart>,
    pub outcome: CompareOutcome,
    /// What Sonarr or Radarr did and why.
    pub theirs: TheirCell,
    /// What Bowerbird did and why.
    pub bowerbird: BowerbirdCell,
    /// The file held, by the judging that scored the sides; the mean over the row's episodes,
    /// and absent unless each held one. No `full_season` points, as on both sides.
    pub your_file: Option<Facts>,
}

/// The film or show a row is about.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum OfTitle {
    Film(u64),
    Show(u64),
    /// With no id both sides hold, Bowerbird's own.
    Own(Option<TitleId>),
}

impl CompareRow {
    fn of_title(&self) -> OfTitle {
        match self.ids {
            Some(ComparedPart::Film { tmdb_id }) => OfTitle::Film(tmdb_id),
            Some(ComparedPart::Episode { tvdb_id, .. }) => OfTitle::Show(tvdb_id),
            None => OfTitle::Own(self.title_id.clone()),
        }
    }
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TheirCell {
    /// Their records, oldest first.
    pub lines: Vec<TheirLine>,
    /// Their latest grab's as Bowerbird judges it; absent when it meets no level.
    pub facts: Option<Facts>,
    /// Why that grab has no score, as `ruled_out` says it; absent with one, and with no profile.
    pub not_scored: Option<String>,
    /// Why they chose nothing; only when Bowerbird chose and they grabbed nothing.
    pub nothing: Option<TheirNothing>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct BowerbirdCell {
    /// Its shadow choices, oldest first.
    pub lines: Vec<BowerbirdLine>,
    /// Its latest choice's.
    pub facts: Option<Facts>,
    /// Why that choice has no score, as for theirs. One kept by its name alone has no size.
    pub not_scored: Option<String>,
    /// Why it did not choose their latest release; absent when it did, when they grabbed
    /// nothing, and when it judged theirs beside its choice and ranked it lower.
    pub nothing: Option<BowerbirdNothing>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CompareListOutput {
    /// Points apart from which two scores differ.
    pub upgrade_threshold: UpgradeThreshold,
    pub counts: CompareCounts,
    /// Warnings not dismissed now.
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
    pub(crate) order_of: TrackerOrderOf,
    pub(crate) names: NameReads,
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
        _: CallContext,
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
        let (profiles, chain) = (self.explain.profiles(), self.explain.settings());
        let (store_profiles, store_languages) = (profiles.clone(), chain.languages.clone());
        let order_of = self.order_of.clone();
        let names = self.names.clone();
        let (found, warnings, reads) = self
            .store
            .read(move |connection| {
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
                    (&store_profiles, &order_of),
                    &store_languages,
                    since,
                    &sources,
                    &names,
                )?;
                let warnings: u32 = connection.query_row(
                    &format!(
                        "SELECT count(*) FROM warning WHERE NOT {}",
                        bowerbird_titles::warning::IS_DISMISSED
                    ),
                    [],
                    |row| row.get(0),
                )?;
                Ok((found, warnings, reads))
            })
            .await?;
        // Parses and judges what no Job judged: CPU work, off the store.
        let profiles = profiles.clone();
        let (_, scoring) = profiles.saved();
        let upgrade_threshold = UpgradeThreshold {
            films: scoring.upgrade_threshold(Kind::Film),
            shows: scoring.upgrade_threshold(Kind::Show),
        };
        let found = bowerbird_core::blocking(move || score_rows(&profiles, &chain, found)).await?;
        let (mut titles, mut differed) = (HashSet::new(), HashSet::new());
        for row in &found {
            titles.insert(row.of_title());
            if row.outcome == CompareOutcome::Differed {
                differed.insert(row.of_title());
            }
        }
        let count = |titles: usize| u32::try_from(titles).unwrap_or(u32::MAX);
        let counts = CompareCounts {
            matched: count(titles.len() - differed.len()),
            differed: count(differed.len()),
        };
        let rows: Vec<_> = found
            .into_iter()
            .filter(|row| match input.outcome {
                None => true,
                Some(CompareOutcome::Differed) => row.outcome == CompareOutcome::Differed,
                Some(CompareOutcome::Matched) => !differed.contains(&row.of_title()),
            })
            .collect();
        let total = u32::try_from(rows.len()).unwrap_or(u32::MAX);
        let start = usize::try_from(input.offset.get()).unwrap_or(usize::MAX);
        let limit = usize::try_from(input.limit.get()).unwrap_or(usize::MAX);
        let items = rows.into_iter().skip(start).take(limit).collect();
        Ok(CompareListOutput {
            upgrade_threshold,
            counts,
            warnings,
            connected,
            reads,
            page: Page::new(items, total, input.offset),
        })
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

    /// The episode's season and number.
    fn number(&self) -> Option<(u32, u32)> {
        match *self {
            Self::Episode { season, number, .. } => Some((season, number)),
            Self::Film(_) | Self::Part(_) => None,
        }
    }

    fn show(&self) -> Option<u64> {
        match self {
            Self::Episode { tvdb_id, .. } => Some(*tvdb_id),
            Self::Film(_) | Self::Part(_) => None,
        }
    }

    fn same_show(&self, other: &Self) -> bool {
        matches!(
            (self, other),
            (Self::Episode { tvdb_id: a, .. }, Self::Episode { tvdb_id: b, .. }) if a == b
        )
    }

    /// Its Part of the Title, when that lists it.
    fn part_in<'a>(&self, parts: &'a Parts, title_id: &TitleId) -> Option<&'a Wanted> {
        let episode = match *self {
            Self::Film(_) => None,
            Self::Episode { season, number, .. } => Some((season, number)),
            Self::Part(_) => return None,
        };
        parts.get(&(title_id.clone(), episode))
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
    bowerbird: Vec<(i64, BowerbirdLine)>,
    theirs: Vec<(i64, TheirLine)>,
    /// From a choice's Event, for a Title found by no id.
    title: Option<Title>,
    /// Compare's searches for their grabs, by the grab's time.
    searched: Vec<(i64, CompareSearch)>,
    /// Each record of theirs, by its time.
    records: Vec<(i64, (ImportSource, i64))>,
}

impl Joined {
    /// The source that holds its Kind.
    fn source(&self, key: &Key) -> Option<ImportSource> {
        match key.ids() {
            Some(part) => Some(their_nothing::source_of(&part)),
            None => (self.title.as_ref()).map(|title| match title.kind {
                Kind::Film => ImportSource::Radarr,
                Kind::Show => ImportSource::Sonarr,
            }),
        }
    }

    fn choices(&self) -> impl Iterator<Item = (i64, &str)> {
        self.bowerbird
            .iter()
            .map(|(at, line)| (*at, line.release.as_str()))
    }

    fn grabs(&self) -> impl Iterator<Item = (i64, &TheirLine)> {
        (self.theirs.iter())
            .filter(|(_, line)| line.event == RecordKind::Grabbed)
            .map(|(at, line)| (*at, line))
    }

    /// The size of the file `grab` imported for this key: their latest import of its
    /// download.
    fn imported(&self, grab: &TheirLine) -> Option<u64> {
        let download_id = grab.download_id.as_ref()?;
        (self.theirs.iter())
            .filter(|(_, line)| {
                line.event == RecordKind::Imported && line.download_id.as_ref() == Some(download_id)
            })
            .max_by_key(|(at, _)| *at)
            .and_then(|(_, line)| line.bytes)
    }

    fn latest_choice(&self) -> Option<&BowerbirdLine> {
        (self.bowerbird.iter())
            .max_by_key(|(at, _)| *at)
            .map(|(_, line)| line)
    }

    fn latest_grab(&self) -> Option<(i64, &TheirLine)> {
        self.grabs().max_by_key(|(at, _)| *at)
    }

    /// The latest choices of both sides are one Release, by name.
    fn same_release(&self) -> bool {
        (self.latest_choice().zip(self.latest_grab()))
            .is_some_and(|(ours, (_, theirs))| same_name(&ours.release, &theirs.release))
    }

    /// Bowerbird did not take their latest grab, and says nothing of it beside its choice.
    fn passed_over(&self) -> bool {
        self.latest_grab().is_some()
            && !self.same_release()
            && (self.latest_choice()).is_none_or(|line| line.theirs.is_none())
    }

    /// The cause a search for their latest grab gives when it would have taken nothing;
    /// none when no Tracker answered it.
    fn searched_none(&self) -> Option<BowerbirdNothing> {
        let (_, search) = self.searched.iter().max_by_key(|(at, _)| *at)?;
        if search.took.is_some() {
            return None;
        }
        match search.seen? {
            // Every Tracker answered.
            false => Some(BowerbirdNothing::NotSeen {
                verdict: None,
                failed: Vec::new(),
            }),
            true if (search.their_ruled_out.as_deref()).is_some_and(RuledOut::is_not_upgrade) => {
                Some(BowerbirdNothing::SameAsTheirFile { job_id: None })
            }
            true => Some(BowerbirdNothing::RuledOut {
                by: RuledOutBy::Search,
                judged_at: date::timestamp(search.at),
                reason: search.ruled_out(),
                beaten_by: None,
            }),
        }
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

    /// Adds `other`'s lines, each once: a season pack is one line on every episode. Bowerbird's
    /// are [`same_choices`], and one that fills an episode and betters another has no one kind.
    fn fold(&mut self, other: Self) {
        for ((_, line), (_, folded)) in self.bowerbird.iter_mut().zip(other.bowerbird) {
            if line.kind != folded.kind {
                line.kind = None;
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
        self.theirs.sort_by_key(|(at, _)| *at);
    }

    /// Names each import by the Release of the grab it came from: a pack's episode is imported
    /// under its file's name, and the row is about the Release.
    fn name_imports(&mut self) {
        let grabbed: HashMap<String, String> = (self.grabs())
            .filter_map(|(_, grab)| Some((grab.download_id.clone()?, grab.release.clone())))
            .collect();
        for (_, line) in &mut self.theirs {
            if line.event == RecordKind::Imported
                && let Some(release) = (line.download_id.as_ref()).and_then(|id| grabbed.get(id))
            {
                line.release.clone_from(release);
            }
        }
    }

    /// The names of the Releases each side chose, [`comparable`]: what folding compares.
    fn names(&self) -> (Vec<String>, Vec<String>) {
        let names = |lines: &mut dyn Iterator<Item = &str>| {
            let mut names: Vec<String> = lines.map(comparable).collect();
            names.sort();
            names.dedup();
            names
        };
        (
            names(&mut self.bowerbird.iter().map(|(_, line)| line.release.as_str())),
            names(&mut self.grabs().map(|(_, line)| line.release.as_str())),
        )
    }
}

/// Each source writes one Release's dots, spaces and case its own way.
fn same_name(a: &str, b: &str) -> bool {
    comparable(a) == comparable(b)
}

/// Their indexer is Bowerbird's Tracker when one name holds the other, in letters and
/// digits, case aside, before any bracket: Prowlarr calls a site `Site (Prowlarr)`. A name
/// that leaves nothing is unknown, so never differs.
fn same_tracker(ours: &TrackerId, theirs: &str) -> bool {
    let (ours, theirs) = (plain_name(ours.as_str()), plain_name(theirs));
    ours.is_empty() || theirs.is_empty() || ours.contains(&theirs) || theirs.contains(&ours)
}

fn plain_name(name: &str) -> String {
    let name = name.split('(').next().unwrap_or(name);
    (name.chars())
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// The one of `ours` that is their indexer, by [`same_tracker`]: the very name first. None when
/// several are, or a name leaves nothing to tell by.
pub(crate) fn tracker_named<'a>(
    ours: impl Iterator<Item = &'a TrackerId>,
    theirs: &str,
) -> Option<&'a TrackerId> {
    let their_name = plain_name(theirs);
    if their_name.is_empty() {
        return None;
    }
    let same: Vec<&TrackerId> = ours
        .filter(|id| !plain_name(id.as_str()).is_empty() && same_tracker(id, theirs))
        .collect();
    let exact = (same.iter()).find(|id| plain_name(id.as_str()) == their_name);
    match (exact, same.as_slice()) {
        (Some(id), _) | (None, [id]) => Some(id),
        _ => None,
    }
}

/// Every row whose film or episode either side chose since `since`, newest first, from
/// the records of `sources`.
fn compare(
    connection: &Connection,
    profiles: (&Profiles, &TrackerOrderOf),
    languages: &[LanguagePoints],
    since: i64,
    sources: &[ImportSource],
    names: &NameReads,
) -> Result<Vec<Unscored>, StoreError> {
    let from = date::timestamp(since - LOOKBACK);
    let mut compared_from: HashMap<ImportSource, i64> = HashMap::new();
    for source in sources {
        if let Some(from) = compare_record::compared_from(connection, *source)? {
            compared_from.insert(*source, from);
        }
    }
    let mut joined: BTreeMap<Key, Joined> = BTreeMap::new();
    let choices = shadow_choices(connection, &from)?;
    let chose: Vec<(&JobId, &str)> = (choices.iter())
        .filter_map(|(_, event)| match event {
            Event::TitleShadowMatched {
                job_id,
                release_name,
                ..
            } => Some((job_id, release_name.as_str())),
            _ => None,
        })
        .collect();
    let job_ids: Vec<&JobId> = chose.iter().map(|(job_id, _)| *job_id).collect();
    let job_ids = serde_json::to_string(&job_ids)?;
    let chosen = chosen_steps(connection, &chose)?;
    let why_chosen = why_chosen(connection, &chose)?;
    let gone = withdrawn(connection, &job_ids)?;
    let held_by_job = held_parts(connection, &job_ids)?;
    let mut was_on_disk = WasOnDisk::prepare(connection)?;
    // A kept search that took a Release one of our Jobs chose follows that Job instead.
    let mut chosen_by_us: HashSet<(Key, String)> = HashSet::new();
    for (at, event) in choices {
        let Event::TitleShadowMatched {
            job_id,
            title,
            parts,
            release_name,
            tracker_id,
            level_name,
            size,
            ..
        } = event
        else {
            continue;
        };
        let step = chosen.get(&(job_id.clone(), release_name.clone()));
        let taken = !gone.contains(&(job_id.clone(), release_name.clone()));
        let (_, _, read) = names.read(title.kind, &release_name);
        let held = held_by_job.get(&job_id);
        for part in parts {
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
            chosen_by_us.insert((key.clone(), comparable(&release_name)));
            if !taken || held.is_some_and(|held| !held.contains(&part.id)) {
                continue;
            }
            let compared = step.map_or(&[][..], |step| &step.compared);
            let kind = replacing(&mut was_on_disk, &part, at, compared)?;
            let entry = joined.entry(key).or_default();
            entry.title.get_or_insert_with(|| title.clone());
            entry.bowerbird.push((
                at,
                BowerbirdLine {
                    release: release_name.clone(),
                    level: (step.and_then(|step| step.level_name.clone()))
                        .or_else(|| level_name.clone()),
                    quality: bowerbird_core::words::quality_lead(&read),
                    hdr: read.hdr,
                    tracker_id: Some(tracker_id.clone()),
                    at: date::timestamp(at),
                    job_id: Some(job_id.clone()),
                    kind,
                    compared: compared.to_vec(),
                    facts: step.and_then(|step| step.facts.clone()),
                    why: (why_chosen.get(&(job_id.clone(), release_name.clone()))).cloned(),
                    bytes: size,
                    theirs: None,
                },
            ));
        }
    }
    let searches = compare_search::kept(connection, &from)?;
    for (source, id, record) in their_records(connection, &from, sources)? {
        if (compared_from.get(&source)).is_none_or(|from| record.at < *from) {
            continue;
        }
        let kind = match record.part {
            ComparedPart::Episode { .. } => Kind::Show,
            ComparedPart::Film { .. } => Kind::Film,
        };
        let (named, numbers, read) = names.read(kind, &record.release_name);
        let key = Key::of(&record.part);
        let search = searches.get(&(source, id));
        let entry = joined.entry(key.clone()).or_default();
        if let Some(search) = search {
            let took = (search.took.as_ref())
                .filter(|took| !chosen_by_us.contains(&(key.clone(), comparable(took))));
            if let Some(took) = took {
                let (_, _, took_read) = names.read(kind, took);
                let taken = search.taken.as_ref();
                entry.bowerbird.push((
                    search.at,
                    BowerbirdLine {
                        release: took.clone(),
                        level: taken.and_then(|taken| taken.level_name.clone()),
                        quality: bowerbird_core::words::quality_lead(&took_read),
                        hdr: took_read.hdr,
                        tracker_id: taken.map(|taken| taken.tracker_id.clone()),
                        at: date::timestamp(search.at),
                        job_id: None,
                        kind: None,
                        compared: taken
                            .map(|taken| taken.compared.clone())
                            .unwrap_or_default(),
                        facts: taken.and_then(|taken| taken.facts.clone()),
                        why: taken.and_then(|taken| taken.why.clone()),
                        bytes: taken.and_then(|taken| taken.bytes),
                        theirs: None,
                    },
                ));
            }
            entry.searched.push((record.at, search.clone()));
        }
        entry.records.push((record.at, (source, id)));
        entry.theirs.push((
            record.at,
            TheirLine {
                source,
                event: record.kind,
                release: record.release_name,
                named,
                named_differs: false,
                quality: record.quality,
                hdr: read.hdr,
                indexer: record.indexer,
                grabbed_from: record.grabbed_from,
                score: record.score,
                bytes: record.bytes,
                at: date::timestamp(record.at),
                seen: search.and_then(|search| search.seen),
                links: [record.guid, record.info_url]
                    .into_iter()
                    .flatten()
                    .collect(),
                download_id: record.download_id,
                numbers,
            },
        ));
    }
    joined.retain(|key, entry| {
        let waits = (entry.source(key))
            .is_some_and(|of| sources.contains(&of) && !compared_from.contains_key(&of));
        !waits && entry.chose_since(since)
    });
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
        entry.bowerbird.sort_by_key(|(at, _)| *at);
        entry.theirs.sort_by_key(|(at, _)| *at);
        entry.name_imports();
    }
    let episodes_of = episodes_of(&joined);
    leave_out_unsearched(connection, &mut joined)?;
    judge_theirs(connection, &mut joined)?;
    let title_ids: BTreeSet<&TitleId> = (joined.values())
        .filter_map(|entry| entry.title.as_ref().map(|title| &title.id))
        .collect();
    let parts = parts(connection, &serde_json::to_string(&title_ids)?)?;
    let missed: Vec<(&Key, &Joined)> = (joined.iter())
        .filter(|(_, entry)| entry.passed_over())
        .collect();
    let mut why = why_nothing(connection, profiles, languages, &parts, &missed)?;
    choosing_until_searched(connection, profiles.0, &missed, &mut why)?;
    // A search that would have taken nothing says why itself. A row already Not seen keeps
    // its verdict.
    for (key, entry) in &missed {
        let Some(cause) = entry.searched_none() else {
            continue;
        };
        let known = why.entry((*key).clone()).or_default();
        if !matches!(cause, BowerbirdNothing::NotSeen { .. })
            || !matches!(known.why, Some(WhyNothing::Unseen(_)))
        {
            known.why = Some(WhyNothing::Known(Box::new(cause)));
        }
    }
    // A show's episodes whose sides name the same Releases fold into one row, following each other
    // or not.
    let mut groups: Vec<Group> = Vec::new();
    for (key, entry) in joined {
        let Passed {
            mut why,
            mut theirs,
            mut file,
            on_disk,
        } = why.remove(&key).unwrap_or_default();
        let mut ours = None;
        if let Some(line) = entry.latest_choice() {
            let (season, number) = key.number().unzip();
            let compared = line.compared.iter().find(|c| c.covers(season, number));
            file = compared.map(|compared| compared.held.clone());
            ours = (line.facts.clone()).or_else(|| compared.map(|c| c.release.clone()));
            if entry.same_release() {
                theirs = ours.clone();
            } else if let Some(judged) = &line.theirs {
                theirs = judged.facts.clone();
                why = judged.ruled_out.clone().map(|reason| {
                    WhyNothing::Known(Box::new(BowerbirdNothing::RuledOut {
                        by: (line.job_id.clone())
                            .map_or(RuledOutBy::Search, |job_id| RuledOutBy::Job { job_id }),
                        judged_at: judged.judged_at.clone(),
                        reason: Some(reason),
                        beaten_by: Some(line.release.clone()),
                    }))
                });
            }
        }
        let their_nothing = match key.ids() {
            _ if entry.latest_grab().is_some() => None,
            Some(part) if sources.contains(&their_nothing::source_of(&part)) => {
                Some(their_nothing::of(connection, &part)?)
            }
            // No ids both sides hold: nothing of theirs joins it.
            None if !sources.is_empty() => Some(TheirNothing::NotRead),
            _ => Some(TheirNothing::NotConnected),
        };
        let names = entry.names();
        let imported = entry
            .latest_grab()
            .and_then(|(_, grab)| entry.imported(grab));
        let minutes = (entry.title.as_ref())
            .and_then(|title| key.part_in(&parts, &title.id))
            .and_then(|part| part.running_minutes);
        // `joined` is in the order of its keys, so a show's groups stand together.
        let same = (groups.iter_mut().rev())
            .take_while(|group| group.first.same_show(&key))
            .find(|group| {
                group.names == names
                    && group.why == why
                    && same_choices(&group.joined.bowerbird, &entry.bowerbird)
            });
        if let Some(group) = same {
            group.imported = (group.imported.zip(imported)).map(|(a, b)| a.saturating_add(b));
            group.their_nothing.push(their_nothing);
            group.minutes.push(minutes);
            group.files.push(file);
            group.numbers.extend(key.number());
            group.joined.fold(entry);
            continue;
        }
        groups.push(Group {
            numbers: key.number().into_iter().collect(),
            first: key,
            names,
            why,
            their_nothing: vec![their_nothing],
            minutes: vec![minutes],
            ours,
            theirs,
            files: vec![file],
            on_disk,
            imported,
            joined: entry,
        });
    }
    groups.sort_by_key(|group| std::cmp::Reverse(group.joined.latest()));
    // Read once per Title, not per row: `same_named` scans every Title of the Kind.
    let mut same_named: HashMap<TitleId, Arc<[Title]>> = HashMap::new();
    let mut measures = Measures {
        episodes_of,
        parts: &parts,
        of_title: HashMap::new(),
    };
    let mut rows = Vec::with_capacity(groups.len());
    for group in groups {
        let same = match (&group.why, &group.joined.title) {
            (Some(WhyNothing::Unseen(_) | WhyNothing::Feed(_)), Some(title)) => {
                match same_named.entry(title.id.clone()) {
                    Entry::Occupied(kept) => kept.get().clone(),
                    Entry::Vacant(slot) => slot
                        .insert(want::same_named(connection, title)?.into())
                        .clone(),
                }
            }
            _ => Arc::from([]),
        };
        rows.push(group.unscored(same, |name, held| measures.over(connection, name, held))?);
    }
    Ok(rows)
}

/// The episodes each Release is on, by show and [`comparable`] name.
type EpisodesOf = HashMap<(u64, String), Vec<(u32, u32)>>;

fn episodes_of(joined: &BTreeMap<Key, Joined>) -> EpisodesOf {
    let mut counts = EpisodesOf::new();
    for (key, entry) in joined {
        let Some((show, number)) = key.show().zip(key.number()) else {
            continue;
        };
        let (mut names, theirs) = entry.names();
        names.extend(theirs);
        names.sort();
        names.dedup();
        for name in names {
            counts.entry((show, name)).or_default().push(number);
        }
    }
    counts
}

/// What a Release known by its name is measured over: the Parts Decide measures it over, though
/// its row holds fewer of them.
struct Measures<'a> {
    episodes_of: EpisodesOf,
    parts: &'a Parts,
    of_title: HashMap<TitleId, ReleaseMeasure>,
}

impl Measures<'_> {
    /// How many Parts, and their running time together; `row`'s own for a film.
    fn over(
        &mut self,
        connection: &Connection,
        name: &str,
        row: &RowParts,
    ) -> Result<(usize, Running), StoreError> {
        let own = (row.minutes.len(), row.running());
        let (Some(show), Some(title)) = (row.show, row.title) else {
            return Ok(own);
        };
        let Some(episodes) = self.episodes_of.get(&(show, comparable(name))) else {
            return Ok(own);
        };
        let held: Vec<PartId> = (episodes.iter())
            .filter_map(|number| self.parts.get(&(title.id.clone(), Some(*number))))
            .map(|part| part.part_id.clone())
            .collect();
        // The Title lists none of them.
        if held.is_empty() {
            let running = Running::assumed_for(row.kind, episodes.len());
            return Ok((episodes.len(), running));
        }
        let measure = match self.of_title.entry(title.id.clone()) {
            Entry::Occupied(read) => read.into_mut(),
            Entry::Vacant(slot) => slot.insert(ReleaseMeasure::read(connection, &title.id)?),
        };
        Ok(measure.of(name, &held))
    }
}

/// A row's Parts, as its Releases are measured over them.
struct RowParts<'a> {
    kind: Kind,
    show: Option<u64>,
    title: Option<&'a Title>,
    /// Each Part's running time.
    minutes: &'a [Option<u32>],
}

impl RowParts<'_> {
    fn running(&self) -> Running {
        Running::of(self.kind, self.minutes.iter().copied())
    }
}

/// The reason of a Feed reject whose Tracker's `search_for` leaves the Title out.
const NOT_USED_FOR: &str = "Tracker not used for it";

/// The reason of a Feed reject naming an episode the source did not list at the poll.
const NOT_LISTED_THEN: &str = "Source did not list it";

/// The reason of a Feed reject for a Title whose Media path was not loaded at the poll.
const NOT_LOADED_THEN: &str = "Media path not loaded";

/// One row before it is served: one film, or a show's episodes.
struct Group {
    first: Key,
    /// Each episode's season and number, the first one's among them; none for a film.
    numbers: Vec<(u32, u32)>,
    names: (Vec<String>, Vec<String>),
    why: Option<WhyNothing>,
    /// Each Part's.
    their_nothing: Vec<Option<TheirNothing>>,
    /// Each Part's running time.
    minutes: Vec<Option<u32>>,
    ours: Option<Facts>,
    theirs: Option<Facts>,
    /// Each Part's file.
    files: Vec<Option<Facts>>,
    /// The first Part's file at their grab, to judge a Release no Job judged against.
    on_disk: Option<OnDisk>,
    /// What their latest grab imported, summed; unknown when any Part's is.
    imported: Option<u64>,
    joined: Joined,
}

/// A row, and the Releases on it that nothing kept a score of.
struct Unscored {
    row: CompareRow,
    title: Option<Title>,
    /// As Decide reads them (`want::same_named`); only where a verdict is asked.
    same_named: Arc<[Title]>,
    ours: Option<Named>,
    theirs: Option<Named>,
    on_disk: Option<OnDisk>,
    /// What their name numbers when that is none of the row's episodes.
    other_part: Option<String>,
    /// Both sides' latest choices have one name.
    same_release: bool,
    kind: Kind,
    ask: Ask,
}

/// A Release known by its name, and the running time its size is for.
struct Named {
    release: ReleaseInput,
    running: Running,
}

/// What judging their Release answers besides its score.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    Nothing,
    /// Why a Feed's Release was ruled out.
    Reason,
    /// The verdict of a Not seen row.
    Verdict,
}

/// A Release known by its name and size alone, over so many Parts.
fn named_release(name: &str, bytes: Option<u64>, (parts, running): (usize, Running)) -> Named {
    Named {
        release: ReleaseInput {
            name: name.to_owned(),
            bytes,
            seeders: None,
            part_count: Some(u32::try_from(parts).unwrap_or(u32::MAX)),
            // Their history names no Category of ours.
            category_language: None,
            added_dub: None,
            published_at: None,
            ids: Default::default(),
            category: None,
        },
        running,
    }
}

impl Group {
    fn unscored(
        self,
        same_named: Arc<[Title]>,
        mut over: impl FnMut(&str, &RowParts) -> Result<(usize, Running), StoreError>,
    ) -> Result<Unscored, StoreError> {
        let kind = match self.joined.source(&self.first) {
            Some(ImportSource::Sonarr) => Kind::Show,
            Some(ImportSource::Radarr) | None => Kind::Film,
        };
        let title = self.joined.title.clone();
        let row_parts = RowParts {
            kind,
            show: self.first.show(),
            title: title.as_ref(),
            minutes: &self.minutes,
        };
        let ours = (self.joined.latest_choice())
            .filter(|_| self.ours.is_none())
            .map(|line| {
                let over = over(&line.release, &row_parts)?;
                Ok::<_, StoreError>(named_release(&line.release, line.bytes, over))
            })
            .transpose()?;
        let mut ask = Ask::Nothing;
        let mut theirs = (self.joined.latest_grab())
            .filter(|_| self.theirs.is_none())
            .map(|(_, grab)| {
                Ok::<_, StoreError>(match grab.bytes {
                    Some(bytes) => {
                        let over = over(&grab.release, &row_parts)?;
                        named_release(&grab.release, Some(bytes), over)
                    }
                    // Its size is what it imported on this row.
                    None => {
                        let over = (self.minutes.len(), row_parts.running());
                        named_release(&grab.release, self.imported, over)
                    }
                })
            })
            .transpose()?;
        let same_release = self.joined.same_release();
        let their_lines: Vec<TheirLine> = (self.joined.theirs.into_iter())
            .map(|(_, line)| TheirLine {
                named_differs: line.numbers.differs(&self.numbers),
                ..line
            })
            .collect();
        let other_part = (their_lines.iter().rev())
            .find(|line| line.event == RecordKind::Grabbed)
            .filter(|line| line.named_differs)
            .and_then(|line| line.named.clone());
        let feed_over = match (&self.why, &theirs) {
            (Some(WhyNothing::Feed(_)), Some(theirs)) => {
                Some(over(&theirs.release.name, &row_parts)?)
            }
            _ => None,
        };
        let nothing = self.why.map(|why| match why {
            WhyNothing::Known(cause) => *cause,
            WhyNothing::Unseen(failed) => {
                ask = Ask::Verdict;
                BowerbirdNothing::NotSeen {
                    verdict: None,
                    failed,
                }
            }
            WhyNothing::Feed(reject) => {
                // Passed over first: such a Release was never judged.
                let then = if reject.passed_over {
                    Some(NOT_USED_FOR)
                } else if reject.not_loaded {
                    Some(NOT_LOADED_THEN)
                } else if reject.not_listed {
                    Some(NOT_LISTED_THEN)
                } else {
                    ask = Ask::Reason;
                    None
                };
                if let Some(over) = feed_over {
                    let named = named_release(&reject.name, reject.bytes, over);
                    theirs = Some(Named {
                        release: ReleaseInput {
                            seeders: reject.seeders,
                            category_language: reject.category_language,
                            added_dub: reject.added_dub,
                            ids: reject.ids.clone(),
                            ..named.release
                        },
                        ..named
                    });
                }
                let seen_at = date::timestamp(reject.seen_at);
                BowerbirdNothing::RuledOut {
                    judged_at: match then {
                        Some(_) => seen_at.clone(),
                        None => date::timestamp(date::now_seconds()),
                    },
                    by: RuledOutBy::Feed {
                        tracker_id: reject.tracker_id,
                        seen_at,
                    },
                    reason: then.map(str::to_owned),
                    beaten_by: None,
                }
            }
        });
        let row = CompareRow {
            title_id: title.as_ref().map(|title| title.id.clone()),
            name: title.as_ref().map(|title| title.name.clone()),
            year: title.as_ref().and_then(|title| title.year),
            parts: episode_runs(self.numbers),
            ids: self.first.ids(),
            // `score_rows` sets it.
            outcome: CompareOutcome::Differed,
            theirs: TheirCell {
                lines: their_lines,
                facts: self.theirs,
                not_scored: None,
                nothing: most(&self.their_nothing).flatten(),
            },
            bowerbird: BowerbirdCell {
                lines: (self.joined.bowerbird.into_iter())
                    .map(|(_, line)| line)
                    .collect(),
                facts: self.ours,
                not_scored: None,
                nothing,
            },
            your_file: mean(self.files),
        };
        Ok(Unscored {
            row,
            title,
            same_named,
            ours,
            theirs,
            on_disk: self.on_disk,
            other_part,
            same_release,
            kind,
            ask,
        })
    }
}

/// The one most of a row's Parts have, the earliest of equals.
fn most<T: PartialEq + Clone>(of: &[T]) -> Option<T> {
    let having = |one: &T| of.iter().filter(|other| *other == one).count();
    (of.iter().rev()).max_by_key(|one| having(one)).cloned()
}

/// One file's facts for a row's several: the mean score and size, and the Level most have. None
/// unless every Part held one.
fn mean(files: Vec<Option<Facts>>) -> Option<Facts> {
    let files: Vec<Facts> = files.into_iter().collect::<Option<_>>()?;
    let mut mean = files.first()?.clone();
    if files.len() == 1 {
        return Some(mean);
    }
    let count = i64::try_from(files.len()).unwrap_or(i64::MAX);
    let having = |level: Option<usize>| files.iter().filter(|file| file.level == level).count();
    mean.level = (files.iter())
        .map(|file| file.level)
        .max_by_key(|level| (having(*level), std::cmp::Reverse(*level)))?;
    let sizes: Option<Vec<u64>> = files.iter().map(|file| file.bytes_per_hour).collect();
    mean.bytes_per_hour = sizes.map(|sizes| sizes.iter().sum::<u64>() / sizes.len() as u64);
    mean.bytes_per_hour_up_to = None;
    mean.incomplete = files.iter().any(|file| file.incomplete);
    let scores: Option<Vec<&Score>> = files.iter().map(|file| file.score.as_ref()).collect();
    mean.score = scores.map(|scores| {
        let mut parts: Vec<ScorePart> = Vec::new();
        for part in scores.iter().flat_map(|score| &score.parts) {
            let same = (parts.iter_mut())
                .find(|kept| kept.point == part.point && kept.language == part.language);
            match same {
                Some(kept) => kept.points += part.points,
                None => parts.push(part.clone()),
            }
        }
        for part in &mut parts {
            part.points /= count;
        }
        let total = scores.iter().map(|score| score.total).sum::<i64>() / count;
        Score { total, parts }
    });
    Some(mean)
}

/// The same choices but for their kind: a pack fills one episode and betters another.
fn same_choices(a: &[(i64, BowerbirdLine)], b: &[(i64, BowerbirdLine)]) -> bool {
    let kindless = |line: &BowerbirdLine| BowerbirdLine {
        kind: None,
        ..line.clone()
    };
    a.len() == b.len()
        && (a.iter().zip(b)).all(|((at, a), (other, b))| at == other && kindless(a) == kindless(b))
}

/// What a Shadow choice made at `at` does for `part`, read off `compared`, its step's
/// comparisons: the kind and the comparison are one judging.
pub(crate) fn replacing(
    was_on_disk: &mut WasOnDisk<'_>,
    part: &Part,
    at: i64,
    compared: &[Comparison],
) -> Result<Option<ChoiceKind>, StoreError> {
    if let Some(comparison) = (compared.iter()).find(|c| c.covers(part.season, part.number)) {
        if comparison.reason == ComparisonReason::HeldIncomplete {
            return Ok(Some(ChoiceKind::Missing));
        }
        return Ok(match (comparison.held.level, comparison.release.level) {
            (_, None) => None,
            (None, Some(_)) => Some(ChoiceKind::HigherLevel),
            (Some(held), Some(chosen)) if chosen < held => Some(ChoiceKind::HigherLevel),
            (Some(_), Some(_)) => Some(ChoiceKind::SameLevel),
        });
    }
    let held = was_on_disk.at(&part.id, &date::timestamp(at))?;
    Ok((!held).then_some(ChoiceKind::Missing))
}

/// What a Job's latest accepted `rule chain` step says of a Release it chose.
pub(crate) struct ChosenStep {
    level_name: Option<String>,
    pub(crate) compared: Vec<Comparison>,
    facts: Option<Facts>,
}

/// Each (Job, Release name)'s latest accepted `rule chain` step, of those in `chose`.
pub(crate) fn chosen_steps(
    connection: &Connection,
    chose: &[(&JobId, &str)],
) -> Result<HashMap<(JobId, String), ChosenStep>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "SELECT job_id, json_extract(chose.value, '$[1]'),
             json_extract(body, '$.detail.compared'), json_extract(body, '$.detail.level_name'),
             step_result.id, json_extract(body, '$.detail.facts')
         FROM json_each(?1) AS chose CROSS JOIN step_result
         WHERE job_id = json_extract(chose.value, '$[0]')
             AND json_extract(body, '$.step') = '{}'
             AND json_extract(body, '$.outcome') = 'accepted'
             AND json_extract(body, '$.release_name') = json_extract(chose.value, '$[1]')
         ORDER BY step_result.id",
        JobStep::RuleChain
    ))?;
    let mut rows = statement.query([serde_json::to_string(chose)?])?;
    let mut chosen = HashMap::new();
    while let Some(row) = rows.next()? {
        let name: String = row.get(1)?;
        let id: String = row.get(4)?;
        let compared = match row.get::<_, Option<String>>(2)? {
            Some(json) => {
                let Some(compared) = record::decode_listed("step_result", &id, &json) else {
                    continue;
                };
                compared
            }
            None => Vec::new(),
        };
        // Later rows replace earlier: the latest judgment wins.
        chosen.insert(
            (row.get(0)?, name),
            ChosenStep {
                level_name: row.get(3)?,
                compared,
                facts: (row.get::<_, Option<String>>(5)?)
                    .and_then(|json| record::decode_listed("step_result", &id, &json)),
            },
        );
    }
    Ok(chosen)
}

/// Why each (Job, Release name) of `chose` won, from the Job's latest `choose` step for it.
fn why_chosen(
    connection: &Connection,
    chose: &[(&JobId, &str)],
) -> Result<HashMap<(JobId, String), ChosenWhy>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT job_id, json_extract(chose.value, '$[1]'), json_extract(body, '$.detail'),
             step_result.id
         FROM json_each(?1) AS chose CROSS JOIN step_result
         WHERE job_id = json_extract(chose.value, '$[0]')
             AND json_extract(body, '$.detail.name') = 'chosen'
             AND json_extract(body, '$.release_name') = json_extract(chose.value, '$[1]')
         ORDER BY step_result.id",
    )?;
    let mut rows = statement.query([serde_json::to_string(chose)?])?;
    let mut why = HashMap::new();
    while let Some(row) = rows.next()? {
        let (id, detail): (String, String) = (row.get(3)?, row.get(2)?);
        if let Some(read) = record::decode_listed("step_result", &id, &detail) {
            why.insert((row.get(0)?, row.get(1)?), read);
        }
    }
    Ok(why)
}

/// Sets, on each latest choice of Bowerbird's whose name is not their latest grab's, what the
/// same Job or search made of theirs.
fn judge_theirs(
    connection: &Connection,
    joined: &mut BTreeMap<Key, Joined>,
) -> Result<(), StoreError> {
    let mut beside: Vec<(&mut BowerbirdLine, String, Option<CompareSearch>)> = Vec::new();
    for entry in joined.values_mut() {
        let Some((at, theirs)) = (entry.grabs().max_by_key(|(at, _)| *at))
            .map(|(at, line)| (at, comparable(&line.release)))
        else {
            continue;
        };
        let search = (entry.searched.iter())
            .find(|(grabbed, _)| *grabbed == at)
            .map(|(_, search)| search.clone());
        if let Some((_, line)) = (entry.bowerbird.iter_mut()).max_by_key(|(at, _)| *at)
            && comparable(&line.release) != theirs
        {
            beside.push((line, theirs, search));
        }
    }
    let of_jobs: Vec<(&JobId, &str)> = (beside.iter())
        .filter_map(|(line, theirs, _)| Some((line.job_id.as_ref()?, theirs.as_str())))
        .collect();
    let judged = their_steps(connection, &of_jobs)?;
    for (line, theirs, search) in beside {
        let found = match &line.job_id {
            Some(job_id) => judged.get(&(job_id.clone(), theirs)).cloned(),
            None => search
                .filter(|search| search.seen == Some(true))
                .map(|search| JudgedTheirs {
                    ruled_out: search.ruled_out(),
                    judged_at: date::timestamp(search.at),
                    facts: search.their_facts,
                }),
        };
        line.theirs = found;
    }
    Ok(())
}

/// What each Job made of the Release it is paired with, the name [`comparable`]. Trackers offer one
/// Release in several copies: a copy that passed speaks for it.
fn their_steps(
    connection: &Connection,
    of_jobs: &[(&JobId, &str)],
) -> Result<HashMap<(JobId, String), JudgedTheirs>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "SELECT job_id, json_extract(theirs.value, '$[1]'),
             json_extract(body, '$.outcome') = 'rejected'
                 AND coalesce(json_extract(body, '$.detail.ruled_out'), '') <> 'not_upgrade',
             json_extract(body, '$.reason'),
             json_extract(body, '$.detail.facts'), step_result.id,
             json_extract(body, '$.happened_at')
         FROM json_each(?1) AS theirs CROSS JOIN step_result
         WHERE job_id = json_extract(theirs.value, '$[0]')
             AND json_extract(body, '$.step') = '{}'
             AND comparable(json_extract(body, '$.release_name')) = json_extract(theirs.value, '$[1]')
         ORDER BY step_result.id",
        JobStep::RuleChain
    ))?;
    let mut rows = statement.query([serde_json::to_string(of_jobs)?])?;
    let mut judged: HashMap<_, JudgedTheirs> = HashMap::new();
    while let Some(row) = rows.next()? {
        let (rejected, id): (bool, String) = (row.get(2)?, row.get(5)?);
        let key = (row.get(0)?, row.get(1)?);
        if rejected
            && judged
                .get(&key)
                .is_some_and(|kept| kept.ruled_out.is_none())
        {
            continue;
        }
        let reason: String = row.get(3)?;
        judged.insert(
            key,
            JudgedTheirs {
                ruled_out: rejected.then_some(reason),
                judged_at: row.get(6)?,
                facts: (row.get::<_, Option<String>>(4)?)
                    .and_then(|json| record::decode_listed("step_result", &id, &json)),
            },
        );
    }
    Ok(judged)
}

/// The (Job, Release name) of each choice in `job_ids` that, judged again, was no longer taken.
/// The key holds because a withdrawn Job is canceled and never chooses that Release again.
pub(crate) fn withdrawn(
    connection: &Connection,
    job_ids: &str,
) -> Result<HashSet<(JobId, String)>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "SELECT job_id, json_extract(body, '$.release_name') FROM step_result
         WHERE job_id IN (SELECT value FROM json_each(?1))
             AND json_extract(body, '$.step') = '{}' AND json_extract(body, '$.reason') = ?2",
        JobStep::Shadow
    ))?;
    let rows = statement.query_map((job_ids, bowerbird_engine::JUDGED_NOT_TAKEN), |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The Parts each Job in `job_ids` holds now: a choice judged again or a pick lets go of some.
pub(crate) fn held_parts(
    connection: &Connection,
    job_ids: &str,
) -> Result<HashMap<JobId, HashSet<PartId>>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT job_id, part_id FROM job_part WHERE job_id IN (SELECT value FROM json_each(?1))",
    )?;
    let mut rows = statement.query([job_ids])?;
    let mut held: HashMap<JobId, HashSet<PartId>> = HashMap::new();
    while let Some(row) = rows.next()? {
        held.entry(row.get(0)?).or_default().insert(row.get(1)?);
    }
    Ok(held)
}

/// Every `title.shadow_matched` from `from` on, and before it each whose Job still holds its
/// choice, with its time.
pub(crate) fn shadow_choices(
    connection: &Connection,
    from: &str,
) -> Result<Vec<(i64, Event)>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, happened_at, payload FROM event
         WHERE name = 'title.shadow_matched'
             AND (happened_at >= ?1 OR json_extract(payload, '$.job_id') IN (
                 SELECT id FROM job WHERE json_extract(body, '$.state') = 'running'
                     AND json_extract(body, '$.shadowed_at') IS NOT NULL))
         ORDER BY seq",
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
    Ok(rows
        .into_iter()
        .filter_map(|(id, at, payload)| {
            let event = record::decode_listed("event", &id, &payload)?;
            Some((date::seconds(&at).unwrap_or(0), event))
        })
        .collect())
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
        let Some(record) = record::decode_listed("compare_record", &id.to_string(), &body) else {
            continue;
        };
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

/// Takes out each key they grabbed whose own first search has not run yet: Bowerbird had no
/// chance at it. The row comes once that search has run.
fn leave_out_unsearched(
    connection: &Connection,
    joined: &mut BTreeMap<Key, Joined>,
) -> Result<(), StoreError> {
    let title_ids: BTreeSet<&TitleId> = (joined.values())
        .filter(|entry| entry.grabs().next().is_some())
        .filter_map(|entry| entry.title.as_ref().map(|title| &title.id))
        .collect();
    let waiting = bowerbird_engine::first_searches(connection, &title_ids)?;
    if waiting.is_empty() {
        return Ok(());
    }
    let parts = parts(connection, &serde_json::to_string(&title_ids)?)?;
    joined.retain(|key, entry| {
        let part = (entry.title.as_ref()).and_then(|title| key.part_in(&parts, &title.id));
        entry.grabs().next().is_none() || part.is_none_or(|part| !waiting.contains(&part.part_id))
    });
    Ok(())
}

/// Parts by Title and episode; a film's has no episode.
type Parts = HashMap<(TitleId, Option<(u32, u32)>), Wanted>;

/// A Part as the cause reads it.
struct Wanted {
    part_id: PartId,
    state: PartState,
    running_minutes: Option<u32>,
}

/// Why Bowerbird did not take their latest grab, or the Feed reject that names it, or that it was
/// not seen. A season pack's episodes share one reject or grab, so they fold on it.
#[derive(Debug, Clone, PartialEq)]
enum WhyNothing {
    Known(Box<BowerbirdNothing>),
    Feed(Box<FeedReject>),
    Unseen(Vec<FailedTracker>),
}

/// What a key Bowerbird passed their latest grab over on says.
#[derive(Default)]
struct Passed {
    why: Option<WhyNothing>,
    /// Their Release's facts, as the Job that judged it kept them.
    theirs: Option<Facts>,
    /// The file held, by that Job, else at their grab.
    file: Option<Facts>,
    on_disk: Option<OnDisk>,
}

/// One key they grabbed on, still to look up: its Part, and their latest grab.
struct LookedUp<'a> {
    key: Key,
    part: &'a Wanted,
    title: &'a Title,
    /// As [`comparable`] writes it.
    name: String,
    grab: &'a TheirLine,
    at: i64,
    /// Compare's own search for the grab.
    search: Option<&'a CompareSearch>,
}

/// Each cause of a key whose latest grab Bowerbird passed over: one read of Wants, Refusals and
/// the Jobs' judgments each, for all keys together, then one of Feed rejects for each Title still
/// unexplained. The file held at each grab is read per key.
fn why_nothing(
    connection: &Connection,
    (profiles, order_of): (&Profiles, &TrackerOrderOf),
    languages: &[LanguagePoints],
    parts: &Parts,
    missed: &[(&Key, &Joined)],
) -> Result<HashMap<Key, Passed>, StoreError> {
    let title_ids: Vec<&TitleId> = (missed.iter())
        .filter_map(|(_, entry)| entry.title.as_ref().map(|title| &title.id))
        .collect();
    let title_ids = serde_json::to_string(&title_ids)?;
    let wants = wants(connection, &title_ids)?;
    let listing: HashSet<&TitleId> = parts.keys().map(|(id, _)| id).collect();
    let mut passed: HashMap<Key, Passed> = HashMap::new();
    let known = |cause| Some(WhyNothing::Known(Box::new(cause)));
    let mut looked_up: Vec<LookedUp> = Vec::new();
    for (key, entry) in missed {
        let Some(title) = &entry.title else {
            passed.entry((*key).clone()).or_default().why = known(BowerbirdNothing::NotWanted);
            continue;
        };
        let into = passed.entry((*key).clone()).or_default();
        let part = key.part_in(parts, &title.id);
        // A cancel leaves held Parts `available`, so the Scope says it, not the Part.
        let cause = match wants.get(&title.id) {
            None | Some(WantRead::Canceled) => Some(BowerbirdNothing::NotWanted),
            Some(WantRead::NotMatched) => Some(BowerbirdNothing::NotMatched),
            Some(WantRead::Matched(scope)) => match (part, key) {
                (Some(part), _) if part.state == PartState::Skipped => {
                    Some(BowerbirdNothing::NotWanted)
                }
                (Some(_), _) => None,
                // As a refresh would add it.
                (None, Key::Episode { season, .. })
                    if scope.includes_season(
                        Some(*season),
                        Announced::Later.given(Kind::Show, !listing.contains(&title.id)),
                    ) =>
                {
                    Some(BowerbirdNothing::NotListed)
                }
                (None, _) => Some(BowerbirdNothing::NotWanted),
            },
        };
        let grab = entry.latest_grab();
        let file = match (part, grab) {
            (Some(part), Some((at, _))) => {
                media_file::on_disk_at(connection, &part.part_id, &date::timestamp(at))?
            }
            _ => None,
        };
        if let (Some(part), Some(file)) = (part, &file) {
            into.file = bowerbird_engine::held_facts(
                connection,
                profiles,
                (languages, order_of),
                &part.part_id,
                file,
            )?;
            into.on_disk = Some(bowerbird_engine::held_measured(
                connection,
                &part.part_id,
                file,
            )?);
        }
        let cause = match (cause, part, grab) {
            (None, Some(part), Some(_)) => match file {
                Some(file)
                    if !bowerbird_engine::looks_for_better(
                        connection,
                        profiles,
                        &part.part_id,
                        &file,
                    )? =>
                {
                    Some(BowerbirdNothing::NotWanted)
                }
                _ => None,
            },
            (cause, _, _) => cause,
        };
        let cause = match (cause, part, grab) {
            (Some(BowerbirdNothing::NotWanted), Some(part), Some((at, grab)))
                if came_with(connection, title, part, at, entry.imported(grab))? =>
            {
                None
            }
            (cause, _, _) => cause,
        };
        match (cause, part, grab) {
            (Some(cause), _, _) => into.why = known(cause),
            (None, Some(part), Some((at, grab))) => looked_up.push(LookedUp {
                key: (*key).clone(),
                part,
                title,
                name: comparable(&grab.release),
                grab,
                at,
                search: (entry.searched.iter())
                    .find(|(grabbed, _)| *grabbed == at)
                    .map(|(_, search)| search),
            }),
            (None, _, _) => {
                into.why = known(BowerbirdNothing::NotSeen {
                    verdict: None,
                    failed: Vec::new(),
                });
            }
        }
    }
    let part_ids: Vec<&PartId> = looked_up.iter().map(|it| &it.part.part_id).collect();
    let names: Vec<&String> = looked_up.iter().map(|it| &it.name).collect();
    let part_ids = serde_json::to_string(&part_ids)?;
    let names = serde_json::to_string(&names)?;
    let refused = refused(connection, &part_ids)?;
    let judged = judged(connection, &part_ids, &names)?;
    let at_work = at_work(connection, &part_ids)?;
    let last_searches = last_searches(connection, &part_ids)?;
    // Read once per Title, not per key: a missed season is one read.
    let mut rejects: HashMap<&TitleId, Vec<FeedReject>> = HashMap::new();
    for it in looked_up {
        let found = (it.part.part_id.clone(), it.name.clone());
        let into = passed.entry(it.key.clone()).or_default();
        into.why = if refused.contains(&found) {
            known(BowerbirdNothing::Refused)
        } else if let Some(judged) = judged.get(&found) {
            if judged.facts.is_some() {
                let (season, number) = it.key.number().unzip();
                into.theirs = judged.facts.clone();
                if let Some(one) = judged.compared.iter().find(|c| c.covers(season, number)) {
                    into.file = Some(one.held.clone());
                }
            }
            known(judged.why(&it.name))
        } else {
            let rejects = match rejects.entry(&it.title.id) {
                Entry::Occupied(kept) => kept.into_mut(),
                Entry::Vacant(slot) => {
                    slot.insert(feed_reject::for_title(connection, &it.title.id)?)
                }
            };
            match feed_match(rejects, &it.name, &it.grab.links) {
                Some(reject) => Some(WhyNothing::Feed(Box::new(reject.clone()))),
                None if listed_after(it.title, &it.part.part_id, it.at) => {
                    known(BowerbirdNothing::NotListed)
                }
                None => match at_work.get(&it.part.part_id) {
                    Some(job_id) => known(BowerbirdNothing::Choosing {
                        job_id: Some(job_id.clone()),
                    }),
                    None => {
                        let terms = match it.search {
                            Some(search) => Some(&search.terms),
                            None => last_searches.get(&it.part.part_id),
                        };
                        Some(WhyNothing::Unseen(failed_trackers(
                            terms.map_or(&[], Vec::as_slice),
                            it.grab.indexer.as_deref(),
                        )))
                    }
                },
            }
        };
    }
    Ok(passed)
}

/// The Title came in after their grab `at`, holding the file that grab brought, of `imported`
/// bytes: Bowerbird did not know it then, so it did not turn it away.
fn came_with(
    connection: &Connection,
    title: &Title,
    part: &Wanted,
    at: i64,
    imported: Option<u64>,
) -> Result<bool, StoreError> {
    if imported.is_none() || title.id.made_at().is_none_or(|made| made <= at) {
        return Ok(false);
    }
    let held = media_file::on_disk(connection, &part.part_id)?;
    Ok(held.map(|file| file.bytes) == imported)
}

/// Bowerbird had the Title at their grab `at` but listed the Part only after: ids sort by
/// when they were made. A Title made after their grab, as one their history is read back
/// for, is judged instead.
fn listed_after(title: &Title, part_id: &PartId, at: i64) -> bool {
    title.id.made_at().is_some_and(|made| made <= at)
        && part_id.made_at().is_some_and(|made| made > at)
}

/// The points no two sides are told apart by: an episode is no better for coming in a pack (4.5).
const PACK_POINTS: &[Point] = &[Point::FullSeason];
/// Those of a row with a Release judged here, whose Tracker's number is not known.
const JUDGED_POINTS: &[Point] = &[Point::FullSeason, Point::Tracker];

/// Judges each Release nothing kept a score of, one compile of each Profile, and sets each row's
/// outcome by the two scores.
fn score_rows(profiles: &Profiles, chain: &ChainSettings, rows: Vec<Unscored>) -> Vec<CompareRow> {
    let mut compiled: HashMap<ProfileId, Option<CompiledProfile>> = HashMap::new();
    let (_, scoring) = profiles.saved();
    (rows.into_iter())
        .map(|mut unscored| {
            let profile_id = (unscored.title.as_ref()).and_then(|title| title.profile_id.clone());
            let profile = profile_id.and_then(|id| {
                (compiled.entry(id.clone()))
                    .or_insert_with(|| profiles.compiled(&id).ok())
                    .as_ref()
            });
            let judged_now = profile.is_some_and(|profile| unscored.judge(profile, chain));
            let mut row = unscored.row;
            let left_out = if judged_now {
                JUDGED_POINTS
            } else {
                PACK_POINTS
            };
            for facts in [
                &mut row.theirs.facts,
                &mut row.bowerbird.facts,
                &mut row.your_file,
            ]
            .into_iter()
            .flatten()
            {
                // An incomplete file holds nothing to compare.
                facts.score = (facts.score.take())
                    .filter(|_| !facts.incomplete)
                    .map(|score| score.without(left_out));
            }
            row.outcome = if unscored.same_release {
                CompareOutcome::Matched
            } else {
                outcome(&row, scoring.upgrade_threshold(unscored.kind))
            };
            row
        })
        .collect()
}

/// Matched where the two scores are closer than the upgrade threshold, whatever set them. A side
/// that chose nothing stands as the file held.
fn outcome(row: &CompareRow, threshold: i64) -> CompareOutcome {
    let grabbed = (row.theirs.lines.iter()).any(|line| line.event == RecordKind::Grabbed);
    let side = |took: bool, facts: &Option<Facts>| {
        let facts = if took { facts } else { &row.your_file };
        Some(facts.as_ref()?.score.as_ref()?.total)
    };
    let ours = side(!row.bowerbird.lines.is_empty(), &row.bowerbird.facts);
    let theirs = side(grabbed, &row.theirs.facts);
    match ours.zip(theirs) {
        // Equal scores match at a threshold of 0 too.
        Some((ours, theirs)) if ours == theirs || (ours - theirs).abs() < threshold => {
            CompareOutcome::Matched
        }
        _ => CompareOutcome::Differed,
    }
}

impl Unscored {
    /// Judges what has no facts, and says whether it judged any.
    fn judge(&mut self, profile: &CompiledProfile, chain: &ChainSettings) -> bool {
        let Some(title) = &self.title else {
            return false;
        };
        let judge = |named: &Named, held: Vec<OnDisk>| {
            bowerbird_profiles::judge(
                profile,
                chain,
                (title, &self.same_named),
                &|_| named.running,
                std::slice::from_ref(&named.release),
                &HeldFiles::Named(held),
            )
            .into_iter()
            .next()
        };
        let ours = (self.ours.as_ref()).and_then(|ours| judge(ours, Vec::new()));
        let theirs = (self.theirs.as_ref())
            .and_then(|theirs| judge(theirs, self.on_disk.iter().cloned().collect()));
        if let Some(ours) = &ours {
            self.row.bowerbird.facts = ours.facts().cloned();
            self.row.bowerbird.not_scored = ours.facts().is_none().then(|| ours.why.clone());
        }
        if let Some(theirs) = &theirs {
            self.row.theirs.facts = theirs.facts().cloned();
            self.row.theirs.not_scored = theirs.facts().is_none().then(|| theirs.why.clone());
            match (self.ask, &mut self.row.bowerbird.nothing) {
                // None when today's Rules take it: Decide turned it down for what this does not
                // weigh, such as the Releases it lost to, and a winner's words must not read as a
                // loss.
                (Ask::Reason, Some(BowerbirdNothing::RuledOut { reason, .. })) => {
                    let out =
                        theirs.level.is_none() || theirs.decision.rejections().next().is_some();
                    *reason = out.then(|| theirs.why.clone());
                    if !out && (theirs.upgrade.as_ref()).is_some_and(|upgrade| !upgrade.better) {
                        self.row.bowerbird.nothing =
                            Some(BowerbirdNothing::SameAsTheirFile { job_id: None });
                    }
                }
                (Ask::Verdict, Some(BowerbirdNothing::NotSeen { verdict: of, .. })) => {
                    *of = Some(Box::new(verdict(theirs, self.other_part.as_deref())));
                }
                _ => {}
            }
        }
        ours.is_some() || theirs.is_some()
    }
}

/// The first that holds: their name numbers another episode, it reads to another Title,
/// it meets no Level for other than its size and its name is not ruled out at any size, a
/// Rule turns it down, its size is unknown, it is not better than the file held, else taken.
fn verdict(release: &ExplainedRelease, other_part: Option<&str>) -> CompareVerdict {
    if let Some(named) = other_part {
        return CompareVerdict::OtherPart {
            named: named.to_owned(),
        };
    }
    let rejections: Vec<_> = release.decision.rejections().collect();
    if let Some(other) = rejections.iter().find(|r| r.rule == TITLE_MATCH) {
        return CompareVerdict::OtherTitle {
            reason: other.decision.reason.clone(),
        };
    }
    let unmet = release.unmet();
    let by = if unmet.is_some_and(|unmet| !matches!(unmet, Unmet::Unsized { .. }))
        && !release.decision.rejects_at_any_size()
    {
        TurnedDownBy::Level
    } else if let Some(rejected) = rejections.first() {
        TurnedDownBy::Rule(rejected.rule.clone())
    } else if unmet.is_some() {
        return CompareVerdict::SizeUnknown;
    } else if (release.upgrade.as_ref()).is_some_and(|upgrade| !upgrade.better) {
        TurnedDownBy::Upgrade
    } else {
        return CompareVerdict::Takes {
            level: release.level_name().to_owned(),
            compared: release.upgrade.clone(),
        };
    };
    let level = Some(release.level_name().to_owned()).filter(|words| !words.is_empty());
    CompareVerdict::TurnedDown {
        by,
        level,
        reason: release.why.clone(),
        compared: release.upgrade.clone(),
    }
}

/// The newest Feed reject with one of their site links, else the newest with `name`,
/// [`comparable`]. A link names the Tracker too; their indexer's name does not name ours. Only
/// our info URL is compared: their Torznab `guid` is mostly the info URL, and our `link`
/// is the download, with its key hidden.
fn feed_match<'a>(
    rejects: &'a [FeedReject],
    name: &str,
    links: &[LinkHash],
) -> Option<&'a FeedReject> {
    let linked = |reject: &&FeedReject| {
        !links.is_empty()
            && (reject.info_url.as_ref()).is_some_and(|url| links.contains(&LinkHash::of(url)))
    };
    (rejects.iter().find(linked)).or_else(|| {
        rejects
            .iter()
            .find(|reject| comparable(&reject.name) == name)
    })
}

/// Compare's three-way view of a Want for why Bowerbird chose nothing; not a `WantState`.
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
    // The empty-Scope test is `open_want!`'s in bowerbird-titles (pub(crate) there): change
    // both together.
    let mut statement = connection.prepare(&format!(
        "SELECT want.title_id,
             json_extract(want.body, '$.future') = 0
             AND coalesce(json_array_length(want.body, '$.selection.seasons'), 1) = 0
             AND coalesce(json_extract(want.body, '$.selection.seasonless'), 0) = 0,
             {},
             -- The patch drops absent fields, so the Scope's defaults fill them. `->`, not
             -- json_extract: its JSON subtype keeps a chosen selection an object.
             json_patch('{{}}', json_object(
                 'selection', want.body -> '$.selection',
                 'future', want.body -> '$.future',
                 'specials', want.body -> '$.specials'
             ))
         FROM want JOIN title ON title.id = want.title_id
         WHERE want.title_id IN (SELECT value FROM json_each(?1))",
        want::MATCHED_WANT
    ))?;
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

/// Each (Part, [`comparable`] Release name) a standing Refusal names.
fn refused(
    connection: &Connection,
    part_ids: &str,
) -> Result<HashSet<(PartId, String)>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT part_id, comparable(json_extract(body, '$.release_name')) FROM refusal
         WHERE part_id IN (SELECT value FROM json_each(?1))
           AND json_extract(body, '$.link.ended') IS NOT TRUE",
    )?;
    let rows = statement
        .query_map([part_ids], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

/// A grab Compare's own search has still to run for is not passed over yet.
fn choosing_until_searched(
    connection: &Connection,
    profiles: &Profiles,
    missed: &[(&Key, &Joined)],
    why: &mut HashMap<Key, Passed>,
) -> Result<(), StoreError> {
    let unseen = |passed: &Passed| matches!(passed.why, Some(WhyNothing::Unseen(_)));
    if !why.values().any(unseen) {
        return Ok(());
    }
    let due: HashSet<(ImportSource, i64)> =
        (compare_search::due(connection, profiles, date::now_seconds())?.into_iter())
            .flat_map(|due| (due.record_ids.into_iter()).map(move |id| (due.source, id)))
            .collect();
    for (key, entry) in missed {
        let searches = (entry.latest_grab()).is_some_and(|(at, _)| {
            (entry.records.iter()).any(|(of, id)| *of == at && due.contains(id))
        });
        if let Some(passed) = why
            .get_mut(*key)
            .filter(|passed| unseen(passed) && searches)
        {
            let choosing = BowerbirdNothing::Choosing { job_id: None };
            passed.why = Some(WhyNothing::Known(Box::new(choosing)));
        }
    }
    Ok(())
}

/// The Job of each Part that still searches or chooses. A Shadow choice's Job runs on past both.
fn at_work(connection: &Connection, part_ids: &str) -> Result<HashMap<PartId, JobId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT job_part.part_id, job.id FROM job_part JOIN job ON job.id = job_part.job_id
         WHERE job_part.part_id IN (SELECT value FROM json_each(?1))
             AND json_extract(job.body, '$.state') = 'running'
             AND json_extract(job.body, '$.stage') IN ('search', 'decide')",
    )?;
    let rows = statement
        .query_map([part_ids], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

/// What each Tracker answered in the Part's newest Job that asked any, without the terms sent:
/// a pack's episodes fold on it.
fn last_searches(
    connection: &Connection,
    part_ids: &str,
) -> Result<HashMap<PartId, Vec<SearchTerms>>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "SELECT job_part.part_id, job_part.job_id,
             json_extract(step_result.body, '$.detail.tracker_ids[0]'),
             json_extract(step_result.body, '$.outcome') = 'ok',
             json_extract(step_result.body, '$.detail.failed')
         FROM job_part JOIN step_result ON step_result.job_id = job_part.job_id
         WHERE job_part.part_id IN (SELECT value FROM json_each(?1))
             AND json_extract(step_result.body, '$.step') LIKE '{TRACKER_STEP}%'
             AND json_extract(step_result.body, '$.detail.name') = 'searched'
             AND json_extract(step_result.body, '$.detail.tracker_ids[0]') IS NOT NULL
         ORDER BY job_part.job_id, step_result.id",
    ))?;
    let mut rows = statement.query([part_ids])?;
    let mut last: HashMap<PartId, (JobId, Vec<SearchTerms>)> = HashMap::new();
    while let Some(row) = rows.next()? {
        let job_id: JobId = row.get(1)?;
        let failed = (!row.get::<_, bool>(3)?).then(|| {
            (row.get_ref(4).ok())
                .and_then(|cause| cause.as_str().ok()?.parse().ok())
                .unwrap_or(SearchFailure::Failed)
        });
        let (of, terms) = (last.entry(row.get(0)?)).or_insert_with(|| (job_id.clone(), Vec::new()));
        // Ids sort by when they were made.
        if *of != job_id {
            (*of, *terms) = (job_id, Vec::new());
        }
        terms.push(SearchTerms {
            tracker_id: TrackerId::new(row.get::<_, String>(2)?),
            terms: None,
            releases: 0,
            failed,
        });
    }
    Ok((last.into_iter())
        .map(|(part_id, (_, terms))| (part_id, terms))
        .collect())
}

/// The Trackers of `terms` whose every search failed. Of those that are `theirs`, their
/// indexer: another's failure does not say why their Release was not seen.
fn failed_trackers(terms: &[SearchTerms], theirs: Option<&str>) -> Vec<FailedTracker> {
    let mut asked: BTreeMap<&TrackerId, Option<SearchFailure>> = BTreeMap::new();
    for one in terms {
        let failed = asked.entry(&one.tracker_id).or_insert(one.failed);
        *failed = failed.and(one.failed);
    }
    let theirs = theirs.and_then(|theirs| tracker_named(asked.keys().copied(), theirs));
    (asked.iter())
        .filter(|(id, _)| theirs.is_none_or(|theirs| theirs == **id))
        .filter_map(|(id, failed)| {
            Some(FailedTracker {
                tracker_id: (*id).clone(),
                failed: (*failed)?,
            })
        })
        .collect()
}

/// A Job's latest `rule chain` step about one Release.
struct Judged {
    job_id: JobId,
    choosing: bool,
    took: Option<String>,
    rejected: bool,
    /// Its ruled-out cause was `not_upgrade`.
    not_upgrade: bool,
    reason: String,
    judged_at: String,
    facts: Option<Facts>,
    compared: Vec<Comparison>,
}

impl Judged {
    fn why(&self, name: &str) -> BowerbirdNothing {
        if self.choosing {
            return BowerbirdNothing::Choosing {
                job_id: Some(self.job_id.clone()),
            };
        }
        if self.not_upgrade {
            return BowerbirdNothing::SameAsTheirFile {
                job_id: Some(self.job_id.clone()),
            };
        }
        BowerbirdNothing::RuledOut {
            by: RuledOutBy::Job {
                job_id: self.job_id.clone(),
            },
            judged_at: self.judged_at.clone(),
            reason: self.rejected.then(|| self.reason.clone()),
            beaten_by: (self.took.clone()).filter(|took| comparable(took) != name),
        }
    }
}

/// The latest judgment of each (Part, [`comparable`] name), through the Parts' Jobs.
fn judged(
    connection: &Connection,
    part_ids: &str,
    names: &str,
) -> Result<HashMap<(PartId, String), Judged>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "SELECT job_part.part_id, comparable(json_extract(step_result.body, '$.release_name')),
             job.id, json_extract(job.body, '$.state') = 'running'
                 AND json_extract(job.body, '$.choose_at') IS NOT NULL
                 AND json_extract(job.body, '$.stage') IN ('search', 'decide'),
             json_extract(job.body, '$.release.name'),
             json_extract(step_result.body, '$.outcome') = 'rejected',
             coalesce(json_extract(step_result.body, '$.detail.ruled_out') = 'not_upgrade', 0),
             json_extract(step_result.body, '$.reason'),
             json_extract(step_result.body, '$.happened_at'),
             json_extract(step_result.body, '$.detail.facts'),
             json_extract(step_result.body, '$.detail.compared'), step_result.id
         FROM job_part
             JOIN job ON job.id = job_part.job_id
             JOIN step_result ON step_result.job_id = job_part.job_id
         WHERE job_part.part_id IN (SELECT value FROM json_each(?1))
             AND json_extract(step_result.body, '$.step') = '{}'
             AND comparable(json_extract(step_result.body, '$.release_name'))
                 IN (SELECT value FROM json_each(?2))
         ORDER BY step_result.id",
        JobStep::RuleChain
    ))?;
    let mut rows = statement.query((part_ids, names))?;
    let mut judged = HashMap::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(11)?;
        // Later rows replace earlier: the latest judgment wins.
        judged.insert(
            (row.get(0)?, row.get(1)?),
            Judged {
                job_id: row.get(2)?,
                choosing: row.get(3)?,
                took: row.get(4)?,
                rejected: row.get(5)?,
                not_upgrade: row.get(6)?,
                reason: row.get(7)?,
                judged_at: row.get(8)?,
                facts: (row.get::<_, Option<String>>(9)?)
                    .and_then(|json| record::decode_listed("step_result", &id, &json)),
                compared: (row.get::<_, Option<String>>(10)?)
                    .and_then(|json| record::decode_listed("step_result", &id, &json))
                    .unwrap_or_default(),
            },
        );
    }
    Ok(judged)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn their_indexer_is_one_tracker_of_ours_or_none() {
        for (case, ours, theirs, named) in [
            (
                "bracket and case",
                &["example"][..],
                "Example (Prowlarr)",
                Some("example"),
            ),
            (
                "part of the name",
                &["example"],
                "ExampleHD",
                Some("example"),
            ),
            (
                "the very name first",
                &["example", "example-hd"],
                "Example HD",
                Some("example-hd"),
            ),
            ("two alike", &["example-a", "example-b"], "Example", None),
            ("not here", &["example"], "Elsewhere", None),
            ("no name", &["example"], "", None),
        ] {
            let ours: Vec<_> = ours.iter().map(|id| TrackerId::new(*id)).collect();
            let found = tracker_named(ours.iter(), theirs);
            assert_eq!(found.map(TrackerId::as_str), named, "{case}");
        }
    }

    #[test]
    fn a_tracker_failed_when_each_of_its_searches_did_and_theirs_speaks_alone() {
        let (refused, down) = (SearchFailure::Refused, SearchFailure::Unanswered);
        for (case, terms, theirs, named) in [
            (
                "theirs failed, another too",
                &[("moth-lane", Some(refused)), ("fern", Some(down))][..],
                Some("Moth Lane (Prowlarr)"),
                &["moth-lane"][..],
            ),
            (
                "theirs answered, another failed",
                &[("moth-lane", None), ("fern", Some(down))],
                Some("Moth Lane"),
                &[],
            ),
            (
                "theirs is none of ours",
                &[("moth-lane", None), ("fern", Some(down))],
                Some("Elsewhere"),
                &["fern"],
            ),
            ("no name", &[("fern", Some(down))], None, &["fern"]),
            (
                "one of its searches answered",
                &[("fern", Some(down)), ("fern", None), ("fern", Some(down))],
                None,
                &[],
            ),
        ] {
            let terms: Vec<_> = (terms.iter())
                .map(|(id, failed)| SearchTerms {
                    tracker_id: TrackerId::new(*id),
                    terms: None,
                    releases: 0,
                    failed: *failed,
                })
                .collect();
            let failed = failed_trackers(&terms, theirs);
            let ids: Vec<_> = failed.iter().map(|one| one.tracker_id.as_str()).collect();
            assert_eq!(ids, named, "{case}");
        }
    }
}

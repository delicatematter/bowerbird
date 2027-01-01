use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::de::{Error as _, IgnoredAny};
use serde::{Deserialize, Deserializer, Serialize};

use crate::id::{IndexerId, JobId, MediaPathId, PartId, WantId};
use crate::missed::{BestMissed, Missed};
use crate::parsed_release::Quality;
use crate::part::{Part, PartState};
use crate::plugin::{DownloadState, ShowStatus, StuckKind};
use crate::release::InfoHash;
use crate::size::Rate;
use crate::text_enum;
use crate::title::Kind;
use crate::title::Title;

/// Its profile is its title's `profile_id`, which stays with the title if the want is canceled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Want {
    pub id: WantId,
    pub title: Title,
    pub scope: Scope,
    /// False until a metadata source matches the title; the parts come with the match.
    pub matched: bool,
    pub progress: WantProgress,
    /// One word for where it stands, the same in every answer and on every page.
    pub state: WantState,
    /// RFC 3339, UTC.
    pub added_at: String,
}

/// A want with what only `title_list_wanted` and `title_read` read: its last search and what its
/// jobs saw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct WantDetail {
    #[serde(flatten)]
    pub want: Want,
    /// When a job last searched for any of its parts; RFC 3339, UTC.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub searched_at: Option<String>,
    /// For its missing parts whose last search took nothing, what that search saw, newest
    /// first.
    pub missed: Vec<Missed>,
    /// Jobs collecting releases better than what is held, to choose among at `choose_at`.
    pub choosing: Vec<Choosing>,
    /// The read-only media path it waits on, while its `state` is `read_only`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only_media_path: Option<MediaPathId>,
    /// `YYYY-MM-DD`, UTC: the day its first part not out yet is out. Absent when every part
    /// is out or none not out yet is dated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub out_date: Option<String>,
    /// Why no job searches for it: null while one may.
    pub not_searched: Option<NotSearched>,
    /// Releases refused for its missing parts, each counted once.
    pub refusals: u32,
    /// Parts whose release a person picked: no better one replaces their file until the
    /// person asks again.
    pub picked: Vec<PartId>,
    /// RFC 3339, UTC: when the worker's match of a pending want is due. Absent once matched
    /// and while it needs a match.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_at: Option<String>,
    /// Its last search, or while it is not matched its last match try.
    pub last_attempt: Option<Attempt>,
    /// RFC 3339, UTC: when the worker's next search for one of its parts starts, as the
    /// pacing stands now. Absent while one runs and when nothing would search it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_at: Option<String>,
    /// `YYYY-MM-DD`, UTC: the day its first part in scope is out, or was. Absent when none
    /// is dated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released: Option<String>,
    /// While nothing is held, the best release its last search saw and did not take: one for
    /// a film, and for a show one per season of which nothing is held.
    pub best_seen: Vec<BestSeen>,
    /// While canceled, the scope Ask again sets: the one it had before its cancel, or the
    /// whole title when no record of that is kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask_again: Option<Scope>,
}

/// A want's last search or match try.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Attempt {
    /// RFC 3339, UTC.
    pub at: String,
    pub outcome: AttemptOutcome,
}

text_enum! {
    /// What a search or match try came to, in one word.
    pub enum AttemptOutcome ("attempt outcome") {
        /// Its Job still searches or judges.
        Searching = "searching",
        /// Its Job collects Releases to choose among.
        Choosing = "choosing",
        /// A Release was taken.
        Taken = "taken",
        /// In Shadow, a Release was chosen and recorded, not fetched.
        Shadowed = "shadowed",
        /// Releases were judged and none fit.
        NoneFit = "none_fit",
        /// The Trackers asked listed nothing. A Want with a last search is not canceled, so
        /// it still waits on its Feeds and searches.
        NothingFoundYet = "nothing_found_yet",
        /// Its Job ended on a person's Cancel and remove, or its look-up was canceled; the Want
        /// stays open.
        Canceled = "canceled",
        /// Something unexpected: no Tracker answered, an error, or its Release failed.
        Failed = "failed",
        /// The metadata source answered and nothing fits the name and year.
        NotFound = "not_found",
        /// Several Titles fit the name and year: `needs_pick`.
        Several = "several",
        /// The metadata source answered and the match was refused: another Want holds that
        /// Title, or it is kept apart (BEHAVIORS.md 8.17).
        Refused = "refused",
        /// The metadata source did not answer.
        Unanswered = "unanswered",
    }
}

/// The best release one season's last search saw, or a film's, and why it was not taken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct BestSeen {
    /// Null for a film.
    pub season: Option<u32>,
    pub job_id: JobId,
    #[serde(flatten)]
    pub best: BestMissed,
    /// The trackers that offered it. Empty once retention pruned its job's judgments.
    pub indexers: Vec<IndexerId>,
    /// Why it was not taken, in a word or two.
    pub why: String,
}

impl From<Want> for WantDetail {
    fn from(want: Want) -> Self {
        Self {
            want,
            searched_at: None,
            missed: Vec::new(),
            choosing: Vec::new(),
            read_only_media_path: None,
            out_date: None,
            not_searched: None,
            refusals: 0,
            picked: Vec::new(),
            match_at: None,
            last_attempt: None,
            search_at: None,
            released: None,
            best_seen: Vec::new(),
            ask_again: None,
        }
    }
}

text_enum! {
    /// What a held file's want looks for in its place.
    pub enum Seeks ("seeks") {
        /// A higher Level, or a language with more points.
        Better = "better",
        /// At the top Level and over its target.
        Smaller = "smaller",
        /// At the top Level and under its target.
        Larger = "larger",
    }
}

text_enum! {
    /// Why no job searches for a title, named as the [`WantState`] it shows as; Quota spent
    /// shows beside its state.
    pub enum NotSearched ("not searched") {
        NoTracker = "no_tracker",
        /// Its Want is not matched: nothing is searched until it is (BEHAVIORS.md 1.2).
        NotMatched = "not_matched",
        /// The Title's Media path is read-only.
        ReadOnly = "read_only",
        /// The Title's Media path is not loaded: its disk may not be mounted.
        NotLoaded = "not_loaded",
        /// No Media path takes the Title.
        NoPlace = "no_place",
        /// Its Want is canceled: no Part is wanted, a held one included.
        Canceled = "canceled",
        /// Every Tracker used for it spent its daily quota: its `search_at` is the first reset.
        QuotaSpent = "quota_spent",
        /// Every Tracker used for it asked for a pause or has no free turn soon: its
        /// `search_at` is when the first takes a search again.
        RateLimited = "rate_limited",
        /// The Trackers still to ask gave no answer: said of a queued search alone, asked again
        /// at its `waits`.
        Unanswered = "unanswered",
    }
}

impl NotSearched {
    /// No Tracker first, then a Want not matched, then why the Title is unplaceable.
    pub const fn of(has_tracker: bool, matched: bool, unplaceable: Option<Self>) -> Option<Self> {
        if !has_tracker {
            return Some(Self::NoTracker);
        }
        if !matched {
            return Some(Self::NotMatched);
        }
        unplaceable
    }

    /// Whether the search waits for its Trackers and goes on by itself.
    pub const fn waits(self) -> bool {
        matches!(
            self,
            Self::QuotaSpent | Self::RateLimited | Self::Unanswered
        )
    }

    /// As an Event's `change` says it.
    pub const fn words(self) -> &'static str {
        match self {
            Self::NoTracker => "no tracker",
            Self::NotMatched => "not matched",
            Self::ReadOnly => "read-only",
            Self::NotLoaded => "not loaded",
            Self::NoPlace => "no place",
            Self::Canceled => "canceled",
            Self::QuotaSpent => "quota spent",
            Self::RateLimited => "rate limited",
            Self::Unanswered => "not answering",
        }
    }
}

/// A Tracker takes no search now, by its limits or because it gave no answer: why, and until
/// when, Unix seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchWait {
    pub why: NotSearched,
    pub until: i64,
}

/// A job choosing for some of a want's parts: what it has seen and when it chooses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Choosing {
    pub job_id: JobId,
    /// RFC 3339, UTC.
    pub choose_at: String,
    /// Releases kept so far, each better than what is held; one name offered by several
    /// indexers counts once.
    pub releases: u32,
    /// The best of them now.
    pub best: String,
    /// The level it meets, 1 best.
    pub level: u32,
    pub on_target: bool,
    /// Every release kept so far, best first as the job ranks them.
    pub collected: Vec<CollectedRelease>,
}

/// One release a choosing job has kept: one row per name, however many indexers offer it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CollectedRelease {
    pub name: String,
    /// Every indexer that offered it.
    pub indexers: Vec<IndexerId>,
    /// RFC 3339, UTC: its publish time, else when it was first seen.
    pub published_at: String,
    /// The level it meets, 1 best.
    pub level: u32,
    pub on_target: bool,
    /// Size per part.
    // Required once the engine's `collected_release.quality` is NOT NULL.
    pub quality: Option<Quality>,
    /// Its size against the running time of the parts it holds.
    pub rate: Option<Rate>,
    /// Distinct, from the releases of this name.
    pub info_hashes: Vec<InfoHash>,
}

/// Which parts of a title a want covers; those outside are `skipped`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    #[serde(default)]
    pub selection: Selection,
    /// Whether parts announced later join; a chosen season's always do. False for a
    /// film.
    #[serde(default = "default_future")]
    pub future: bool,
    /// Whether season 0 (specials) joins `all` and `future`; off by default. A chosen
    /// season 0 or special counts either way. Only a show has it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub specials: bool,
}

fn is_false(value: &bool) -> bool {
    !value
}

fn default_future() -> bool {
    true
}

impl Default for Scope {
    fn default() -> Self {
        Self {
            selection: Selection::All,
            future: true,
            specials: false,
        }
    }
}

/// `"all"`, or `{"seasons": [2, 3], "seasonless": true}`: whole seasons, never single episodes.
/// An empty choice with `future` on is "future only".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(from = "SelectionText", into = "SelectionText")]
pub enum Selection {
    /// Every part known now.
    #[default]
    All,
    Chosen {
        /// Every part of these seasons, also ones announced later.
        seasons: BTreeSet<u32>,
        /// Every part with no season, also ones announced later.
        seasonless: bool,
    },
}

/// Selection as written: the word `all` or an object.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(
    untagged,
    expecting = "selection takes \"all\" or the seasons, such as {\"seasons\": [1, 2]}"
)]
enum SelectionText {
    All(AllWord),
    Chosen(Chosen),
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum AllWord {
    All,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Chosen {
    #[serde(default)]
    seasons: BTreeSet<u32>,
    /// Single episodes, as wants and events stored before whole seasons only hold them. Read
    /// and left out; [`Scope::asked`] refuses one asked for now.
    #[serde(default, rename = "parts", skip_serializing)]
    #[schemars(skip)]
    _parts: IgnoredAny,
    #[serde(default, skip_serializing_if = "is_false")]
    seasonless: bool,
}

impl From<SelectionText> for Selection {
    fn from(text: SelectionText) -> Self {
        match text {
            SelectionText::All(AllWord::All) => Self::All,
            SelectionText::Chosen(Chosen {
                seasons,
                seasonless,
                ..
            }) => Self::Chosen {
                seasons,
                seasonless,
            },
        }
    }
}

impl From<Selection> for SelectionText {
    fn from(selection: Selection) -> Self {
        match selection {
            Selection::All => Self::All(AllWord::All),
            Selection::Chosen {
                seasons,
                seasonless,
            } => Self::Chosen(Chosen {
                seasons,
                _parts: IgnoredAny,
                seasonless,
            }),
        }
    }
}

/// One episode.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct PartNumber {
    pub season: u32,
    pub number: u32,
}

/// Which Part of a show a file's name holds.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileNumbering {
    Numbered(PartNumber),
    /// A daily show's air date.
    Aired(String),
    /// An anime's Absolute number.
    Absolute(u32),
}

/// When a Part became known, relative to the Want's Scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Announced {
    /// By the time the Title was matched or the Want last re-scoped: the Selection decides.
    Before,
    /// Since then: `future` decides, unless a chosen season names it.
    Later,
    /// In the first listing of a show that listed nothing by then: either decides. Its first
    /// episodes are what "all" asked for, not a back catalog `future` guards.
    First,
}

impl Announced {
    /// `self` for a Part new to a Title of `kind`: [`Self::First`] in place of
    /// [`Self::Later`] while a show `lists_none`. A film has no episodes to come.
    pub fn given(self, kind: Kind, lists_none: bool) -> Self {
        match self {
            Self::Later if kind.is_show() && lists_none => Self::First,
            other => other,
        }
    }
}

impl Scope {
    pub fn includes(&self, part: &Part, announced: Announced) -> bool {
        self.includes_season(part.season, announced)
    }

    /// [`Self::includes`] for a Part of `season` not listed yet.
    pub fn includes_season(&self, season: Option<u32>, announced: Announced) -> bool {
        let in_whole = self.specials || season != Some(0);
        let selected = match &self.selection {
            Selection::All => in_whole && announced != Announced::Later,
            Selection::Chosen {
                seasons,
                seasonless,
            } => season.map_or(*seasonless, |season| seasons.contains(&season)),
        };
        selected || (in_whole && self.future && announced != Announced::Before)
    }

    /// Whether `season` is wanted whole: chosen, or announced later and joined, when every Part
    /// of it in `stored` left `skipped`. `stored` are the Title's Parts as stored, not as
    /// the Library reads them.
    pub fn covers_season(&self, season: Option<u32>, stored: &[Part]) -> bool {
        let mut parts = (stored.iter())
            .filter(|part| part.season == season)
            .peekable();
        !self.is_empty()
            && parts.peek().is_some()
            && (self.includes_season(season, Announced::Before)
                || parts.all(|part| part.state != PartState::Skipped))
    }

    /// How many Parts of `season` are wanted: all of a season it covers whole
    /// ([`Self::covers_season`]), else those announced later that joined.
    pub fn wanted_of(&self, season: Option<u32>, stored: &[Part]) -> usize {
        let whole = self.covers_season(season, stored);
        (stored.iter())
            .filter(|part| part.season == season && !self.is_empty())
            .filter(|part| whole || part.state != PartState::Skipped)
            .count()
    }

    /// The state `part` takes under this Scope: `skipped` outside it. Inside, it keeps its
    /// state, unless it is leaving `skipped`: then `available` with a media file, else
    /// `missing` when its dates say it is `out` ([`crate::part::is_out`]), else `unreleased`.
    pub fn resolve(
        &self,
        part: &Part,
        announced: Announced,
        has_file: bool,
        out: bool,
    ) -> PartState {
        if !self.includes(part, announced) {
            PartState::Skipped
        } else if part.state != PartState::Skipped {
            part.state
        } else if has_file {
            PartState::Available
        } else if out {
            PartState::Missing
        } else {
            PartState::Unreleased
        }
    }

    /// Narrowed to nothing: the Want is canceled.
    pub fn is_empty(&self) -> bool {
        !self.future && self.names_no_known_part()
    }

    /// Covers Parts announced later and none known now.
    pub fn only_later(&self) -> bool {
        self.future && self.names_no_known_part()
    }

    fn names_no_known_part(&self) -> bool {
        matches!(&self.selection, Selection::Chosen { seasons, seasonless }
            if seasons.is_empty() && !seasonless)
    }

    /// The Scope a canceled Want has.
    pub fn nothing() -> Self {
        Self::seasons(BTreeSet::new(), false)
    }

    /// This Scope without the Parts of no season. `listed` are the show's Parts.
    pub fn without_seasonless(&self, listed: &[Part]) -> Self {
        let seasons = match &self.selection {
            Selection::All => (listed.iter().filter_map(|part| part.season))
                .filter(|season| *season > 0 || self.specials)
                .collect(),
            Selection::Chosen { seasons, .. } => seasons.clone(),
        };
        Self {
            selection: Selection::Chosen {
                seasons,
                seasonless: false,
            },
            ..self.clone()
        }
    }

    /// These whole seasons and, with `future`, what is announced later.
    pub fn seasons(seasons: BTreeSet<u32>, future: bool) -> Self {
        Self {
            selection: Selection::Chosen {
                seasons,
                seasonless: false,
            },
            future,
            specials: false,
        }
    }

    /// Deserializes a Scope asked for now, refusing the single episodes [`Selection`] reads
    /// past in a stored one: `#[serde(deserialize_with = "Scope::asked")]`.
    pub fn asked<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let asked = serde_json::Value::deserialize(deserializer)?;
        let parts = asked.pointer("/selection/parts");
        if parts.is_some_and(|parts| parts.as_array().is_none_or(|parts| !parts.is_empty())) {
            return Err(D::Error::custom(
                "a want takes whole seasons, never single episodes: name them in seasons",
            ));
        }
        serde_json::from_value(asked).map_err(D::Error::custom)
    }

    /// The union of this and `asked`: what asking again for a Title makes its Want. `all`
    /// absorbs any choice; a chosen special turns `specials` on, since `all` would drop it.
    pub fn widened(&self, asked: &Scope) -> Self {
        let selection = match (&self.selection, &asked.selection) {
            (Selection::All, _) | (_, Selection::All) => Selection::All,
            (
                Selection::Chosen {
                    seasons,
                    seasonless,
                },
                Selection::Chosen {
                    seasons: more_seasons,
                    seasonless: more_seasonless,
                },
            ) => Selection::Chosen {
                seasons: seasons.union(more_seasons).copied().collect(),
                seasonless: *seasonless || *more_seasonless,
            },
        };
        let special = |scope: &Scope| match &scope.selection {
            Selection::All => false,
            Selection::Chosen { seasons, .. } => seasons.contains(&0),
        };
        let specials = self.specials
            || asked.specials
            || (selection == Selection::All && (special(self) || special(asked)));
        Self {
            selection,
            future: self.future || asked.future,
            specials,
        }
    }

    /// This Scope after `change`. `listed` are the show's Parts. Taking a
    /// season out while it airs ([`season_airing`]) also stops new episodes; a finished one
    /// leaves them as they were.
    pub fn with_seasons(
        &self,
        change: &SeasonChange,
        listed: &[Part],
        status: Option<ShowStatus>,
        today: &str,
    ) -> Self {
        let SeasonChange {
            wanted,
            unwanted,
            new_episodes,
        } = change;
        let specials = !unwanted.contains(&0)
            && (self.specials || (self.selection == Selection::All && wanted.contains(&0)));
        let selection = match &self.selection {
            Selection::All if unwanted.iter().all(|season| *season == 0) => Selection::All,
            Selection::All => Selection::Chosen {
                seasons: (listed.iter().filter_map(|part| part.season))
                    .filter(|season| *season > 0 || self.specials)
                    .chain(wanted.iter().copied())
                    .filter(|season| !unwanted.contains(season))
                    .collect(),
                seasonless: listed.iter().any(|part| part.season.is_none()),
            },
            Selection::Chosen {
                seasons,
                seasonless,
            } => Selection::Chosen {
                seasons: (seasons.union(wanted))
                    .filter(|season| !unwanted.contains(season))
                    .copied()
                    .collect(),
                seasonless: *seasonless,
            },
        };
        let stops = (unwanted.iter()).any(|season| season_airing(*season, status, listed, today));
        Self {
            selection,
            future: !stops && new_episodes.unwrap_or(self.future),
            specials,
        }
    }

    /// Nothing more can come into it, given the show's `status` (unknown counts as running)
    /// and the Parts the source lists. A chosen season closes once the show has ended or a
    /// later season is listed, dated or not; season 0 and seasonless Parts only when the show
    /// ends, since those come at any time. A film's `future` is off, so it is always closed.
    pub fn closed(&self, status: Option<ShowStatus>, parts: &[Part]) -> bool {
        let ended = status == Some(ShowStatus::Ended);
        if self.future {
            return ended;
        }
        let Selection::Chosen {
            seasons,
            seasonless,
            ..
        } = &self.selection
        else {
            return true;
        };
        if *seasonless && !ended {
            return false;
        }
        seasons
            .iter()
            .all(|&season| season_closed(season, status, parts))
    }
}

/// What a person changes of a show's seasons; the rest stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeasonChange {
    pub wanted: BTreeSet<u32>,
    pub unwanted: BTreeSet<u32>,
    pub new_episodes: Option<bool>,
}

/// The seasons of `listed` whose every episode `has`. With `future`, one not out on `today`
/// need not be: it joins by itself.
pub fn whole_seasons(
    listed: &[Part],
    future: bool,
    today: &str,
    has: impl Fn(&Part) -> bool,
) -> BTreeSet<u32> {
    let (had, lacked): (Vec<&Part>, Vec<&Part>) = listed.iter().partition(|part| has(part));
    let lacking: BTreeSet<u32> = (lacked.iter())
        .filter(|part| !future || crate::part::is_out(**part, listed, None, None, today))
        .filter_map(|part| part.season)
        .collect();
    (had.iter().filter_map(|part| part.season))
        .filter(|season| !lacking.contains(season))
        .collect()
}

/// Whether a season is still airing: it is not Closed and lists an episode not out on `today`.
/// Never season 0.
pub fn season_airing(season: u32, status: Option<ShowStatus>, parts: &[Part], today: &str) -> bool {
    season > 0
        && !season_closed(season, status, parts)
        && (parts.iter())
            .filter(|part| part.season == Some(season))
            .any(|part| !crate::part::is_out(part, parts, None, None, today))
}

/// Whether a season is Closed: the show has ended, or the season is not 0 and a later
/// season is listed, dated or not.
pub fn season_closed(season: u32, status: Option<ShowStatus>, parts: &[Part]) -> bool {
    status == Some(ShowStatus::Ended)
        || (season > 0
            && parts
                .iter()
                .any(|part| part.season.is_some_and(|s| s > season)))
}

/// Whether a Part in the Scope counts toward its Want being done: one the source dropped
/// only while it has a file, and one with no `out_day` ([`crate::part::out_day`]) not once
/// the show has ended, since it will never air.
pub fn counts_toward_done(
    part: &Part,
    out_day: Option<i64>,
    dropped: bool,
    status: Option<ShowStatus>,
) -> bool {
    let never_airs = status == Some(ShowStatus::Ended) && out_day.is_none();
    part.state == PartState::Available || !(dropped || never_airs)
}

/// A part a scope change moves into or out of `skipped`: the part as it was, and its new
/// state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PartChange {
    pub part: Part,
    pub to: PartState,
}

/// Where a want stands: its parts in scope, each counted once under its [`WantState`] word.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WantProgress {
    /// Parts in scope.
    pub parts: u32,
    pub available: u32,
    /// Out, and nothing running for it.
    pub missing: u32,
    pub searching: u32,
    /// Searching or missing, its job choosing among releases at its `choose_at`.
    pub choosing: u32,
    /// Downloading, its download not stuck, paused or in error.
    pub downloading: u32,
    /// Downloading, its download paused in the client.
    #[serde(default)]
    pub paused: u32,
    /// Downloading, its download stopped by the client on its own error.
    #[serde(default)]
    pub error: u32,
    /// Downloading, its download stuck with no byte yet.
    #[serde(default)]
    pub not_started: u32,
    /// Downloading, its download stuck with no new byte.
    #[serde(default)]
    pub stalled: u32,
    /// Its release taken, its download not started: not sent yet, or waiting in the client's
    /// queue.
    pub queued: u32,
    pub processing: u32,
    pub unreleased: u32,
    /// Of `available`, those whose file the profile wants better: below its top level, off
    /// its target, a cam, or below every level.
    #[serde(default)]
    pub wants_better: u32,
    /// Of `wants_better`, those of a fulfilled want whose file is off its level's target: they keep
    /// it from Done.
    #[serde(default)]
    pub off_target: u32,
    /// Of its held files that want better, the first reason in [`WantsBetterReason`]'s order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wants_better_reason: Option<WantsBetterReason>,
}

text_enum! {
    /// Why a held file wants better, in the order a want with several reads them: level
    /// first, as a release is judged (2.3), then target.
    #[derive(PartialOrd, Ord)]
    pub enum WantsBetterReason ("wants better reason") {
        // A cam, or a file below every Level, is below the top Level too.
        BelowTopLevel = "below_top_level",
        OffTarget = "off_target",
        /// Never set now: only the Want in an Event an older build stored names it.
        LanguageStanding = "language_standing",
    }
}

/// What a held file is under its Want's Profile, as `judge_held` decides.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Judged {
    /// At the top Level, on its target where it has one, else in range.
    #[default]
    GoodEnough,
    WantsBetter(WantsBetterReason),
    /// Held for a done Want, at a Level whose target it misses: still searched for.
    OffTarget(WantsBetterReason),
}

impl Judged {
    pub fn reason(self) -> Option<WantsBetterReason> {
        match self {
            Self::GoodEnough => None,
            Self::WantsBetter(reason) | Self::OffTarget(reason) => Some(reason),
        }
    }
}

/// A Part's state and what its running Job adds to it: the one rule pages and Wants count
/// a Part by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartActivity {
    /// As it counts, which for a `missing` Part with a running Download is `downloading`.
    pub state: PartState,
    /// Searching or missing, its Job choosing among Releases.
    pub choosing: bool,
    /// Its Release taken and its Download not started.
    pub queued: bool,
    /// Downloading, its Download Stuck.
    pub stuck: Option<StuckKind>,
    /// Downloading and not queued: its Download's state in the client. Stuck wins over it.
    pub client: Option<DownloadState>,
    /// Its Job holds a Shadow choice: it reads `missing`, as with no choice.
    pub shadowed: bool,
    /// Its file, when `state` is `available`.
    pub judged: Judged,
    /// [`counts_toward_done`]: a Part that does not is left out of every count.
    pub counts: bool,
    /// `skipped` in the Scope because its file is gone, named by an open `file_gone`
    /// Warning: it counts as missing until a person answers.
    pub gone: bool,
}

/// What a Part's running Job and stored Download show, read for [`PartActivity::new`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunningJob {
    /// Its running Job is choosing (`Job::choosing`).
    pub choosing: bool,
    /// Its running Job holds a Release the client does not have yet.
    pub taken: bool,
    /// Its stored Download's state in the client.
    pub client: Option<DownloadState>,
    /// Its running Job holds a Shadow choice (`shadowed_at`).
    pub shadowed: bool,
    /// Its stored Download is Stuck.
    pub stuck: Option<StuckKind>,
}

impl PartActivity {
    pub fn new(state: PartState, job: RunningJob) -> Self {
        // A scan that finds an upgrade's held file incomplete leaves the Part `missing` while
        // its Job still runs. `taken` is safe here for a `missing` one: it holds only
        // while the Job has no client download id, so a sent upgrade never reads Queued. Once
        // sent, the writers (`want::set_part_state`, `set_download`) keep Download progress on
        // it only while that Job holds the Download, so progress alone means downloading.
        // Here, not at each call site, since every reader of the activity needs it.
        let may_choose = matches!(state, PartState::Searching | PartState::Missing);
        let shadowed = may_choose && job.shadowed;
        let state = match (state, job.client) {
            _ if shadowed => PartState::Missing,
            (PartState::Missing, Some(_)) => PartState::Downloading,
            _ => state,
        };
        let downloading = state == PartState::Downloading;
        let in_queue = downloading && job.client == Some(DownloadState::Queued);
        // Queued wins, then Stuck, as in `downloadWord`; `stall::observe` already clears a
        // queued or paused one's clock.
        let stuck = job.stuck.filter(|_| downloading && !in_queue);
        Self {
            state,
            choosing: may_choose && job.choosing,
            shadowed,
            queued: match state {
                PartState::Searching | PartState::Missing => job.taken && !shadowed,
                PartState::Downloading => in_queue,
                _ => false,
            },
            stuck,
            client: job.client.filter(|_| downloading && !in_queue),
            // Only `title_list_wanted` and `title_read` judge the held file.
            judged: Judged::GoodEnough,
            counts: true,
            gone: false,
        }
    }
}

impl WantProgress {
    /// `skipped` Parts are not counted, unless [`PartActivity::gone`].
    pub fn of(parts: impl IntoIterator<Item = PartActivity>) -> Self {
        let mut progress = Self::default();
        for part in parts {
            if !part.counts {
                continue;
            }
            if part.state == PartState::Available
                && let Some(reason) = part.judged.reason()
            {
                progress.wants_better += 1;
                progress.off_target += u32::from(matches!(part.judged, Judged::OffTarget(_)));
                progress.wants_better_reason = Some(
                    progress
                        .wants_better_reason
                        .map_or(reason, |first| first.min(reason)),
                );
            }
            let count = match part.state {
                PartState::Skipped if part.gone => &mut progress.missing,
                PartState::Skipped => continue,
                _ if part.choosing => &mut progress.choosing,
                _ if part.queued => &mut progress.queued,
                PartState::Available => &mut progress.available,
                PartState::Missing => &mut progress.missing,
                PartState::Searching => &mut progress.searching,
                PartState::Downloading => match (part.stuck, part.client) {
                    (Some(StuckKind::NotStarted), _) => &mut progress.not_started,
                    (Some(StuckKind::Stalled), _) => &mut progress.stalled,
                    (None, Some(DownloadState::Paused)) => &mut progress.paused,
                    (None, Some(DownloadState::Error)) => &mut progress.error,
                    (None, Some(DownloadState::Completed)) => &mut progress.processing,
                    (None, _) => &mut progress.downloading,
                },
                PartState::Processing => &mut progress.processing,
                PartState::Unreleased => &mut progress.unreleased,
            };
            *count += 1;
            progress.parts += 1;
        }
        progress
    }

    /// `closed` is [`Scope::closed`]: then every Part that counts is held, whatever its
    /// file's quality.
    pub fn done(&self, closed: bool) -> bool {
        closed && self.available == self.parts
    }
}

/// What [`WantState::of`] reads besides a Want's [`WantProgress`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WantFacts {
    pub needs_pick: bool,
    pub matched: bool,
    /// An open `not_merged` Warning is about its Title: a match kept it apart from another
    /// Title, and a person decides (BEHAVIORS.md 8.17).
    pub not_merged: bool,
    /// [`Scope::is_empty`].
    pub canceled: bool,
    /// [`Scope::closed`].
    pub closed: bool,
    /// Its Title lists no Part: a show whose source lists no episode yet.
    pub lists_none: bool,
    /// [`Warning::client_down`](crate::Warning::client_down) is open.
    pub client_down: bool,
    pub no_tracker: bool,
    /// Its Title's Media path is not loaded.
    pub not_loaded: bool,
    /// Its Title's Media path is read-only.
    pub read_only: bool,
    /// No Media path takes its Title.
    pub no_place: bool,
    /// Its held files' running upgrades past Decide, counted as Parts. Their Parts stay
    /// available, so the Want stays done, and the headline still shows their word.
    pub upgrades: WantProgress,
}

text_enum! {
    /// A want's state is the first of these that holds; canceled is read before every other.
    // Plain comments, not docs, on the variants: a doc splits the schema's one ordered
    // `enum`, and the agents' tool list has a size budget. vocabulary.md says each.
    pub enum WantState ("want state") {
        NeedsPick = "needs_pick",
        // Not matched, and its match was kept apart from another Title: a person decides.
        NotMerged = "not_merged",
        NotMatched = "not_matched",
        // A Part's Download is stopped by the client on its own error.
        Error = "error",
        // A Part is queued or downloading while the download client does not answer.
        ClientDown = "client_down",
        NoTracker = "no_tracker",
        // No Job starts for it; one started earlier waits before its Download, and a complete
        // Download before it is placed.
        NotLoaded = "not_loaded",
        // No Job starts for it; one started earlier waits before its Download.
        ReadOnly = "read_only",
        NoPlace = "no_place",
        Stalled = "stalled",
        NotStarted = "not_started",
        // A Part's Download is paused in the client.
        Paused = "paused",
        Downloading = "downloading",
        // No Part downloading, and one or more whose Release is taken and Download not started.
        Queued = "queued",
        Processing = "processing",
        // A Job collects Releases to choose among at its `choose_at`.
        Choosing = "choosing",
        Searching = "searching",
        // A stored record's `shadowed` is a Shadow choice, its `stopped` a canceled
        // Download: both read as their Part does.
        Missing = "missing" (was "shadowed", "stopped", "needs_help"),
        // Everything out is held, and a Part is not out yet or the show lists none.
        Unreleased = "unreleased",
        // Everything is held, and the Scope can still grow.
        MayReturn = "may_return",
        // Everything is held, and a file is off its Level's target: still searched for.
        OffTarget = "off_target",
        // Done: stored `title.completed` snapshots hold this word.
        Available = "available",
        Canceled = "canceled",
    }
}

impl WantState {
    /// No Tracker, Not loaded, Read-only and No place only while it has something to search: a Want
    /// that only waits shows its waiting word. A done Want looks for better only over a
    /// file off target.
    /// A complete Download waits for a place too.
    pub fn of(facts: &WantFacts, progress: &WantProgress) -> Self {
        let (f, p) = (facts, progress);
        let either = |count: fn(&WantProgress) -> u32| count(p) + count(&f.upgrades) > 0;
        let to_upgrade = p.wants_better > 0 && !p.done(f.closed) || p.off_target > 0;
        let to_search = p.choosing + p.searching + p.missing > 0 || to_upgrade;
        let first = [
            // Nothing is in an empty Scope: no other row applies.
            (f.canceled, Self::Canceled),
            (f.needs_pick, Self::NeedsPick),
            (!f.matched && f.not_merged, Self::NotMerged),
            (!f.matched, Self::NotMatched),
            // Before Client down: the client coming back leaves that Download in error.
            (either(|n| n.error), Self::Error),
            (
                f.client_down
                    && either(|n| n.downloading + n.paused + n.not_started + n.stalled + n.queued),
                Self::ClientDown,
            ),
            (to_search && f.no_tracker, Self::NoTracker),
            (
                f.not_loaded && (to_search || either(|n| n.processing)),
                Self::NotLoaded,
            ),
            (to_search && f.read_only, Self::ReadOnly),
            (
                f.no_place && (to_search || either(|n| n.processing)),
                Self::NoPlace,
            ),
            (either(|n| n.stalled), Self::Stalled),
            (either(|n| n.not_started), Self::NotStarted),
            (either(|n| n.paused), Self::Paused),
            (either(|n| n.downloading), Self::Downloading),
            (either(|n| n.queued), Self::Queued),
            (either(|n| n.processing), Self::Processing),
            (p.choosing > 0, Self::Choosing),
            (p.searching > 0, Self::Searching),
            (p.missing > 0, Self::Missing),
            // A show listing no episode has nothing out yet, ended or not.
            (p.unreleased > 0 || f.lists_none, Self::Unreleased),
            (!f.closed, Self::MayReturn),
            (p.off_target > 0, Self::OffTarget),
        ];
        first
            .into_iter()
            .find_map(|(holds, state)| holds.then_some(state))
            .unwrap_or(Self::Available)
    }

    /// Whether the Want is done: Done once a running upgrade's working word is set aside.
    pub fn done(facts: &WantFacts, progress: &WantProgress) -> bool {
        let without = WantFacts {
            upgrades: WantProgress::default(),
            ..*facts
        };
        Self::of(&without, progress) == Self::Available
    }

    /// Its place in the order [`WantState::of`] reads them in, Canceled last: `title_list_wanted`
    /// sorts by it.
    pub fn rank(self) -> usize {
        self as usize
    }

    /// A Title's `want_state`: none for a held Title's canceled Want, which reads what it
    /// holds (BEHAVIORS 1.29).
    pub fn of_title(self, held: bool) -> Option<Self> {
        (!(held && self == Self::Canceled)).then_some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::TitleId;
    use crate::plugin::ReleaseDates;
    use PartState::{Available, Downloading, Missing, Searching, Skipped, Unreleased};

    const BETTER: Judged = Judged::WantsBetter(WantsBetterReason::BelowTopLevel);

    #[test]
    fn progress_counts_parts_in_scope() {
        let progress = of(&[Available, Skipped, Missing, Downloading, Unreleased]);
        assert_eq!(
            progress,
            WantProgress {
                parts: 4,
                available: 1,
                missing: 1,
                downloading: 1,
                unreleased: 1,
                ..WantProgress::default()
            }
        );
        assert!(!progress.done(true));
        assert!(of(&[Available, Skipped]).done(true));
        assert!(!of(&[Available, Skipped]).done(false), "more may come");
        assert!(of(&[Skipped]).done(true), "waiting for nothing");
    }

    #[test]
    fn progress_stored_without_the_judged_counts_reads_them_as_0() {
        let stored = r#"{"parts": 2, "available": 2, "missing": 0, "searching": 0,
            "choosing": 0, "downloading": 0, "queued": 0, "processing": 0, "unreleased": 0,
            "needs_help": 0}"#;
        let progress: WantProgress = serde_json::from_str(stored).unwrap();
        assert_eq!(progress.wants_better, 0);
        assert!(progress.done(true));
        let to_upgrade = WantProgress {
            wants_better: 1,
            ..progress
        };
        assert!(to_upgrade.done(true), "quality plays no part");
    }

    #[test]
    fn a_stuck_download_counts_under_its_stuck_word_not_downloading() {
        let job = |stuck, client| RunningJob {
            stuck: Some(stuck),
            client,
            ..RunningJob::default()
        };
        let progress = WantProgress::of([
            PartActivity::new(Downloading, job(StuckKind::NotStarted, None)),
            PartActivity::new(Downloading, job(StuckKind::NotStarted, None)),
            PartActivity::new(Downloading, job(StuckKind::Stalled, None)),
            PartActivity::new(
                Downloading,
                job(StuckKind::Stalled, Some(DownloadState::Queued)),
            ),
            part(Downloading),
        ]);
        assert_eq!(
            (
                progress.not_started,
                progress.stalled,
                progress.queued,
                progress.downloading
            ),
            (2, 1, 1, 1)
        );
        let facts = WantFacts {
            matched: true,
            ..WantFacts::default()
        };
        assert_eq!(WantState::of(&facts, &progress), WantState::Stalled);
    }

    /// A paused or failed Download's Parts count under its word, never as downloading.
    #[test]
    fn a_paused_or_failed_download_counts_under_its_word_not_downloading() {
        let in_client = |state| {
            PartActivity::new(
                Downloading,
                RunningJob {
                    client: Some(state),
                    ..RunningJob::default()
                },
            )
        };
        let progress = WantProgress::of([
            in_client(DownloadState::Paused),
            in_client(DownloadState::Error),
            in_client(DownloadState::Downloading),
        ]);
        assert_eq!(
            (progress.paused, progress.error, progress.downloading),
            (1, 1, 1)
        );
        let facts = WantFacts {
            matched: true,
            // The error opens the client's Warning.
            client_down: true,
            ..WantFacts::default()
        };
        assert_eq!(WantState::of(&facts, &progress), WantState::Error);
        let paused = WantProgress::of([
            in_client(DownloadState::Paused),
            in_client(DownloadState::Downloading),
        ]);
        let up = WantFacts {
            client_down: false,
            ..facts
        };
        assert_eq!(WantState::of(&up, &paused), WantState::Paused);
        assert_eq!(WantState::of(&facts, &paused), WantState::ClientDown);
    }

    fn of(states: &[PartState]) -> WantProgress {
        WantProgress::of(states.iter().map(|&state| part(state)))
    }

    fn part(state: PartState) -> PartActivity {
        PartActivity::new(state, RunningJob::default())
    }

    #[test]
    fn judged_counts_are_of_held_parts_and_uncounted_parts_are_left_out() {
        let judged = |state, judged| PartActivity {
            judged,
            ..part(state)
        };
        let progress = WantProgress::of([
            judged(Available, BETTER),
            judged(Available, BETTER),
            judged(Missing, BETTER),
            PartActivity {
                counts: false,
                ..part(Missing)
            },
        ]);
        assert_eq!(
            progress,
            WantProgress {
                parts: 3,
                available: 2,
                missing: 1,
                wants_better: 2,
                wants_better_reason: Some(WantsBetterReason::BelowTopLevel),
                ..WantProgress::default()
            }
        );
    }

    /// The Want an older build stored in an Event still reads, though nothing sets it now.
    #[test]
    fn a_stored_language_standing_still_reads() {
        let stored = serde_json::json!("language_standing");
        assert_eq!(
            serde_json::from_value::<WantsBetterReason>(stored).unwrap(),
            WantsBetterReason::LanguageStanding
        );
    }

    /// A show whose files want better for several reasons reads the first, Level
    /// before target.
    #[test]
    fn a_want_reads_the_first_reason_among_its_held_files() {
        use WantsBetterReason::{BelowTopLevel, OffTarget};
        let held = |judged| PartActivity {
            judged,
            ..part(Available)
        };
        let reason_of = |judged: &[Judged]| {
            WantProgress::of(judged.iter().map(|&judged| held(judged))).wants_better_reason
        };
        assert_eq!(reason_of(&[Judged::GoodEnough]), None);
        assert_eq!(
            reason_of(&[Judged::OffTarget(OffTarget), Judged::GoodEnough]),
            Some(OffTarget)
        );
        assert_eq!(
            reason_of(&[
                Judged::OffTarget(OffTarget),
                Judged::WantsBetter(BelowTopLevel),
            ]),
            Some(BelowTopLevel)
        );
    }

    #[test]
    fn a_gone_part_counts_as_missing_and_keeps_its_want_from_done() {
        let gone = PartActivity {
            gone: true,
            ..part(Skipped)
        };
        let progress = WantProgress::of([part(Available), gone, part(Skipped)]);
        assert_eq!(
            progress,
            WantProgress {
                parts: 2,
                available: 1,
                missing: 1,
                ..WantProgress::default()
            }
        );
        assert!(!progress.done(true));
    }

    /// A Part whose Job holds a Shadow choice counts missing, never queued, and a stored
    /// `shadowed` reads Missing.
    #[test]
    fn a_shadow_choice_reads_as_its_part_would_without_it() {
        let job = RunningJob {
            taken: true,
            shadowed: true,
            ..RunningJob::default()
        };
        for state in [PartState::Searching, PartState::Missing] {
            let part = PartActivity::new(state, job);
            assert_eq!((part.state, part.queued), (PartState::Missing, false));
            let progress = WantProgress::of([part]);
            assert_eq!((progress.missing, progress.queued), (1, 0));
        }
        let held = PartActivity::new(PartState::Available, job);
        assert_eq!(held.state, PartState::Available);
        for old in [r#""shadowed""#, r#""stopped""#, r#""needs_help""#] {
            let stored: WantState = serde_json::from_str(old).unwrap();
            assert_eq!(stored, WantState::Missing);
        }
        assert_eq!(serde_json::json!(WantState::Missing), "missing");
    }

    /// From Canceled up: each step makes one more row hold, and the Want reads that row.
    #[test]
    fn a_want_reads_as_the_first_state_that_holds() {
        type Step = fn(&mut WantFacts, &mut WantProgress);
        let steps: [(Step, WantState); 23] = [
            (|_, _| {}, WantState::Canceled),
            (|f, _| f.canceled = false, WantState::Available),
            (
                |_, p| {
                    p.available = 1;
                    p.wants_better = 1;
                    p.off_target = 1;
                    p.parts += 1;
                },
                WantState::OffTarget,
            ),
            (|f, _| f.closed = false, WantState::MayReturn),
            (
                |_, p| {
                    p.unreleased = 1;
                    p.parts += 1;
                },
                WantState::Unreleased,
            ),
            (|_, p| p.missing = 1, WantState::Missing),
            (|_, p| p.searching = 1, WantState::Searching),
            (|_, p| p.choosing = 1, WantState::Choosing),
            (|_, p| p.processing = 1, WantState::Processing),
            (|_, p| p.queued = 1, WantState::Queued),
            (|_, p| p.downloading = 1, WantState::Downloading),
            (|_, p| p.paused = 1, WantState::Paused),
            (|_, p| p.not_started = 1, WantState::NotStarted),
            (|_, p| p.stalled = 1, WantState::Stalled),
            (|f, _| f.no_place = true, WantState::NoPlace),
            (|f, _| f.read_only = true, WantState::ReadOnly),
            (|f, _| f.not_loaded = true, WantState::NotLoaded),
            (|f, _| f.no_tracker = true, WantState::NoTracker),
            (|f, _| f.client_down = true, WantState::ClientDown),
            (|_, p| p.error = 1, WantState::Error),
            (|f, _| f.matched = false, WantState::NotMatched),
            (|f, _| f.not_merged = true, WantState::NotMerged),
            (|f, _| f.needs_pick = true, WantState::NeedsPick),
        ];
        let mut facts = WantFacts {
            matched: true,
            closed: true,
            canceled: true,
            ..WantFacts::default()
        };
        let mut progress = WantProgress::default();
        for (row, (step, want)) in steps.into_iter().enumerate() {
            step(&mut facts, &mut progress);
            assert_eq!(WantState::of(&facts, &progress), want, "row {}", 23 - row);
        }
    }

    /// A refresh's `not_merged` about a matched Title leaves its state alone; only an
    /// unmatched one waits on a person.
    #[test]
    fn not_merged_reads_only_while_unmatched() {
        let progress = WantProgress::default();
        let matched = WantFacts {
            matched: true,
            not_merged: true,
            closed: true,
            ..WantFacts::default()
        };
        assert_eq!(WantState::of(&matched, &progress), WantState::Available);
        let unmatched = WantFacts {
            matched: false,
            ..matched
        };
        assert_eq!(WantState::of(&unmatched, &progress), WantState::NotMerged);
    }

    #[test]
    fn a_done_wants_upgrade_shows_its_working_word_and_it_stays_done() {
        let done = WantFacts {
            matched: true,
            closed: true,
            ..WantFacts::default()
        };
        let held = of(&[Available]);
        let counted = |set: fn(&mut WantProgress)| {
            let mut upgrades = WantProgress::default();
            set(&mut upgrades);
            upgrades
        };
        // An upgrade reads its Download's own word, as a Part does.
        for (upgrades, word, waits_on_client) in [
            (counted(|u| u.queued = 1), WantState::Queued, true),
            (counted(|u| u.downloading = 1), WantState::Downloading, true),
            (counted(|u| u.stalled = 1), WantState::Stalled, true),
            (counted(|u| u.not_started = 1), WantState::NotStarted, true),
            (counted(|u| u.paused = 1), WantState::Paused, true),
            (counted(|u| u.error = 1), WantState::Error, false),
            (counted(|u| u.processing = 1), WantState::Processing, false),
        ] {
            let facts = WantFacts { upgrades, ..done };
            assert_eq!(WantState::of(&facts, &held), word);
            assert!(WantState::done(&facts, &held), "{word}");
            let down = WantFacts {
                client_down: true,
                ..facts
            };
            let read = WantState::of(&down, &held);
            assert_eq!(read == WantState::ClientDown, waits_on_client, "{word}");
        }
        assert!(
            !WantState::done(&WantFacts::default(), &held),
            "not matched"
        );
    }

    #[test]
    fn no_tracker_and_no_place_apply_only_with_something_to_search() {
        let blocked = WantFacts {
            matched: true,
            no_tracker: true,
            no_place: true,
            ..WantFacts::default()
        };
        let waiting = WantProgress {
            parts: 1,
            unreleased: 1,
            ..WantProgress::default()
        };
        assert_eq!(WantState::of(&blocked, &waiting), WantState::Unreleased);
        let better = WantProgress {
            parts: 1,
            available: 1,
            wants_better: 1,
            ..WantProgress::default()
        };
        assert_eq!(WantState::of(&blocked, &better), WantState::NoTracker);
        let done = WantFacts {
            closed: true,
            ..blocked
        };
        assert_eq!(
            WantState::of(&done, &better),
            WantState::Available,
            "a done want searches nothing for better"
        );
        let downloading = WantProgress {
            parts: 1,
            downloading: 1,
            ..WantProgress::default()
        };
        assert_eq!(
            WantState::of(&blocked, &downloading),
            WantState::Downloading
        );
        let client_down = WantFacts {
            client_down: true,
            ..blocked
        };
        assert_eq!(
            WantState::of(&client_down, &downloading),
            WantState::ClientDown
        );
        assert_eq!(WantState::of(&client_down, &waiting), WantState::Unreleased);
    }

    /// A Part of a Want's Title as a test sets it up: its real state, and whether it is in
    /// the Scope is the Scope's to decide.
    #[derive(Clone)]
    struct Listed {
        part: Part,
        judged: Judged,
        announced: Announced,
        dropped: bool,
    }

    fn ep(season: u32, number: u32, state: PartState) -> Listed {
        Listed {
            part: episode(season, number, state),
            judged: Judged::GoodEnough,
            announced: Before,
            dropped: false,
        }
    }

    impl Listed {
        fn judged(self, judged: Judged) -> Self {
            Self { judged, ..self }
        }
        fn later(self) -> Self {
            Self {
                announced: Later,
                ..self
            }
        }
        fn undated(mut self) -> Self {
            self.part.release_dates = ReleaseDates::default();
            self
        }
        fn dropped(self) -> Self {
            Self {
                dropped: true,
                ..self
            }
        }
    }

    fn a_film(state: PartState) -> Listed {
        Listed {
            part: film(state),
            ..ep(0, 0, state)
        }
    }

    const FILM: Scope = Scope {
        selection: Selection::All,
        future: false,
        specials: false,
    };

    const RUNNING: Option<ShowStatus> = Some(ShowStatus::Continuing);
    const ENDED: Option<ShowStatus> = Some(ShowStatus::Ended);

    /// The state a matched Want with `scope` reads, its Title's Parts `listed`.
    fn reads(scope: &Scope, status: Option<ShowStatus>, listed: &[Listed]) -> WantState {
        let known: Vec<Part> = listed
            .iter()
            .filter(|l| !l.dropped)
            .map(|l| l.part.clone())
            .collect();
        let progress = progress_of(scope, status, listed);
        let closed = scope.closed(status, &known);
        let facts = WantFacts {
            matched: true,
            closed,
            canceled: scope.is_empty(),
            lists_none: listed.is_empty(),
            ..WantFacts::default()
        };
        let state = WantState::of(&facts, &progress);
        assert_eq!(
            state == WantState::Available,
            progress.done(closed) && !scope.is_empty() && !listed.is_empty(),
            "Done is done(closed)"
        );
        state
    }

    fn progress_of(scope: &Scope, status: Option<ShowStatus>, listed: &[Listed]) -> WantProgress {
        WantProgress::of(listed.iter().map(|l| {
            let mut part = l.part.clone();
            if !scope.includes(&part, l.announced) {
                part.state = Skipped;
            }
            PartActivity {
                judged: l.judged,
                counts: counts_toward_done(
                    &part,
                    crate::part::out_day(&l.part, listed.iter().map(|l| &l.part), None),
                    l.dropped,
                    status,
                ),
                ..PartActivity::new(part.state, RunningJob::default())
            }
        }))
    }

    fn whole_show(future: bool) -> Scope {
        Scope {
            selection: Selection::All,
            future,
            specials: false,
        }
    }

    #[test]
    fn a_film_not_out_yet_reads_not_out_yet() {
        let film = [a_film(Unreleased)];
        assert_eq!(reads(&FILM, None, &film), WantState::Unreleased);
    }

    #[test]
    fn a_film_out_with_nothing_held_reads_missing() {
        assert_eq!(reads(&FILM, None, &[a_film(Missing)]), WantState::Missing);
        assert_eq!(
            reads(&FILM, None, &[a_film(Searching)]),
            WantState::Searching,
            "or a working word"
        );
    }

    #[test]
    fn a_film_held_is_done_at_once_whatever_its_quality() {
        for judged in [Judged::GoodEnough, BETTER] {
            let held = a_film(Available).judged(judged);
            assert_eq!(reads(&FILM, None, &[held]), WantState::Available);
        }
    }

    #[test]
    fn a_running_show_taking_new_episodes_is_never_done() {
        let show = whole_show(true);
        let held = [ep(1, 1, Available), ep(1, 2, Available)];
        assert_eq!(reads(&show, RUNNING, &held), WantState::MayReturn);
        let next = [ep(1, 1, Available), ep(1, 2, Unreleased).later()];
        assert_eq!(reads(&show, RUNNING, &next), WantState::Unreleased);
        let better = [ep(1, 1, Available).judged(BETTER)];
        assert_eq!(reads(&show, RUNNING, &better), WantState::MayReturn);
        let missing = [ep(1, 1, Missing)];
        assert_eq!(reads(&show, RUNNING, &missing), WantState::Missing);
    }

    #[test]
    fn a_show_of_unknown_status_counts_as_running() {
        let held = [ep(1, 1, Available)];
        assert_eq!(reads(&whole_show(true), None, &held), WantState::MayReturn);
    }

    #[test]
    fn an_ended_show_taking_new_episodes_is_done_once_all_are_held() {
        let show = whole_show(true);
        let held = [ep(1, 1, Available), ep(2, 1, Available).later()];
        assert_eq!(reads(&show, ENDED, &held), WantState::Available);
        let better = [ep(1, 1, Available).judged(BETTER)];
        assert_eq!(reads(&show, ENDED, &better), WantState::Available);
        assert_eq!(
            reads(&show, ENDED, &[ep(1, 1, Missing)]),
            WantState::Missing
        );
    }

    #[test]
    fn a_show_with_new_episodes_off_is_done_once_every_known_one_is_held() {
        let show = whole_show(false);
        let held = [ep(1, 1, Available), ep(2, 1, Missing).later()];
        assert_eq!(reads(&show, RUNNING, &held), WantState::Available);
        let missing = [ep(1, 1, Available), ep(1, 2, Missing)];
        assert_eq!(reads(&show, RUNNING, &missing), WantState::Missing);
    }

    #[test]
    fn a_chosen_season_closes_once_a_later_season_is_listed() {
        let season = chosen(&[1], false);
        let held = [ep(1, 1, Available), ep(1, 2, Available)];
        let later = [held[0].clone(), held[1].clone(), ep(2, 1, Unreleased)];
        assert_eq!(reads(&season, RUNNING, &later), WantState::Available);
        let undated = [held[0].clone(), ep(2, 1, Unreleased).undated()];
        assert_eq!(
            reads(&season, RUNNING, &undated),
            WantState::Available,
            "dated or not"
        );
        let better = [ep(1, 1, Available).judged(BETTER), ep(2, 1, Unreleased)];
        assert_eq!(reads(&season, RUNNING, &better), WantState::Available);
    }

    #[test]
    fn the_last_chosen_season_of_a_running_show_may_still_grow() {
        let season = chosen(&[2], false);
        let held = [ep(1, 1, Available), ep(2, 1, Available)];
        assert_eq!(reads(&season, RUNNING, &held), WantState::MayReturn);
        let next = [ep(2, 1, Available), ep(2, 2, Unreleased).later()];
        assert_eq!(reads(&season, RUNNING, &next), WantState::Unreleased);
    }

    #[test]
    fn a_chosen_season_of_an_ended_show_closes() {
        let season = chosen(&[2], false);
        let held = [ep(1, 1, Missing), ep(2, 1, Available)];
        assert_eq!(reads(&season, ENDED, &held), WantState::Available);
        let missing = [ep(2, 1, Available), ep(2, 2, Missing)];
        assert_eq!(reads(&season, ENDED, &missing), WantState::Missing);
    }

    #[test]
    fn new_episodes_only_on_a_running_show_is_never_done() {
        let future = chosen(&[], true);
        let held = [ep(1, 1, Missing), ep(2, 1, Available).later()];
        assert_eq!(reads(&future, RUNNING, &held), WantState::MayReturn);
        assert_eq!(
            reads(&future, RUNNING, &[]),
            WantState::Unreleased,
            "none listed yet"
        );
        let next = [ep(2, 1, Unreleased).later()];
        assert_eq!(reads(&future, RUNNING, &next), WantState::Unreleased);
    }

    /// A show whose source lists no episode yet never reads Available.
    #[test]
    fn a_show_listing_no_episode_reads_unreleased() {
        for scope in [whole_show(true), whole_show(false), chosen(&[1], true)] {
            for status in [RUNNING, ENDED, None] {
                assert_eq!(reads(&scope, status, &[]), WantState::Unreleased);
            }
        }
    }

    #[test]
    fn new_episodes_only_on_an_ended_show_is_done_once_what_it_took_is_held() {
        let future = chosen(&[], true);
        let held = [ep(1, 1, Missing), ep(2, 1, Available).later()];
        assert_eq!(reads(&future, ENDED, &held), WantState::Available);
        let better = [ep(2, 1, Available).later().judged(BETTER)];
        assert_eq!(reads(&future, ENDED, &better), WantState::Available);
    }

    #[test]
    fn with_specials_off_season_0_does_not_count() {
        let parts = [ep(0, 1, Missing), ep(1, 1, Available)];
        assert_eq!(
            reads(&whole_show(false), RUNNING, &parts),
            WantState::Available
        );
        let later = [ep(0, 2, Missing).later(), ep(1, 1, Available)];
        assert_eq!(
            reads(&whole_show(true), ENDED, &later),
            WantState::Available
        );
    }

    #[test]
    fn season_0_counts_when_asked_for_and_closes_only_when_the_show_ends() {
        let specials = Scope {
            specials: true,
            ..whole_show(false)
        };
        let parts = [ep(0, 1, Missing), ep(1, 1, Available)];
        assert_eq!(reads(&specials, RUNNING, &parts), WantState::Missing);
        let season_0 = chosen(&[0], false);
        let held = [ep(0, 1, Available), ep(1, 1, Available)];
        assert_eq!(
            reads(&season_0, RUNNING, &held),
            WantState::MayReturn,
            "a later season does not close it"
        );
        assert_eq!(reads(&season_0, ENDED, &held), WantState::Available);
    }

    #[test]
    fn a_scope_narrowed_to_nothing_reads_canceled() {
        let nothing = chosen(&[], false);
        assert!(nothing.is_empty());
        let held = [ep(1, 1, Available), ep(1, 2, Missing)];
        assert_eq!(reads(&nothing, RUNNING, &held), WantState::Canceled);
        assert_eq!(
            reads(&nothing, None, &[a_film(Available)]),
            WantState::Canceled
        );
        assert!(!chosen(&[], true).is_empty(), "new episodes only");
        assert!(!chosen(&[1], false).is_empty());
        assert!(Scope::nothing().is_empty());
        let unmatched = WantFacts {
            canceled: true,
            ..WantFacts::default()
        };
        assert_eq!(
            WantState::of(&unmatched, &WantProgress::default()),
            WantState::Canceled,
            "not Not matched"
        );
    }

    #[test]
    fn widening_takes_the_union() {
        let one = chosen(&[1], false);
        assert_eq!(one.widened(&chosen(&[2], true)), chosen(&[1, 2], true));
        assert_eq!(Scope::nothing().widened(&one), one, "asked after cancel");
        assert_eq!(one.widened(&Scope::nothing()), one);
        let all = Scope {
            future: false,
            ..Scope::default()
        };
        assert_eq!(one.widened(&all), all, "all absorbs a choice");
        assert_eq!(
            all.widened(&chosen(&[0], false)),
            Scope {
                specials: true,
                ..all.clone()
            },
            "a chosen special stays in"
        );
    }

    #[test]
    fn an_undated_part_waits_on_a_running_show_and_does_not_count_on_an_ended_one() {
        let show = whole_show(false);
        let parts = [ep(1, 1, Available), ep(1, 2, Unreleased).undated()];
        assert_eq!(reads(&show, RUNNING, &parts), WantState::Unreleased);
        assert_eq!(reads(&show, ENDED, &parts), WantState::Available);
    }

    #[test]
    fn a_dropped_part_counts_only_with_a_file() {
        let show = whole_show(false);
        let missing = [ep(1, 1, Available), ep(1, 2, Missing).dropped()];
        assert_eq!(reads(&show, RUNNING, &missing), WantState::Available);
        let held = [ep(1, 1, Available), ep(1, 2, Available).dropped()];
        let progress = progress_of(&show, RUNNING, &held);
        assert_eq!((progress.parts, progress.available), (2, 2), "counted");
    }

    use crate::id::PartId;
    use Announced::{Before, First, Later};

    fn episode(season: u32, number: u32, state: PartState) -> Part {
        Part {
            id: PartId::generate(),
            title_id: TitleId::generate(),
            state,
            season: Some(season),
            number: Some(number),
            name: None,
            release_dates: ReleaseDates {
                digital: Some("2025-01-01".into()),
                ..ReleaseDates::default()
            },
            absolute: None,
            tvdb_id: None,
        }
    }

    fn unreleased(season: u32, number: u32) -> Part {
        Part {
            release_dates: ReleaseDates {
                digital: Some("2099-01-01".into()),
                ..ReleaseDates::default()
            },
            ..episode(season, number, Skipped)
        }
    }

    fn film(state: PartState) -> Part {
        Part {
            season: None,
            number: None,
            ..episode(0, 0, state)
        }
    }

    fn scope(json: &str) -> Scope {
        serde_json::from_str(json).unwrap()
    }

    fn chosen(seasons: &[u32], future: bool) -> Scope {
        Scope::seasons(seasons.iter().copied().collect(), future)
    }

    /// The add dialog counts episodes with `inScope` in ui/src/scope-adding.ts; its test
    /// reads the same cases, so the two rules cannot drift apart.
    #[test]
    fn includes_matches_the_shared_cases() {
        #[derive(Deserialize)]
        struct Case {
            scope: Scope,
            part: PartNumber,
            #[serde(rename = "in")]
            included: bool,
        }
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("scope-includes.cases.json")).unwrap();
        for case in cases {
            let part = episode(case.part.season, case.part.number, Missing);
            assert_eq!(
                case.scope.includes(&part, Before),
                case.included,
                "{:?} {:?}",
                case.scope,
                case.part
            );
        }
    }

    #[test]
    fn scope_reads_from_words_and_objects() {
        assert_eq!(scope("{}"), Scope::default());
        assert_eq!(scope(r#"{"selection": "all"}"#), Scope::default());
        assert_eq!(
            scope(r#"{"selection": {"seasons": [3, 2, 2]}, "future": false}"#),
            chosen(&[2, 3], false)
        );
        assert_eq!(scope(r#"{"selection": {}}"#), chosen(&[], true));
        for bad in [
            r#"{"selection": "everything"}"#,
            r#"{"selection": {"season": [1]}}"#,
            r#"{"futur": true}"#,
            r#""all""#,
        ] {
            assert!(serde_json::from_str::<Scope>(bad).is_err(), "{bad} parsed");
        }
    }

    #[test]
    fn single_episodes_read_from_a_stored_scope_and_are_refused_in_an_asked_one() {
        #[derive(Debug, Deserialize)]
        struct Input {
            #[serde(deserialize_with = "Scope::asked")]
            scope: Scope,
        }
        let one = r#"{"selection": {"seasons": [2], "parts": [{"season": 1, "number": 4}]}}"#;
        assert_eq!(scope(one), chosen(&[2], true));
        let refused = serde_json::from_str::<Input>(&format!(r#"{{"scope": {one}}}"#));
        assert!(refused.unwrap_err().to_string().contains("whole seasons"));
        let none = r#"{"scope": {"selection": {"seasons": [2], "parts": []}}}"#;
        let asked = serde_json::from_str::<Input>(none).unwrap();
        assert_eq!(asked.scope, chosen(&[2], true));
    }

    #[test]
    fn a_season_is_whole_when_every_episode_has_it_or_is_yet_to_come() {
        let listed = [
            episode(1, 1, Available),
            episode(1, 2, Available),
            episode(2, 1, Available),
            episode(2, 2, Skipped),
            unreleased(3, 2),
            Part {
                state: Available,
                ..episode(3, 1, Available)
            },
        ];
        let whole = |future| {
            super::whole_seasons(&listed, future, "2026-12-22", |part| {
                part.state == Available
            })
        };
        assert_eq!(whole(true), BTreeSet::from([1, 3]));
        assert_eq!(whole(false), BTreeSet::from([1]));
    }

    #[test]
    fn seasonless_parts_join_a_chosen_scope_only_when_it_names_them() {
        let loose = Part {
            number: Some(7),
            ..film(Missing)
        };
        let seasons = chosen(&[1], false);
        let mut with = seasons.clone();
        if let Selection::Chosen { seasonless, .. } = &mut with.selection {
            *seasonless = true;
        }
        assert!(!seasons.includes(&loose, Before));
        assert!(with.includes(&loose, Before) && with.includes(&loose, Later));
        assert!(Scope::default().includes(&loose, Before));
        assert_eq!(seasons.widened(&with), with);

        let only = scope(r#"{"selection": {"seasonless": true}, "future": false}"#);
        assert!(!only.is_empty(), "seasonless parts alone are not a cancel");

        let later_season = [ep(1, 1, Available).part, ep(3, 1, Missing).part];
        assert!(seasons.closed(RUNNING, &later_season));
        assert!(
            !with.closed(RUNNING, &later_season),
            "more may come with no season"
        );
        assert!(!only.closed(RUNNING, &later_season));
        assert!(with.closed(ENDED, &later_season));
        assert_eq!(
            serde_json::to_value(&seasons).unwrap()["selection"],
            serde_json::json!({"seasons": [1]})
        );
    }

    #[test]
    fn scope_round_trips() {
        for scope in [Scope::default(), chosen(&[2, 3], false), chosen(&[], true)] {
            let json = serde_json::to_string(&scope).unwrap();
            assert_eq!(
                serde_json::from_str::<Scope>(&json).unwrap(),
                scope,
                "{json}"
            );
        }
        assert_eq!(
            serde_json::to_value(Scope::default()).unwrap(),
            serde_json::json!({"selection": "all", "future": true})
        );
    }

    #[test]
    fn all_takes_known_parts_and_future_decides_later_ones() {
        let part = episode(1, 1, Missing);
        for future in [true, false] {
            let all = Scope {
                selection: Selection::All,
                future,
                specials: false,
            };
            assert!(all.includes(&part, Before), "future {future}");
            assert_eq!(all.includes(&part, Later), future, "future {future}");
        }
    }

    #[test]
    fn a_title_listing_nothing_takes_its_first_parts_as_before_or_later() {
        assert_eq!(Later.given(Kind::Show, true), First);
        assert_eq!(Later.given(Kind::Film, true), Later);
        assert_eq!(Later.given(Kind::Show, false), Later);
        assert_eq!(Before.given(Kind::Show, true), Before);
        let part = episode(1, 1, Missing);
        let whole_only = Scope {
            future: false,
            ..Scope::default()
        };
        assert!(whole_only.includes(&part, First));
        let new_only = chosen(&[], true);
        assert!(new_only.includes(&part, First));
        assert!(!chosen(&[2], false).includes(&part, First));
    }

    #[test]
    fn chosen_seasons_combine() {
        let scope = chosen(&[2, 3], false);
        assert!(scope.includes(&episode(2, 1, Missing), Before));
        assert!(scope.includes(&episode(3, 9, Missing), Before));
        assert!(!scope.includes(&episode(1, 3, Missing), Before));
        assert!(!scope.includes(&episode(4, 4, Missing), Before));
        assert!(
            !scope.includes(&episode(4, 1, Missing), Later),
            "future off"
        );
    }

    #[test]
    fn a_chosen_season_takes_its_later_parts_even_with_future_off() {
        let scope = chosen(&[3], false);
        assert!(scope.includes(&episode(3, 10, Missing), Later));
        assert!(!scope.includes(&episode(1, 5, Missing), Later));
    }

    #[test]
    fn future_only_skips_known_parts_and_takes_later_ones() {
        let scope = chosen(&[], true);
        assert!(!scope.includes(&episode(1, 1, Missing), Before));
        assert!(scope.includes(&episode(5, 1, Missing), Later));
    }

    #[test]
    fn specials_join_a_whole_show_only_when_asked_or_chosen() {
        let special = episode(0, 1, Missing);
        assert!(!Scope::default().includes(&special, Before));
        assert!(!Scope::default().includes(&special, Later), "nor follow");
        let with = scope(r#"{"selection": "all", "specials": true}"#);
        assert!(with.includes(&special, Before) && with.includes(&special, Later));
        assert!(with.includes(&episode(1, 1, Missing), Before));
        assert!(chosen(&[0], false).includes(&special, Before));
        assert!(!chosen(&[1], true).includes(&special, Later));
        assert_eq!(
            serde_json::to_value(&with).unwrap(),
            serde_json::json!({"selection": "all", "future": true, "specials": true})
        );
    }

    #[test]
    fn a_film_is_in_with_all_and_out_of_any_choice() {
        assert!(Scope::default().includes(&film(Missing), Before));
        assert!(!chosen(&[0, 1], false).includes(&film(Missing), Before));
    }

    #[test]
    fn resolve_skips_outside_and_keeps_inside() {
        let scope = chosen(&[2], false);
        for state in PartState::ALL {
            let outside = episode(1, 1, *state);
            assert_eq!(scope.resolve(&outside, Before, true, true), Skipped);
            let inside = episode(2, 1, *state);
            if *state != Skipped {
                assert_eq!(
                    scope.resolve(&inside, Before, false, true),
                    *state,
                    "{state}"
                );
            }
        }
    }

    #[test]
    fn resolve_gives_a_part_leaving_skipped_its_real_state() {
        let all = Scope::default();
        assert_eq!(
            all.resolve(&episode(1, 1, Skipped), Before, true, true),
            Available
        );
        assert_eq!(
            all.resolve(&episode(1, 1, Skipped), Before, false, true),
            Missing
        );
        assert_eq!(
            all.resolve(&unreleased(1, 2), Before, false, false),
            Unreleased
        );
        assert_eq!(
            all.resolve(&unreleased(1, 2), Later, false, false),
            Unreleased
        );
    }
}

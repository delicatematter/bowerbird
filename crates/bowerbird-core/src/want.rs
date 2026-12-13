use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::{IndexerId, JobId, MediaPathId, WantId};
use crate::missed::Missed;
use crate::parsed_release::Quality;
use crate::part::{Part, PartState};
use crate::release::InfoHash;
use crate::text_enum;
use crate::title::Title;

/// Its Profile is its Title's `profile_id`, which stays with the Title once the Want is gone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Want {
    pub id: WantId,
    pub title: Title,
    pub scope: Scope,
    /// False until a metadata source matches the Title; the Parts come with the match.
    pub matched: bool,
    pub progress: WantProgress,
    /// One word for where it stands, the same in every answer and on every page.
    pub state: WantState,
    /// RFC 3339, UTC.
    pub added_at: String,
}

/// A Want with what only `want_list` and `want_get` read: its last search and what its
/// Jobs saw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct WantDetail {
    #[serde(flatten)]
    pub want: Want,
    /// When a Job last searched for any of its Parts; RFC 3339, UTC.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub searched_at: Option<String>,
    /// For its missing Parts whose last search took nothing, what that search saw, newest
    /// first.
    pub missed: Vec<Missed>,
    /// Jobs collecting Releases better than what is held, to choose among at `choose_at`.
    pub collecting: Vec<Collecting>,
    /// The read-only Media path it waits on, while its `state` is `read_only`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only_media_path: Option<MediaPathId>,
    /// `YYYY-MM-DD`, UTC: the day its first Part not out yet is out. Absent when every Part
    /// is out or none not out yet is dated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub out_date: Option<String>,
    /// Why no Job searches for it: null while one may.
    pub not_searched: Option<NotSearched>,
    /// RFC 3339, UTC: when the worker's match of a pending Want is due. Absent once matched
    /// and while it waits for a pick.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_at: Option<String>,
}

impl From<Want> for WantDetail {
    fn from(want: Want) -> Self {
        Self {
            want,
            searched_at: None,
            missed: Vec::new(),
            collecting: Vec::new(),
            read_only_media_path: None,
            out_date: None,
            not_searched: None,
            match_at: None,
        }
    }
}

text_enum! {
    /// Why no Job searches for a Title.
    pub enum NotSearched ("not searched") {
        NoIndexer = "no_indexer",
        /// The Title's Media path is read-only.
        NotPlaceable = "not_placeable",
    }
}

impl NotSearched {
    /// No Indexer first, then a read-only Media path.
    pub fn of(has_indexer: bool, read_only: bool) -> Option<Self> {
        if !has_indexer {
            return Some(Self::NoIndexer);
        }
        read_only.then_some(Self::NotPlaceable)
    }

    /// As an Event's `change` says it.
    pub const fn words(self) -> &'static str {
        match self {
            Self::NoIndexer => "no Indexer",
            Self::NotPlaceable => "not placeable",
        }
    }
}

/// A Job collecting for some of a Want's Parts: what it has seen and when it chooses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Collecting {
    pub job_id: JobId,
    /// RFC 3339, UTC.
    pub choose_at: String,
    /// Releases kept so far, each better than what is held; one name offered by several
    /// Indexers counts once.
    pub releases: u32,
    /// The best of them now.
    pub best: String,
    /// The Level it meets, 1 best.
    pub level: u32,
    pub on_target: bool,
    /// Every Release kept so far, best first as the Job ranks them.
    pub collected: Vec<CollectedRelease>,
}

/// One Release a collecting Job has kept: one row per name, however many Indexers offer it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CollectedRelease {
    pub name: String,
    /// Every Indexer that offered it.
    pub indexers: Vec<IndexerId>,
    /// RFC 3339, UTC: its publish time, else when it was first seen.
    pub published_at: String,
    /// The Level it meets, 1 best.
    pub level: u32,
    pub on_target: bool,
    /// Size per Part.
    // #437: required once the engine's `collected_release.quality` is NOT NULL.
    pub quality: Option<Quality>,
    /// Its size against the running time of the Parts it holds.
    pub bytes_per_hour: Option<u64>,
    /// Distinct, from the Releases of this name.
    pub info_hashes: Vec<InfoHash>,
}

/// Which Parts of a Title a Want covers: a Selection of the Parts known now, and whether
/// Parts announced later join. Parts outside are `skipped`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    #[serde(default)]
    pub selection: Selection,
    /// Whether Parts announced later join, unless a chosen season already names them. False for
    /// a film.
    #[serde(default = "default_future")]
    pub future: bool,
    /// Whether season 0 (specials) joins `all` and `future`. Off by default: specials are
    /// rarely what a request for a whole show means. A chosen season 0 or special counts
    /// either way. Only a show has it.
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

/// `"all"`, or `{"seasons": [2, 3], "parts": [{"season": 1, "number": 4}]}`. Seasons and
/// Parts combine; an empty choice with `future` on is "future only".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(from = "SelectionText", into = "SelectionText")]
pub enum Selection {
    /// Every Part known now.
    #[default]
    All,
    Chosen {
        /// Every Part of these seasons, also ones announced later.
        seasons: BTreeSet<u32>,
        parts: BTreeSet<PartNumber>,
    },
}

/// Selection as written: the word `all` or an object.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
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
    #[serde(default)]
    parts: BTreeSet<PartNumber>,
}

impl From<SelectionText> for Selection {
    fn from(text: SelectionText) -> Self {
        match text {
            SelectionText::All(AllWord::All) => Self::All,
            SelectionText::Chosen(Chosen { seasons, parts }) => Self::Chosen { seasons, parts },
        }
    }
}

impl From<Selection> for SelectionText {
    fn from(selection: Selection) -> Self {
        match selection {
            Selection::All => Self::All(AllWord::All),
            Selection::Chosen { seasons, parts } => Self::Chosen(Chosen { seasons, parts }),
        }
    }
}

/// Where a Part of a show sits, e.g. S01E04.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct PartNumber {
    pub season: u32,
    pub number: u32,
}

/// Which Part of a show a file's name holds.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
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
}

impl Scope {
    pub fn includes(&self, part: &Part, announced: Announced) -> bool {
        let in_whole = self.specials || part.season != Some(0);
        let selected = match &self.selection {
            Selection::All => in_whole && announced == Announced::Before,
            Selection::Chosen { seasons, parts } => part.season.is_some_and(|season| {
                seasons.contains(&season)
                    || part
                        .number
                        .is_some_and(|number| parts.contains(&PartNumber { season, number }))
            }),
        };
        selected || (in_whole && self.future && announced == Announced::Later)
    }

    /// The state `part` takes under this Scope: `skipped` outside it. Inside, it keeps its
    /// state, unless it is leaving `skipped`: then `available` with a media file, else
    /// `missing` once out on `today`, else `unreleased`.
    pub fn resolve(
        &self,
        part: &Part,
        announced: Announced,
        has_file: bool,
        today: &str,
    ) -> PartState {
        if !self.includes(part, announced) {
            PartState::Skipped
        } else if part.state != PartState::Skipped {
            part.state
        } else if has_file {
            PartState::Available
        } else if part.release_dates.is_out(today) {
            PartState::Missing
        } else {
            PartState::Unreleased
        }
    }
}

/// A Part a Scope change moves into or out of `skipped`: the Part as it was, and its new
/// state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PartChange {
    pub part: Part,
    pub to: PartState,
}

/// Where a Want stands: its Parts in scope, each counted once under its [`WantState`] word.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WantProgress {
    /// Parts in scope.
    pub parts: u32,
    pub available: u32,
    /// Out, and nothing running for it.
    pub missing: u32,
    pub searching: u32,
    /// Searching, its Job collecting Releases to choose among at its `choose_at`.
    pub choosing: u32,
    pub downloading: u32,
    /// Its Release taken, its Download not started: not sent yet, or waiting in the client's
    /// queue.
    pub queued: u32,
    pub processing: u32,
    pub unreleased: u32,
    pub needs_help: u32,
}

/// A Part's state and what its running Job adds to it: the one rule pages and Wants count
/// a Part by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartActivity {
    pub state: PartState,
    /// Searching, its Job collecting Releases to choose among.
    pub choosing: bool,
    /// Its Release taken and its Download not started.
    pub queued: bool,
}

/// What a Part's running Job and stored Download show, read for [`PartActivity::new`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunningJob {
    /// Its running Job collects (`Job::collecting`).
    pub collecting: bool,
    /// Its running Job holds a Release the client does not have yet.
    pub taken: bool,
    /// Its Download waits in the client's queue.
    pub in_queue: bool,
}

impl PartActivity {
    pub fn new(state: PartState, job: RunningJob) -> Self {
        Self {
            state,
            choosing: state == PartState::Searching && job.collecting,
            queued: match state {
                PartState::Searching => job.taken,
                PartState::Downloading => job.in_queue,
                _ => false,
            },
        }
    }
}

impl WantProgress {
    /// `skipped` Parts are outside the Scope and not counted.
    pub fn of(parts: impl IntoIterator<Item = PartActivity>) -> Self {
        let mut progress = Self::default();
        for part in parts {
            let count = match part.state {
                PartState::Skipped => continue,
                _ if part.choosing => &mut progress.choosing,
                _ if part.queued => &mut progress.queued,
                PartState::Available => &mut progress.available,
                PartState::Missing => &mut progress.missing,
                PartState::Searching => &mut progress.searching,
                PartState::Downloading => &mut progress.downloading,
                PartState::Processing => &mut progress.processing,
                PartState::Unreleased => &mut progress.unreleased,
                PartState::NeedsHelp => &mut progress.needs_help,
            };
            *count += 1;
            progress.parts += 1;
        }
        progress
    }

    /// Nothing it asked for is missing: a matched Want in this state goes away.
    pub fn fulfilled(&self) -> bool {
        self.available == self.parts
    }
}

text_enum! {
    /// Where a Want stands, in one word: the first of these that holds for it or for any
    /// Part it covers.
    pub enum WantState ("want state") {
        /// Its name fits several Titles and nobody has picked one.
        NeedsPick = "needs_pick",
        /// No metadata source has matched it yet.
        NotMatched = "not_matched",
        NeedsHelp = "needs_help",
        Downloading = "downloading",
        /// No Part downloading, and one or more whose Release is taken and Download not started.
        Queued = "queued",
        Processing = "processing",
        /// Its Title's Media path is read-only: no Job starts for it; one started earlier waits
        /// before its Download. Only an answer that knows the Media paths says so
        /// ([`WantState::on_read_only_media_path`]).
        ReadOnly = "read_only",
        /// A Job collects Releases to choose among at its `choose_at`.
        Choosing = "choosing",
        Searching = "searching",
        Missing = "missing",
        /// Nothing it covers is out yet, or no Part is known.
        Unreleased = "unreleased",
        Available = "available",
    }
}

impl WantState {
    pub fn of(needs_pick: bool, matched: bool, progress: &WantProgress) -> Self {
        let p = progress;
        let first = [
            (needs_pick, Self::NeedsPick),
            (!matched, Self::NotMatched),
            (p.needs_help > 0, Self::NeedsHelp),
            (p.downloading > 0, Self::Downloading),
            (p.queued > 0, Self::Queued),
            (p.processing > 0, Self::Processing),
            (p.choosing > 0, Self::Choosing),
            (p.searching > 0, Self::Searching),
            (p.missing > 0, Self::Missing),
            (p.unreleased > 0 || p.parts == 0, Self::Unreleased),
        ];
        first
            .into_iter()
            .find_map(|(holds, state)| holds.then_some(state))
            .unwrap_or(Self::Available)
    }

    /// What it reads as while its Title's Media path is read-only: a word that waits on a search
    /// or a Download becomes `ReadOnly`, since none starts there.
    pub fn on_read_only_media_path(self) -> Self {
        match self {
            Self::Choosing | Self::Searching | Self::Missing => Self::ReadOnly,
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::TitleId;
    use crate::plugin::ReleaseDates;
    use PartState::{
        Available, Downloading, Missing, NeedsHelp, Processing, Searching, Skipped, Unreleased,
    };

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
        assert!(!progress.fulfilled());
        assert!(of(&[Available, Skipped]).fulfilled());
        assert!(of(&[Skipped]).fulfilled(), "waiting for nothing");
        assert!(!of(&[NeedsHelp]).fulfilled());
    }

    fn of(states: &[PartState]) -> WantProgress {
        WantProgress::of(states.iter().map(|&state| part(state)))
    }

    fn part(state: PartState) -> PartActivity {
        PartActivity::new(state, RunningJob::default())
    }

    const CHOOSING: PartActivity = PartActivity {
        state: Searching,
        choosing: true,
        queued: false,
    };
    const QUEUED: PartActivity = PartActivity {
        state: Downloading,
        choosing: false,
        queued: true,
    };

    #[test]
    fn a_want_reads_as_the_first_state_that_holds() {
        let state = |parts: &[PartActivity]| {
            WantState::of(false, true, &WantProgress::of(parts.iter().copied()))
        };
        let every = [
            part(Available),
            part(Unreleased),
            part(Missing),
            part(Searching),
            CHOOSING,
            part(Processing),
            QUEUED,
            part(Downloading),
            part(NeedsHelp),
        ];
        let expected = [
            WantState::Available,
            WantState::Unreleased,
            WantState::Missing,
            WantState::Searching,
            WantState::Choosing,
            WantState::Processing,
            WantState::Queued,
            WantState::Downloading,
            WantState::NeedsHelp,
        ];
        // A show with Parts in every state up to one reads as that one.
        for (at, want) in expected.iter().enumerate() {
            assert_eq!(state(&every[..=at]), *want, "{:?}", &every[..=at]);
        }
        assert_eq!(state(&[part(Skipped)]), WantState::Unreleased, "no Part");
        assert_eq!(state(&[]), WantState::Unreleased, "no Part known");
        let progress = WantProgress::of(every);
        assert_eq!(
            WantState::of(false, false, &progress),
            WantState::NotMatched
        );
        assert_eq!(WantState::of(true, false, &progress), WantState::NeedsPick);
        assert_eq!(
            (progress.choosing, progress.searching, progress.queued),
            (1, 1, 1)
        );
    }

    use crate::id::PartId;
    use Announced::{Before, Later};

    const TODAY: &str = "2026-12-11";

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

    fn chosen(seasons: &[u32], parts: &[(u32, u32)], future: bool) -> Scope {
        Scope {
            selection: Selection::Chosen {
                seasons: seasons.iter().copied().collect(),
                parts: parts
                    .iter()
                    .map(|&(season, number)| PartNumber { season, number })
                    .collect(),
            },
            future,
            specials: false,
        }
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
            chosen(&[2, 3], &[], false)
        );
        assert_eq!(
            scope(r#"{"selection": {"parts": [{"season": 1, "number": 4}]}}"#),
            chosen(&[], &[(1, 4)], true)
        );
        assert_eq!(scope(r#"{"selection": {}}"#), chosen(&[], &[], true));
        for bad in [
            r#"{"selection": "everything"}"#,
            r#"{"selection": {"season": [1]}}"#,
            r#"{"selection": {"parts": [{"season": 1}]}}"#,
            r#"{"futur": true}"#,
            r#""all""#,
        ] {
            assert!(serde_json::from_str::<Scope>(bad).is_err(), "{bad} parsed");
        }
    }

    #[test]
    fn scope_round_trips() {
        for scope in [
            Scope::default(),
            chosen(&[2, 3], &[(1, 4)], false),
            chosen(&[], &[], true),
        ] {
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
    fn chosen_seasons_and_parts_combine() {
        let scope = chosen(&[2, 3], &[(1, 4)], false);
        assert!(scope.includes(&episode(2, 1, Missing), Before));
        assert!(scope.includes(&episode(3, 9, Missing), Before));
        assert!(scope.includes(&episode(1, 4, Missing), Before));
        assert!(!scope.includes(&episode(1, 3, Missing), Before));
        assert!(!scope.includes(&episode(4, 4, Missing), Before));
        assert!(
            !scope.includes(&episode(4, 1, Missing), Later),
            "future off"
        );
    }

    #[test]
    fn a_chosen_season_takes_its_later_parts_even_with_future_off() {
        let scope = chosen(&[3], &[(1, 4)], false);
        assert!(scope.includes(&episode(3, 10, Missing), Later));
        assert!(!scope.includes(&episode(1, 5, Missing), Later));
    }

    #[test]
    fn future_only_skips_known_parts_and_takes_later_ones() {
        let scope = chosen(&[], &[], true);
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
        assert!(chosen(&[0], &[], false).includes(&special, Before));
        assert!(chosen(&[], &[(0, 1)], false).includes(&special, Before));
        assert!(!chosen(&[1], &[], true).includes(&special, Later));
        assert_eq!(
            serde_json::to_value(&with).unwrap(),
            serde_json::json!({"selection": "all", "future": true, "specials": true})
        );
    }

    #[test]
    fn a_film_is_in_with_all_and_out_of_any_choice() {
        assert!(Scope::default().includes(&film(Missing), Before));
        assert!(!chosen(&[0, 1], &[(0, 0)], false).includes(&film(Missing), Before));
    }

    #[test]
    fn resolve_skips_outside_and_keeps_inside() {
        let scope = chosen(&[2], &[], false);
        for state in PartState::ALL {
            let outside = episode(1, 1, *state);
            assert_eq!(scope.resolve(&outside, Before, true, TODAY), Skipped);
            let inside = episode(2, 1, *state);
            if *state != Skipped {
                assert_eq!(
                    scope.resolve(&inside, Before, false, TODAY),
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
            all.resolve(&episode(1, 1, Skipped), Before, true, TODAY),
            Available
        );
        assert_eq!(
            all.resolve(&episode(1, 1, Skipped), Before, false, TODAY),
            Missing
        );
        assert_eq!(
            all.resolve(&unreleased(1, 2), Before, false, TODAY),
            Unreleased
        );
        assert_eq!(
            all.resolve(&unreleased(1, 2), Later, false, TODAY),
            Unreleased
        );
    }
}

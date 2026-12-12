use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::{IndexerId, JobId, PartId, ProfileId, WantId};
use crate::missed::Missed;
use crate::parsed_release::Quality;
use crate::part::{Part, PartState};
use crate::text_enum;
use crate::title::Title;

// Serialized by hand only to leave `scope.future` and `scope.specials` out for a film,
// which has no Parts announced later.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
pub struct Want {
    pub id: WantId,
    pub title: Title,
    pub scope: Scope,
    /// The Title's: a Want and its Title share one Profile, which stays with the Title
    /// once the Want is gone.
    pub profile_id: ProfileId,
    /// False until a metadata source matches the Title; the Parts come with the match.
    pub matched: bool,
    pub progress: WantProgress,
    /// One word for where it stands, the same in every answer and on every page.
    #[serde(default)]
    pub state: WantState,
    /// While `engine.shadow` is on, its Jobs grab and place for real; meaningless with
    /// shadow mode off. Its Title's upgrades after the Want is fulfilled are shadowed again.
    #[serde(default)]
    pub live: bool,
    /// What shadowed Jobs chose for its Parts, one entry per decision, newest first.
    #[serde(default)]
    pub would_take: Vec<WouldTake>,
    /// RFC 3339, UTC.
    pub added_at: String,
    /// When a Job last searched for any of its Parts; RFC 3339, UTC. Only `want_list` and
    /// `want_get` fill this and `comb_due_at`.
    #[serde(default)]
    pub searched_at: Option<String>,
    /// The earliest the comb searches again for a missing Part: its last search plus
    /// `indexers.comb_min_interval_hours`, or now if never searched. Absent when no Part is
    /// missing but for a shadowed choice. Ignores the Feed fallback and the catch-up after a
    /// Gap, so the worker may search sooner, and a Feed may find a Release sooner.
    #[serde(default)]
    pub comb_due_at: Option<String>,
    /// For its missing Parts whose last search took nothing, what that search saw, newest
    /// first. Only `want_list` and `want_get` fill it.
    #[serde(default)]
    pub missed: Vec<Missed>,
    /// Jobs collecting Releases better than what is held, to choose among at `choose_at`.
    /// Only `want_list` and `want_get` fill it.
    #[serde(default)]
    pub collecting: Vec<Collecting>,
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
    #[serde(default)]
    pub collected: Vec<CollectedRelease>,
}

/// One Release a collecting Job has kept: one row per name, however many Indexers offer it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CollectedRelease {
    pub name: String,
    /// Every Indexer that offered it.
    #[serde(default)]
    pub indexers: Vec<IndexerId>,
    /// RFC 3339, UTC: its publish time, else when it was first seen.
    pub published_at: String,
    /// The Level it meets, 1 best.
    pub level: u32,
    pub on_target: bool,
    /// Size per Part. Absent when collected before this was kept.
    #[serde(default)]
    pub quality: Option<Quality>,
    /// Its size against the running time of the Parts it holds.
    #[serde(default)]
    pub bytes_per_hour: Option<u64>,
}

impl Serialize for Want {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Shown<'a> {
            id: &'a WantId,
            title: &'a Title,
            scope: ShownScope<'a>,
            profile_id: &'a ProfileId,
            matched: bool,
            progress: &'a WantProgress,
            state: WantState,
            live: bool,
            would_take: &'a [WouldTake],
            added_at: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            searched_at: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            comb_due_at: Option<&'a str>,
            missed: &'a [Missed],
            collecting: &'a [Collecting],
        }
        #[derive(Serialize)]
        struct ShownScope<'a> {
            selection: &'a Selection,
            #[serde(skip_serializing_if = "Option::is_none")]
            future: Option<bool>,
            #[serde(skip_serializing_if = "Option::is_none")]
            specials: Option<bool>,
        }
        Shown {
            id: &self.id,
            title: &self.title,
            scope: ShownScope {
                selection: &self.scope.selection,
                future: self.title.kind.is_show().then_some(self.scope.future),
                specials: self.title.kind.is_show().then_some(self.scope.specials),
            },
            profile_id: &self.profile_id,
            matched: self.matched,
            progress: &self.progress,
            state: self.state,
            live: self.live,
            would_take: &self.would_take,
            added_at: &self.added_at,
            searched_at: self.searched_at.as_deref(),
            comb_due_at: self.comb_due_at.as_deref(),
            missed: &self.missed,
            collecting: &self.collecting,
        }
        .serialize(serializer)
    }
}

/// The Release a shadowed Job's Decide chose, kept on the Parts it holds until a file is
/// placed for them. While shadow mode applies, Decide treats it as the Parts' file, so only
/// a better Release is decided again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WouldTake {
    pub job_id: JobId,
    pub part_ids: Vec<PartId>,
    pub release_name: String,
    /// The Profile's Level it met, in words: `level 1, 2160p`.
    pub level: String,
    /// Size per Part, as Decide judged it.
    pub quality: Quality,
    /// RFC 3339, UTC.
    pub decided_at: String,
}

/// Which Parts of a Title a Want covers: a Selection of the Parts known now, and whether
/// Parts announced later join. Parts outside are `skipped`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    #[serde(default)]
    pub selection: Selection,
    /// Whether Parts announced later join, unless a chosen season already names them. Only a
    /// show has it.
    #[serde(default = "default_future")]
    #[schemars(skip_serializing_if = "is_film_scope")]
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

/// Only for the schema: whether `future` is shown depends on the Want's Kind.
#[allow(
    dead_code,
    reason = "named by the JsonSchema derive, which never calls it"
)]
fn is_film_scope(_: &bool) -> bool {
    false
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
#[serde(default)]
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
    /// Downloading, its Download waiting in the client's queue.
    pub queued: u32,
    pub processing: u32,
    pub unreleased: u32,
    pub needs_help: u32,
}

/// A Part's state and what its running Job adds to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartActivity {
    pub state: PartState,
    pub choosing: bool,
    pub queued: bool,
}

impl From<PartState> for PartActivity {
    fn from(state: PartState) -> Self {
        Self {
            state,
            choosing: false,
            queued: false,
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
                PartState::Available => &mut progress.available,
                PartState::Missing => &mut progress.missing,
                PartState::Searching if part.choosing => &mut progress.choosing,
                PartState::Searching => &mut progress.searching,
                PartState::Downloading if part.queued => &mut progress.queued,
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
        /// Downloading, but every Download waits in the client's queue.
        Queued = "queued",
        Processing = "processing",
        /// A Job collects Releases to choose among at its `choose_at`.
        Choosing = "choosing",
        Searching = "searching",
        Missing = "missing",
        /// Nothing it covers is out yet, or no Part is known.
        Unreleased = "unreleased",
        Available = "available",
    }
}

/// Read before this field existed; the next read of the Want says it right.
impl Default for WantState {
    fn default() -> Self {
        Self::NotMatched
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
        WantProgress::of(states.iter().map(|&state| state.into()))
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
        let part = |state: PartState| PartActivity::from(state);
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

    #[test]
    fn text_matches_serde() {
        for state in PartState::ALL {
            assert_eq!(serde_json::json!(state), serde_json::json!(state.as_str()));
            assert_eq!(state.as_str().parse::<PartState>(), Ok(*state));
        }
        assert!("done".parse::<PartState>().is_err(), "unknown word parses");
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

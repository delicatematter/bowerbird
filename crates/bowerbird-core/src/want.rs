use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::{LibraryId, ProfileId, WantId};
use crate::part::{Part, PartState};
use crate::text_enum;
use crate::title::Title;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Want {
    pub id: WantId,
    pub title: Title,
    pub scope: Scope,
    pub profile_id: ProfileId,
    pub library_id: LibraryId,
    pub state: WantState,
    /// RFC 3339, UTC.
    pub added_at: String,
}

/// Which Parts of a Title a Want covers: a Selection of the Parts known now, and whether
/// Parts announced later join. Parts outside are `skipped`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    #[serde(default)]
    pub selection: Selection,
    /// Whether Parts announced later join, unless a chosen season already names them.
    #[serde(default = "default_future")]
    pub future: bool,
}

fn default_future() -> bool {
    true
}

impl Default for Scope {
    fn default() -> Self {
        Self {
            selection: Selection::All,
            future: true,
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
        let selected = match &self.selection {
            Selection::All => announced == Announced::Before,
            Selection::Chosen { seasons, parts } => part.season.is_some_and(|season| {
                seasons.contains(&season)
                    || part
                        .number
                        .is_some_and(|number| parts.contains(&PartNumber { season, number }))
            }),
        };
        selected || (self.future && announced == Announced::Later)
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

text_enum! {
    pub enum WantState ("want state") {
        Pending = "pending",
        Active = "active",
        Waiting = "waiting",
        Fulfilled = "fulfilled",
        Stuck = "stuck",
        Paused = "paused",
        Cancelled = "cancelled",
    }
}

text_enum! {
    /// The Want states set by hand; only these are stored. The rest are derived.
    pub enum StoredWantState ("stored want state") {
        Pending = "pending",
        Paused = "paused",
        Cancelled = "cancelled",
    }
}

impl From<StoredWantState> for WantState {
    fn from(state: StoredWantState) -> Self {
        match state {
            StoredWantState::Pending => Self::Pending,
            StoredWantState::Paused => Self::Paused,
            StoredWantState::Cancelled => Self::Cancelled,
        }
    }
}

impl WantState {
    /// A stored state wins. Otherwise the most urgent Part decides: one that needs help
    /// makes the Want `stuck`, then any Part still to get makes it `active`, then any
    /// unreleased Part makes it `waiting`. `parts` are the Parts in scope; `skipped` ones
    /// are ignored. With none left there is nothing to do yet, so `waiting`.
    ///
    /// "Nothing acceptable turned up in time" is also `stuck`, but needs a clock: the
    /// engine records it as a Part that needs help.
    pub fn derive(
        stored: Option<StoredWantState>,
        parts: impl IntoIterator<Item = PartState>,
    ) -> Self {
        if let Some(stored) = stored {
            return stored.into();
        }
        let mut state = None;
        for part in parts {
            let implied = match part {
                PartState::NeedsHelp => Self::Stuck,
                PartState::Missing
                | PartState::Searching
                | PartState::Downloading
                | PartState::Processing => Self::Active,
                PartState::Unreleased => Self::Waiting,
                PartState::Available => Self::Fulfilled,
                PartState::Skipped => continue,
            };
            if state.is_none_or(|current| urgency(implied) > urgency(current)) {
                state = Some(implied);
            }
        }
        state.unwrap_or(Self::Waiting)
    }
}

fn urgency(state: WantState) -> u8 {
    match state {
        WantState::Stuck => 3,
        WantState::Active => 2,
        WantState::Waiting => 1,
        _ => 0,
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

    fn derive(parts: &[PartState]) -> WantState {
        WantState::derive(None, parts.iter().copied())
    }

    #[test]
    fn stored_state_wins() {
        for stored in StoredWantState::ALL {
            assert_eq!(
                WantState::derive(Some(*stored), [NeedsHelp, Missing]),
                WantState::from(*stored),
                "{stored}"
            );
        }
    }

    #[test]
    fn every_part_available_is_fulfilled() {
        assert_eq!(derive(&[Available]), WantState::Fulfilled);
        assert_eq!(derive(&[Available, Skipped]), WantState::Fulfilled);
    }

    #[test]
    fn unreleased_parts_wait() {
        assert_eq!(derive(&[Available, Unreleased]), WantState::Waiting);
        assert_eq!(derive(&[Unreleased]), WantState::Waiting);
    }

    #[test]
    fn nothing_in_scope_waits() {
        assert_eq!(derive(&[]), WantState::Waiting);
        assert_eq!(derive(&[Skipped, Skipped]), WantState::Waiting);
    }

    #[test]
    fn a_part_to_get_is_active() {
        for part in [Missing, Searching, Downloading, Processing] {
            assert_eq!(
                derive(&[Available, Unreleased, part]),
                WantState::Active,
                "{part}"
            );
        }
    }

    #[test]
    fn needs_help_is_stuck_whatever_else() {
        assert_eq!(derive(&[Downloading, NeedsHelp, Missing]), WantState::Stuck);
        assert_eq!(derive(&[NeedsHelp, Available]), WantState::Stuck);
    }

    #[test]
    fn stored_states_are_want_states() {
        for stored in StoredWantState::ALL {
            assert_eq!(stored.as_str(), WantState::from(*stored).as_str());
        }
    }

    #[test]
    fn text_matches_serde() {
        for state in PartState::ALL {
            assert_eq!(serde_json::json!(state), serde_json::json!(state.as_str()));
            assert_eq!(state.as_str().parse::<PartState>(), Ok(*state));
        }
        assert!("done".parse::<WantState>().is_err(), "unknown word parses");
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

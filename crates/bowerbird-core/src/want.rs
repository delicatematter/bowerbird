use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::{LibraryId, PartId, ProfileId, WantId};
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

/// Which Parts of a Title a Want covers. `"all"` and `"future"` are plain strings, so
/// `--scope all` works on the CLI.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Every Part, including ones announced later.
    #[default]
    All,
    /// Only Parts released after the Want was added.
    Future,
    Seasons(Vec<u32>),
    Parts(Vec<PartId>),
}

impl Scope {
    /// `Future` covers every Part here: telling old Parts from new needs release dates,
    /// so the engine marks the old ones `skipped` instead.
    pub fn covers(&self, part: &Part) -> bool {
        match self {
            Self::All | Self::Future => true,
            Self::Seasons(seasons) => part.season.is_some_and(|s| seasons.contains(&s)),
            Self::Parts(parts) => parts.contains(&part.id),
        }
    }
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

    #[test]
    fn scope_reads_from_cli_words_and_objects() {
        let scope: Scope = serde_json::from_str(r#""all""#).unwrap();
        assert_eq!(scope, Scope::All);
        let scope: Scope = serde_json::from_str(r#"{"seasons": [1, 3]}"#).unwrap();
        let part = |season| Part {
            id: PartId::new(1),
            title_id: TitleId::new(1),
            state: Missing,
            season,
            number: Some(1),
            release_dates: ReleaseDates::default(),
        };
        assert!(scope.covers(&part(Some(3))), "season 3 is chosen");
        assert!(!scope.covers(&part(Some(2))), "season 2 is not");
        assert!(!scope.covers(&part(None)), "a film has no season");
    }
}

//! What a player says was watched, as one `watch_sync` pass read it. The events
//! crate reads it, the wants crate matches it to Titles.

use crate::title::{ExternalIds, Kind};

/// Every played film and episode of every user of every syncing player. An item may come
/// once per user: matching merges them, the latest date winning.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WatchHistory {
    pub films: Vec<WatchedFilm>,
    pub shows: Vec<WatchedShow>,
    /// Films, and shows by an episode, begun and not finished.
    pub started: Vec<StartedTitle>,
    /// Every film and show the players hold, played or not.
    pub present: Vec<(Kind, ExternalIds)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartedTitle {
    pub kind: Kind,
    pub ids: ExternalIds,
    pub at: Option<i64>,
    pub user: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedFilm {
    pub ids: ExternalIds,
    /// Unix seconds; `None` for one marked played with no play.
    pub at: Option<i64>,
    /// By name; `None` where the player tells one account's plays alone.
    pub user: Option<String>,
}

/// A show's played episodes, as one user played them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedShow {
    pub ids: ExternalIds,
    pub episodes: Vec<WatchedEpisode>,
    pub user: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedEpisode {
    pub tvdb_id: Option<u64>,
    pub season: Option<u32>,
    pub number: Option<u32>,
    /// The last episode a multi-episode file holds.
    pub last_number: Option<u32>,
    /// Unix seconds; `None` for one marked played with no play.
    pub at: Option<i64>,
}

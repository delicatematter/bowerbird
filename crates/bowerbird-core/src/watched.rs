//! What a player lists and says was watched, as one `watch_sync` pass read it. The events
//! crate reads it, `bowerbird-titles` matches it to Titles.

use crate::title::ExternalIds;

/// Every film and episode every syncing player lists, played or not. An item may come once per
/// user: matching merges them, any play and the latest date winning.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WatchHistory {
    pub films: Vec<WatchedFilm>,
    pub shows: Vec<WatchedShow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedFilm {
    pub ids: ExternalIds,
    pub played: bool,
    /// Unix seconds; `None` for one marked played with no play, or not played.
    pub at: Option<i64>,
}

/// A show's episodes, as one user sees them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedShow {
    pub ids: ExternalIds,
    pub episodes: Vec<WatchedEpisode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedEpisode {
    pub tvdb_id: Option<u64>,
    pub season: Option<u32>,
    pub number: Option<u32>,
    /// The last episode a multi-episode file holds.
    pub last_number: Option<u32>,
    pub played: bool,
    /// Unix seconds; `None` for one marked played with no play, or not played.
    pub at: Option<i64>,
}

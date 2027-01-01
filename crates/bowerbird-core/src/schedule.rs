//! When a Schedule runs: every Span, counted from the last run's start
//! (docs/architecture/schedules.md).

use crate::span::Span;
use crate::text_enum;

text_enum! {
    #[derive(PartialOrd, Ord)]
    pub enum ScheduleName ("schedule") {
        NewReleases = "new_releases",
        SearchAgain = "search_again",
        StuckDownloads = "stuck_downloads",
        LibraryScan = "library_scan",
        MetadataRefresh = "metadata_refresh",
        Pruning = "pruning",
        WatchSync = "watch_sync",
        ProwlarrSync = "prowlarr_sync",
        ListSync = "list_sync",
        Enumerate = "enumerate",
    }
}

text_enum! {
    /// What started a run that neither its time nor a caller started.
    pub enum RunCause ("run cause") {
        /// A Jellyfin or Plex connection's `sync_watch_data` turned on: `watch_sync` runs at once.
        WatchSyncOn = "watch_sync_on",
        /// A player's `sync_watch_data` turned off: `watch_sync` runs at once and drops its plays.
        WatchSyncOff = "watch_sync_off",
        /// The Prowlarr connection was saved or removed: `prowlarr_sync` runs at once.
        ProwlarrSaved = "prowlarr_saved",
        /// A List or its Secret was saved: `list_sync` runs at once.
        ListSaved = "list_saved",
    }
}

/// The shortest `when`: no Schedule's work is worth running more often.
pub const SHORTEST: Span = Span::minutes(1);

/// The longest `when`: past it the next run is a date nobody can read.
pub const LONGEST: Span = Span::days(365);

/// Why `when` cannot be a Schedule's, if it cannot.
pub fn check(when: Span) -> Result<(), String> {
    if when < SHORTEST {
        Err(format!("at least {SHORTEST}"))
    } else if when > LONGEST {
        Err(format!("at most {LONGEST}"))
    } else {
        Ok(())
    }
}

/// The next run after one that started at `after`, Unix seconds.
pub fn next_after(when: Span, after: i64) -> i64 {
    after.saturating_add(when.as_i64())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::date;

    #[test]
    fn each_unit_lands_on_its_instant() {
        let start = date::seconds("2026-12-12T03:00:00Z").unwrap();
        let next = |when: &str| date::timestamp(next_after(when.parse().unwrap(), start));
        assert_eq!(next("15m"), "2026-12-12T03:15:00Z");
        assert_eq!(next("6h"), "2026-12-12T09:00:00Z");
        assert_eq!(next("1d"), "2026-12-13T03:00:00Z");
        assert_eq!(next("1w"), "2026-12-19T03:00:00Z");
    }

    #[test]
    fn less_than_a_minute_is_refused() {
        assert!(check("59s".parse().unwrap()).is_err());
        assert!(check(Span::ZERO).is_err());
        assert!(check(Span::minutes(1)).is_ok());
    }

    #[test]
    fn more_than_a_year_is_refused() {
        assert!(check("365d".parse().unwrap()).is_ok());
        assert_eq!(check("366d".parse().unwrap()).unwrap_err(), "at most 365d");
        assert!(check("99999d".parse().unwrap()).is_err());
    }
}

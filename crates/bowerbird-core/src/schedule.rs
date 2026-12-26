//! When a Schedule runs: every Span, counted from the last run's start
//! (docs/architecture/schedules.md).

use serde::{Deserialize, Deserializer};

use crate::span::Span;
use crate::text_enum;

text_enum! {
    /// One of Bowerbird's timed jobs.
    #[derive(PartialOrd, Ord)]
    pub enum ScheduleName ("schedule") {
        NewReleases = "new_releases" (was "feed_poll"),
        /// Only in what an older build stored: it is no Schedule now.
        MissingSearch = "missing_search",
        SearchAgain = "search_again" (was "needs_upgrading"),
        StuckDownloads = "stuck_downloads",
        LibraryScan = "library_scan",
        MetadataRefresh = "metadata_refresh",
        /// Only in what an older build stored: `metadata_refresh` took its place.
        TitleRefresh = "title_refresh",
        Pruning = "pruning",
        WatchSync = "watch_sync",
        Certificate = "certificate",
        ProwlarrSync = "prowlarr_sync",
        ListSync = "list_sync",
    }
}

text_enum! {
    /// What started a run that neither its time nor a Caller started.
    pub enum RunCause ("run cause") {
        /// Only in runs an older build stored: the first Tracker on ran `missing_search`.
        FirstTracker = "first_tracker",
        /// A Jellyfin or Plex connection's `sync_watch_data` turned on: `watch_sync` runs at once.
        WatchSyncOn = "watch_sync_on",
        /// A player's `sync_watch_data` turned off: `watch_sync` runs at once and drops its plays.
        WatchSyncOff = "watch_sync_off",
        /// `server.lets_encrypt` turned on: `certificate` runs at once.
        LetsEncryptOn = "lets_encrypt_on",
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
        Err(format!("when: at least {SHORTEST}"))
    } else if when > LONGEST {
        Err(format!("when: at most {LONGEST}"))
    } else {
        Ok(())
    }
}

/// The next run after one that started at `after`, Unix seconds.
pub fn next_after(when: Span, after: i64) -> i64 {
    after.saturating_add(when.as_i64())
}

/// A stored `when`: a Span, or `{"every": 6, "unit": "hours"}` as older builds wrote it.
pub fn read_when<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Span, D::Error> {
    #[derive(Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Unit {
        Minutes,
        Hours,
        Days,
    }
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Span(Span),
        Every { every: u32, unit: Unit },
    }
    Ok(match Stored::deserialize(deserializer)? {
        Stored::Span(span) => span,
        Stored::Every { every, unit } => match unit {
            Unit::Minutes => Span::minutes(every),
            Unit::Hours => Span::hours(every),
            Unit::Days => Span::days(every),
        },
    })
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
        assert_eq!(
            check("366d".parse().unwrap()).unwrap_err(),
            "when: at most 365d"
        );
        assert!(check("99999d".parse().unwrap()).is_err());
    }

    #[derive(Deserialize)]
    struct Stored {
        #[serde(deserialize_with = "read_when")]
        when: Span,
    }

    #[test]
    fn reads_a_span_or_the_every_and_unit_older_builds_wrote() {
        let read = |json: &str| serde_json::from_str::<Stored>(json).map(|s| s.when.to_string());
        assert_eq!(read(r#"{"when": "6h"}"#).unwrap(), "6h");
        assert_eq!(
            read(r#"{"when": {"every": 7, "unit": "hours"}}"#).unwrap(),
            "7h"
        );
        assert_eq!(
            read(r#"{"when": {"every": 15, "unit": "minutes"}}"#).unwrap(),
            "15m"
        );
        assert_eq!(
            read(r#"{"when": {"every": 1, "unit": "days"}}"#).unwrap(),
            "1d"
        );
        assert!(read(r#"{"when": {"every": 1, "unit": "weeks"}}"#).is_err());
        assert!(read(r#"{"when": 6}"#).is_err());
    }
}

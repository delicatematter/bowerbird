//! The one place a Schedule's default lives. It only seeds the store the first time it sees
//! the Schedule; `schedule_set` changes it after.

use bowerbird_core::Span;
use bowerbird_core::schedule::ScheduleName;

#[derive(Debug, Clone, Copy)]
pub struct ScheduleDefault {
    pub name: ScheduleName,
    pub description: &'static str,
    pub on: bool,
    pub when: Span,
    /// Set for a Schedule that is on exactly while its feature is, in words: `on` is then
    /// read from the feature, not stored, and `schedule_set` cannot change it.
    pub follows: Option<&'static str>,
    /// Its first run after a launch comes one `when` later, not at once when it came due while
    /// Bowerbird was down. Off for one that would lose something by it
    /// (docs/architecture/schedules.md).
    pub waits_at_launch: bool,
}

pub const SCHEDULE_DEFAULTS: [ScheduleDefault; 8] = [
    ScheduleDefault {
        name: ScheduleName::NewReleases,
        description: "Reads each Tracker's newest Releases for what is wanted.",
        on: true,
        when: Span::minutes(15),
        follows: None,
        waits_at_launch: false,
    },
    ScheduleDefault {
        name: ScheduleName::NeedsUpgrading,
        description: "Searches again once a download to be replaced is done.",
        on: true,
        when: Span::days(1),
        follows: None,
        waits_at_launch: false,
    },
    ScheduleDefault {
        name: ScheduleName::StuckDownloads,
        description: "Cancels a stuck download and tries another Release.",
        on: true,
        when: Span::hours(1),
        follows: None,
        waits_at_launch: true,
    },
    ScheduleDefault {
        name: ScheduleName::LibraryScan,
        description: "Finds files added or removed outside Bowerbird.",
        on: true,
        when: Span::hours(6),
        follows: None,
        waits_at_launch: true,
    },
    ScheduleDefault {
        name: ScheduleName::TitleRefresh,
        description: "Looks up wanted shows again, and each Title by age.",
        on: true,
        when: Span::days(1),
        follows: None,
        waits_at_launch: false,
    },
    ScheduleDefault {
        name: ScheduleName::Pruning,
        description: "Deletes old Activity and finished Jobs.",
        on: true,
        when: Span::days(1),
        follows: None,
        waits_at_launch: false,
    },
    ScheduleDefault {
        name: ScheduleName::WatchSync,
        description: "Reads what was watched from each syncing Jellyfin and Plex.",
        on: false,
        when: Span::hours(6),
        follows: Some("a Jellyfin or Plex syncs watch data"),
        waits_at_launch: true,
    },
    ScheduleDefault {
        name: ScheduleName::Certificate,
        description: "Gets and renews the Let's Encrypt certificate.",
        on: false,
        when: Span::days(1),
        follows: Some("Let's Encrypt is configured"),
        waits_at_launch: false,
    },
];

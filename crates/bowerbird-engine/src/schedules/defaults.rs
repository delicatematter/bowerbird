//! The one place a Schedule's default lives. It only seeds the store the first time it sees
//! the Schedule; `schedule_set` changes it after, unless the Schedule is fixed.

use bowerbird_core::Span;
use bowerbird_core::schedule::ScheduleName;

/// How long after a launch a Schedule that [`waits`](ScheduleDefault::waits_at_launch) starts at
/// the soonest, whatever its own length.
pub const LAUNCH_WAIT: Span = Span::hours(1);

#[derive(Debug, Clone, Copy)]
pub struct ScheduleDefault {
    pub name: ScheduleName,
    pub description: &'static str,
    pub enabled: bool,
    pub when: Span,
    /// Set for a Schedule that is on exactly while its feature is, in words: `on` is then
    /// read from the feature, not stored, and `schedule_set` cannot change it.
    pub follows: Option<&'static str>,
    /// Always as it is here: what the store holds is not read, and `schedule_set` changes nothing.
    pub fixed: bool,
    /// It starts no sooner than [`LAUNCH_WAIT`] after a launch: set for one whose run could
    /// cancel, delete or pass over something only because a Tracker, the download client, a
    /// disk or Bowerbird was down (docs/architecture/schedules.md).
    pub waits_at_launch: bool,
}

pub const SCHEDULE_DEFAULTS: [ScheduleDefault; 11] = [
    ScheduleDefault {
        name: ScheduleName::NewReleases,
        description: "Reads each tracker's newest releases for what is wanted.",
        enabled: true,
        when: Span::minutes(15),
        follows: None,
        fixed: false,
        waits_at_launch: false,
    },
    ScheduleDefault {
        name: ScheduleName::SearchAgain,
        description: "Searches for what had to wait, an hour or more after start.",
        enabled: true,
        when: Span::days(1),
        follows: None,
        fixed: false,
        waits_at_launch: true,
    },
    ScheduleDefault {
        name: ScheduleName::StuckDownloads,
        description: "Cancels a stuck download and tries another release.",
        enabled: true,
        when: Span::hours(1),
        follows: None,
        fixed: false,
        waits_at_launch: true,
    },
    ScheduleDefault {
        name: ScheduleName::LibraryScan,
        description: "Finds files added or removed outside Bowerbird.",
        enabled: true,
        when: Span::hours(6),
        follows: None,
        fixed: false,
        waits_at_launch: false,
    },
    ScheduleDefault {
        name: ScheduleName::Enumerate,
        description: "Runs automations on each film, show and season.",
        enabled: true,
        when: Span::hours(4),
        follows: None,
        fixed: false,
        waits_at_launch: false,
    },
    ScheduleDefault {
        name: ScheduleName::MetadataRefresh,
        description: "Looks each title up again, the newest ones most often.",
        enabled: true,
        when: Span::hours(1),
        follows: None,
        fixed: true,
        waits_at_launch: false,
    },
    ScheduleDefault {
        name: ScheduleName::Pruning,
        description: "Deletes old activity and finished jobs.",
        enabled: true,
        when: Span::days(1),
        follows: None,
        fixed: false,
        waits_at_launch: false,
    },
    ScheduleDefault {
        name: ScheduleName::WatchSync,
        description: "Reads what was watched from each syncing Jellyfin and Plex.",
        enabled: false,
        when: Span::hours(6),
        follows: Some("a Jellyfin or Plex syncs watch data"),
        fixed: false,
        waits_at_launch: false,
    },
    ScheduleDefault {
        name: ScheduleName::Certificate,
        description: "Gets and renews the Let's Encrypt certificate.",
        enabled: false,
        when: Span::days(1),
        follows: Some("Let's Encrypt is configured"),
        fixed: false,
        waits_at_launch: false,
    },
    ScheduleDefault {
        name: ScheduleName::ProwlarrSync,
        description: "Adds and removes trackers as Prowlarr has them.",
        enabled: false,
        when: Span::hours(1),
        follows: Some("Prowlarr is connected"),
        fixed: false,
        waits_at_launch: false,
    },
    ScheduleDefault {
        name: ScheduleName::ListSync,
        description: "Reads each list and asks for what is new on it.",
        enabled: false,
        when: Span::hours(1),
        follows: Some("a list is enabled"),
        fixed: false,
        waits_at_launch: false,
    },
];

//! The one place a Schedule's default lives. It only seeds the store the first time it sees
//! the Schedule; `schedule_set` changes it after.

use bowerbird_core::Span;
use bowerbird_core::schedule::ScheduleName;

#[derive(Debug, Clone, Copy)]
pub struct BuiltIn {
    pub name: ScheduleName,
    pub description: &'static str,
    pub on: bool,
    pub when: Span,
}

pub const BUILT_IN: [BuiltIn; 7] = [
    BuiltIn {
        name: ScheduleName::FeedPoll,
        description: "Reads each Tracker's newest Releases for what is wanted.",
        on: true,
        when: Span::minutes(15),
    },
    BuiltIn {
        name: ScheduleName::MissingSearch,
        description: "Searches for everything missing, if a Tracker has no Feed.",
        on: true,
        when: Span::days(1),
    },
    BuiltIn {
        name: ScheduleName::LibraryScan,
        description: "Finds files added or removed outside Bowerbird.",
        on: true,
        when: Span::hours(6),
    },
    BuiltIn {
        name: ScheduleName::TitleRefresh,
        description: "Looks up wanted shows again, and each Title by age.",
        on: true,
        when: Span::days(1),
    },
    BuiltIn {
        name: ScheduleName::Retention,
        description: "Deletes old Activity and finished Jobs.",
        on: true,
        when: Span::days(1),
    },
    BuiltIn {
        name: ScheduleName::WatchSync,
        description: "Reads what was watched from each syncing Jellyfin and Plex.",
        on: true,
        when: Span::hours(6),
    },
    BuiltIn {
        name: ScheduleName::Certificate,
        description: "Gets and renews the Let's Encrypt certificate.",
        on: true,
        when: Span::hours(1),
    },
];

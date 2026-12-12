//! The one place a Schedule's default lives. `schedules.defaults` overrides one for an
//! install; either only seeds the store the first time it sees the Schedule.

use bowerbird_core::schedule::{ScheduleName, TimeOfDay, When};

#[derive(Debug, Clone, Copy)]
pub struct BuiltIn {
    pub name: ScheduleName,
    pub description: &'static str,
    pub on: bool,
    pub when: When,
}

const fn every(minutes: f64) -> When {
    When::Every { minutes }
}

pub const BUILT_IN: [BuiltIn; 6] = [
    BuiltIn {
        name: ScheduleName::FeedPoll,
        description: "Read each Indexer's Feed for new Releases.",
        on: true,
        when: every(15.0),
    },
    BuiltIn {
        name: ScheduleName::MissingSearch,
        description: "Search every missing Part while an Indexer has no usable Feed.",
        on: true,
        when: every(24.0 * 60.0),
    },
    BuiltIn {
        name: ScheduleName::LibraryScan,
        description: "Scan every Root for files added or gone.",
        on: true,
        when: every(6.0 * 60.0),
    },
    BuiltIn {
        name: ScheduleName::TitleRefresh,
        description: "Ask the metadata source about every followed show again.",
        on: true,
        when: every(24.0 * 60.0),
    },
    BuiltIn {
        name: ScheduleName::Backup,
        description: "Copy the database and the Config directory under backups.dir.",
        on: true,
        when: When::Daily {
            at: TimeOfDay::at(3, 0),
        },
    },
    BuiltIn {
        name: ScheduleName::Retention,
        description: "Delete Events and finished Jobs past events.keep_days and jobs.keep_days.",
        on: true,
        when: every(60.0),
    },
];

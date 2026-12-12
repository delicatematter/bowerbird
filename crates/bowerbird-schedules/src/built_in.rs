//! The one place a Schedule's default lives. `schedules.defaults` overrides one for an
//! install; either only seeds the store the first time it sees the Schedule.

use bowerbird_core::schedule::TimeUnit::{Days, Hours, Minutes};
use bowerbird_core::schedule::{ScheduleName, When};

#[derive(Debug, Clone, Copy)]
pub struct BuiltIn {
    pub name: ScheduleName,
    pub description: &'static str,
    pub on: bool,
    pub when: When,
}

pub const BUILT_IN: [BuiltIn; 5] = [
    BuiltIn {
        name: ScheduleName::FeedPoll,
        description: "Read each Indexer's Feed for new Releases.",
        on: true,
        when: When::new(15, Minutes),
    },
    BuiltIn {
        name: ScheduleName::MissingSearch,
        description: "Search every missing Part while an Indexer has no usable Feed.",
        on: true,
        when: When::new(1, Days),
    },
    BuiltIn {
        name: ScheduleName::LibraryScan,
        description: "Scan every Root for files added or gone.",
        on: true,
        when: When::new(6, Hours),
    },
    BuiltIn {
        name: ScheduleName::TitleRefresh,
        description: "Ask the metadata source about every followed show again.",
        on: true,
        when: When::new(1, Days),
    },
    BuiltIn {
        name: ScheduleName::Retention,
        description: "Delete Events and finished Jobs past events.keep_days and jobs.keep_days.",
        on: true,
        when: When::new(1, Hours),
    },
];

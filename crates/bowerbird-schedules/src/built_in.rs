//! The one place a Schedule's default lives. It only seeds the store the first time it sees
//! the Schedule; `schedule_set` changes it after.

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
        description: "Reads the newest releases on each Indexer and takes any that are wanted.",
        on: true,
        when: When::new(15, Minutes),
    },
    BuiltIn {
        name: ScheduleName::MissingSearch,
        description: "Searches for every missing film and episode, while some Indexer has its feed off.",
        on: true,
        when: When::new(1, Days),
    },
    BuiltIn {
        name: ScheduleName::LibraryScan,
        description: "Checks every Media path for files added or removed outside Bowerbird.",
        on: true,
        when: When::new(6, Hours),
    },
    BuiltIn {
        name: ScheduleName::TitleRefresh,
        description: "Looks up every followed show again, to learn of new episodes and changed dates.",
        on: true,
        when: When::new(1, Days),
    },
    BuiltIn {
        name: ScheduleName::Retention,
        description: "Deletes Activity entries and finished Jobs older than the retention settings keep.",
        on: true,
        when: When::new(1, Days),
    },
];

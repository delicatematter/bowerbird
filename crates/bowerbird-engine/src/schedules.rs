//! Schedules: recurring work a person or agent switches off and retimes. The work itself
//! lives in other crates; the binary hands it to [`Schedules::new`].

mod defaults;
pub mod gauges;
mod operations;
mod schedule;

use bowerbird_core::store::Tables;

pub(crate) use schedule::new_releases_every;

pub use defaults::{SCHEDULE_DEFAULTS, ScheduleDefault};
pub use operations::{ScheduleIdInput, ScheduleListOutput, ScheduleSetInput, register};
pub use schedule::{
    Follows, Outcome, Run, Schedule, ScheduleRef, ScheduleRun, Schedules, TrackersOn, Work, work,
};

pub const TABLES: Tables = Tables {
    area: "schedules",
    sql: include_str!("schedules/tables.sql"),
    at_open: None,
};

//! Schedules: recurring work a person or agent switches off and retimes. The work itself
//! lives in other crates; the binary attaches it to each built-in Schedule by name.

mod built_in;
mod operations;
mod schedule_settings;
mod schedules;

use bowerbird_store::Migrations;

pub use built_in::{BUILT_IN, BuiltIn};
pub use operations::{ScheduleIdInput, ScheduleListOutput, ScheduleSetInput, register};
pub use schedule_settings::{ScheduleDefault, ScheduleSettings};
pub use schedules::{Outcome, Run, Schedule, ScheduleRun, Schedules, SchedulesError, Work, work};

pub const MIGRATIONS: Migrations = Migrations {
    area: "schedules",
    steps: &[
        include_str!("../migrations/0001_schedule.sql"),
        include_str!("../migrations/0002_drop_backup_schedule.sql"),
    ],
};

//! Schedules: recurring work a person or agent switches off and retimes. The work itself
//! lives in other crates; the binary hands it to [`Schedules::new`].

mod built_in;
mod operations;
mod schedules;

use bowerbird_store::Migrations;

pub use built_in::{BUILT_IN, BuiltIn};
pub use operations::{ScheduleIdInput, ScheduleListOutput, ScheduleSetInput, register};
pub use schedules::{Outcome, Run, Schedule, ScheduleRun, Schedules, Work, work};

pub const MIGRATIONS: Migrations = Migrations {
    area: "schedules",
    steps: &[include_str!("../migrations/0001_schedule.sql")],
};

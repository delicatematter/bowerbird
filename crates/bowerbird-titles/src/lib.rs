//! Titles, Parts, Wants and Warnings: their tables, reads, writes and operations.

use bowerbird_core::store::Tables;

pub mod automation;
mod by_ids;
pub mod cleaned_up;
pub mod cleanup;
pub mod enumerate;
pub mod gauges;
pub mod listed;
mod operations;
mod other_order;
mod pruning_settings;
pub mod retention;
pub mod tag;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod want;
pub mod warning;
pub mod watched;

pub use operations::{DatedPart, PartGroup, by_season, check_profile, recheck_profile, register};
pub use pruning_settings::PruningSettings;
pub use retention::{Pruned, Retention};

/// Title, Part, Want and Warning. Run before every area whose tables name a Title or Part.
pub const TABLES: Tables = Tables {
    area: "wants",
    sql: include_str!("../tables.sql"),
};

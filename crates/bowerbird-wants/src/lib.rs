//! Titles, Parts, Wants and Warnings: their tables, reads, writes and operations.

use bowerbird_core::store::{StoreError, Tables};
use rusqlite::Connection;

pub mod automation;
pub mod cleaned_up;
pub mod cleanup;
pub mod enumerate;
mod first_start;
pub mod gauges;
pub mod listed;
mod old_kinds;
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
mod whole_seasons;

pub use first_start::{FirstStart, first_start};
pub use operations::{DatedPart, PartGroup, by_season, check_profile, recheck_profile, register};
pub use pruning_settings::PruningSettings;
pub use retention::{Pruned, Retention};

/// Title, Part, Want and Warning. Run before every area whose tables name a Title or Part.
pub const TABLES: Tables = Tables {
    area: "wants",
    sql: include_str!("../tables.sql"),
    at_open: Some(at_open),
};

fn at_open(connection: &Connection) -> Result<(), StoreError> {
    let rewritten = old_kinds::rewrite(connection)?;
    warning::close_no_longer_raised(connection)?;
    let started = first_start(connection)?;
    let rounded = whole_seasons::round_down(connection)?;
    if rounded > 0 {
        tracing::info!(
            rounded,
            "Wants of single episodes rounded down to whole seasons"
        );
    }
    if started.any() {
        tracing::info!(
            kept = started.kept,
            made = started.made,
            canceled = started.canceled,
            "older titles given their one want"
        );
    }
    if rewritten.any() {
        tracing::info!(
            daily = rewritten.daily,
            anime = rewritten.anime,
            match_attempts = rewritten.match_attempts,
            "Titles of kind daily_show or anime rewritten as show with the tag daily or anime"
        );
    }
    Ok(())
}

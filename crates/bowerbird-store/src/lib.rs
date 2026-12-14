//! The SQLite store: state and the event log, never cache. Other crates bring their
//! tables as [`Tables`] and run SQL through [`Store::call`].

pub mod event_log;
mod first_start;
pub mod gauges;
mod old_kinds;
mod operations;
pub mod record;
pub mod retention;
mod retention_settings;
mod store;
pub mod tag;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod want;
mod want_settings;
pub mod warning;

pub use first_start::{FirstStart, first_start};
pub use operations::{DatedPart, PartGroup, by_season, check_profile, register};
pub use retention::{Pruned, Retention};
pub use retention_settings::RetentionSettings;
pub use store::{OpenError, Store, StoreError, TABLES, Tables};
pub use want_settings::WantSettings;

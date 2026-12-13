//! The SQLite store: state and the event log, never cache. Other crates bring their
//! tables as [`Tables`] and run SQL through [`Store::call`].

pub mod event_log;
pub mod gauges;
#[cfg(test)]
mod kept_state_all;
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

pub use operations::{DatedPart, PartGroup, by_season, check_profile, register};
pub use retention::{Pruned, Retention};
pub use retention_settings::{EventLogSettings, JobHistorySettings};
pub use store::{OpenError, Store, StoreError, TABLES, Tables};
pub use want_settings::WantSettings;

//! The SQLite store: state and the event log, never cache. Other crates bring their
//! tables as [`Migrations`] and run SQL through [`Store::call`].

pub mod event_log;
pub mod gauges;
mod housekeeping;
mod operations;
pub mod placing;
pub mod retention;
mod retention_settings;
mod store;
mod store_settings;
pub mod tag;
#[cfg(test)]
mod testing;
pub mod want;
mod want_settings;
pub mod warning;

pub use housekeeping::{Housekeeping, Pruned};
pub use operations::{PartGroup, WantView, by_season, check_profile, register};
pub use retention_settings::{EventLogSettings, JobHistorySettings};
pub use store::{MIGRATIONS, Migrations, OpenError, Store, StoreError};
pub use store_settings::StoreSettings;
pub use want_settings::WantSettings;

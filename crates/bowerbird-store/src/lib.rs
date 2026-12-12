//! The SQLite store: state and the event log, never cache. Other crates bring their
//! tables as [`Migrations`] and run SQL through [`Store::call`].

pub mod event_log;
pub mod gauges;
mod operations;
mod store;
mod store_settings;
pub mod tag;
pub mod want;
mod want_settings;
pub mod warning;

pub use operations::{PartGroup, by_season, register};
pub use store::{MIGRATIONS, Migrations, OpenError, Store, StoreError};
pub use store_settings::StoreSettings;
pub use want_settings::WantSettings;

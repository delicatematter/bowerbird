//! The SQLite store: state and the event log, never cache. Other crates bring their
//! tables as [`Tables`] and run SQL through [`Store::call`].

mod database;
pub mod event_log;
pub mod feed_reject;
mod kept;
pub mod old_kinds;
mod old_spelling;
pub mod record;

pub use database::{OpenError, Store, StoreError, TABLES, Tables};
pub use kept::Kept;

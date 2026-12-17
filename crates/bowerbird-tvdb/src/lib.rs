//! TheTVDB's API v4, read with the user's key, as the Metadata source for shows.

mod tvdb;
mod tvdb_settings;

pub use tvdb::{API, Tvdb};
pub use tvdb_settings::TvdbSettings;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

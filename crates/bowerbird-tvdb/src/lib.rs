//! TheTVDB's API v4, read with the user's key, as the Metadata source for shows. Also
//! TheTVDB's own words for countries and genres, which Skyhook passes on unchanged.

pub mod codes;
mod response;
mod tvdb;
mod tvdb_settings;

pub use tvdb::{API, Tvdb};
pub use tvdb_settings::TvdbSettings;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

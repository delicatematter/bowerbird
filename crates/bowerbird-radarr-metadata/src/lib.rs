//! Radarr's metadata service, TMDB's data as Radarr reads it, as the Metadata source for
//! films.

mod radarr_metadata;
mod radarr_metadata_settings;
mod response;

pub use radarr_metadata::RadarrMetadata;
pub use radarr_metadata_settings::RadarrMetadataSettings;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

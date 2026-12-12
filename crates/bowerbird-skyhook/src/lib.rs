//! Sonarr's Skyhook, TheTVDB's data as Sonarr reads it, as the Metadata source for shows.

mod codes;
mod response;
mod skyhook;
mod skyhook_settings;

pub use skyhook::Skyhook;
pub use skyhook_settings::SkyhookSettings;

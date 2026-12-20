//! TMDB API v3 as the Metadata source for films and shows.

mod client;
mod tmdb_settings;

pub use client::{API, Tmdb};
pub use tmdb_settings::TmdbSettings;

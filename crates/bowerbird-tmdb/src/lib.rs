//! TMDB API v3 as the Metadata source for films and shows.

mod response;
mod tmdb;
mod tmdb_settings;

pub use tmdb::{API, Tmdb};
pub use tmdb_settings::TmdbSettings;

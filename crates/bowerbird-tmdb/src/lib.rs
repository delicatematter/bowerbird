//! TMDB API v3 as the Metadata source for films.

mod operations;
mod response;
mod tmdb;
mod tmdb_settings;

pub use operations::{
    TitleSearch, TitleSearchInput, TitleSearchOutput, WantMatch, WantMatchInput, WantMatchOutput,
    register,
};
pub use tmdb::Tmdb;
pub use tmdb_settings::TmdbSettings;

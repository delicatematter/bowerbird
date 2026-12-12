//! TMDB API v3 as the Metadata source for films and shows.

mod operations;
mod response;
mod tmdb;
mod tmdb_settings;

pub use operations::{
    Found, Known, RefreshFailure, RefreshedTitle, TitleRefresh, TitleRefreshInput,
    TitleRefreshOutput, TitleSearch, TitleSearchInput, TitleSearchOutput, WantMatch,
    WantMatchInput, WantMatchOutput, refresh, register,
};
pub use tmdb::Tmdb;
pub use tmdb_settings::TmdbSettings;

//! Stubs: very dumb HTTP stand-ins for TMDB, a Torznab Indexer, qBittorrent, Jellyfin,
//! Radarr and Sonarr, so Bowerbird's real clients run the whole flow with no keys and no
//! network.

mod arr;
pub mod avi;
mod catalogue;
mod jellyfin;
mod magnet;
pub mod mkv;
mod not_found;
mod poster;
mod qbittorrent;
pub mod rar;
mod stubs;
mod tmdb;
mod torznab;

pub use jellyfin::{JELLYFIN_CALLS_PATH, JellyfinCall};
pub use qbittorrent::QbittorrentStubSettings;
pub use stubs::{BindError, StubSettings, Stubs};

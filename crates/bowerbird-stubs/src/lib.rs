//! Stubs: very dumb HTTP stand-ins for TMDB, a Torznab Indexer and qBittorrent, so
//! Bowerbird's real clients run the whole flow with no keys and no network.

mod catalogue;
mod magnet;
pub mod mkv;
mod not_found;
mod qbittorrent;
pub mod rar;
mod stubs;
mod tmdb;
mod torznab;

pub use qbittorrent::QbittorrentStubSettings;
pub use stubs::{BindError, StubSettings, Stubs};

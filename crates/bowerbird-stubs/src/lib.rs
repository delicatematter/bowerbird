//! Stubs: very dumb HTTP stand-ins for TMDB, a Torznab Indexer and qBittorrent, so
//! Bowerbird's real clients run the whole flow with no keys and no network.

mod catalogue;
mod magnet;
mod not_found;
mod qbittorrent;
mod stubs;
mod tmdb;
mod torznab;

pub use qbittorrent::QbittorrentStubSettings;
pub use stubs::{BindError, StubSettings, Stubs};

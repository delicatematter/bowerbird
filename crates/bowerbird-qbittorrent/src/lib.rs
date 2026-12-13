//! The Download client for qBittorrent.

mod info_hash;
mod qbittorrent;
mod qbittorrent_settings;
mod torrent;

pub use qbittorrent::{Qbittorrent, QbittorrentError};
pub use qbittorrent_settings::{PathMapping, QbittorrentLogin, QbittorrentSettings};

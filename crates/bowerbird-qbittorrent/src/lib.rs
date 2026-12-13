//! The Download client for qBittorrent.

mod client_download_id;
mod qbittorrent;
mod qbittorrent_settings;
mod torrent;

pub use qbittorrent::{Qbittorrent, QbittorrentError};
pub use qbittorrent_settings::{PathMapping, QbittorrentLogin, QbittorrentSettings};

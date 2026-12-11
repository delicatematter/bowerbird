//! The Download client for qBittorrent, and `qbittorrent_list`.

mod info_hash;
mod operations;
mod qbittorrent;
mod qbittorrent_settings;
mod torrent;

pub use operations::register;
pub use qbittorrent::{Qbittorrent, QbittorrentError};
pub use qbittorrent_settings::{PathMapping, QbittorrentLogin, QbittorrentSettings};

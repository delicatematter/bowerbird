//! The Download client for qBittorrent.

mod client;
mod client_download_id;
mod qbittorrent_settings;
mod save_folder;
mod torrent;

pub use client::{NOT_MAPPED, Qbittorrent, QbittorrentError, REFUSED_FOR};
pub use qbittorrent_settings::{PathMapping, QbittorrentSettings};

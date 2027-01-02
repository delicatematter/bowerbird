//! The Download client for rTorrent.

mod client;
mod rtorrent_settings;
mod torrent;
mod xml_rpc;

pub use client::{RTorrent, RTorrentError};
pub use rtorrent_settings::RTorrentSettings;

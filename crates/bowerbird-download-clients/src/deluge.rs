//! The Download client for Deluge.

mod client;
mod deluge_settings;
mod torrent;

pub use client::{Deluge, DelugeError};
pub use deluge_settings::DelugeSettings;

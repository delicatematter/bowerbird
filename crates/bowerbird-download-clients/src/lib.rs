//! The download clients behind core's `DownloadClient`, and how each one's paths and answers read
//! here.

mod client_download_id;
mod client_now;
mod client_paths;
mod client_sign_in;
mod client_text;
pub mod deluge;
pub mod qbittorrent;
pub mod rtorrent;
pub mod transmission;

pub use client_now::{REFUSED_FOR, following};
pub use client_paths::{NOT_MAPPED, PathMapping, theirs};
pub use client_text::client_address;

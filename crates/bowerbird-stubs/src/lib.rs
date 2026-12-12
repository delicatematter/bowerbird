//! Stubs: very dumb HTTP stand-ins for TMDB, Skyhook, Radarr's metadata service, a
//! Torznab Indexer and tracker-shaped sites, qBittorrent, Jellyfin, Radarr and Sonarr, so
//! Bowerbird's real clients run the whole flow with no keys and no network.

mod arr;
pub mod avi;
mod catalogue;
mod generated_catalogue;
mod jellyfin;
mod library_tree;
mod magnet;
pub mod mkv;
mod not_found;
mod poster;
mod qbittorrent;
mod radarr_metadata;
pub mod rar;
mod recorded_metadata;
mod sign_in_sites;
mod sites;
mod skyhook;
mod stubs;
mod tmdb;
pub mod tmdb_fixtures;
mod torrent_file;
mod torznab;
pub mod wait;

pub use arr::write_arr_files;
pub use catalogue::OUT_TODAY;
pub use generated_catalogue::{GeneratedCatalogue, Trouble, Troubled};
pub use jellyfin::{JELLYFIN_CALLS_PATH, JellyfinCall};
pub use library_tree::{LibraryTree, write_library_tree};
pub use poster::set_poster_host;
pub use qbittorrent::QbittorrentStubSettings;
pub use sign_in_sites::{SITE_COOKIE, SITE_PASSWORD, SITE_USER};
pub use sites::{SITE_API_KEY, SITE_PASSKEY, SiteFault};
pub use stubs::{BindError, REQUESTS_PATH, StubSettings, Stubs, today};
pub use torznab::{OUT_TODAY_SEQUENCE, PACK_SEQUENCE};

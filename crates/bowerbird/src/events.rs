//! Events leaving Bowerbird: the Jellyfin and Plex Sinks, the Live stream the UI reads, and
//! `event_list`; and the players whose watch history `watch_sync` reads. The Sinks and
//! the Live stream read the event log when the store's [`bowerbird_core::EventBus`] wakes them.

pub mod gauges;
mod jellyfin_sink;
mod jellyfin_sink_config;
pub mod jellyfin_sink_config_patches;
mod live;
mod media_server;
mod operations;
mod outlets;
mod plex;
mod plex_server_config;
pub mod plex_server_config_patches;
mod server_calls;
mod sink;
mod sink_runner;
mod watch_history;

pub use jellyfin_sink_config::{JellyfinSink, PathMapping};
pub use live::LIVE_PATH;
pub use media_server::SinkPace;
pub use operations::{JellyfinTestOutput, PlexTestOutput, register};
pub use outlets::Outlets;
pub use plex_server_config::{PlexPathMapping, PlexServer};
pub use sink::{SinkError, SinkName};
pub use sink_runner::TABLES;

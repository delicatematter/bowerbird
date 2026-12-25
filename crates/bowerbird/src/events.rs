//! Events leaving Bowerbird: the Jellyfin Sink, the Live stream the UI reads, and
//! `event_list`; and the players whose watch history `watch_sync` reads. The bus itself is
//! [`bowerbird_core::EventBus`], so any crate can publish without depending on this one.

pub mod gauges;
mod jellyfin_sink;
mod live;
mod operations;
mod outlets;
mod plex;
mod server_calls;
mod sink;
mod sink_runner;
mod watch_history;

pub use jellyfin_sink::{JellyfinPace, JellyfinSink, PathMapping};
pub use live::LIVE_PATH;
pub use operations::{JellyfinTestOutput, PlexTestOutput, register};
pub use outlets::Outlets;
pub use plex::PlexServer;
pub use sink::{SinkError, SinkName};
pub use sink_runner::TABLES;

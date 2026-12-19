//! Events leaving Bowerbird: the Jellyfin Sink, the Live stream the UI reads, and
//! `event_list`. The bus itself is [`bowerbird_core::EventBus`], so any crate can publish
//! without depending on this one.

pub mod gauges;
mod jellyfin_sink;
mod live;
mod operations;
mod outlets;
mod sink;
mod sink_runner;
mod watch_history;

pub use jellyfin_sink::{JellyfinSink, PathMapping};
pub use live::LIVE_PATH;
pub use operations::{JellyfinTestOutput, register};
pub use outlets::Outlets;
pub use sink::{SinkError, SinkName};
pub use sink_runner::TABLES;

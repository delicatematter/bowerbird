//! Events leaving Bowerbird: the Jellyfin Sink, the Live stream the UI reads, and
//! `event_list`. The bus itself is [`bowerbird_core::EventBus`], so any crate can publish
//! without depending on this one.

mod events;
pub mod gauges;
mod jellyfin_sink;
mod live;
mod operations;
mod sink;
mod sink_runner;

pub use events::Events;
pub use jellyfin_sink::{JellyfinSink, PathMapping};
pub use live::LIVE_PATH;
pub use operations::register;
pub use sink::{SinkError, SinkName};
pub use sink_runner::TABLES;

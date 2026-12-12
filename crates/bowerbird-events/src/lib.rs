//! Events leaving and entering Bowerbird: Sinks that send the event log out, the Live
//! stream the UI reads, inbound Webhooks that call Operations, and `event_list`. The bus
//! itself is [`bowerbird_core::EventBus`], so any crate can publish without depending on
//! this one.

mod events;
pub mod gauges;
mod jellyfin_sink;
mod live;
mod operations;
pub mod signature;
mod sink;
mod sink_runner;
mod webhook;
mod webhook_sink;

pub use events::Events;
pub use jellyfin_sink::{JellyfinSink, PathMapping};
pub use live::LIVE_PATH;
pub use operations::register;
pub use sink::{Sink, SinkError, SinkName};
pub use sink_runner::MIGRATIONS;
pub use webhook::{WEBHOOKS_PATH, Webhook};
pub use webhook_sink::WebhookSink;

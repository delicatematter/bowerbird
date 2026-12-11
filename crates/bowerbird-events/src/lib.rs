//! Events leaving and entering Bowerbird: Sinks that send the event log out, inbound
//! Webhooks that call Operations, and `event_list`. The bus itself is
//! [`bowerbird_core::EventBus`], so any crate can publish without depending on this one.

mod events;
mod operations;
pub mod signature;
mod sink;
mod sink_runner;
mod webhook;
mod webhook_sink;

pub use events::Events;
pub use operations::register;
pub use sink::{Sink, SinkError};
pub use sink_runner::MIGRATIONS;
pub use webhook::{WEBHOOKS_PATH, Webhook};
pub use webhook_sink::WebhookSink;

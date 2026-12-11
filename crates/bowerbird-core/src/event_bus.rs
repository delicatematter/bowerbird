use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::event::Event;
use crate::id::EventId;

/// An Event as the event log holds it. What the bus carries and Sinks send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LoggedEvent {
    pub id: EventId,
    /// RFC 3339, UTC.
    pub happened_at: String,
    #[serde(flatten)]
    pub event: Event,
}

/// Room for a burst; a subscriber that falls further behind gets `Lagged` and should
/// catch up from the event log.
const CAPACITY: usize = 1024;

/// The in-process bus. Publish only Events already committed to the event log, so a
/// subscriber can always fall back to reading the log. Cheap to clone.
#[derive(Debug, Clone)]
pub struct EventBus {
    sender: broadcast::Sender<LoggedEvent>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self {
            sender: broadcast::Sender::new(CAPACITY),
        }
    }
}

impl EventBus {
    pub fn publish(&self, event: LoggedEvent) {
        // No subscribers is normal (any CLI command); the log has the Event anyway.
        let _ = self.sender.send(event);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<LoggedEvent> {
        self.sender.subscribe()
    }
}

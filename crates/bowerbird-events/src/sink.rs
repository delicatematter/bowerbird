use std::fmt;

use bowerbird_core::id::ConfigItemId;
use bowerbird_core::{ConfigKind, Event, LoggedEvent};
use bowerbird_http::HttpError;
use futures::future::BoxFuture;
use reqwest::StatusCode;

/// A Sink's Config item. Displays as `<kind>/<id>`, its `sink_cursor` key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinkName {
    pub kind: &'static str,
    pub id: ConfigItemId,
}

impl SinkName {
    pub fn of<K: ConfigKind>(id: &K::Id) -> Self
    where
        K::Id: Into<ConfigItemId>,
    {
        Self {
            kind: K::KEY,
            id: id.clone().into(),
        }
    }

    /// Whether `event` is this Sink's own `sink_failing`.
    pub(crate) fn failing_in(&self, event: &Event) -> bool {
        matches!(event, Event::SinkFailing { kind, id, .. } if kind == self.kind && *id == self.id)
    }
}

impl fmt::Display for SinkName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.kind, self.id)
    }
}

/// Sends Events out. A NATS sink implements this next to [`crate::WebhookSink`]. Delivery
/// is at least once: an Event can arrive twice after a restart, so receivers dedupe on
/// its `id`.
pub trait Sink: Send + Sync {
    /// Keys the Sink's delivery progress in the store.
    fn name(&self) -> &SinkName;

    /// Ok also when the Sink chose not to send this Event.
    fn send<'a>(&'a self, event: &'a LoggedEvent) -> BoxFuture<'a, Result<(), SinkError>>;
}

#[derive(Debug, thiserror::Error)]
pub enum SinkError {
    #[error(transparent)]
    Http(#[from] HttpError),
    #[error("receiver answered {0}")]
    Status(StatusCode),
    #[error("encoding the Event: {0}")]
    Encode(#[from] serde_json::Error),
}

impl SinkError {
    /// Retrying cannot help: the receiver rejected the request itself.
    pub fn is_permanent(&self) -> bool {
        match self {
            Self::Status(status) => {
                status.is_client_error()
                    && *status != StatusCode::REQUEST_TIMEOUT
                    && *status != StatusCode::TOO_MANY_REQUESTS
            }
            Self::Encode(_) => true,
            Self::Http(_) => false,
        }
    }
}

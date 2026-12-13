use bowerbird_secrets::{Plaintext, SecretName, Secrets};
use std::fmt;

use bowerbird_core::id::ConfigItemId;
use bowerbird_core::{ConfigKind, Event};
use bowerbird_http::HttpError;
use reqwest::StatusCode;

/// A Sink's Config item, its `sink_cursor` key. Displays as `<kind>/<id>`.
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

#[derive(Debug, thiserror::Error)]
pub enum SinkError {
    #[error(transparent)]
    Http(#[from] HttpError),
    #[error("receiver answered {0}")]
    Status(StatusCode),
    #[error("encoding the Event: {0}")]
    Encode(#[from] serde_json::Error),
    #[error("Secret {0} is not set")]
    Unset(SecretName),
    #[error("the Secret for header {0} is not a valid header value")]
    NotAHeader(String),
}

/// A Sink's Secret, or why it cannot send.
pub(crate) fn secret(secrets: &Secrets, name: &SecretName) -> Result<Plaintext, SinkError> {
    secrets
        .get(name)
        .ok_or_else(|| SinkError::Unset(name.clone()))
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
            Self::Encode(_) | Self::NotAHeader(_) => true,
            Self::Http(_) | Self::Unset(_) => false,
        }
    }
}

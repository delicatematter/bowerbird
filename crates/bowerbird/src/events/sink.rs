use bowerbird_secrets::{Plaintext, SecretName, SecretUse, Secrets};
use std::fmt;

use bowerbird_core::ConfigKind;
use bowerbird_core::id::ConfigItemId;
use bowerbird_core::words::UNAUTHORIZED;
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
    #[error("{UNAUTHORIZED}")]
    Unauthorized,
    #[error("the server answered {0}")]
    Status(StatusCode),
    /// What was asked, and what is wrong with the answer.
    #[error("{0}")]
    Answer(String),
    #[error("a path mapping points into none of its libraries")]
    WrongPath,
    #[error("encoding the request: {0}")]
    Encode(#[from] serde_json::Error),
    #[error("Secret {0} is not set")]
    Unset(SecretName),
}

/// Sink `sink`'s Secret, or why it cannot send.
pub(crate) fn secret(
    secrets: &Secrets,
    sink: &SinkName,
    name: &SecretName,
) -> Result<Plaintext, SinkError> {
    secrets
        .get(name, SecretUse::item(sink.kind, sink.id.clone()))
        .ok_or_else(|| SinkError::Unset(name.clone()))
}

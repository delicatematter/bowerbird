use bowerbird_core::id::WebhookSinkId;
use bowerbird_core::{ConfigKind, LoggedEvent};
use bowerbird_http::HttpClient;
use bowerbird_settings::Secret;
use futures::future::BoxFuture;
use reqwest::Method;
use reqwest::header::CONTENT_TYPE;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::signature;
use crate::sink::{Sink, SinkError};

/// A Sink that POSTs each Event as JSON, signed with its secret, defined in
/// `config/webhook_sinks/<id>.yaml`. The id keys delivery progress: a new id starts at the
/// newest Event, and renaming one skips what it had not sent yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WebhookSink {
    pub url: String,
    /// Signs every body: `X-Bowerbird-Signature: sha256=<hex HMAC-SHA256 of the body>`.
    pub secret: Secret,
    /// Event names to send, e.g. `want_added`; empty sends every Event.
    #[serde(default)]
    pub events: Vec<String>,
    /// Tries per Event, with doubling backoff, before it is skipped.
    #[serde(default = "default_attempts")]
    pub attempts: u32,
}

fn default_attempts() -> u32 {
    6
}

impl ConfigKind for WebhookSink {
    const KEY: &'static str = "webhook_sink";
    const FOLDER: &'static str = "webhook_sinks";
    type Id = WebhookSinkId;
}

pub(crate) struct Poster {
    id: WebhookSinkId,
    sink: WebhookSink,
    http: HttpClient,
}

impl Poster {
    pub(crate) fn new(id: WebhookSinkId, sink: WebhookSink, http: HttpClient) -> Self {
        Self { id, sink, http }
    }

    async fn post(&self, event: &LoggedEvent) -> Result<(), SinkError> {
        let name = event.event.name();
        if !self.sink.events.is_empty() && !self.sink.events.iter().any(|e| e == name) {
            return Ok(());
        }
        let body = serde_json::to_vec(event)?;
        let request = self
            .http
            .request(Method::POST, &self.sink.url)
            .header(CONTENT_TYPE, "application/json")
            .header(signature::EVENT_HEADER, name)
            .header(
                signature::HEADER,
                signature::sign(self.sink.secret.expose(), &body),
            )
            .body(body);
        let response = self.http.send(request).await?;
        let status = response.status();
        if !status.is_success() {
            return Err(SinkError::Status(status));
        }
        Ok(())
    }
}

impl Sink for Poster {
    fn name(&self) -> &str {
        self.id.as_str()
    }

    fn send<'a>(&'a self, event: &'a LoggedEvent) -> BoxFuture<'a, Result<(), SinkError>> {
        Box::pin(self.post(event))
    }
}

use std::collections::BTreeMap;

use bowerbird_core::id::WebhookSinkId;
use bowerbird_core::{ConfigKind, LoggedEvent, ValidationError};
use bowerbird_http::HttpClient;
use bowerbird_secrets::{SecretName, Secrets};
use reqwest::Method;
use reqwest::header::CONTENT_TYPE;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::signature;
use crate::sink::{SinkError, SinkName, secret};

/// A Sink that POSTs each Event as JSON, signed with its secret, defined in
/// `config/webhook_sinks/<id>.yaml`. The id keys delivery progress: a new id starts at the
/// newest Event, and renaming one skips what it had not sent yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WebhookSink {
    /// Where Bowerbird POSTs each Event, as JSON.
    pub url: String,
    /// The Secret that signs every body, so the receiver can check it came from Bowerbird:
    /// `X-Bowerbird-Signature: sha256=<hex HMAC-SHA256 of the body>`.
    pub secret: SecretName,
    /// The names of the Events to send, e.g. `want_added`. Empty: every Event.
    #[serde(default)]
    pub events: Vec<String>,
    /// How many times Bowerbird tries to send one Event, waiting twice as long after each failure,
    /// before it skips it.
    #[serde(default = "default_attempts")]
    pub attempts: u32,
    /// Headers sent with every request, e.g. `Authorization`, each the value of the Secret
    /// named: a header is where keys go.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, SecretName>,
}

fn default_attempts() -> u32 {
    6
}

impl ConfigKind for WebhookSink {
    const KEY: &'static str = "webhook_sink";
    const FOLDER: &'static str = "webhook_sinks";
    type Id = WebhookSinkId;

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        for name in self.headers.keys() {
            if reqwest::header::HeaderName::from_bytes(name.as_bytes()).is_err() {
                errors.push(ValidationError::new(
                    format!("headers.{name}"),
                    "not a valid header name",
                ));
            }
            // A second copy would be appended, not replace Bowerbird's own.
            let reserved = [
                CONTENT_TYPE.as_str(),
                signature::HEADER,
                signature::EVENT_HEADER,
            ];
            if reserved.iter().any(|r| name.eq_ignore_ascii_case(r)) {
                errors.push(ValidationError::new(
                    format!("headers.{name}"),
                    "Bowerbird sets this header itself",
                ));
            }
        }
        errors
    }
}

pub(crate) struct Poster {
    pub(crate) name: SinkName,
    sink: WebhookSink,
    http: HttpClient,
    secrets: Secrets,
}

impl Poster {
    pub(crate) fn new(
        name: SinkName,
        sink: WebhookSink,
        http: HttpClient,
        secrets: Secrets,
    ) -> Self {
        Self {
            name,
            sink,
            http,
            secrets,
        }
    }

    /// Ok also when the Sink chose not to send this Event.
    pub(crate) async fn post(&self, event: &LoggedEvent) -> Result<(), SinkError> {
        let name = event.event.name();
        if !self.sink.events.is_empty() && !self.sink.events.iter().any(|e| e == name) {
            return Ok(());
        }
        // A receiver that is down would otherwise be sent news of its own failure, and
        // each new error text would log another.
        if self.name.failing_in(&event.event) {
            return Ok(());
        }
        let body = serde_json::to_vec(event)?;
        let signing = secret(&self.secrets, &self.sink.secret)?;
        let mut request = self
            .http
            .request(Method::POST, &self.sink.url)
            .header(CONTENT_TYPE, "application/json")
            .header(signature::EVENT_HEADER, name)
            .header(signature::HEADER, signature::sign(signing.expose(), &body))
            .body(body);
        for (header, name) in &self.sink.headers {
            let value = secret(&self.secrets, name)?;
            // Only the name: an error must never quote a Secret's value.
            if reqwest::header::HeaderValue::from_str(value.expose()).is_err() {
                return Err(SinkError::NotAHeader(header.clone()));
            }
            request = request.header(header.as_str(), value.expose());
        }
        let response = self.http.send(request).await?;
        let status = response.status();
        if !status.is_success() {
            return Err(SinkError::Status(status));
        }
        Ok(())
    }
}

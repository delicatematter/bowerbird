use bowerbird_core::LoggedEvent;
use bowerbird_http::HttpClient;
use futures::future::BoxFuture;
use reqwest::Method;
use reqwest::header::CONTENT_TYPE;

use crate::events_settings::WebhookSinkSettings;
use crate::signature;
use crate::sink::{Sink, SinkError};

/// POSTs each Event as JSON, signed with the sink's secret.
pub struct WebhookSink {
    name: String,
    settings: WebhookSinkSettings,
    http: HttpClient,
}

impl WebhookSink {
    pub fn new(name: String, settings: WebhookSinkSettings, http: HttpClient) -> Self {
        Self {
            name,
            settings,
            http,
        }
    }

    async fn post(&self, event: &LoggedEvent) -> Result<(), SinkError> {
        let name = event.event.name();
        if !self.settings.events.is_empty() && !self.settings.events.iter().any(|e| e == name) {
            return Ok(());
        }
        let body = serde_json::to_vec(event)?;
        let request = self
            .http
            .request(Method::POST, &self.settings.url)
            .header(CONTENT_TYPE, "application/json")
            .header(signature::EVENT_HEADER, name)
            .header(
                signature::HEADER,
                signature::sign(self.settings.secret.expose(), &body),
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

impl Sink for WebhookSink {
    fn name(&self) -> &str {
        &self.name
    }

    fn send<'a>(&'a self, event: &'a LoggedEvent) -> BoxFuture<'a, Result<(), SinkError>> {
        Box::pin(self.post(event))
    }
}

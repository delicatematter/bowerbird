use std::sync::Arc;

use axum::Router;
use bowerbird_core::{EventBus, Registry};
use bowerbird_http::HttpClient;
use bowerbird_store::{Store, StoreError};

use crate::events_settings::EventsSettings;
use crate::sink::Sink;
use crate::sink_runner;
use crate::webhook::{self, UnknownOperation};
use crate::webhook_sink::WebhookSink;

/// What `serve` runs beside the registry: Sinks and inbound Webhooks.
pub struct Events {
    settings: EventsSettings,
    store: Store,
    bus: EventBus,
    http: HttpClient,
}

impl Events {
    pub fn new(settings: EventsSettings, store: Store, bus: EventBus, http: HttpClient) -> Self {
        Self {
            settings,
            store,
            bus,
            http,
        }
    }

    /// One task per Sink, for the life of the process. Only `serve` starts them: a CLI
    /// command exits before a delivery could finish, and `serve` sends its Events from
    /// the log. Returns once every Sink has its cursor, so no later Event is missed.
    pub async fn start_sinks(&self) -> Result<(), StoreError> {
        for (name, settings) in &self.settings.webhook_sinks {
            let cursor = sink_runner::cursor(&self.store, name).await?;
            let sink: Arc<dyn Sink> = Arc::new(WebhookSink::new(
                name.clone(),
                settings.clone(),
                self.http.clone(),
            ));
            tokio::spawn(sink_runner::run(
                self.store.clone(),
                self.bus.clone(),
                sink,
                cursor,
                settings.attempts,
            ));
        }
        Ok(())
    }

    /// Fails when a Webhook names an Operation the registry does not have.
    pub fn router(&self, registry: Arc<Registry>) -> Result<Router, UnknownOperation> {
        webhook::router(registry, self.settings.webhooks.clone())
    }
}

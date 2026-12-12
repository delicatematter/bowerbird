use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Router;
use bowerbird_config::KindReceiver;
use bowerbird_core::id::WebhookSinkId;
use bowerbird_core::{EventBus, Registry};
use bowerbird_http::HttpClient;
use bowerbird_store::{Store, StoreError};
use tokio::task::AbortHandle;

use crate::live::Live;
use crate::sink::Sink;
use crate::sink_runner;
use crate::webhook::{self, Webhook};
use crate::webhook_sink::{Poster, WebhookSink};

/// What `serve` runs beside the registry: Sinks, inbound Webhooks and the Live stream.
pub struct Events {
    webhooks: KindReceiver<Webhook>,
    webhook_sinks: KindReceiver<WebhookSink>,
    runner: Runner,
    live: Live,
}

impl Events {
    pub fn new(
        webhooks: KindReceiver<Webhook>,
        webhook_sinks: KindReceiver<WebhookSink>,
        store: Store,
        bus: EventBus,
        http: HttpClient,
    ) -> Self {
        Self {
            webhooks,
            webhook_sinks,
            live: Live::new(store.clone(), bus.clone()),
            runner: Runner { store, bus, http },
        }
    }

    /// One task per Sink, restarted when an apply changes it. Only `serve` starts them: a
    /// CLI command exits before a delivery could finish, and `serve` sends its Events from
    /// the log. Returns once every Sink has its cursor, so no later Event is missed.
    pub async fn start_sinks(&self) -> Result<(), StoreError> {
        let mut sinks = self.webhook_sinks.clone();
        let mut running = BTreeMap::new();
        let wanted = Arc::clone(&sinks.borrow_and_update());
        self.runner.reconcile(&mut running, &wanted).await?;
        let runner = self.runner.clone();
        tokio::spawn(async move {
            while sinks.changed().await.is_ok() {
                let wanted = Arc::clone(&sinks.borrow_and_update());
                if let Err(error) = runner.reconcile(&mut running, &wanted).await {
                    // The next apply retries whatever did not start.
                    tracing::error!(%error, "starting webhook sinks");
                }
            }
        });
        Ok(())
    }

    pub fn router(&self, registry: Arc<Registry>) -> Router {
        webhook::router(registry, self.webhooks.clone())
    }

    /// The Live stream; mount it behind sign-in.
    pub fn live_router(&self) -> Router {
        self.live.router()
    }

    /// Ends every Live stream when called, so graceful shutdown does not wait on open tabs.
    pub fn live_closer(&self) -> impl FnOnce() + Send + 'static {
        let live = self.live.clone();
        move || live.close()
    }
}

struct Running {
    sink: WebhookSink,
    task: AbortHandle,
}

#[derive(Clone)]
struct Runner {
    store: Store,
    bus: EventBus,
    http: HttpClient,
}

impl Runner {
    /// Stops Sinks that were removed or changed, then starts what is missing. An aborted
    /// delivery is sent again from the saved cursor: at least once still holds.
    async fn reconcile(
        &self,
        running: &mut BTreeMap<WebhookSinkId, Running>,
        wanted: &BTreeMap<WebhookSinkId, WebhookSink>,
    ) -> Result<(), StoreError> {
        running.retain(|id, run| {
            let unchanged = wanted.get(id) == Some(&run.sink);
            if !unchanged {
                run.task.abort();
            }
            // A removed Sink stays until its cursor is forgotten, so a failed forget is retried.
            unchanged || !wanted.contains_key(id)
        });
        let removed: Vec<_> = running
            .keys()
            .filter(|id| !wanted.contains_key(*id))
            .cloned()
            .collect();
        for id in removed {
            // `abort` does not cancel a save already queued on the store thread, which can
            // bring the cursor back. Rare, and it only matters if the id is added again.
            sink_runner::forget(&self.store, id.as_str()).await?;
            running.remove(&id);
        }
        for (id, sink) in wanted {
            if running.contains_key(id) {
                continue;
            }
            let cursor = sink_runner::cursor(&self.store, id.as_str()).await?;
            let poster: Arc<dyn Sink> =
                Arc::new(Poster::new(id.clone(), sink.clone(), self.http.clone()));
            let task = tokio::spawn(sink_runner::run(
                self.store.clone(),
                self.bus.clone(),
                poster,
                cursor,
                sink.attempts,
            ));
            running.insert(
                id.clone(),
                Running {
                    sink: sink.clone(),
                    task: task.abort_handle(),
                },
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_http::HttpSettings;
    use bowerbird_store::StoreSettings;
    use serde_json::json;

    use super::*;

    fn sinks(
        file: &std::path::Path,
        entries: &[(&str, &str)],
    ) -> BTreeMap<WebhookSinkId, WebhookSink> {
        let entries: serde_json::Map<_, _> = entries
            .iter()
            .map(|(id, url)| {
                (
                    (*id).to_owned(),
                    json!({ "url": url, "secret": { "file": file } }),
                )
            })
            .collect();
        serde_json::from_value(entries.into()).unwrap()
    }

    async fn cursors(store: &Store) -> Vec<String> {
        store
            .call(|connection| {
                let mut statement =
                    connection.prepare("SELECT sink FROM sink_cursor ORDER BY sink")?;
                let rows = statement.query_map([], |row| row.get(0))?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn an_apply_restarts_changed_sinks_and_forgets_removed_ones() {
        let dir = tempfile::tempdir().unwrap();
        let secret = dir.path().join("secret");
        std::fs::write(&secret, "s").unwrap();
        let store = Store::new(
            StoreSettings {
                path: dir.path().join("bowerbird.db"),
            },
            &[crate::MIGRATIONS],
        );
        let runner = Runner {
            store: store.clone(),
            bus: EventBus::default(),
            http: HttpClient::new(&HttpSettings::default()).unwrap(),
        };
        let mut running = BTreeMap::new();

        let before = sinks(
            &secret,
            &[("a", "http://a.invalid"), ("b", "http://b.invalid")],
        );
        runner.reconcile(&mut running, &before).await.unwrap();
        assert_eq!(cursors(&store).await, ["a", "b"]);

        let after = sinks(&secret, &[("b", "http://b2.invalid")]);
        runner.reconcile(&mut running, &after).await.unwrap();
        assert_eq!(cursors(&store).await, ["b"]);
        assert_eq!(
            running.keys().collect::<Vec<_>>(),
            after.keys().collect::<Vec<_>>()
        );
        assert_eq!(
            running[&WebhookSinkId::new("b")].sink,
            after[&WebhookSinkId::new("b")]
        );
    }
}

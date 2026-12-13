use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;

use axum::Router;
use bowerbird_auth::Auth;
use bowerbird_config::KindReceiver;
use bowerbird_core::id::{ConfigItemId, EventId};
use bowerbird_core::{ConfigKind, EventBus, Registry};
use bowerbird_http::HttpClient;
use bowerbird_secrets::Secrets;
use bowerbird_store::{Store, StoreError};
use tokio::task::AbortHandle;

use crate::jellyfin_sink::{self, Jellyfin, JellyfinSink};
use crate::live::Live;
use crate::sink::SinkName;
use crate::sink_runner;
use crate::webhook::{self, Webhook};
use crate::webhook_sink::{Poster, WebhookSink};

/// What `serve` runs beside the registry: Sinks, inbound Webhooks and the Live stream.
pub struct Events {
    webhooks: KindReceiver<Webhook>,
    webhook_sinks: KindReceiver<WebhookSink>,
    jellyfin_sinks: KindReceiver<JellyfinSink>,
    runner: Runner,
    live: Live,
}

impl Events {
    pub fn new(
        webhooks: KindReceiver<Webhook>,
        webhook_sinks: KindReceiver<WebhookSink>,
        jellyfin_sinks: KindReceiver<JellyfinSink>,
        store: Store,
        bus: EventBus,
        http: HttpClient,
        secrets: Secrets,
    ) -> Self {
        Self {
            webhooks,
            webhook_sinks,
            jellyfin_sinks,
            live: Live::new(store.clone(), bus.clone()),
            runner: Runner {
                store,
                bus,
                http,
                secrets,
            },
        }
    }

    /// One task per Sink, restarted when an apply changes it. Returns once every Sink has
    /// its cursor, so no later Event is missed.
    pub async fn start_sinks(&self) -> Result<(), StoreError> {
        let runner = self.runner.clone();
        self.runner
            .watch(self.webhook_sinks.clone(), move |name, sink, cursor| {
                sink_runner::run(
                    runner.store.clone(),
                    runner.bus.clone(),
                    Poster::new(
                        name,
                        sink.clone(),
                        runner.http.clone(),
                        runner.secrets.clone(),
                    ),
                    cursor,
                    sink.attempts,
                )
            })
            .await?;
        let runner = self.runner.clone();
        self.runner
            .watch(self.jellyfin_sinks.clone(), move |name, sink, cursor| {
                jellyfin_sink::run(
                    runner.store.clone(),
                    runner.bus.clone(),
                    name,
                    Jellyfin::new(sink.clone(), runner.http.clone(), runner.secrets.clone()),
                    cursor,
                )
            })
            .await
    }

    pub fn router(&self, registry: Arc<Registry>) -> Router {
        webhook::router(registry, self.webhooks.clone(), self.runner.secrets.clone())
    }

    /// The Live stream; mount it behind sign-in. `auth` ends a stream whose Session or Token
    /// stops being valid.
    pub fn live_router(&self, auth: Auth) -> Router {
        self.live.router(auth)
    }

    /// Ends every Live stream when called, so graceful shutdown does not wait on open tabs.
    pub fn live_closer(&self) -> impl FnOnce() + Send + 'static {
        let live = self.live.clone();
        move || live.close()
    }

    /// How many Live streams are open when called.
    pub fn live_streams(&self) -> impl Fn() -> usize + Send + Sync + 'static {
        let live = self.live.clone();
        move || live.streams()
    }
}

struct Running<K> {
    sink: K,
    task: AbortHandle,
}

#[derive(Clone)]
struct Runner {
    store: Store,
    bus: EventBus,
    http: HttpClient,
    secrets: Secrets,
}

impl Runner {
    /// Starts the kind's Sinks now and follows every apply after.
    async fn watch<K, F, R>(&self, mut sinks: KindReceiver<K>, start: R) -> Result<(), StoreError>
    where
        K: ConfigKind + PartialEq + Clone,
        K::Id: Into<ConfigItemId>,
        F: Future<Output = ()> + Send + 'static,
        R: Fn(SinkName, &K, Option<EventId>) -> F + Send + Sync + 'static,
    {
        let mut running = BTreeMap::new();
        let wanted = Arc::clone(&sinks.borrow_and_update());
        self.reconcile(&mut running, &wanted, &start).await?;
        let runner = self.clone();
        tokio::spawn(async move {
            while sinks.changed().await.is_ok() {
                let wanted = Arc::clone(&sinks.borrow_and_update());
                if let Err(error) = runner.reconcile(&mut running, &wanted, &start).await {
                    // The next apply retries whatever did not start.
                    tracing::error!(%error, kind = K::KEY, "starting sinks");
                }
            }
        });
        Ok(())
    }

    /// Stops Sinks that were removed or changed, then starts what is missing. An aborted
    /// delivery is sent again from the saved cursor: at least once still holds.
    async fn reconcile<K, F, R>(
        &self,
        running: &mut BTreeMap<K::Id, Running<K>>,
        wanted: &BTreeMap<K::Id, K>,
        start: &R,
    ) -> Result<(), StoreError>
    where
        K: ConfigKind + PartialEq + Clone,
        K::Id: Into<ConfigItemId>,
        F: Future<Output = ()> + Send + 'static,
        R: Fn(SinkName, &K, Option<EventId>) -> F,
    {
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
            sink_runner::forget(&self.store, &SinkName::of::<K>(&id)).await?;
            running.remove(&id);
        }
        for (id, sink) in wanted {
            if running.contains_key(id) {
                continue;
            }
            let name = SinkName::of::<K>(id);
            let cursor = sink_runner::cursor(&self.store, &name).await?;
            let task = tokio::spawn(start(name, sink, cursor));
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
    use bowerbird_core::id::WebhookSinkId;
    use bowerbird_http::HttpSettings;
    use serde_json::json;

    use super::*;

    fn sinks(entries: &[(&str, &str)]) -> BTreeMap<WebhookSinkId, WebhookSink> {
        let entries: serde_json::Map<_, _> = entries
            .iter()
            .map(|(id, url)| ((*id).to_owned(), json!({ "url": url, "secret": "hook" })))
            .collect();
        serde_json::from_value(entries.into()).unwrap()
    }

    async fn cursors(store: &Store) -> Vec<String> {
        store
            .call(|connection| {
                let mut statement =
                    connection.prepare("SELECT kind || '/' || id FROM sink_cursor ORDER BY 1")?;
                let rows = statement.query_map([], |row| row.get(0))?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn an_apply_restarts_changed_sinks_and_forgets_removed_ones() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("bowerbird.db"), &[crate::TABLES]);
        let runner = Runner {
            store: store.clone(),
            bus: EventBus::default(),
            http: HttpClient::new(&HttpSettings::default()).unwrap(),
            secrets: bowerbird_secrets::testing::secrets_with(&[("hook", "s")]).1,
        };
        let mut running = BTreeMap::new();
        let start = |_, _: &WebhookSink, _| std::future::pending::<()>();

        let before = sinks(&[("a", "http://a.invalid"), ("b", "http://b.invalid")]);
        runner
            .reconcile(&mut running, &before, &start)
            .await
            .unwrap();
        assert_eq!(cursors(&store).await, ["webhook_sink/a", "webhook_sink/b"]);

        let after = sinks(&[("b", "http://b2.invalid")]);
        runner
            .reconcile(&mut running, &after, &start)
            .await
            .unwrap();
        assert_eq!(cursors(&store).await, ["webhook_sink/b"]);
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

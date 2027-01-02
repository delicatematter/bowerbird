use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;

use axum::Router;
use bowerbird_auth::Auth;
use bowerbird_core::id::{ConfigItemId, EventId};
use bowerbird_core::store::{Store, StoreError};
use bowerbird_core::{ConfigKind, EventBus, Nudge, WatchHistory};
use bowerbird_http::HttpClient;
use bowerbird_secrets::Secrets;
use bowerbird_settings::config::KindReceiver;
use tokio::task::AbortHandle;

use crate::events::jellyfin_sink::Jellyfin;
use crate::events::jellyfin_sink_config::JellyfinSink;
use crate::events::live::Live;
use crate::events::media_server::{self, SinkPace};
use crate::events::plex::Plex;
use crate::events::plex_server_config::PlexServer;
use crate::events::sink::SinkName;
use crate::events::sink_runner;

/// What `serve` runs beside the registry: Sinks, the Live stream and the players' watch
/// history.
#[derive(Clone)]
pub struct Outlets {
    pub(crate) jellyfin_sinks: KindReceiver<JellyfinSink>,
    pub(crate) plex_servers: KindReceiver<PlexServer>,
    pub(crate) runner: Runner,
    live: Live,
    sink_pace: SinkPace,
}

impl Outlets {
    pub fn new(
        jellyfin_sinks: KindReceiver<JellyfinSink>,
        plex_servers: KindReceiver<PlexServer>,
        store: Store,
        bus: EventBus,
        http: HttpClient,
        secrets: Secrets,
    ) -> Self {
        Self {
            jellyfin_sinks,
            plex_servers,
            live: Live::new(store.clone(), bus.clone()),
            sink_pace: SinkPace::default(),
            runner: Runner {
                store,
                bus,
                http,
                secrets,
            },
        }
    }

    pub fn with_sink_pace(mut self, pace: SinkPace) -> Self {
        self.sink_pace = pace;
        self
    }

    /// One task per Sink, restarted when a save changes it. Returns once every Sink has
    /// its cursor, so no later Event is missed.
    pub async fn start_sinks(&self) -> Result<(), StoreError> {
        let runner = self.runner.clone();
        let pace = self.sink_pace;
        self.runner
            .watch(self.jellyfin_sinks.clone(), move |name, sink, cursor| {
                let (http, secrets) = (runner.http.clone(), runner.secrets.clone());
                let jellyfin = Jellyfin::new(name.clone(), sink.clone(), http, secrets);
                let (store, bus) = (runner.store.clone(), runner.bus.clone());
                media_server::run(store, bus, name, jellyfin, cursor, pace)
            })
            .await?;
        let runner = self.runner.clone();
        self.runner
            .watch(self.plex_servers.clone(), move |name, server, cursor| {
                let (http, secrets) = (runner.http.clone(), runner.secrets.clone());
                let plex = Plex::new(name.clone(), server.clone(), http, secrets);
                let (store, bus) = (runner.store.clone(), runner.bus.clone());
                media_server::run(store, bus, name, plex, cursor, pace)
            })
            .await
    }

    /// One pass over every Jellyfin and Plex that syncs watch data; `None` when none does.
    /// Any one failing fails the pass, so a half-read history never replaces a whole one.
    pub async fn watch_history(&self) -> Result<Option<WatchHistory>, String> {
        let sinks = Arc::clone(&self.jellyfin_sinks.borrow());
        let mut history = WatchHistory::default();
        let mut any = false;
        for (id, sink) in sinks.iter().filter(|(_, sink)| sink.sync_watch_data) {
            any = true;
            let name = SinkName::of::<JellyfinSink>(id);
            let jellyfin = Jellyfin::new(
                name.clone(),
                sink.clone(),
                self.runner.http.clone(),
                self.runner.secrets.clone(),
            );
            (jellyfin.watch_history(&mut history).await)
                .map_err(|error| format!("{name}: {error}"))?;
        }
        let servers = Arc::clone(&self.plex_servers.borrow());
        for (id, server) in servers.iter().filter(|(_, server)| server.sync_watch_data) {
            any = true;
            let name = SinkName::of::<PlexServer>(id);
            let plex = Plex::new(
                name.clone(),
                server.clone(),
                self.runner.http.clone(),
                self.runner.secrets.clone(),
            );
            (plex.watch_history(&mut history).await).map_err(|error| format!("{name}: {error}"))?;
        }
        Ok(any.then_some(history))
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

    /// Sends `nudge` to every open Live stream when called.
    pub fn nudger(&self) -> impl Fn(Nudge) + Send + Sync + 'static {
        let bus = self.runner.bus.clone();
        move |nudge| bus.nudge(nudge)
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
pub(crate) struct Runner {
    store: Store,
    bus: EventBus,
    pub(crate) http: HttpClient,
    pub(crate) secrets: Secrets,
}

impl Runner {
    /// Starts the kind's Sinks now and follows every save after.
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
                    // The next save retries whatever did not start.
                    tracing::error!(%error, sink_kind = K::KEY, "starting sinks");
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
    use bowerbird_core::id::JellyfinSinkId;
    use serde_json::json;

    use super::*;

    fn sinks(entries: &[(&str, &str)]) -> BTreeMap<JellyfinSinkId, JellyfinSink> {
        let entries: serde_json::Map<_, _> = entries
            .iter()
            .map(|(id, url)| ((*id).to_owned(), json!({ "url": url, "api_key": "key" })))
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

    fn runner(store: &Store) -> Runner {
        Runner {
            store: store.clone(),
            bus: EventBus::default(),
            http: HttpClient::new().unwrap(),
            secrets: bowerbird_secrets::testing::secrets_with(&[("key", "s")]).1,
        }
    }

    #[tokio::test]
    async fn a_save_restarts_changed_sinks_and_forgets_removed_ones() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("bowerbird.db"), &[crate::events::TABLES]).unwrap();
        let runner = runner(&store);
        let mut running = BTreeMap::new();
        let start = |_, _: &JellyfinSink, _| std::future::pending::<()>();

        let before = sinks(&[("a", "http://a.invalid"), ("b", "http://b.invalid")]);
        runner
            .reconcile(&mut running, &before, &start)
            .await
            .unwrap();
        assert_eq!(
            cursors(&store).await,
            ["jellyfin_sink/a", "jellyfin_sink/b"]
        );

        let after = sinks(&[("b", "http://b2.invalid")]);
        runner
            .reconcile(&mut running, &after, &start)
            .await
            .unwrap();
        assert_eq!(cursors(&store).await, ["jellyfin_sink/b"]);
        assert_eq!(
            running.keys().collect::<Vec<_>>(),
            after.keys().collect::<Vec<_>>()
        );
        assert_eq!(
            running[&JellyfinSinkId::new("b")].sink,
            after[&JellyfinSinkId::new("b")]
        );
    }
}

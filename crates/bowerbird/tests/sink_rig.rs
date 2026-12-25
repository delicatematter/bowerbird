//! One Sink over a store and an event log, for the tests of what each media server is told.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bowerbird::events::{JellyfinSink, Outlets, PlexServer};
use bowerbird_core::id::{JellyfinSinkId, JobId, PlexServerId, TitleId};
use bowerbird_core::store::{Store, event_log};
use bowerbird_core::title::{Kind, Title};
use bowerbird_core::{CallContext, Caller, ConfigKind as _, Event, EventBus, Registry};
use bowerbird_http::HttpClient;
use serde_json::{Value, json};
use tokio::sync::watch;

/// The outlets over one Sink `home`, and the Events it is told of.
pub(crate) struct Harness {
    store: Store,
    bus: EventBus,
    registry: Registry,
    kind: &'static str,
    _dir: tempfile::TempDir,
    _secrets: tempfile::TempDir,
    _jellyfin: watch::Sender<Arc<BTreeMap<JellyfinSinkId, JellyfinSink>>>,
    plex: watch::Sender<Arc<BTreeMap<PlexServerId, PlexServer>>>,
}

/// `sink` as Config item `home` of `kind`; its key or token is `any-key`.
pub(crate) async fn start(kind: &'static str, mut sink: Value) -> Harness {
    let (secrets_dir, secrets) = bowerbird_secrets::testing::secrets_with(&[("home", "any-key")]);
    let (mut jellyfin, mut plex) = (BTreeMap::new(), BTreeMap::new());
    if kind == JellyfinSink::KEY {
        sink["api_key"] = json!("home");
        let sink = serde_json::from_value(sink).unwrap();
        jellyfin.insert(JellyfinSinkId::new("home"), sink);
    } else {
        sink["token"] = json!("home");
        let sink = serde_json::from_value(sink).unwrap();
        plex.insert(PlexServerId::new("home"), sink);
    }
    let (jellyfin_sender, jellyfin) = watch::channel(Arc::new(jellyfin));
    let (plex_sender, plex) = watch::channel(Arc::new(plex));
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(
        dir.path().join("bowerbird.db"),
        &[bowerbird::events::TABLES],
    )
    .unwrap();
    let bus = EventBus::default();
    let http = HttpClient::new().unwrap();
    let outlets = Outlets::new(jellyfin, plex, store.clone(), bus.clone(), http, secrets)
        .with_sink_pace(bowerbird::events::SinkPace {
            window: Duration::from_millis(200),
            first_retry: Duration::from_millis(100),
        });
    let mut registry = Registry::default();
    bowerbird::events::register(&mut registry, &store, &outlets).unwrap();
    outlets.start_sinks().await.unwrap();
    Harness {
        store,
        bus,
        registry,
        kind,
        _dir: dir,
        _secrets: secrets_dir,
        _jellyfin: jellyfin_sender,
        plex: plex_sender,
    }
}

impl Harness {
    /// Saves `server` as the Plex server `home`.
    pub(crate) fn save(&self, mut server: Value) {
        server["token"] = json!("home");
        let server = serde_json::from_value(server).unwrap();
        let servers = BTreeMap::from([(PlexServerId::new("home"), server)]);
        self.plex.send(Arc::new(servers)).unwrap();
    }

    pub(crate) async fn place(&self, files: &[&str]) {
        let event = Event::ReleasePlaced {
            job_id: JobId::generate(),
            title: Title {
                id: TitleId::generate(),
                ..Title::new(Kind::Film, "Dune", Some(2021))
            },
            want_id: None,
            parts: Vec::new(),
            release_id: bowerbird_core::id::ReleaseId::of(
                &bowerbird_core::id::IndexerId::new("test"),
                "Dune.2021",
            ),
            release_name: "Dune.2021".into(),
            files: files.iter().map(PathBuf::from).collect(),
            replaced: Some(Vec::new()),
        };
        let logged = self
            .store
            .call(move |connection| event_log::append(connection, &event))
            .await
            .unwrap();
        self.bus.publish(logged);
    }

    pub(crate) async fn call(&self, name: &str) -> Value {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        self.registry.call(context, name, json!({})).await.unwrap()
    }

    /// The Sink's status in `sink_list`, once `ready` holds for it.
    pub(crate) async fn status_when(&self, ready: impl Fn(&Value) -> bool) -> Value {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        let mut every = tokio::time::interval(Duration::from_millis(50));
        loop {
            every.tick().await;
            let listed = self.call("sink_list").await;
            let status = listed["sinks"][0].clone();
            assert_eq!(
                (&status["kind"], &status["id"]),
                (&json!(self.kind), &json!("home")),
                "{listed:#}"
            );
            if ready(&status) {
                return status;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "waited 30s for the Sink's status; last saw: {status:#}"
            );
        }
    }
}

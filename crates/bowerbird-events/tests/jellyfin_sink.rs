//! A Jellyfin sink against a fake Jellyfin: path mapping, the fallback to a full refresh,
//! and a retry after a failure, as `sink_list` and the event log show them.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::http::{StatusCode, Uri};
use axum::routing::post;
use bowerbird_core::id::{JellyfinSinkId, JobId, TitleId};
use bowerbird_core::title::{Kind, Title};
use bowerbird_core::{CallContext, Caller, Event, EventBus, Registry};
use bowerbird_events::{Events, JellyfinSink};
use bowerbird_http::{HttpClient, HttpSettings};
use bowerbird_store::{Store, event_log};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::watch;

type Calls = Arc<Mutex<Vec<(String, String)>>>;

/// Answers each call with the next status in `answers`, the last one ever after.
async fn fake_jellyfin(answers: Vec<StatusCode>) -> (String, Calls) {
    let calls: Calls = Arc::default();
    let answers = Arc::new(Mutex::new(answers));
    let record = {
        let calls = Arc::clone(&calls);
        move |uri: Uri, body: String| {
            let (calls, answers) = (Arc::clone(&calls), Arc::clone(&answers));
            async move {
                calls.lock().unwrap().push((uri.path().to_owned(), body));
                let mut answers = answers.lock().unwrap();
                if answers.len() > 1 {
                    answers.remove(0)
                } else {
                    answers[0]
                }
            }
        }
    };
    let router = Router::new()
        .route("/Library/Media/Updated", post(record.clone()))
        .route("/Library/Refresh", post(record));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await });
    (url, calls)
}

struct Harness {
    store: Store,
    bus: EventBus,
    registry: Registry,
    _dir: tempfile::TempDir,
    _secrets: tempfile::TempDir,
    _sinks: watch::Sender<Arc<BTreeMap<JellyfinSinkId, JellyfinSink>>>,
}

async fn start(sink: Value) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let (secrets_dir, secrets) =
        bowerbird_secrets::testing::secrets_with(&[("jellyfin.home", "any-key")]);
    let mut sink = sink;
    sink["api_key"] = json!("jellyfin.home");
    let sinks: BTreeMap<JellyfinSinkId, JellyfinSink> =
        serde_json::from_value(json!({ "home": sink })).unwrap();
    let (sinks_sender, sinks) = watch::channel(Arc::new(sinks));
    let (_, webhooks) = watch::channel(Arc::new(BTreeMap::new()));
    let (_, webhook_sinks) = watch::channel(Arc::new(BTreeMap::new()));
    let store = Store::new(dir.path().join("bowerbird.db"), &[bowerbird_events::TABLES]);
    let bus = EventBus::default();
    let http = HttpClient::new(&HttpSettings {
        per_host_interval_ms: 0,
        ..HttpSettings::default()
    })
    .unwrap();
    let mut registry = Registry::default();
    bowerbird_events::register(&mut registry, &store).unwrap();
    let events = Events::new(
        webhooks,
        webhook_sinks,
        sinks,
        store.clone(),
        bus.clone(),
        http,
        secrets,
    );
    events.start_sinks().await.unwrap();
    Harness {
        store,
        bus,
        registry,
        _dir: dir,
        _secrets: secrets_dir,
        _sinks: sinks_sender,
    }
}

impl Harness {
    async fn place(&self, files: &[&str]) {
        let event = Event::ReleasePlaced {
            job_id: JobId::generate(),
            title: Title {
                id: TitleId::generate(),
                kind: Kind::Film,
                name: "Dune".into(),
                year: Some(2021),
                ids: Default::default(),
                poster: None,
                aliases: Vec::new(),
                profile_id: None,
                never_upgrade: false,
                follow: false,
                removed: false,
                needs_pick: false,
                tags: Vec::new(),
                show_type: None,
            },
            want_id: None,
            parts: Vec::new(),
            release_id: bowerbird_core::id::ReleaseId::of(
                &bowerbird_core::id::IndexerId::new("test"),
                "Dune.2021",
            ),
            release_name: "Dune.2021".into(),
            files: files.iter().map(PathBuf::from).collect(),
        };
        let logged = self
            .store
            .call(move |connection| event_log::append(connection, &event))
            .await
            .unwrap();
        self.bus.publish(logged);
    }

    async fn call(&self, name: &str) -> Value {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        self.registry.call(context, name, json!({})).await.unwrap()
    }

    /// `jellyfin_sink/home` in `sink_list`, once `ready` holds for it.
    async fn status_when(&self, ready: impl Fn(&Value) -> bool) -> Value {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        let mut every = tokio::time::interval(Duration::from_millis(50));
        loop {
            every.tick().await;
            let listed = self.call("sink_list").await;
            let status = listed["sinks"][0].clone();
            assert_eq!(
                (&status["kind"], &status["id"]),
                (&json!("jellyfin_sink"), &json!("home")),
                "{listed:#}"
            );
            if ready(&status) {
                return status;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "waited 15s for the Sink's status; last saw: {status:#}"
            );
        }
    }
}

#[tokio::test]
async fn a_refused_folder_refresh_falls_back_to_the_whole_library() {
    let (url, calls) = fake_jellyfin(vec![StatusCode::NOT_FOUND, StatusCode::NO_CONTENT]).await;
    let harness = start(json!({
        "url": url,
        "batch_seconds": 0,
        "path_mappings": [{"local": "/pool/films", "jellyfin": "/media/movies"}],
    }))
    .await;
    harness
        .place(&["/pool/films/Dune (2021)/Dune (2021).mkv"])
        .await;

    let status = harness
        .status_when(|status| status["sent_at"].is_string())
        .await;
    assert_eq!(status["fallback"], "404", "{status:#}");
    assert_eq!(status["failing"], Value::Null);
    let calls = calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_eq!(calls[0].0, "/Library/Media/Updated");
    let body: Value = serde_json::from_str(&calls[0].1).unwrap();
    assert_eq!(
        body,
        json!({"Updates": [{"Path": "/media/movies/Dune (2021)", "UpdateType": "Created"}]}),
        "the folder, as Jellyfin sees it"
    );
    assert_eq!(calls[1].0, "/Library/Refresh");
}

#[tokio::test]
async fn more_than_100_folders_is_one_full_refresh() {
    let (url, calls) = fake_jellyfin(vec![StatusCode::NO_CONTENT]).await;
    let harness = start(json!({ "url": url, "batch_seconds": 0 })).await;
    let files: Vec<String> = (0..101)
        .map(|n| format!("/films/Film {n}/Film {n}.mkv"))
        .collect();
    harness
        .place(&files.iter().map(String::as_str).collect::<Vec<_>>())
        .await;

    let status = harness
        .status_when(|status| status["sent_at"].is_string())
        .await;
    assert_eq!(status["fallback"], "too_many_folders", "{status:#}");
    let calls = calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].0, "/Library/Refresh");
}

#[tokio::test]
async fn a_failed_announce_is_retried_and_shows_as_failing_once() {
    let (url, calls) = fake_jellyfin(vec![
        StatusCode::SERVICE_UNAVAILABLE,
        StatusCode::NO_CONTENT,
    ])
    .await;
    let harness = start(json!({ "url": url, "batch_seconds": 0 })).await;
    harness.place(&["/films/Dune (2021)/Dune (2021).mkv"]).await;

    let failing = harness
        .status_when(|status| status["failing"].is_string())
        .await;
    assert!(
        failing["failing"].as_str().unwrap().contains("503"),
        "{failing:#}"
    );
    let sent = harness
        .status_when(|status| status["sent_at"].is_string())
        .await;
    assert_eq!(sent["failing"], Value::Null, "{sent:#}");
    assert_eq!(sent["fallback"], Value::Null);
    let calls = calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 2, "one failure, one retry: {calls:?}");
    assert_eq!(calls[0], calls[1], "the same folders again");

    let logged = harness.call("event_list").await;
    let failures: Vec<&Value> = logged["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "sink_failing")
        .collect();
    assert_eq!(failures.len(), 1, "{logged:#}");
    assert_eq!(
        (&failures[0]["kind"], &failures[0]["id"]),
        (&json!("jellyfin_sink"), &json!("home"))
    );
}

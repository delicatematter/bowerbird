//! A Jellyfin sink against a fake Jellyfin: path mapping, a full refresh past 100 folders,
//! a retry after a failure, as `sink_list` and the event log show them, and `jellyfin_test`.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::http::{StatusCode, Uri};
use axum::response::IntoResponse as _;
use axum::routing::post;
use bowerbird_core::id::{JellyfinSinkId, JobId, TitleId};
use bowerbird_core::title::{Kind, Title};
use bowerbird_core::{CallContext, Caller, Event, EventBus, Registry};
use bowerbird_events::{JellyfinSink, Outlets};
use bowerbird_http::HttpClient;
use bowerbird_http::testing::{Answer, Call, REFUSING, replay};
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
    let store = Store::open(dir.path().join("bowerbird.db"), &[bowerbird_events::TABLES]).unwrap();
    let bus = EventBus::default();
    let http = HttpClient::new().unwrap();
    let outlets = Outlets::new(
        sinks,
        watch::channel(Arc::default()).1,
        store.clone(),
        bus.clone(),
        http,
        secrets,
    );
    let mut registry = Registry::default();
    bowerbird_events::register(&mut registry, &store, &outlets).unwrap();
    outlets.start_sinks().await.unwrap();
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
                locked: false,
                removed: false,
                needs_pick: false,
                tags: Vec::new(),
                show_type: None,
                status: None,
                namesakes: None,
                genre: None,
                rating: None,
                language_names: Vec::new(),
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

    async fn call(&self, name: &str) -> Value {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        self.registry.call(context, name, json!({})).await.unwrap()
    }

    /// `jellyfin_sink/home` in `sink_list`, once `ready` holds for it.
    async fn status_when(&self, ready: impl Fn(&Value) -> bool) -> Value {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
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
                "waited 30s for the Sink's status; last saw: {status:#}"
            );
        }
    }
}

#[tokio::test]
async fn a_folder_refresh_names_the_folder_as_jellyfin_sees_it() {
    let (url, calls) = fake_jellyfin(vec![StatusCode::NO_CONTENT]).await;
    let harness = start(json!({
        "url": url,
        "path_mappings": [{"local": "/pool/films", "jellyfin": "/media/movies"}],
    }))
    .await;
    harness
        .place(&["/pool/films/Dune (2021)/Dune (2021).mkv"])
        .await;

    let status = harness
        .status_when(|status| status["sent_at"].is_string())
        .await;
    assert_eq!(status["failing"], Value::Null, "{status:#}");
    let calls = calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].0, "/Library/Media/Updated");
    let body: Value = serde_json::from_str(&calls[0].1).unwrap();
    assert_eq!(
        body,
        json!({"Updates": [{"Path": "/media/movies/Dune (2021)", "UpdateType": "Created"}]}),
    );
}

#[tokio::test]
async fn more_than_100_folders_is_one_full_refresh() {
    let (url, calls) = fake_jellyfin(vec![StatusCode::NO_CONTENT]).await;
    let harness = start(json!({ "url": url })).await;
    let files: Vec<String> = (0..101)
        .map(|n| format!("/films/Film {n}/Film {n}.mkv"))
        .collect();
    harness
        .place(&files.iter().map(String::as_str).collect::<Vec<_>>())
        .await;

    harness
        .status_when(|status| status["sent_at"].is_string())
        .await;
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
    let harness = start(json!({ "url": url })).await;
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

/// `jellyfin_test` against one stand-in that plays a server per path: Jellyfin, Emby, and one
/// that answers an error; a wrong key is refused at every path.
#[tokio::test]
async fn a_test_reads_each_server_in_the_client_state_words() {
    const KEY: &str = "made-up-key";
    let paths: Arc<Mutex<Vec<String>>> = Arc::default();
    let answer = {
        let paths = Arc::clone(&paths);
        move |call: &Call| {
            paths.lock().unwrap().push(call.path.clone());
            let token = call
                .headers
                .get("authorization")
                .and_then(|value| value.to_str().ok());
            if token != Some(&format!("MediaBrowser Token=\"{KEY}\"")) {
                return Answer::Made(StatusCode::UNAUTHORIZED.into_response());
            }
            match call.path.strip_prefix('/') {
                Some(path) if call.is_recorded(&format!("{path}.json")) => {
                    Answer::Recorded(format!("{path}.json"), StatusCode::OK)
                }
                _ => Answer::Made(StatusCode::INTERNAL_SERVER_ERROR.into_response()),
            }
        }
    };
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hand-written");
    let base = replay(fixtures, answer).await.unwrap();

    let (_secrets_dir, secrets) =
        bowerbird_secrets::testing::secrets_with(&[("good", KEY), ("bad", "wrong-key")]);
    let sink = |url: String, key: &str| json!({ "url": url, "api_key": key });
    let sinks: BTreeMap<JellyfinSinkId, JellyfinSink> = serde_json::from_value(json!({
        "ready": sink(format!("{base}/jellyfin"), "good"),
        "refused": sink(format!("{base}/jellyfin"), "bad"),
        "erring": sink(format!("{base}/broken"), "good"),
        "closed": sink(format!("http://{REFUSING}"), "good"),
        "emby": sink(format!("{base}/emby"), "good"),
        "unset": sink(format!("{base}/jellyfin"), "never-set"),
    }))
    .unwrap();
    let (_sinks, sinks) = watch::channel(Arc::new(sinks));
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("bowerbird.db"), &[bowerbird_events::TABLES]).unwrap();
    let outlets = Outlets::new(
        sinks,
        watch::channel(Arc::default()).1,
        store.clone(),
        EventBus::default(),
        HttpClient::new().unwrap(),
        secrets,
    );
    let mut registry = Registry::default();
    bowerbird_events::register(&mut registry, &store, &outlets).unwrap();
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };

    let tested = registry
        .call(context, "jellyfin_test", json!({}))
        .await
        .unwrap();
    assert_eq!(
        tested,
        json!({"sinks": {
            "ready": "ready",
            "refused": "refused",
            "erring": "down",
            "closed": "down",
            "emby": "wrong_app",
            "unset": null,
        }})
    );
    let mut paths = paths.lock().unwrap().clone();
    paths.sort();
    assert_eq!(
        paths,
        [
            "/broken/System/Info",
            "/emby/System/Info",
            "/jellyfin/System/Info",
            "/jellyfin/System/Info"
        ],
        "one call per server whose key is set, at its own address"
    );
}

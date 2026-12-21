//! BEHAVIORS.md 5.9: what the engine places or deletes reaches Jellyfin as the folders that
//! changed, through a Jellyfin sink on the same store. Real time: the sink waits out its
//! batching window against a fake Jellyfin on loopback.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

#[path = "../../bowerbird-engine/tests/common/mod.rs"]
mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::http::StatusCode;
use axum::routing::post;
use bowerbird::events::{JellyfinSink, Outlets};
use bowerbird_core::PartState;
use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{JellyfinSinkId, TitleId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_engine::{Engine, EngineSettings, Plugins};
use bowerbird_files::placer::FilePlacer;
use bowerbird_http::HttpClient;
use bowerbird_wants::want::Commit;
use common::World;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::watch;

type Calls = Arc<Mutex<Vec<Value>>>;

/// A Jellyfin on `listener` that records each `/Library/Media/Updated` body and answers 204.
fn serve_jellyfin(listener: TcpListener) -> Calls {
    let calls: Calls = Arc::default();
    let record = {
        let calls = Arc::clone(&calls);
        move |body: String| {
            let calls = Arc::clone(&calls);
            async move {
                calls
                    .lock()
                    .unwrap()
                    .push(serde_json::from_str(&body).unwrap());
                StatusCode::NO_CONTENT
            }
        }
    };
    let router = Router::new().route("/Library/Media/Updated", post(record));
    tokio::spawn(async move { axum::serve(listener, router).await });
    calls
}

struct Told {
    world: World,
    engine: Engine,
    _sinks: watch::Sender<Arc<BTreeMap<JellyfinSinkId, JellyfinSink>>>,
    _secrets: tempfile::TempDir,
}

/// A film Want and a sink telling Jellyfin at `url`, which sees the `films` Media path as
/// `/media/films`.
async fn told(url: &str) -> Told {
    let world = World::new();
    let plugins = Plugins {
        indexers: common::indexers(vec![(
            "fake",
            FakeFeed::finding(vec![common::release_from(
                "fake",
                "Glass.Harbor.2021.1080p.WEB-DL-GROUP",
            )]),
        )]),
        profiles: common::profiles(json!({"up": {
            "levels": [{ "resolution": "1080p" }],
            "choose_after": "0s",
        }})),
        placer: Arc::new(FilePlacer),
        ..world.plugins()
    };
    let settings = EngineSettings {
        delete_files_of_removed_titles: true,
        ..world.settings()
    };
    let engine = world.engine(settings, plugins);
    let (secrets_dir, secrets) =
        bowerbird_secrets::testing::secrets_with(&[("jellyfin.home", "any-key")]);
    let sinks: BTreeMap<JellyfinSinkId, JellyfinSink> = serde_json::from_value(json!({"home": {
        "url": url,
        "api_key": "jellyfin.home",
        "path_mappings": [{"local": world.path("films"), "jellyfin": "/media/films"}],
    }}))
    .unwrap();
    let (sinks_sender, sinks) = watch::channel(Arc::new(sinks));
    let http = HttpClient::new().unwrap();
    let outlets = Outlets::new(
        sinks,
        watch::channel(Arc::default()).1,
        world.store.clone(),
        world.bus.clone(),
        http,
        secrets,
    )
    .with_jellyfin_pace(bowerbird::events::JellyfinPace {
        window: Duration::from_millis(200),
        first_retry: Duration::from_millis(100),
    });
    outlets.start_sinks().await.unwrap();
    Told {
        world,
        engine,
        _sinks: sinks_sender,
        _secrets: secrets_dir,
    }
}

impl Told {
    /// Searches, downloads and places the film with the real Placer.
    async fn place(&self) -> TitleId {
        let (want, _) = self
            .world
            .matched_film("Glass Harbor", 2021, "up", PartState::Missing, None)
            .await;
        self.engine
            .search_title(want.title.id.clone())
            .await
            .unwrap();
        self.engine.tick().await.unwrap();
        let path = self
            .world
            .path("downloads/Glass.Harbor.2021.1080p/glass.harbor.mkv");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"the film").unwrap();
        let file = DownloadFile { path, bytes: 8 };
        (self.world.client).complete(&ClientDownloadId::new("fake-1"), vec![file]);
        self.engine.tick().await.unwrap();
        let placed = self.world.path("films/Glass Harbor (2021)");
        assert_eq!(std::fs::read_dir(&placed).unwrap().count(), 1, "placed");
        want.title.id
    }
}

/// The calls once there are `count`, waiting up to 60 seconds.
async fn calls_when(calls: &Calls, count: usize) -> Vec<Value> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    let mut every = tokio::time::interval(Duration::from_millis(100));
    loop {
        every.tick().await;
        let seen = calls.lock().unwrap().clone();
        if seen.len() >= count {
            return seen;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "waited 60s for {count} calls; saw {seen:?}"
        );
    }
}

fn updated(update_type: &str) -> Value {
    json!({"Updates": [{"Path": "/media/films/Glass Harbor (2021)", "UpdateType": update_type}]})
}

#[tokio::test]
async fn jellyfin_is_told_the_folder_a_film_is_placed_in_and_deleted_from() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let calls = serve_jellyfin(listener);
    let told = told(&url).await;

    let title_id = told.place().await;
    assert_eq!(calls_when(&calls, 1).await, [updated("Created")]);

    told.engine
        .remove_title(title_id, Commit::Apply, "local".into(), None)
        .await
        .unwrap();
    assert!(
        !told
            .world
            .path("films/Glass Harbor (2021)/Glass Harbor (2021).mkv")
            .exists()
    );
    let calls = calls_when(&calls, 2).await;
    assert_eq!(calls, [updated("Created"), updated("Deleted")]);
}

/// Jellyfin dropping every connection when the film is placed is told once it answers.
#[tokio::test]
async fn jellyfin_down_is_told_once_it_answers() {
    // Held throughout, dropping each connection until Jellyfin comes up: a port freed and bound
    // again can be taken by another test in between (#2145).
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (up, mut coming_up) = tokio::sync::oneshot::channel::<()>();
    let down = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut coming_up => return listener,
                accepted = listener.accept() => drop(accepted),
            }
        }
    });
    let told = told(&format!("http://{address}")).await;
    told.place().await;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    let mut every = tokio::time::interval(Duration::from_millis(100));
    while failures(&told.world).await == 0 {
        every.tick().await;
        assert!(tokio::time::Instant::now() < deadline, "never failed");
    }
    up.send(()).unwrap();
    let calls = serve_jellyfin(down.await.unwrap());
    assert_eq!(calls_when(&calls, 1).await, [updated("Created")]);
}

/// `sink_failing` Events logged.
async fn failures(world: &World) -> i64 {
    world
        .store
        .call(|c| {
            Ok(c.query_row(
                "SELECT count(*) FROM event WHERE name = 'sink_failing'",
                [],
                |row| row.get(0),
            )?)
        })
        .await
        .unwrap()
}

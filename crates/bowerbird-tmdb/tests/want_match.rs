//! A pending Want becomes a Title with one Part, from TMDB responses replayed by a local
//! server.

#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::extract::RawQuery;
use axum::routing::get;
use bowerbird_cache::{CacheSettings, Caches};
use bowerbird_core::plugin::MetadataSource;
use bowerbird_core::{CallContext, Caller, ErrorKind, EventBus, Registry};
use bowerbird_http::{HttpClient, HttpSettings};
use bowerbird_store::{Store, StoreSettings};
use bowerbird_tmdb::{Tmdb, TmdbSettings};
use serde_json::{Value, json};

fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path).unwrap()
}

/// Serves the fixtures at TMDB's paths and counts requests.
async fn fake_tmdb(hits: Arc<AtomicUsize>) -> String {
    let route = |name: &'static str| {
        let hits = Arc::clone(&hits);
        get(move |RawQuery(query): RawQuery| {
            hits.fetch_add(1, Ordering::SeqCst);
            let keyed = query.unwrap_or_default().contains("api_key=k3y");
            async move {
                assert!(keyed, "the API key is sent");
                ([("content-type", "application/json")], fixture(name))
            }
        })
    };
    let app = Router::new()
        .route("/3/search/movie", route("search_movie_dune_2021.json"))
        .route("/3/movie/438631", route("movie_438631.json"));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/3", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

async fn call(registry: &Registry, name: &str, args: Value) -> Result<Value, ErrorKind> {
    let context = CallContext {
        caller: Caller::Local,
    };
    registry
        .call(context, name, args)
        .await
        .map_err(|error| error.kind)
}

#[tokio::test]
async fn a_pending_want_becomes_a_title_with_one_part() {
    let dir = tempfile::tempdir().unwrap();
    let key_file = dir.path().join("tmdb_key");
    std::fs::write(&key_file, "k3y\n").unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let settings = TmdbSettings {
        api_key: Some(serde_json::from_value(json!({"file": key_file})).unwrap()),
        url: fake_tmdb(Arc::clone(&hits)).await,
        ..TmdbSettings::default()
    };
    let http = HttpClient::new(&HttpSettings {
        per_host_interval_ms: 0,
        ..HttpSettings::default()
    })
    .unwrap();
    let caches = Caches::new(CacheSettings {
        dir: dir.path().join("cache"),
        ..CacheSettings::default()
    });
    let store = Store::new(
        StoreSettings {
            path: dir.path().join("bowerbird.db"),
        },
        &[bowerbird_library::MIGRATIONS],
    );
    let bus = EventBus::default();
    let mut registry = Registry::default();
    let profiles = bowerbird_rules::fake::want_add_profiles();
    let backups = bowerbird_store::Backups::new(
        &bowerbird_store::BackupSettings::default(),
        store.clone(),
        bus.clone(),
        dir.path().join("config"),
    );
    bowerbird_store::register(
        &mut registry,
        &store,
        &bus,
        &profiles,
        &backups,
        bowerbird_store::WantView {
            shadow: true,
            ..Default::default()
        },
        &bowerbird_store::WantSettings::default().default_profile,
    )
    .unwrap();
    let tmdb = Tmdb::new(settings, http, &caches).unwrap();
    let source: Arc<dyn MetadataSource> = Arc::new(tmdb);
    bowerbird_metadata::register(
        &mut registry,
        &source,
        &store,
        &bus,
        &no_placement(),
        &caches,
    )
    .unwrap();

    let add = json!({"kind": "film", "name": "dune", "year": 2021,
                     "profile_id": "1080p"});
    let want = call(&registry, "want_add", add.clone()).await.unwrap();
    let matched = call(&registry, "want_match", json!({"want_id": want["id"]}))
        .await
        .unwrap();

    let title = &matched["want"]["title"];
    assert_eq!(title["name"], "Dune", "TMDB's spelling wins");
    assert_eq!(
        title["ids"],
        json!({"tmdb_id": 438631, "imdb_id": "tt1160419", "tvdb_id": null})
    );
    assert_eq!(
        title["poster"],
        "https://image.tmdb.org/t/p/w342/madeUpPosterPath00000000000.jpg"
    );
    let parts = matched["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 1, "{parts:?}");
    assert_eq!(
        parts[0]["release_dates"],
        json!({"cinema": "2021-09-15", "digital": "2021-11-23", "physical": "2022-01-11",
               "air": null})
    );
    assert_eq!(parts[0]["state"], "missing", "out since 2021");
    assert_eq!(matched["want"]["matched"], true);

    let again = call(&registry, "want_match", json!({"want_id": want["id"]})).await;
    assert_eq!(again, Err(ErrorKind::Conflict));

    // Asking again changes the open Want: one per Title. Once it is cancelled, a new one
    // shares its Title and is matched by its id.
    let same = call(&registry, "want_add", add.clone()).await.unwrap();
    assert_eq!(same["id"], want["id"]);
    call(&registry, "want_cancel", json!({"want_id": want["id"]}))
        .await
        .unwrap();
    let second = call(&registry, "want_add", add).await.unwrap();
    assert_eq!(second["title"]["id"], title["id"]);
    let rematched = call(&registry, "want_match", json!({"want_id": second["id"]}))
        .await
        .unwrap();
    assert_eq!(rematched["parts"].as_array().map(Vec::len), Some(1));
    assert_eq!(hits.load(Ordering::SeqCst), 2, "one search, one film fetch");
}

#[tokio::test]
async fn without_a_key_it_says_what_to_set() {
    let dir = tempfile::tempdir().unwrap();
    let caches = Caches::new(CacheSettings {
        dir: dir.path().to_owned(),
        ..CacheSettings::default()
    });
    let http = HttpClient::new(&HttpSettings::default()).unwrap();
    let tmdb = Tmdb::new(TmdbSettings::default(), http, &caches).unwrap();
    let store = Store::new(
        StoreSettings {
            path: dir.path().join("bowerbird.db"),
        },
        &[],
    );
    let mut registry = Registry::default();
    let source: Arc<dyn MetadataSource> = Arc::new(tmdb);
    bowerbird_metadata::register(
        &mut registry,
        &source,
        &store,
        &EventBus::default(),
        &no_placement(),
        &caches,
    )
    .unwrap();
    let found = call(
        &registry,
        "title_search",
        json!({"kind": "film", "name": "Dune"}),
    )
    .await;
    assert_eq!(found, Err(ErrorKind::Unavailable));
}

/// Without a Library, title_lookup places nothing.
fn no_placement() -> bowerbird_library::PlacementScript {
    let scripts = Arc::new(bowerbird_script::ScriptHost::new(Default::default()));
    let libraries = tokio::sync::watch::channel(Arc::new(std::collections::BTreeMap::new())).1;
    bowerbird_library::PlacementScript::new(&scripts, libraries)
}

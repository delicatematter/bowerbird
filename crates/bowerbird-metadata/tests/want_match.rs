//! A pending Want becomes a Title with one Part, from TMDB responses replayed by a local
//! server.

#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::extract::RawQuery;
use axum::routing::get;
use bowerbird_core::plugin::MetadataSource;
use bowerbird_core::store::Store;
use bowerbird_core::{CallContext, Caller, ErrorKind, EventBus, Registry};
use bowerbird_http::HttpClient;
use bowerbird_http::cache::Caches;
use bowerbird_metadata::tmdb::{Tmdb, TmdbSettings};
use bowerbird_settings::Live;
use serde_json::{Value, json};

fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/tmdb/{name}", env!("CARGO_MANIFEST_DIR"));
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
        .route(
            "/3/search/movie",
            route("search_movie_velvet_quarry_2021.json"),
        )
        .route("/3/movie/9300001", route("movie_9300001.json"));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/3", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

async fn call(registry: &Registry, name: &str, args: Value) -> Result<Value, ErrorKind> {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    registry
        .call(context, name, args)
        .await
        .map_err(|error| error.kind)
}

#[tokio::test]
async fn a_pending_want_becomes_a_title_with_one_part() {
    let dir = tempfile::tempdir().unwrap();
    let (_secrets_dir, secrets) =
        bowerbird_secrets::testing::secrets_with(&[("tmdb.api_key", "k3y")]);
    let hits = Arc::new(AtomicUsize::new(0));
    let url = fake_tmdb(Arc::clone(&hits)).await;
    let settings = TmdbSettings {
        api_key: Some(bowerbird_secrets::SecretName::try_new("tmdb.api_key").unwrap()),
        ..TmdbSettings::default()
    };
    let http = HttpClient::new().unwrap();
    let caches = Caches::new(dir.path().join("cache"));
    let store = bowerbird_wants::testing::store(&dir);
    let bus = EventBus::default();
    let mut registry = Registry::default();
    let profiles = bowerbird_profiles::Profiles::shipped();
    bowerbird_wants::register(
        &mut registry,
        &store,
        &bus,
        &profiles,
        &tokio::sync::watch::channel(Arc::new(std::collections::BTreeMap::new())).1,
        &bowerbird_wants::want::Served {
            // These tests place nothing, and want_add needs a Media path.
            unplaceable_of: bowerbird_wants::want::all_placeable(),
            has_indexer: Arc::new(|_| true),
            is_searched: Arc::new(|_| true),
            judged_of: bowerbird_wants::testing::nothing_judged(),
        },
        &(Arc::new(|_: &bowerbird_core::Title| bowerbird_profiles::TrackerOrder::default())
            as bowerbird_wants::want::TrackerOrderOf),
        &bowerbird_wants::testing::default_languages(),
        &bowerbird_wants::testing::no_ask_again(),
        &bowerbird_wants::testing::no_match_at(),
        &bowerbird_wants::testing::no_search_at(),
        &bowerbird_wants::want::adopts_nothing(),
        &bowerbird_wants::testing::no_picks(),
        &bowerbird_wants::testing::no_remove_refused(),
    )
    .unwrap();
    let tmdb = Tmdb::new(Live::fixed(settings), &url, http, &caches, secrets.clone()).unwrap();
    let source: Arc<dyn MetadataSource> = Arc::new(tmdb);
    bowerbird_metadata::register(
        &mut registry,
        &source,
        &store,
        &bus,
        &no_library_config(),
        &caches,
        &bowerbird_wants::testing::served(),
        bowerbird_core::Mode::Active,
        &bowerbird_wants::testing::no_refresh_queue(),
    )
    .unwrap();

    let add = json!({"kind": "film", "name": "velvet quarry", "year": 2021,
                     "profile_id": "1080p-compressed"});
    let want = call(&registry, "want_add", add.clone()).await.unwrap();
    let matched = call(&registry, "want_match", json!({"want_id": want["id"]}))
        .await
        .unwrap();

    let title = &matched["want"]["title"];
    assert_eq!(title["name"], "Velvet Quarry", "TMDB's spelling wins");
    assert_eq!(
        title["ids"],
        json!({"tmdb_id": 9300001, "imdb_id": "tt99300001", "tvdb_id": null})
    );
    assert_eq!(
        title["poster"],
        "https://image.tmdb.org/t/p/w342/velvet-quarry.jpg"
    );
    let parts = matched["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 1, "{parts:?}");
    assert_eq!(
        parts[0]["release_dates"],
        json!({"cinema": "2021-03-10", "digital": "2021-06-01", "physical": "2021-08-10",
               "air": null})
    );
    assert_eq!(parts[0]["state"], "missing", "out since 2021");
    assert_eq!(matched["want"]["matched"], true);

    assert_eq!(matched["change"], "matched");
    let again = call(&registry, "want_match", json!({"want_id": want["id"]}))
        .await
        .unwrap();
    assert_eq!(again["change"], json!(null), "a repeat changes nothing");
    assert_eq!(again["want"]["matched"], true);

    // Asking again widens the one Want, canceled too: it stays matched.
    let same = call(&registry, "want_add", add.clone()).await.unwrap();
    assert_eq!(same["id"], want["id"]);
    call(&registry, "want_cancel", json!({"want_id": want["id"]}))
        .await
        .unwrap();
    let second = call(&registry, "want_add", add).await.unwrap();
    assert_eq!(second["id"], want["id"]);
    assert_eq!(second["title"]["id"], title["id"]);
    assert_eq!(second["state"], "missing");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        2,
        "one search and one film fetch"
    );
}

#[tokio::test]
async fn without_a_key_it_says_what_to_set() {
    let dir = tempfile::tempdir().unwrap();
    let caches = Caches::new(dir.path().to_owned());
    let http = HttpClient::new().unwrap();
    let tmdb = Tmdb::new(
        Live::fixed(TmdbSettings::default()),
        bowerbird_metadata::tmdb::API,
        http,
        &caches,
        bowerbird_secrets::testing::secrets().1,
    )
    .unwrap();
    let store = Store::open(dir.path().join("bowerbird.db"), &[]).unwrap();
    let mut registry = Registry::default();
    let source: Arc<dyn MetadataSource> = Arc::new(tmdb);
    bowerbird_metadata::register(
        &mut registry,
        &source,
        &store,
        &EventBus::default(),
        &no_library_config(),
        &caches,
        &bowerbird_wants::testing::served(),
        bowerbird_core::Mode::Active,
        &bowerbird_wants::testing::no_refresh_queue(),
    )
    .unwrap();
    let found = call(
        &registry,
        "title_search",
        json!({"kind": "film", "name": "Velvet Quarry"}),
    )
    .await;
    assert_eq!(found, Err(ErrorKind::Unavailable));
}

/// Without a Library, title_lookup places nothing.
fn no_library_config() -> bowerbird_library::LibraryConfig {
    let libraries = tokio::sync::watch::channel(Arc::new(std::collections::BTreeMap::new())).1;
    bowerbird_library::LibraryConfig::new(libraries)
}

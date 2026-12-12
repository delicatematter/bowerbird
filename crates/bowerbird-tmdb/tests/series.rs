//! A pending Want for a show becomes a Title with a Part per episode, and a refresh adds
//! the episodes announced since, from TMDB responses replayed by a local server.

#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::Router;
use axum::extract::RawQuery;
use axum::routing::get;
use bowerbird_cache::{CacheSettings, Caches};
use bowerbird_core::plugin::MetadataSource;
use bowerbird_core::{CallContext, Caller, EventBus, Registry};
use bowerbird_http::{HttpClient, HttpSettings};
use bowerbird_store::{Store, StoreSettings};
use bowerbird_tmdb::{Tmdb, TmdbSettings};
use serde_json::{Value, json};

fn fixture(name: &str) -> Value {
    let path = format!(
        "{}/tests/fixtures/recorded/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// Severance's seasons, and once `later` is set, as TMDB would answer after episode 11
/// was announced and episode 10 moved.
fn seasons(later: bool) -> Value {
    let mut seasons = fixture("tv_95396_seasons_0-3.json");
    if later {
        let episodes = seasons["season/2"]["episodes"].as_array_mut().unwrap();
        episodes[9]["air_date"] = json!("2025-03-28");
        let mut announced = episodes[9].clone();
        announced["episode_number"] = json!(11);
        announced["air_date"] = json!("2099-01-01");
        episodes.push(announced);
    }
    seasons
}

async fn fake_tmdb(later: Arc<AtomicBool>) -> String {
    let show = get(move |RawQuery(query): RawQuery| {
        let query = query.unwrap_or_default();
        let body = if query.contains("season%2F") {
            seasons(later.load(Ordering::SeqCst))
        } else {
            fixture("tv_95396.json")
        };
        async move { axum::Json(body) }
    });
    let app = Router::new()
        .route(
            "/3/search/tv",
            get(|| async { axum::Json(fixture("search_tv_severance.json")) }),
        )
        .route("/3/tv/95396", show);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/3", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

async fn call(registry: &Registry, name: &str, args: Value) -> Value {
    let context = CallContext {
        caller: Caller::Local,
    };
    registry.call(context, name, args).await.unwrap()
}

fn part(parts: &Value, season: u32, number: u32) -> &Value {
    parts
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["season"] == season && p["number"] == number)
        .unwrap()
}

#[tokio::test]
async fn a_show_becomes_a_part_per_episode_and_refresh_adds_new_ones() {
    let dir = tempfile::tempdir().unwrap();
    let key_file = dir.path().join("tmdb_key");
    std::fs::write(&key_file, "k3y\n").unwrap();
    let later = Arc::new(AtomicBool::new(false));
    let settings = TmdbSettings {
        api_key: Some(serde_json::from_value(json!({"file": key_file})).unwrap()),
        url: fake_tmdb(Arc::clone(&later)).await,
        // Every refresh asks TMDB again.
        cache_hours: 0,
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

    let add = json!({"kind": "show", "name": "severance",
                     "profile_id": "1080p"});
    let want = call(&registry, "want_add", add).await;
    let matched = call(&registry, "want_match", json!({"want_id": want["id"]})).await;
    let title = &matched["want"]["title"];
    assert_eq!(title["name"], "Severance");
    assert_eq!(
        title["ids"],
        json!({"tmdb_id": 95396, "imdb_id": "tt99112807", "tvdb_id": 371980})
    );
    let parts = &matched["parts"];
    assert_eq!(parts.as_array().unwrap().len(), 20, "{parts}");
    let pilot = part(parts, 1, 1);
    assert_eq!(pilot["release_dates"]["air"], "2022-02-17");
    assert_eq!(pilot["state"], "missing", "aired in 2022");

    // The same show again: one Want per Title, so it changes.
    let again = json!({"kind": "show", "name": "severance",
                       "profile_id": "1080p"});
    let changed = call(&registry, "want_add", again).await;
    assert_eq!(changed["id"], want["id"]);

    // Episode 10 was found and placed before TMDB moved its date.
    let finale_id = part(parts, 2, 10)["id"].as_str().unwrap().to_owned();
    let finale = finale_id.clone();
    store
        .call(move |connection| {
            Ok(connection.execute(
                "UPDATE part SET state = 'available' WHERE id = ?1",
                [finale],
            )?)
        })
        .await
        .unwrap();

    later.store(true, Ordering::SeqCst);
    let refreshed = call(&registry, "title_refresh", json!({})).await;
    assert_eq!(refreshed["failed"], json!([]));
    let first = &refreshed["refreshed"][0];
    assert_eq!(first["title_id"], title["id"]);
    assert_eq!(first["added"].as_array().unwrap().len(), 1, "{refreshed}");
    assert_eq!(first["redated"], json!([finale_id]));

    let parts = want_parts(&registry, &want).await;
    assert_eq!(parts.as_array().unwrap().len(), 21);
    let announced = part(&parts, 2, 11);
    assert_eq!(announced["state"], "unreleased", "future on, airs in 2099");
    let finale = part(&parts, 2, 10);
    assert_eq!(
        finale["state"], "available",
        "a refresh leaves states alone"
    );
    assert_eq!(finale["release_dates"]["air"], "2025-03-28");

    // Nothing new the second time.
    let unchanged = call(&registry, "title_refresh", json!({"title_id": title["id"]})).await;
    assert_eq!(
        unchanged["refreshed"][0],
        json!({"title_id": title["id"], "added": [], "redated": [], "unlisted": [], "wanted": null})
    );

    // Wanted again after a cancel: the same Title, its finale still in the Library.
    call(&registry, "want_cancel", json!({"want_id": want["id"]})).await;
    let again = json!({"kind": "show", "name": "severance", "scope": {"future": false},
                       "profile_id": "1080p"});
    let readded = call(&registry, "want_add", again).await;
    let matched = call(&registry, "want_match", json!({"want_id": readded["id"]})).await;
    assert_eq!(matched["want"]["title"]["id"], title["id"]);
    assert_eq!(part(&matched["parts"], 2, 10)["state"], "available");
}

/// Every Part of the Want, across its seasons.
async fn want_parts(registry: &Registry, want: &Value) -> Value {
    let got = call(registry, "want_get", json!({"want_id": want["id"]})).await;
    let mut parts = Vec::new();
    for season in got["seasons"].as_array().unwrap() {
        parts.extend(season["parts"].as_array().unwrap().iter().cloned());
    }
    Value::Array(parts)
}

/// Without a Library, title_lookup places nothing.
fn no_placement() -> bowerbird_library::PlacementScript {
    let scripts = Arc::new(bowerbird_script::ScriptHost::new(Default::default()));
    let libraries = tokio::sync::watch::channel(Arc::new(std::collections::BTreeMap::new())).1;
    bowerbird_library::PlacementScript::new(&scripts, libraries)
}

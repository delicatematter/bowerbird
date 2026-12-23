//! A pending Want for a show becomes a Title with a Part per episode, and a refresh adds
//! the episodes announced since, from TMDB responses replayed by a local server.

#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::Router;
use axum::extract::RawQuery;
use axum::routing::get;
use bowerbird_core::plugin::MetadataSource;
use bowerbird_core::{CallContext, Caller, EventBus, Registry};
use bowerbird_http::HttpClient;
use bowerbird_http::cache::Caches;
use bowerbird_metadata::tmdb::{Tmdb, TmdbSettings};
use bowerbird_settings::Live;
use serde_json::{Value, json};

fn fixture(name: &str) -> Value {
    let path = format!(
        "{}/tests/fixtures/tmdb/recorded/{name}",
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
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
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
    let (_secrets_dir, secrets) =
        bowerbird_secrets::testing::secrets_with(&[("tmdb.api_key", "k3y")]);
    let later = Arc::new(AtomicBool::new(false));
    let settings = TmdbSettings {
        api_key: Some(bowerbird_secrets::SecretName::try_new("tmdb.api_key").unwrap()),
        // Every refresh asks TMDB again.
        cache_hours: 0,
        ..TmdbSettings::default()
    };
    let caches = Caches::new(dir.path().join("cache"));
    let store = bowerbird_wants::testing::store(&dir);
    let url = fake_tmdb(Arc::clone(&later)).await;
    let registry = registry(&store, settings, &url, &caches, secrets);

    let add = json!({"kind": "show", "name": "severance",
                     "profile_id": "1080p-compressed"});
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
                       "profile_id": "1080p-compressed"});
    let changed = call(&registry, "want_add", again).await;
    assert_eq!(changed["id"], want["id"]);

    // Episode 10 was found and placed before TMDB moved its date.
    let finale_id = part(parts, 2, 10)["id"].as_str().unwrap().to_owned();
    let finale = finale_id.clone();
    store
        .call(move |connection| {
            Ok(connection.execute(
                "UPDATE part SET body = json_set(body, '$.state', 'available') WHERE id = ?1",
                [finale],
            )?)
        })
        .await
        .unwrap();

    later.store(true, Ordering::SeqCst);
    let refreshed = call(&registry, "title_refresh", json!({"title_id": title["id"]})).await;
    let first = &refreshed["refreshed"][0];
    assert_eq!(first["title_id"], title["id"]);
    assert_eq!(first["added"].as_array().unwrap().len(), 1, "{refreshed}");
    assert_eq!(first["redated"], json!([finale_id]));

    let parts = want_parts(&registry, &want).await;
    // 21 with the special, which is outside its Scope.
    assert_eq!(parts.as_array().unwrap().len(), 20);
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
        json!({"title_id": title["id"], "added": [], "redated": [], "unlisted": []})
    );

    // Wanted again after a cancel: the same Want, matched, its finale still in the Library.
    call(&registry, "want_cancel", json!({"want_id": want["id"]})).await;
    let again = json!({"kind": "show", "name": "severance", "scope": {"future": false},
                       "profile_id": "1080p-compressed"});
    let readded = call(&registry, "want_add", again).await;
    assert_eq!(readded["id"], want["id"]);
    assert_eq!(readded["matched"], true);
    let got = call(&registry, "want_get", json!({"want_id": readded["id"]})).await;
    let season_2 = got["seasons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["season"] == 2)
        .unwrap();
    assert_eq!(part(&season_2["parts"], 2, 10)["state"], "available");
}

/// #864: `want_get` serves the Parts in the Want's Scope; `skipped: true` serves the rest.
#[tokio::test]
async fn want_get_serves_the_parts_in_its_scope() {
    let dir = tempfile::tempdir().unwrap();
    let (_secrets_dir, secrets) =
        bowerbird_secrets::testing::secrets_with(&[("tmdb.api_key", "k3y")]);
    let settings = TmdbSettings {
        api_key: Some(bowerbird_secrets::SecretName::try_new("tmdb.api_key").unwrap()),
        ..TmdbSettings::default()
    };
    let caches = Caches::new(dir.path().join("cache"));
    let store = bowerbird_wants::testing::store(&dir);
    let url = fake_tmdb(Arc::new(AtomicBool::new(false))).await;
    let registry = registry(&store, settings, &url, &caches, secrets);

    let add = json!({"kind": "show", "name": "severance", "profile_id": "1080p-compressed",
                     "scope": {"selection": {"seasons": [2]}, "future": false}});
    let want = call(&registry, "want_add", add).await;
    call(&registry, "want_match", json!({"want_id": want["id"]})).await;

    let scoped = call(&registry, "want_get", json!({"want_id": want["id"]})).await;
    let seasons = scoped["seasons"].as_array().unwrap();
    assert_eq!(seasons.len(), 1, "{scoped}");
    assert_eq!(seasons[0]["season"], 2);
    assert_eq!(seasons[0]["parts"].as_array().unwrap().len(), 10);
    let all = call(
        &registry,
        "want_get",
        json!({"want_id": want["id"], "skipped": true}),
    )
    .await;
    let parts = seasons_parts(&all);
    assert_eq!(parts.as_array().unwrap().len(), 20, "{all}");
    assert_eq!(part(&parts, 1, 1)["state"], "skipped");
}

/// The store's and the metadata area's operations over a TMDB at `url`.
fn registry(
    store: &bowerbird_core::store::Store,
    settings: TmdbSettings,
    url: &str,
    caches: &Caches,
    secrets: bowerbird_secrets::Secrets,
) -> Registry {
    let bus = EventBus::default();
    let mut registry = Registry::default();
    bowerbird_wants::register(
        &mut registry,
        store,
        &bus,
        &bowerbird_profiles::Profiles::shipped(),
        &tokio::sync::watch::channel(Arc::new(std::collections::BTreeMap::new())).1,
        &bowerbird_wants::want::Served {
            // These tests place nothing, and want_add needs a Media path (#2496).
            unplaceable_of: bowerbird_wants::want::all_placeable(),
            has_indexer: Arc::new(|_| true),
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
    let tmdb = Tmdb::new(
        Live::fixed(settings),
        url,
        HttpClient::new().unwrap(),
        caches,
        secrets,
    )
    .unwrap();
    let source: Arc<dyn MetadataSource> = Arc::new(tmdb);
    bowerbird_metadata::register(
        &mut registry,
        &source,
        store,
        &bus,
        &no_library_config(),
        caches,
        &bowerbird_wants::testing::served(),
        bowerbird_core::Mode::Active,
        &bowerbird_wants::testing::no_refresh_queue(),
    )
    .unwrap();
    registry
}

/// Every Part of the Want, across its seasons.
async fn want_parts(registry: &Registry, want: &Value) -> Value {
    let got = call(registry, "want_get", json!({"want_id": want["id"]})).await;
    seasons_parts(&got)
}

/// Every Part of a `want_get` answer.
fn seasons_parts(got: &Value) -> Value {
    let mut parts = Vec::new();
    for season in got["seasons"].as_array().unwrap() {
        parts.extend(season["parts"].as_array().unwrap().iter().cloned());
    }
    Value::Array(parts)
}

/// Without a Library, title_lookup places nothing.
fn no_library_config() -> bowerbird_library::LibraryConfig {
    let libraries = tokio::sync::watch::channel(Arc::new(std::collections::BTreeMap::new())).1;
    bowerbird_library::LibraryConfig::new(libraries)
}

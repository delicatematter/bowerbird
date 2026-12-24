//! The search finds a Title by its IMDb, TMDB or TheTVDB id or link. A Title
//! Bowerbird has costs no call; any other one lookup by id, never a search by name.

use bowerbird_metadata::tvdb::testing::KEY;
use serde_json::{Value, json};

use crate::relay_source::{
    OWN_TMDB_KEY, RELAY_TMDB_KEY, TestRelay, app, call, ok, relay, save, tmdb,
};

const LINK: &str = "https://www.themoviedb.org/movie/9300001-a-name";

fn own_keys() -> Value {
    json!({
        "secrets": {"tmdb.api_key": OWN_TMDB_KEY, "tvdb.api_key": KEY},
        "values": {"tmdb.api_key": "tmdb.api_key", "tvdb.api_key": "tvdb.api_key",
            "metadata.films": "tmdb", "metadata.shows": "tvdb"},
    })
}

fn only(found: &Value) -> &Value {
    let titles = found["titles"].as_array().expect("titles");
    assert_eq!(titles.len(), 1, "{found}");
    &titles[0]
}

#[tokio::test]
async fn a_tmdb_link_finds_its_film_with_one_lookup_direct_and_through_the_relay() {
    let (tmdb, keys) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;

    let dir = tempfile::tempdir().expect("temp dir");
    let direct = app(dir.path(), &tmdb, &tvdb).await;
    save(&direct, own_keys()).await;
    let found = ok(&direct, "metadata_search", json!({"name": LINK})).await;
    assert_eq!(only(&found)["title"]["ids"]["tmdb_id"], 9300001);
    assert_eq!(only(&found)["known"], Value::Null);
    assert_eq!(*keys.lock().expect("keys"), [OWN_TMDB_KEY], "one call");

    let dir = tempfile::tempdir().expect("temp dir");
    let relayed = app(dir.path(), &tmdb, &tvdb).await;
    let through = json!({"values": {"metadata.films": "relay", "metadata.relay_url": relay.url}});
    save(&relayed, through).await;
    let found = ok(&relayed, "metadata_search", json!({"name": LINK})).await;
    assert_eq!(only(&found)["title"]["ids"]["tmdb_id"], 9300001);
    let asked = asked(&relay);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains("9300001"), "{asked:?}");
    assert_eq!(
        *keys.lock().expect("keys"),
        [OWN_TMDB_KEY, RELAY_TMDB_KEY],
        "one call through the relay"
    );
}

#[tokio::test]
async fn a_tvdb_id_finds_its_show_with_no_search_by_name() {
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    let dir = tempfile::tempdir().expect("temp dir");
    let app = app(dir.path(), &tmdb, &tvdb).await;
    save(&app, through(&relay)).await;

    let found = ok(&app, "metadata_search", json!({"name": "tvdb:900001"})).await;
    let show = only(&found);
    assert_eq!(
        (&show["title"]["kind"], &show["title"]["ids"]["tvdb_id"]),
        (&json!("show"), &json!(900001))
    );
    assert_eq!(show["title"]["parts"], json!([]), "as a search answers it");
    let asked = asked(&relay);
    assert!(!asked.is_empty());
    assert!(
        (asked.iter()).all(|request| request.contains("900001") && !request.contains("search")),
        "the show's lookup alone: {asked:?}"
    );
}

#[tokio::test]
async fn a_title_bowerbird_has_is_found_by_any_of_its_ids_with_no_call() {
    let (tmdb, keys) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let dir = tempfile::tempdir().expect("temp dir");
    let app = app(dir.path(), &tmdb, &tvdb).await;
    let films = dir.path().join("films");
    std::fs::create_dir_all(&films).expect("folder");
    let library = json!({"kind": "library", "id": "library", "item": {"media_paths": [
        {"id": "films", "path": films, "placement": [{"kind": "film"}]},
    ], "default_for_films": "films", "default_for_shows": "films"}});
    save(&app, json!({"config": [library]})).await;
    save(&app, own_keys()).await;
    let looked = ok(
        &app,
        "metadata_lookup",
        json!({"kind": "film", "tmdb_id": 9300001}),
    )
    .await;
    let imdb_id = looked["title"]["ids"]["imdb_id"]
        .as_str()
        .expect("an IMDb id")
        .to_owned();
    let added = json!({"kind": "film", "name": looked["title"]["name"],
        "ids": looked["title"]["ids"], "profile_id": "2160p-compressed"});
    let added = ok(&app, "title_create", added).await;
    // A lookup would fail now, even one the File cache could answer.
    save(&app, json!({"values": {"metadata.films": "relay"}})).await;
    let calls = keys.lock().expect("keys").len();

    for name in [imdb_id.as_str(), "tmdb:9300001", LINK] {
        for local in [true, false] {
            let found = ok(
                &app,
                "metadata_search",
                json!({"name": name, "local": local}),
            )
            .await;
            let known = &only(&found)["known"];
            assert_eq!(known["title_id"], added["title"]["id"], "{name}: {found}");
            assert_eq!(known["want_id"], added["id"], "{name}");
        }
    }
    let wrong_kind = json!({"name": imdb_id, "kind": "show", "local": true});
    let found = ok(&app, "metadata_search", wrong_kind).await;
    assert_eq!(found["titles"], json!([]), "no show has it");
    assert_eq!(keys.lock().expect("keys").len(), calls, "no call");
}

#[tokio::test]
async fn an_id_the_source_does_not_know_finds_nothing() {
    let (tmdb, keys) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let dir = tempfile::tempdir().expect("temp dir");
    let app = app(dir.path(), &tmdb, &tvdb).await;
    save(&app, own_keys()).await;
    let found = call(&app, "metadata_search", json!({"name": "tmdb:900002"}))
        .await
        .expect("an answer, not an error");
    assert_eq!(found["titles"], json!([]));
    assert_eq!(keys.lock().expect("keys").len(), 1, "one lookup");
}

const SLUG_LINK: &str = "https://thetvdb.com/series/harbor-lights";

/// What the relay was asked for, but its `/about`.
fn asked(relay: &TestRelay) -> Vec<String> {
    (relay.seen().into_iter())
        .filter(|request| !request.contains("/about"))
        .collect()
}

fn through(relay: &TestRelay) -> Value {
    json!({"values": {"metadata.shows": "relay", "metadata.relay_url": relay.url}})
}

/// A slug costs one call for the show's id, then the lookup a number link costs.
#[tokio::test]
async fn a_tvdb_link_by_slug_finds_its_show_by_its_id_never_by_name() {
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    let dir = tempfile::tempdir().expect("temp dir");
    let app = app(dir.path(), &tmdb, &tvdb).await;
    save(&app, through(&relay)).await;

    let found = ok(
        &app,
        "metadata_search",
        json!({"name": SLUG_LINK, "local": true}),
    )
    .await;
    assert_eq!(found["titles"], json!([]), "no Title stores a slug");
    assert_eq!(asked(&relay), Vec::<String>::new(), "local asks no one");

    let found = ok(&app, "metadata_search", json!({"name": SLUG_LINK})).await;
    assert_eq!(only(&found)["title"]["ids"]["tvdb_id"], 900001);
    assert_eq!(only(&found)["title"]["parts"], json!([]));
    let asked = asked(&relay);
    assert!(
        asked[0].contains("/tvdb/series/slug/harbor-lights"),
        "{asked:?}"
    );
    assert!(
        (asked[1..].iter())
            .all(|request| request.contains("900001") && !request.contains("search")),
        "then the show's lookup alone: {asked:?}"
    );
}

#[tokio::test]
async fn a_slug_no_show_has_finds_nothing_with_one_call() {
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    let dir = tempfile::tempdir().expect("temp dir");
    let app = app(dir.path(), &tmdb, &tvdb).await;
    save(&app, through(&relay)).await;
    let link = "https://thetvdb.com/series/no-such-show";
    let found = call(&app, "metadata_search", json!({"name": link}))
        .await
        .expect("an answer, not an error");
    assert_eq!(found["titles"], json!([]));
    assert_eq!(asked(&relay).len(), 1, "{:?}", asked(&relay));
}

/// No Title stores its slug, so a held show costs the one call for its id and no lookup.
#[tokio::test]
async fn a_held_show_is_found_by_its_slug_with_one_call() {
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    let dir = tempfile::tempdir().expect("temp dir");
    let app = app(dir.path(), &tmdb, &tvdb).await;
    let shows = dir.path().join("shows");
    std::fs::create_dir_all(&shows).expect("folder");
    let library = json!({"kind": "library", "id": "library", "item": {"media_paths": [
        {"id": "shows", "path": shows, "placement": [{"kind": "show"}]},
    ], "default_for_films": "shows", "default_for_shows": "shows"}});
    save(&app, json!({"config": [library]})).await;
    save(&app, own_keys()).await;
    let looked = ok(
        &app,
        "metadata_lookup",
        json!({"kind": "show", "tvdb_id": 900001}),
    )
    .await;
    let added = json!({"kind": "show", "name": looked["title"]["name"],
        "ids": looked["title"]["ids"], "profile_id": "2160p-compressed"});
    let added = ok(&app, "title_create", added).await;
    // The relay's File cache is empty: a lookup would show in what it was asked.
    save(&app, through(&relay)).await;

    let found = ok(&app, "metadata_search", json!({"name": SLUG_LINK})).await;
    assert_eq!(only(&found)["known"]["want_id"], added["id"], "{found}");
    let asked = asked(&relay);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].contains("/tvdb/series/slug/harbor-lights"),
        "{asked:?}"
    );
}

//! #2303: a relay that serves its own paths is asked them, one answer per search, film or
//! show. Each answer is read through Bowerbird's results, so these hold whatever the format.

use bowerbird_metadata::tvdb::testing::KEY;
use serde_json::{Value, json};

use crate::relay_source::{OWN_TMDB_KEY, TestRelay, app, call, ok, relay, save, unreadable_at};

fn own_keys() -> Value {
    json!({
        "secrets": {"tmdb.api_key": OWN_TMDB_KEY, "tvdb.api_key": KEY},
        "values": {"tmdb.api_key": "tmdb.api_key", "tvdb.api_key": "tvdb.api_key",
            "metadata.films": "tmdb", "metadata.shows": "tvdb"},
    })
}

fn through(relay: &TestRelay) -> Value {
    json!({"values": {"metadata.films": "relay", "metadata.shows": "relay",
        "metadata.relay_url": relay.url}})
}

/// Every call the relay saw was to one of its own paths.
fn only_own_paths(relay: &TestRelay) {
    for request in relay.seen() {
        assert!(
            !request.contains(" /tmdb/") && !request.contains(" /tvdb/"),
            "passed through: {request}"
        );
    }
}

fn names_and_ids(found: &Value) -> Vec<(Value, Value)> {
    (found["titles"].as_array().expect("titles").iter())
        .map(|found| {
            (
                found["title"]["name"].clone(),
                found["title"]["ids"].clone(),
            )
        })
        .collect()
}

#[tokio::test]
async fn the_relays_own_answers_read_as_the_own_keys_read_the_same_fixture() {
    let (tmdb, _) = crate::relay_source::tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    let direct_dir = tempfile::tempdir().expect("temp dir");
    let direct = app(direct_dir.path(), &tmdb, &tvdb).await;
    save(&direct, own_keys()).await;
    let relayed_dir = tempfile::tempdir().expect("temp dir");
    let relayed = app(relayed_dir.path(), &tmdb, &tvdb).await;
    save(&relayed, through(&relay)).await;

    let film = json!({"kind": "film", "tmdb_id": 9300001});
    let shows = [
        json!({"kind": "show", "tvdb_id": 900001}),
        json!({"kind": "show", "tmdb_id": 700001}),
        json!({"kind": "show", "imdb_id": "tt9000001"}),
    ];
    for lookup in std::iter::once(&film).chain(&shows) {
        let own = ok(&direct, "title_lookup", lookup.clone()).await;
        let through = ok(&relayed, "title_lookup", lookup.clone()).await;
        assert_eq!(through["title"], own["title"], "{lookup}");
    }
    let by_imdb = json!({"kind": "film", "imdb_id": "tt99300001"});
    let by_imdb = ok(&relayed, "title_lookup", by_imdb).await;
    let by_tmdb = ok(&relayed, "title_lookup", film).await;
    assert_eq!(by_imdb["title"], by_tmdb["title"], "one film by either id");

    let search = |name| json!({"kind": "show", "name": name});
    let own = ok(&direct, "title_search", search("Harbor Lights")).await;
    assert!(!names_and_ids(&own).is_empty(), "{own}");
    for name in ["Harbor Lights", "  harbor   LIGHTS "] {
        let through = ok(&relayed, "title_search", search(name)).await;
        assert_eq!(names_and_ids(&through), names_and_ids(&own), "{name}");
    }
    let films = json!({"kind": "film", "name": "Velvet Quarry", "year": 2021});
    let found = ok(&relayed, "title_search", films).await;
    let ids: Vec<Value> = (names_and_ids(&found).into_iter())
        .map(|(_, ids)| ids["tmdb_id"].clone())
        .collect();
    assert_eq!(ids, [json!(9300001), json!(900001)], "{found}");

    only_own_paths(&relay);
    let seen = relay.seen();
    assert!(
        seen.iter()
            .any(|request| request.starts_with("GET /search/show?q=harbor+lights ")),
        "lower case, spaces collapsed: {seen:?}"
    );
    assert!(
        seen.iter()
            .any(|request| request.starts_with("GET /search/film?q=velvet+quarry&year=2021 ")),
        "{seen:?}"
    );
}

/// #2318: the relay refuses a blank search and a year not of 4 digits; the own keys and the
/// relay answer both alike.
#[tokio::test]
async fn a_blank_search_asks_nothing_and_a_year_not_of_4_digits_is_left_off() {
    let (tmdb, _) = crate::relay_source::tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    let direct_dir = tempfile::tempdir().expect("temp dir");
    let direct = app(direct_dir.path(), &tmdb, &tvdb).await;
    save(&direct, own_keys()).await;
    let relayed_dir = tempfile::tempdir().expect("temp dir");
    let relayed = app(relayed_dir.path(), &tmdb, &tvdb).await;
    save(&relayed, through(&relay)).await;

    let blank = json!({"name": " \t "});
    for app in [&direct, &relayed] {
        let found = ok(app, "title_search", blank.clone()).await;
        assert_eq!(found["titles"], json!([]), "{found}");
    }
    assert!(
        !relay
            .seen()
            .iter()
            .any(|request| request.contains("/search")),
        "{:?}",
        relay.seen()
    );

    let show = |year: Option<u16>| json!({"kind": "show", "name": "Harbor Lights", "year": year});
    let own = ok(&direct, "title_search", show(None)).await;
    assert!(!names_and_ids(&own).is_empty(), "{own}");
    for year in [0, 999, 12345] {
        for app in [&direct, &relayed] {
            let found = ok(app, "title_search", show(Some(year))).await;
            assert_eq!(names_and_ids(&found), names_and_ids(&own), "{year}");
        }
        let film = json!({"kind": "film", "name": "Velvet Quarry", "year": year});
        ok(&relayed, "title_search", film).await;
    }
    // Each search with its year left off is one URL, so the cache answers the repeats.
    let searched: Vec<String> = (relay.seen().into_iter())
        .filter_map(|request| Some(request.split_once(' ')?.1.split_once(' ')?.0.to_owned()))
        .filter(|path| path.starts_with("/search/"))
        .collect();
    assert_eq!(
        searched,
        [
            "/search/show?q=harbor+lights",
            "/search/film?q=velvet+quarry"
        ]
    );
}

/// A show with its episode orders, as a Want: one refresh asks the relay once.
#[tokio::test]
async fn one_show_refresh_is_one_relay_call_where_the_relay_serves_its_own_paths() {
    let (tmdb, _) = crate::relay_source::tmdb().await;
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
    save(&app, through(&relay)).await;

    let looked = ok(
        &app,
        "title_lookup",
        json!({"kind": "show", "tvdb_id": 900001}),
    )
    .await;
    let added = json!({"kind": "show", "name": looked["title"]["name"],
        "ids": looked["title"]["ids"], "profile_id": "2160p-compressed"});
    let added = ok(&app, "want_add", added).await;
    let matched = json!({"want_id": added["id"], "tvdb_id": 900001});
    let matched = ok(&app, "want_match", matched).await;
    let title_id = matched["want"]["title"]["id"].clone();
    let before = relay.seen().len();
    ok(&app, "title_refresh", json!({"title_id": title_id})).await;
    let refresh = relay.seen().split_off(before);
    assert_eq!(refresh.len(), 1, "{refresh:#?}");
    let held = ok(&app, "title_get", json!({"title_id": title_id})).await;
    assert_eq!(held["title"]["name"], looked["title"]["name"], "{held}");
}

/// A film id whose answer is a page in front of the relay, not the relay's.
const UNREADABLE: &str = "900999";

#[tokio::test]
async fn an_unknown_id_is_not_found_and_an_answer_that_does_not_read_is_never_kept() {
    let (tmdb, _) = crate::relay_source::tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    relay.behind(unreadable_at(UNREADABLE));
    let dir = tempfile::tempdir().expect("temp dir");
    let app = app(dir.path(), &tmdb, &tvdb).await;
    save(&app, through(&relay)).await;

    for unknown in [
        json!({"kind": "film", "tmdb_id": 900002}),
        json!({"kind": "show", "tvdb_id": 900002}),
    ] {
        let missing = call(&app, "title_lookup", unknown.clone())
            .await
            .expect_err("the relay has no such Title");
        assert!(missing.contains("NotFound"), "{unknown}: {missing}");
    }
    let unreadable = json!({"kind": "film", "tmdb_id": UNREADABLE.parse::<u64>().expect("an id")});
    for asked in 1..=2 {
        let failed = call(&app, "title_lookup", unreadable.clone())
            .await
            .expect_err("no answer reads");
        assert!(failed.contains("Unavailable"), "{failed}");
        let asks = (relay.seen().iter())
            .filter(|request| request.contains(UNREADABLE))
            .count();
        assert_eq!(asks, asked, "never kept, so asked again");
    }
    only_own_paths(&relay);
}

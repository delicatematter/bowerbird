//! A relay that serves its own paths is asked them, one answer per search, film or
//! show. Each answer is read through Bowerbird's results, so these hold whatever the format.

use bowerbird_library::LibraryScanInput;
use bowerbird_metadata::tvdb::testing::KEY;
use serde_json::{Value, json};

use crate::relay_source::{OWN_TMDB_KEY, TestRelay, app, call, ok, relay, save, unreadable_at};

pub(crate) fn own_keys() -> Value {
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
        let own = ok(&direct, "metadata_lookup", lookup.clone()).await;
        let through = ok(&relayed, "metadata_lookup", lookup.clone()).await;
        assert_eq!(through["title"], own["title"], "{lookup}");
    }
    let by_imdb = json!({"kind": "film", "imdb_id": "tt99300001"});
    let by_imdb = ok(&relayed, "metadata_lookup", by_imdb).await;
    let by_tmdb = ok(&relayed, "metadata_lookup", film).await;
    assert_eq!(by_imdb["title"], by_tmdb["title"], "one film by either id");

    let search = |name| json!({"kind": "show", "name": name});
    let own = ok(&direct, "metadata_search", search("Harbor Lights")).await;
    assert!(!names_and_ids(&own).is_empty(), "{own}");
    for name in ["Harbor Lights", "  harbor   LIGHTS "] {
        let through = ok(&relayed, "metadata_search", search(name)).await;
        assert_eq!(names_and_ids(&through), names_and_ids(&own), "{name}");
    }
    let films = json!({"kind": "film", "name": "Velvet Quarry", "year": 2021});
    let found = ok(&relayed, "metadata_search", films).await;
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

/// The relay refuses a blank search and a year not of 4 digits; the own keys and the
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
        let found = ok(app, "metadata_search", blank.clone()).await;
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
    let own = ok(&direct, "metadata_search", show(None)).await;
    assert!(!names_and_ids(&own).is_empty(), "{own}");
    for year in [0, 999, 12345] {
        for app in [&direct, &relayed] {
            let found = ok(app, "metadata_search", show(Some(year))).await;
            assert_eq!(names_and_ids(&found), names_and_ids(&own), "{year}");
        }
        let film = json!({"kind": "film", "name": "Velvet Quarry", "year": year});
        ok(&relayed, "metadata_search", film).await;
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
        {"id": "shows", "path": shows, "download_folder": crate::testing::DOWNLOADS, "shows": true},
    ]}});
    save(&app, json!({"config": [library]})).await;
    save(&app, through(&relay)).await;

    let looked = ok(
        &app,
        "metadata_lookup",
        json!({"kind": "show", "tvdb_id": 900001}),
    )
    .await;
    let added = json!({"kind": "show", "name": looked["title"]["name"],
        "ids": looked["title"]["ids"], "profile_id": "2160p-compressed"});
    let added = ok(&app, "title_create", added).await;
    let title_id = added["title"]["id"].clone();
    ok(&app, "title_refresh", json!({"title_id": title_id})).await;
    let before = relay.seen().len();
    ok(&app, "title_refresh", json!({"title_id": title_id})).await;
    let refresh = relay.seen().split_off(before);
    assert_eq!(refresh.len(), 1, "{refresh:#?}");
    let held = ok(&app, "title_read", json!({"title_id": title_id})).await;
    assert_eq!(held["title"]["name"], looked["title"]["name"], "{held}");
}

const SHOW_FOLDER: &str = "Harbor Lights (2019) [tvdbid-900001]";

/// Shows come from TheTVDB; TMDB is asked, through the same relay, only for a show that holds a
/// special TheTVDB has no number for.
#[tokio::test]
async fn a_special_thetvdb_has_no_number_for_is_found_in_tmdbs_list() {
    let (tmdb, _) = crate::relay_source::tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    let dir = tempfile::tempdir().expect("temp dir");
    let app = app(dir.path(), &tmdb, &tvdb).await;
    let shows = dir.path().join("shows");
    let video = |path: &str| {
        let path = shows.join(SHOW_FOLDER).join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("folder");
        std::fs::write(path, b"video").expect("video");
    };
    video("Season 01/Harbor Lights - S01E01.mkv");
    let library = json!({"kind": "library", "id": "library", "item": {"media_paths": [
        {"id": "shows", "path": shows, "download_folder": crate::testing::DOWNLOADS, "shows": true},
    ]}});
    save(&app, json!({"config": [library]})).await;
    save(&app, through(&relay)).await;
    app.engine
        .library_scan()
        .scan(LibraryScanInput::default())
        .await
        .expect("scanned");
    let import = json!({"media_path_id": "shows", "path": SHOW_FOLDER, "kind": "show",
        "name": "Harbor Lights", "ids": {"tvdb_id": 900001}, "profile_id": "2160p-compressed"});
    ok(&app, "library_adopt", import).await;
    let listed = ok(&app, "title_list", json!({})).await;
    let title_id = listed["items"][0]["title"]["id"].clone();
    assert!(title_id.is_string(), "{listed}");
    let refresh = json!({"title_id": title_id});
    ok(&app, "title_refresh", refresh.clone()).await;
    let asked_tmdb = || (relay.seen().iter()).any(|asked| asked.contains("/tmdb/tv/700001"));
    assert!(!asked_tmdb(), "it holds no special: {:?}", relay.seen());

    let special = "Specials/Harbor Lights - S00E02.mkv";
    video(special);
    app.engine
        .library_scan()
        .scan(LibraryScanInput::default())
        .await
        .expect("scanned");
    ok(&app, "title_refresh", refresh).await;
    assert!(asked_tmdb(), "{:?}", relay.seen());
    let asked = json!({"title_id": title_id, "seasons": [0]});
    let held = ok(&app, "title_read", asked).await;
    let specials = &held["seasons"][0];
    assert_eq!(
        (&specials["season"], &specials["parts_total"]),
        (&json!(0), &json!(1)),
        "{held}"
    );
    assert_eq!(
        held["media_files"][0]["path"],
        format!("{SHOW_FOLDER}/{special}")
    );
    let warned = ok(&app, "warning_list", json!({})).await;
    assert_eq!(warned["items"], json!([]), "nothing to ask");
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
        let missing = call(&app, "metadata_lookup", unknown.clone())
            .await
            .expect_err("the relay has no such Title");
        assert!(missing.contains("NotFound"), "{unknown}: {missing}");
    }
    let unreadable = json!({"kind": "film", "tmdb_id": UNREADABLE.parse::<u64>().expect("an id")});
    for asked in 1..=2 {
        let failed = call(&app, "metadata_lookup", unreadable.clone())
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

//! #2303: a relay that serves its own paths (bowerbird-relay#16) is asked them, one answer per
//! search, film or show. The stand-in relay builds each answer as bowerbird-relay does: the
//! made-up fixtures mapped by `bowerbird_upstream`, encoded with `relay::encode` and gzipped.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use bowerbird_core::Kind;
use bowerbird_core::plugin::TitleMetadata;
use bowerbird_tvdb::testing::KEY;
use bowerbird_upstream::{relay, tmdb, tvdb};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::relay_source::{
    OWN_TMDB_KEY, QUERY, RelayRefusal, StandInRelay, app, app_at, call, clock, ok, relay,
    retry_after_of, save,
};

/// A film id whose answer is not the relay's format.
const UNREADABLE: u64 = 900_999;

const ABOUT_OWN: &[u8] = include_bytes!("../tests/fixtures/relay/about_own.json");

/// What bowerbird-relay#25 serves: each upstream's pass-through paths, then its own.
fn about_own() -> Value {
    serde_json::from_slice(ABOUT_OWN).expect("about")
}

/// The same document with only the pass-through paths, as a relay before #16 serves it.
fn about_passed() -> Value {
    let mut about = about_own();
    for upstream in about["upstreams"].as_array_mut().expect("upstreams") {
        let paths = upstream["paths"].as_array_mut().expect("paths");
        paths.retain(|rule| {
            let prefix = rule["prefix"].as_str().unwrap_or_default();
            !["/search/film", "/search/show", "/film/", "/show/"]
                .iter()
                .any(|own| prefix.starts_with(own))
        });
    }
    about
}

fn fixtures(source: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../bowerbird-{source}/tests/fixtures"))
}

fn read<T: DeserializeOwned>(path: PathBuf) -> Option<T> {
    let bytes = std::fs::read(&path).ok()?;
    let read = serde_json::from_slice(&bytes);
    Some(read.unwrap_or_else(|error| panic!("{}: {error}", path.display())))
}

/// TMDB's poster path on the image host Bowerbird's own key uses, as the relay serves it.
fn with_poster_url(mut title: TitleMetadata) -> TitleMetadata {
    let host = bowerbird_tmdb::TmdbSettings::default().image_url;
    title.poster = title.poster.map(|poster| format!("{host}{poster}"));
    title
}

fn film(id: u64) -> Option<TitleMetadata> {
    let movie: tmdb::Movie = read(fixtures("tmdb").join(format!("movie_{id}.json")))?;
    Some(with_poster_url(movie.into_metadata()))
}

fn episodes(stem: &str) -> Vec<tvdb::Episode> {
    let mut episodes = Vec::new();
    for page in 0.. {
        let file = fixtures("tvdb").join(format!("{stem}_page_{page}.json"));
        let answer: tvdb::Answer<tvdb::EpisodePage> =
            read(file).unwrap_or_else(|| panic!("{stem} page {page}"));
        let more = answer.has_next();
        episodes.extend(answer.data.episodes);
        if !more {
            break;
        }
    }
    episodes
}

/// The record, then every page of the aired order and of each other order it names.
fn show(id: u64) -> Option<TitleMetadata> {
    let file = fixtures("tvdb").join(format!("series_{id}_extended.json"));
    let series: tvdb::Answer<tvdb::Series> = read(file)?;
    let series = series.data;
    let aired = episodes(&format!("series_{id}_episodes_official_{}", tvdb::ENGLISH));
    let orders = (series.orders().into_iter())
        .map(|order| {
            let stem = format!("series_{id}_episodes_{}", tvdb::season_type(order));
            (order, episodes(&stem))
        })
        .collect();
    Some(series.into_metadata(Kind::Show, aired, orders))
}

fn show_by_remote_id(remote: &str) -> Option<TitleMetadata> {
    let file = fixtures("tvdb").join(format!("remoteid_{remote}.json"));
    let found: tvdb::Answer<Option<Vec<tvdb::ByRemoteId>>> = read(file)?;
    let series = (found.data.unwrap_or_default().into_iter()).find_map(|record| record.series)?;
    show(series.id)
}

fn film_by_imdb_id(imdb: &str) -> Option<TitleMetadata> {
    let found: tmdb::FindResponse = read(fixtures("tmdb").join(format!("find_{imdb}.json")))?;
    film(found.movie_results.first()?.id)
}

fn search(query: &str) -> (String, Option<String>) {
    let pairs = url::form_urlencoded::parse(query.as_bytes());
    let (mut q, mut year) = (String::new(), None);
    for (name, value) in pairs {
        match &*name {
            "q" => q = value.into_owned(),
            "year" => year = Some(value.into_owned()),
            name => panic!("the relay refuses the query name {name}"),
        }
    }
    (q, year)
}

/// As bowerbird-relay reads a search: a text, and a year of 4 digits if any.
fn well_asked(query: &str) -> bool {
    let (q, year) = search(query);
    let four_digits = |year: &str| year.len() == 4 && year.bytes().all(|b| b.is_ascii_digit());
    !q.is_empty() && year.as_deref().is_none_or(four_digits)
}

fn films_found(query: &str) -> Vec<TitleMetadata> {
    let (q, year) = search(query);
    let year = year.map(|year| format!("_{year}")).unwrap_or_default();
    let name = format!("search_movie_{}{year}.json", q.replace(' ', "_"));
    let found: Option<tmdb::SearchResponse<tmdb::SearchResult>> = read(fixtures("tmdb").join(name));
    (found
        .map(|found| found.results)
        .unwrap_or_default()
        .into_iter())
    .map(|film| with_poster_url(film.into_metadata()))
    .collect()
}

fn shows_found(query: &str) -> Vec<TitleMetadata> {
    let (q, _) = search(query);
    let name = format!("search_{}.json", q.replace([' ', ':'], "_"));
    let found: tvdb::Answer<Option<Vec<tvdb::SearchResult>>> = read(fixtures("tvdb").join(name))
        .or_else(|| read(fixtures("tvdb").join("search_unknown.json")))
        .expect("search_unknown.json");
    (found.data.unwrap_or_default().into_iter())
        .filter_map(|show| show.into_metadata(Kind::Show))
        .collect()
}

/// The relay's answer at one of its own paths; `None` for any other path.
pub(crate) fn own_answer(uri: &Uri, headers: &HeaderMap) -> Option<Response> {
    let query = uri.query().unwrap_or_default();
    let segments: Vec<&str> = uri.path().split('/').collect();
    let id = |id: &str| id.parse::<u64>().expect("a number");
    let title = match segments.as_slice() {
        ["", "search", _] if !well_asked(query) => {
            return Some(QUERY.into_response());
        }
        ["", "search", "film"] => {
            return Some(served(&relay::encode_search(&films_found(query)), headers));
        }
        ["", "search", "show"] => {
            return Some(served(&relay::encode_search(&shows_found(query)), headers));
        }
        ["", "film", "tmdb", n] if id(n) == UNREADABLE => {
            return Some(served(b"<html>not the relay's</html>", headers));
        }
        ["", "film", "tmdb", n] => film(id(n)),
        ["", "film", "imdb", imdb] => film_by_imdb_id(imdb),
        ["", "show", "tvdb", n] => show(id(n)),
        ["", "show", "tmdb" | "imdb", remote] => show_by_remote_id(remote),
        _ => return None,
    };
    Some(match title {
        Some(title) => served(&relay::encode(&title), headers),
        None => (
            StatusCode::NOT_FOUND,
            [(header::CONTENT_TYPE, "application/json")],
            json!({"error": "not_found"}).to_string(),
        )
            .into_response(),
    })
}

/// Gzipped to a client that takes it, as the relay serves its own answers.
fn served(bytes: &[u8], headers: &HeaderMap) -> Response {
    let gzip = (headers.get(header::ACCEPT_ENCODING))
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.contains("gzip"));
    let content_type = (header::CONTENT_TYPE, "application/x-protobuf");
    if !gzip {
        return (StatusCode::OK, [content_type], bytes.to_vec()).into_response();
    }
    let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    packed.write_all(bytes).expect("gzip");
    let packed = packed.finish().expect("gzip");
    let encoding = (header::CONTENT_ENCODING, "gzip");
    (StatusCode::OK, [content_type, encoding], packed).into_response()
}

fn own_keys() -> Value {
    json!({
        "secrets": {"tmdb.api_key": OWN_TMDB_KEY, "tvdb.api_key": KEY},
        "values": {"tmdb.api_key": "tmdb.api_key", "tvdb.api_key": "tvdb.api_key",
            "metadata.films": "tmdb", "metadata.shows": "skyhook"},
    })
}

fn through(relay: &StandInRelay) -> Value {
    json!({"values": {"metadata.films": "relay", "metadata.shows": "relay",
        "relay.addresses": [relay.url]}})
}

/// Every call the relay saw was to one of its own paths.
fn only_own_paths(relay: &StandInRelay) {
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
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    relay.serve(about_own());
    let direct_dir = tempfile::tempdir().expect("temp dir");
    let direct = app(direct_dir.path(), &tmdb, &tvdb).await;
    save(&direct, own_keys()).await;
    let relayed_dir = tempfile::tempdir().expect("temp dir");
    let relayed = app(relayed_dir.path(), &tmdb, &tvdb).await;
    save(&relayed, through(&relay)).await;

    let film = json!({"kind": "film", "tmdb_id": 438631});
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
    let by_imdb = json!({"kind": "film", "imdb_id": "tt1160419"});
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
    let films = json!({"kind": "film", "name": "Dune", "year": 2021});
    let found = ok(&relayed, "title_search", films).await;
    let ids: Vec<Value> = (names_and_ids(&found).into_iter())
        .map(|(_, ids)| ids["tmdb_id"].clone())
        .collect();
    assert_eq!(ids, [json!(438631), json!(900001)], "{found}");

    only_own_paths(&relay);
    let seen = relay.seen();
    assert!(
        seen.iter()
            .any(|request| request.starts_with("GET /search/show?q=harbor+lights ")),
        "lower case, spaces collapsed: {seen:?}"
    );
    assert!(
        seen.iter()
            .any(|request| request.starts_with("GET /search/film?q=dune&year=2021 ")),
        "{seen:?}"
    );
}

/// #2318: the relay refuses a blank search and a year not of 4 digits; the own keys and the
/// relay answer both alike.
#[tokio::test]
async fn a_blank_search_asks_nothing_and_a_year_not_of_4_digits_is_left_off() {
    let (tmdb, _) = crate::relay_source::tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    relay.serve(about_own());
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
        let film = json!({"kind": "film", "name": "Dune", "year": year});
        ok(&relayed, "title_search", film).await;
    }
    // Each search with its year left off is one URL, so the cache answers the repeats.
    let searched: Vec<String> = (relay.seen().into_iter())
        .filter_map(|request| Some(request.split_once(' ')?.1.split_once(' ')?.0.to_owned()))
        .filter(|path| path.starts_with("/search/"))
        .collect();
    assert_eq!(
        searched,
        ["/search/show?q=harbor+lights", "/search/film?q=dune"]
    );
}

/// A show with its episode orders, as a Want: one refresh asks the relay's own path once,
/// where a relay that lists only the pass-through paths is asked for each page.
#[tokio::test]
async fn one_show_refresh_is_one_relay_call_where_the_relay_serves_its_own_paths() {
    let (tmdb, _) = crate::relay_source::tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    for (about, calls) in [(about_own(), 1), (about_passed(), 6)] {
        let relay = relay(&tmdb, &tvdb).await;
        relay.serve(about);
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
            "ids": looked["title"]["ids"], "profile_id": "4k"});
        let added = ok(&app, "want_add", added).await;
        let matched = json!({"want_id": added["id"], "tvdb_id": 900001});
        let matched = ok(&app, "want_match", matched).await;
        let title_id = matched["want"]["title"]["id"].clone();
        let before = relay.seen().len();
        ok(&app, "title_refresh", json!({"title_id": title_id})).await;
        let refresh = relay.seen().split_off(before);
        assert_eq!(refresh.len(), calls, "{refresh:#?}");
        let held = ok(&app, "title_get", json!({"title_id": title_id})).await;
        assert_eq!(held["title"]["name"], looked["title"]["name"], "{held}");
    }
}

#[tokio::test]
async fn an_unknown_id_is_not_found_and_an_answer_that_does_not_read_is_never_kept() {
    let (tmdb, _) = crate::relay_source::tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    relay.serve(about_own());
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
    let unreadable = json!({"kind": "film", "tmdb_id": UNREADABLE});
    for asked in 1..=2 {
        let failed = call(&app, "title_lookup", unreadable.clone())
            .await
            .expect_err("no answer reads");
        assert!(failed.contains("Unavailable"), "{failed}");
        let asks = (relay.seen().iter())
            .filter(|request| request.contains(&format!("/film/tmdb/{UNREADABLE}")))
            .count();
        assert_eq!(asks, asked, "never kept, so asked again");
    }
    only_own_paths(&relay);
}

/// #2280's pause of one kind of call holds at the relay's own paths.
#[tokio::test]
async fn a_search_503_at_an_own_path_pauses_searches_and_lookups_go_on() {
    let (tmdb, _) = crate::relay_source::tmdb().await;
    let tvdb = bowerbird_tvdb::testing::serve().await;
    let relay = relay(&tmdb, &tvdb).await;
    relay.serve(about_own());
    let dir = tempfile::tempdir().expect("temp dir");
    let app = app_at(dir.path(), &tmdb, &tvdb, &clock()).await;
    save(&app, through(&relay)).await;
    let unknown = json!({"kind": "film", "tmdb_id": 900002});
    call(&app, "title_lookup", unknown)
        .await
        .expect_err("the relay has no such film");

    relay.refuse(RelayRefusal(
        StatusCode::SERVICE_UNAVAILABLE,
        "search_budget",
        Some("3600"),
    ));
    let search = || json!({"kind": "film", "name": "Dune", "year": 2021});
    for _ in 0..2 {
        let paused = retry_after_of(&app, "title_search", search()).await;
        assert!(
            paused.is_some_and(|wait| wait.as_secs() <= 300),
            "at most five minutes: {paused:?}"
        );
    }
    assert_eq!(relay.seen().len(), 2, "the search asked once, then paused");
    relay.answer();
    let looked = ok(
        &app,
        "title_lookup",
        json!({"kind": "film", "tmdb_id": 438631}),
    )
    .await;
    assert_eq!(looked["title"]["ids"]["tmdb_id"], 438631);
    assert_eq!(relay.seen().len(), 3, "the lookup went");
    only_own_paths(&relay);
}

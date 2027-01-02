//! The relay's own show answers, from a stand-in TheTVDB. Each served answer is decoded with
//! the client's decoder and compared with the shared mapping run on the same fixtures.

#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use crate::common;

use std::io::Read as _;

use bowerbird_metadata_api::metadata_types::metadata::{EpisodeOrderName, TitleMetadata};
use bowerbird_metadata_api::metadata_types::title::Kind;
use bowerbird_metadata_api::relay::{decode, decode_search};
use bowerbird_metadata_api::tvdb::{Answer, EpisodePage, SearchResult, Series};
use common::{Options, Setup, TestRelay, clock, fixture_bytes};

async fn fixture<T: serde::de::DeserializeOwned>(name: &str) -> T {
    serde_json::from_slice(&fixture_bytes(name).await).unwrap()
}

/// The show as Bowerbird maps it from TheTVDB with its own key.
async fn expected_show() -> TitleMetadata {
    let series: Answer<Series> = fixture("tvdb-series.json").await;
    let mut aired = Vec::new();
    for page in ["tvdb-episodes-0.json", "tvdb-episodes-1.json"] {
        let page: Answer<EpisodePage> = fixture(page).await;
        aired.extend(page.data.episodes);
    }
    let dvd: Answer<EpisodePage> = fixture("tvdb-dvd.json").await;
    let orders = vec![(EpisodeOrderName::Dvd, dvd.data.episodes)];
    series.data.into_metadata(Kind::Show, aired, orders)
}

fn gunzip(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .read_to_end(&mut out)
        .unwrap();
    out
}

async fn relay() -> (Setup, TestRelay) {
    let setup = Setup::new(Options::default()).await;
    common::tvdb_show(&setup.tvdb).await;
    let relay = setup.relay(clock()).await;
    (setup, relay)
}

#[tokio::test]
async fn a_show_by_tvdb_id_is_the_mapping_as_json() {
    let (setup, relay) = relay().await;

    let plain = relay.get("/show/tvdb/81001").await;
    let zipped = relay.get_gzip("/show/tvdb/81001").await;
    let gets = setup.tvdb.calls();

    assert_eq!(plain.status, 200);
    assert_eq!(
        decode(&plain.body).unwrap(),
        expected_show().await,
        "the mapping"
    );
    assert_eq!(plain.header("content-type"), Some("application/json"));
    assert_eq!(
        plain.header("cache-control"),
        Some("public, max-age=15552000, must-revalidate")
    );
    assert_eq!(
        zipped.header("content-encoding"),
        Some("gzip"),
        "stored gzip"
    );
    assert_eq!(gunzip(&zipped.body), plain.body, "the same bytes");
    assert_eq!(
        gets, 4,
        "record, two aired pages, one other order; then the cache"
    );
    let mut received = 0;
    for name in [
        "tvdb-series.json",
        "tvdb-episodes-0.json",
        "tvdb-episodes-1.json",
        "tvdb-dvd.json",
    ] {
        received += fixture_bytes(name).await.len();
    }
    let sent = plain.body.len() + zipped.body.len();
    let counted = relay.metric("relay_month_egress_bytes").await;
    assert!(
        counted >= u64::try_from(received + sent).unwrap(),
        "the caps count the calls a show takes"
    );
    println!(
        "show: {} bytes gzip, {} plain",
        zipped.body.len(),
        plain.body.len()
    );
}

/// The first page names a second one, which TheTVDB does not have.
#[tokio::test]
async fn a_missing_page_of_episodes_keeps_the_pages_before_it() {
    let setup = Setup::new(Options::default()).await;
    let show = "/v4/series/81001";
    for (path, file) in [
        ("extended", "tvdb-series.json"),
        ("episodes/official/eng?page=0", "tvdb-episodes-0.json"),
    ] {
        let path = format!("{show}/{path}");
        setup.tvdb.route(&path, 200, file).await;
    }
    let relay = setup.relay(clock()).await;

    let served = relay.get("/show/tvdb/81001").await;

    let first: Answer<EpisodePage> = fixture("tvdb-episodes-0.json").await;
    let series: Answer<Series> = fixture("tvdb-series.json").await;
    let expected = series
        .data
        .into_metadata(Kind::Show, first.data.episodes, Vec::new());
    assert_eq!(decode(&served.body).unwrap().parts, expected.parts);
}

/// An episode is its season, number, name and air date; the upstream's overview stays
/// behind.
#[tokio::test]
async fn a_shows_episodes_hold_no_overview_and_hold_season_number_name_and_air_date() {
    let (_setup, relay) = relay().await;

    let served = relay.get("/show/tvdb/81001").await;

    let show: serde_json::Value = serde_json::from_slice(&served.body).unwrap();
    let parts = show["parts"].as_array().unwrap();
    assert!(!parts.is_empty());
    for part in parts {
        assert!(part.get("overview").is_none(), "{part}");
        assert!(part["season"].is_u64(), "{part}");
        assert!(part["number"].is_u64(), "{part}");
        assert!(part["release_dates"].get("air").is_some(), "{part}");
    }
    let first = parts.iter().find(|p| p["tvdb_id"] == 9_100_101).unwrap();
    assert_eq!(first["name"], "The Lamp");
    assert_eq!(first["release_dates"]["air"], "2019-03-04");
    assert!(
        !String::from_utf8_lossy(&served.body).contains("A keeper lights the lamp."),
        "the upstream's episode overview"
    );
}

#[tokio::test]
async fn a_show_by_tmdb_or_imdb_id_is_found_through_tvdb() {
    let (setup, relay) = relay().await;
    for id in ["91001", "tt0810010"] {
        setup
            .tvdb
            .route(
                &format!("/v4/search/remoteid/{id}"),
                200,
                "tvdb-remoteid.json",
            )
            .await;
    }

    let by_tmdb = relay.get("/show/tmdb/91001").await;
    let by_imdb = relay.get("/show/imdb/tt0810010").await;
    let after_both = setup.tvdb.calls();
    let again = relay.get("/show/tmdb/91001").await;

    let expected = expected_show().await;
    assert_eq!(decode(&by_tmdb.body).unwrap(), expected, "by TMDB id");
    assert_eq!(decode(&by_imdb.body).unwrap(), expected, "by IMDb id");
    assert_eq!(after_both, 6, "two id lookups, one show");
    assert_eq!(again.body, by_tmdb.body, "kept");
    assert_eq!(setup.tvdb.calls(), 6, "no call for a kept id");
}

#[tokio::test]
async fn a_show_by_its_tvdb_link_is_found_through_its_slug() {
    let (setup, relay) = relay().await;
    let record = br#"{"data":{"id":81001,"name":"The Swallows","slug":"the-swallows"}}"#;
    let path = "/v4/series/slug/the-swallows";
    setup.tvdb.body_route(path, record.to_vec()).await;

    let by_slug = relay.get("/show/slug/the-swallows").await;
    let again = relay.get("/show/slug/the-swallows").await;
    let calls = setup.tvdb.calls();
    let unknown = relay.get("/show/slug/no-such-show").await;

    assert_eq!(decode(&by_slug.body).unwrap(), expected_show().await);
    assert_eq!(again.body, by_slug.body);
    assert_eq!(calls, 5, "the slug, one show; then the cache");
    assert_eq!(unknown.status, 404);
    assert_eq!(unknown.body, r#"{"error":"not_found"}"#);
}

#[tokio::test]
async fn a_show_search_is_the_mapping_as_json() {
    let setup = Setup::new(Options::default()).await;
    setup
        .tvdb
        .route("/v4/search", 200, "tvdb-search.json")
        .await;
    let relay = setup.relay(clock()).await;

    let plain = relay.get("/search/show?q=Swallows&year=2019").await;
    let zipped = relay.get_gzip("/search/show?year=2019&q=%20Swallows").await;
    let sent = setup.tvdb.seen();

    let found: Answer<Vec<SearchResult>> = fixture("tvdb-search.json").await;
    let expected: Vec<TitleMetadata> = found
        .data
        .into_iter()
        .filter_map(|show| show.into_metadata(Kind::Show))
        .collect();
    assert_eq!(
        decode_search(&plain.body).unwrap(),
        expected,
        "every result"
    );
    assert_eq!(gunzip(&zipped.body), plain.body, "one spelling, one entry");
    assert_eq!(
        sent.iter().filter(|r| r.method == "GET").count(),
        1,
        "one call"
    );
    assert!(
        sent.iter()
            .any(|r| r.target == "/v4/search?query=swallows&type=series&year=2019"),
        "TheTVDB's own query"
    );
    println!(
        "search: {} bytes gzip, {} plain",
        zipped.body.len(),
        plain.body.len()
    );
}

#[tokio::test]
async fn an_unknown_show_is_404_and_kept_briefly() {
    let setup = Setup::new(Options::default()).await;
    setup
        .tvdb
        .route("/v4/search/remoteid/99", 200, "tvdb-remoteid-none.json")
        .await;
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;

    let by_tvdb = relay.get("/show/tvdb/99").await;
    let by_tmdb = relay.get("/show/tmdb/99").await;
    let calls = setup.tvdb.calls();
    let again = relay.get("/show/tvdb/99").await;
    let calls_again = setup.tvdb.calls();
    clock.advance(std::time::Duration::from_secs(300));
    relay.get("/show/tvdb/99").await;

    for got in [&by_tvdb, &by_tmdb, &again] {
        assert_eq!(got.status, 404);
        assert_eq!(got.body, r#"{"error":"not_found"}"#);
    }
    assert_eq!(calls, 2, "the record, the id lookup");
    assert_eq!(calls_again, 2, "kept");
    assert_eq!(setup.tvdb.calls(), 3, "asked again after 5 minutes");
}

#[tokio::test]
async fn a_bad_show_path_or_query_is_refused() {
    let (setup, relay) = relay().await;

    let cases = [
        ("/show/tvdb/abc", 404, "unknown_path"),
        ("/show/imdb/0810010", 404, "unknown_path"),
        ("/show/tvdb/81001?x=1", 404, "query"),
        ("/show/slug/The-Swallows", 404, "unknown_path"),
        ("/search/show", 404, "query"),
        ("/search/show?q=a&type=movie", 404, "query"),
    ];
    for (target, status, reason) in cases {
        let got = relay.get(target).await;
        assert_eq!(got.status, status, "{target}");
        assert_eq!(got.body, format!(r#"{{"error":"{reason}"}}"#), "{target}");
    }
    assert_eq!(setup.tvdb.calls(), 0, "no call");
}

#[tokio::test]
async fn a_show_by_any_id_is_kept_once() {
    let (setup, relay) = relay().await;
    for id in ["91001", "tt0810010"] {
        setup
            .tvdb
            .route(
                &format!("/v4/search/remoteid/{id}"),
                200,
                "tvdb-remoteid.json",
            )
            .await;
    }

    relay.get("/show/tvdb/81001").await;
    relay.get("/show/tmdb/91001").await;
    relay.get("/show/imdb/tt0810010").await;

    let shows = std::fs::read_dir(setup.dir.0.join("cache/entries"))
        .unwrap()
        .filter(|item| {
            let body = std::fs::read(item.as_ref().unwrap().path()).unwrap();
            body.starts_with(br#"{"key":"/show/tvdb/"#)
        })
        .count();
    assert_eq!(shows, 1, "no copies");
}

#[tokio::test]
async fn a_search_text_over_200_characters_is_refused_with_400() {
    let setup = Setup::new(Options::default()).await;
    setup
        .tvdb
        .route("/v4/search", 200, "tvdb-search.json")
        .await;
    let relay = setup.relay(clock()).await;

    let long = relay
        .get(&format!("/search/show?q={}", "a".repeat(201)))
        .await;
    let at_most = relay
        .get(&format!("/search/show?q={}", "a".repeat(200)))
        .await;

    assert_eq!(long.status, 400);
    assert_eq!(long.body, r#"{"error":"query_too_long"}"#);
    assert_eq!(at_most.status, 200, "200 characters pass");
    assert_eq!(setup.tvdb.calls(), 1, "no call for the long one");
}

#[tokio::test]
async fn a_refused_sign_in_is_remembered_briefly() {
    let setup = Setup::new(Options::default()).await;
    common::tvdb_show(&setup.tvdb).await;
    setup.tvdb.refuse_sign_ins();
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;

    let show = relay.get("/show/tvdb/81001").await;
    relay.get("/show/tvdb/81002").await;
    let posted = setup.tvdb.logins();
    clock.advance(std::time::Duration::from_secs(60));
    relay.get("/show/tvdb/81004").await;

    assert_eq!(show.status, 502, "TheTVDB refused the relay");
    assert_eq!(posted, 1, "one sign-in for two misses");
    assert_eq!(setup.tvdb.logins(), 2, "tried again a minute on");
}

#[tokio::test]
async fn a_build_whose_time_ran_out_is_refused_before_its_next_call_then_goes_on() {
    let setup = Setup::new(Options::default()).await;
    common::tvdb_show(&setup.tvdb).await;
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;
    let gate = setup.tvdb.hold();

    // TheTVDB takes 20 s over the record: no time is left for a page and its 10 s timeout.
    let slow = async {
        setup.tvdb.arrived().await;
        clock.advance(std::time::Duration::from_secs(20));
        gate.add_permits(100);
    };
    let (got, ()) = tokio::join!(relay.get("/show/tvdb/81001"), slow);
    let calls = setup.tvdb.calls();
    let again = relay.get("/show/tvdb/81001").await;

    assert_eq!(got.status, 503);
    assert_eq!(got.body, r#"{"error":"unfinished"}"#);
    assert_eq!(got.header("retry-after"), Some("1"));
    assert_eq!(calls, 1, "no page asked for");
    assert_eq!(again.status, 200);
    assert_eq!(setup.tvdb.calls(), 4, "the record was kept");
}

#[tokio::test]
async fn a_page_carrying_the_key_is_refused_and_not_kept() {
    let setup = Setup::new(Options::default()).await;
    let record = format!(r#"{{"data":{{"id":81009,"name":"{}"}}}}"#, common::TVDB_KEY);
    setup
        .tvdb
        .body_route("/v4/series/81009/extended", record.into_bytes())
        .await;
    let relay = setup.relay(clock()).await;

    let own = relay.get("/show/tvdb/81009").await;
    let again = relay.get("/show/tvdb/81009").await;

    assert_eq!(own.body, r#"{"error":"key_in_answer"}"#);
    assert_eq!(again.body, r#"{"error":"key_in_answer"}"#);
    assert_eq!(setup.tvdb.calls(), 2, "asked again: nothing kept");
}

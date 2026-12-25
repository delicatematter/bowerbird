//! The hourly run against stand-in feeds: what a source names is asked for again, the rest
//! stays. How long each kind of answer is kept.

#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use bowerbird_relay::clock::ManualClock;
use common::{Options, START, Setup, StandIn, TestRelay, clock};
use serde_json::{Value, json};

const HOUR: Duration = Duration::from_secs(3600);
const DAY: Duration = Duration::from_secs(86_400);

async fn answers(source: &StandIn, target: &str, body: Value) {
    source
        .body_route(target, body.to_string().into_bytes())
        .await;
}

/// Every feed names nothing.
async fn quiet(setup: &Setup) {
    let none = json!({"results": [], "page": 1, "total_pages": 1, "total_results": 0});
    answers(&setup.tmdb, "/3/movie/changes", none.clone()).await;
    answers(&setup.tmdb, "/3/tv/changes", none).await;
    answers(&setup.tvdb, "/v4/updates", json!({"data": [], "links": {}})).await;
}

/// A relay whose feeds were read once, so the next run goes on from there.
async fn followed() -> (Setup, Arc<ManualClock>, TestRelay) {
    let setup = Setup::new(Options::default()).await;
    quiet(&setup).await;
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;
    assert!(relay.relay.run().await, "a feed run failed");
    (setup, clock, relay)
}

fn asked(source: &StandIn, path: &str) -> Vec<String> {
    let seen = source.seen().into_iter().map(|r| r.target);
    seen.filter(|target| target.starts_with(path)).collect()
}

async fn feeds(relay: &TestRelay) -> Value {
    let about: Value = serde_json::from_slice(&relay.get("/about").await.body).unwrap();
    about["feeds"].clone()
}

async fn max_age(relay: &TestRelay, target: &str) -> u64 {
    let got = relay.get(target).await;
    let cache = got.header("cache-control").unwrap().to_owned();
    let age = cache.strip_prefix("public, max-age=").unwrap();
    age.strip_suffix(", must-revalidate")
        .unwrap()
        .parse()
        .unwrap()
}

#[tokio::test]
async fn a_film_the_feed_names_is_asked_for_again_and_another_is_not() {
    let (setup, clock, relay) = followed().await;
    for id in [1, 2] {
        let path = format!("/3/movie/{id}");
        setup.tmdb.route(&path, 200, "tmdb-movie.json").await;
        relay.get(&format!("/film/tmdb/{id}")).await;
    }
    let days = "start_date=2027-01-15&end_date=2027-01-16";
    let page = |id: u64| json!({"results": [{"id": id, "adult": false}], "total_pages": 2});
    let changes = format!("/3/movie/changes?{days}");
    answers(&setup.tmdb, &format!("{changes}&page=1"), page(77)).await;
    answers(&setup.tmdb, &format!("{changes}&page=2"), page(1)).await;

    clock.advance(HOUR);
    assert!(relay.relay.run().await);
    relay.get("/film/tmdb/1").await;
    relay.get("/film/tmdb/2").await;

    assert_eq!(
        asked(&setup.tmdb, "/3/movie/1?").len(),
        2,
        "named on page 2"
    );
    assert_eq!(asked(&setup.tmdb, "/3/movie/2?").len(), 1, "not named");

    // TMDB still lists the film for the open day, and its row is older than this run.
    clock.advance(HOUR);
    assert!(relay.relay.run().await);
    relay.get("/film/tmdb/1").await;
    assert_eq!(
        asked(&setup.tmdb, "/3/movie/1?").len(),
        3,
        "the open day again"
    );

    // From 11:00 UTC the next day: a run after noon no longer reads the day before.
    for (hours, asks) in [(25, 4), (1, 5), (1, 6), (1, 6)] {
        clock.advance(HOUR * hours);
        assert!(relay.relay.run().await);
        relay.get("/film/tmdb/1").await;
        let seen = asked(&setup.tmdb, "/3/movie/1?").len();
        assert_eq!(seen, asks, "{hours} more hours on");
    }
}

#[tokio::test]
async fn a_search_is_asked_again_once_a_feed_names_a_title_it_lists() {
    let (setup, clock, relay) = followed().await;
    let lists = |id: u64| json!({"results": [{"id": id, "title": "Keeper"}]});
    for (q, id) in [("one", 1), ("two", 2)] {
        answers(
            &setup.tmdb,
            &format!("/3/search/movie?query={q}"),
            lists(id),
        )
        .await;
        relay.get(&format!("/search/film?q={q}")).await;
    }
    let named = json!({"results": [{"id": 1}], "total_pages": 1});
    answers(&setup.tmdb, "/3/movie/changes", named).await;

    clock.advance(HOUR);
    assert!(relay.relay.run().await);
    relay.get("/search/film?q=one").await;
    relay.get("/search/film?q=two").await;

    let asks = |q: &str| asked(&setup.tmdb, &format!("/3/search/movie?query={q}")).len();
    assert_eq!((asks("one"), asks("two")), (2, 1));
}

/// TheTVDB names a season or a translated episode by its own id, without the show.
#[tokio::test]
async fn every_record_a_show_is_made_of_drops_it() {
    let long_ago = START.as_secs() - 3600;
    let soon = START.as_secs() + 60;
    let cases = [
        (
            "series",
            json!({"recordId": 81001, "timeStamp": soon}),
            true,
        ),
        (
            "translatedseries",
            json!({"recordId": 81001, "timeStamp": soon}),
            true,
        ),
        (
            "seasons",
            json!({"recordId": 71001, "timeStamp": soon}),
            true,
        ),
        (
            "translatedseasons",
            json!({"recordId": 71001, "timeStamp": soon}),
            true,
        ),
        (
            "episodes",
            json!({"recordId": 9100101, "timeStamp": soon}),
            true,
        ),
        // New to the show, so in no stored list.
        (
            "episodes",
            json!({"recordId": 5, "seriesId": 81001, "timeStamp": soon}),
            true,
        ),
        (
            "translatedepisodes",
            json!({"recordId": 9100101, "timeStamp": soon}),
            true,
        ),
        // A duplicate that went into the show.
        (
            "series",
            json!({"recordId": 5, "mergeToId": 81001, "timeStamp": soon}),
            true,
        ),
        (
            "series",
            json!({"recordId": 5, "seriesId": 0, "timeStamp": soon}),
            false,
        ),
        (
            "seasons",
            json!({"recordId": 81001, "timeStamp": soon}),
            false,
        ),
        (
            "series",
            json!({"recordId": 81001, "timeStamp": long_ago}),
            false,
        ),
    ];
    for (kind, record, dropped) in cases {
        let (setup, clock, relay) = followed().await;
        common::tvdb_show(&setup.tvdb).await;
        relay.get("/show/tvdb/81001").await;
        let since = START.as_secs() - 600;
        let updates = format!("/v4/updates?since={since}&type={kind}&page=0");
        let body = json!({"data": [record], "links": {"next": null}});
        answers(&setup.tvdb, &updates, body).await;

        clock.advance(HOUR);
        assert!(relay.relay.run().await);
        relay.get("/show/tvdb/81001").await;

        let builds = asked(&setup.tvdb, "/v4/series/81001/extended").len();
        assert_eq!(builds, if dropped { 2 } else { 1 }, "{kind} {record}");
    }
}

#[tokio::test]
async fn a_show_tmdb_changed_is_looked_up_by_its_tmdb_id_again() {
    let (setup, clock, relay) = followed().await;
    common::tvdb_show(&setup.tvdb).await;
    let lookup = "/v4/search/remoteid/91001";
    setup.tvdb.route(lookup, 200, "tvdb-remoteid.json").await;
    relay.get("/show/tmdb/91001").await;
    let named = json!({"results": [{"id": 91001}], "total_pages": 1});
    answers(&setup.tmdb, "/3/tv/changes", named).await;

    clock.advance(HOUR);
    assert!(relay.relay.run().await);
    relay.get("/show/tmdb/91001").await;

    assert_eq!(asked(&setup.tvdb, lookup).len(), 2);
    let builds = asked(&setup.tvdb, "/v4/series/81001/extended").len();
    assert_eq!(builds, 1, "the show itself is TheTVDB's");
}

#[tokio::test]
async fn a_show_tmdb_changed_is_listed_again_as_tmdb_has_it() {
    let (setup, clock, relay) = followed().await;
    for id in [1, 2] {
        let show = json!({"id": id, "name": "Harbor", "seasons": []});
        answers(&setup.tmdb, &format!("/3/tv/{id}"), show).await;
        relay.get(&format!("/tmdb-show/tmdb/{id}")).await;
    }
    let named = json!({"results": [{"id": 1}], "total_pages": 1});
    answers(&setup.tmdb, "/3/tv/changes", named).await;

    clock.advance(HOUR);
    assert!(relay.relay.run().await);
    for id in [1, 2] {
        relay.get(&format!("/tmdb-show/tmdb/{id}")).await;
    }

    let asks = |id: u64| asked(&setup.tmdb, &format!("/3/tv/{id}?")).len();
    assert_eq!((asks(1), asks(2)), (2, 1));
}

#[tokio::test]
async fn a_feed_that_fails_is_read_again_from_the_same_place() {
    let (setup, clock, relay) = followed().await;
    setup.tvdb.route("/v4/updates", 500, "not-found.json").await;
    let before = feeds(&relay).await;

    clock.advance(HOUR);
    assert!(!relay.relay.run().await);
    let failed = feeds(&relay).await;
    quiet(&setup).await;
    clock.advance(HOUR);
    assert!(relay.relay.run().await);

    assert_eq!(before["tvdb"]["through"], "2027-01-15T07:50:00Z");
    assert_eq!(before["tvdb"]["ran_at"], "2027-01-15T08:00:00Z");
    assert_eq!(failed["tvdb"], before["tvdb"], "it did not move");
    assert_eq!(failed["tmdb"]["ran_at"], "2027-01-15T09:00:00Z", "TMDB did");
    let since = START.as_secs() - 600;
    let first = format!("/v4/updates?since={since}&type=series&page=0");
    assert_eq!(asked(&setup.tvdb, &first).len(), 2, "both times");
    assert_eq!(
        feeds(&relay).await["tvdb"]["ran_at"],
        "2027-01-15T10:00:00Z"
    );
}

#[tokio::test]
async fn past_a_feeds_reach_every_row_ends_within_a_day() {
    let (setup, clock, relay) = followed().await;
    let film = "/3/movie/9200001";
    setup.tmdb.route(film, 200, "tmdb-movie.json").await;
    relay.get("/film/tmdb/9200001").await;
    let feed_calls = asked(&setup.tmdb, "/3/movie/changes").len();

    clock.advance(DAY * 12);
    assert!(relay.relay.run().await);

    assert_eq!(asked(&setup.tmdb, "/3/movie/changes").len(), feed_calls);
    assert_eq!(max_age(&relay, "/film/tmdb/9200001").await, DAY.as_secs());
    clock.advance(HOUR);
    assert!(relay.relay.run().await);
    let read = asked(&setup.tmdb, "/3/movie/changes").len();
    assert_eq!(read, feed_calls + 2, "yesterday and today are read again");
}

#[tokio::test]
async fn a_run_deletes_the_rows_that_ended_once_a_day() {
    let (setup, clock, relay) = followed().await;
    let search = "/3/search/movie";
    setup
        .tmdb
        .route(search, 200, "tmdb-search-movie.json")
        .await;
    relay.get("/search/film?q=keeper").await;

    clock.advance(HOUR * 23);
    assert!(relay.relay.run().await);
    assert!(relay.metric("relay_cache_bytes").await > 0, "not over yet");
    clock.advance(HOUR);
    assert!(relay.relay.run().await);
    assert!(
        relay.metric("relay_cache_bytes").await > 0,
        "swept that day"
    );
    clock.advance(DAY);
    assert!(relay.relay.run().await);
    assert_eq!(relay.metric("relay_cache_bytes").await, 0);
}

#[tokio::test]
async fn an_answer_is_kept_by_its_kind_and_its_titles_age() {
    let setup = Setup::new(Options::default()).await;
    common::tvdb_show(&setup.tvdb).await;
    // The clock starts on 2027-01-15.
    let dates = [
        (1, json!("2026-12-15"), 180),
        (2, json!("2026-12-16"), 30),
        (3, json!("2028-01-01"), 30),
        (4, json!(null), 30),
    ];
    for (id, date, _) in &dates {
        let film = json!({"id": id, "title": "Keeper", "release_date": date});
        answers(&setup.tmdb, &format!("/3/movie/{id}"), film).await;
    }
    let search = "/3/search/movie";
    setup
        .tmdb
        .route(search, 200, "tmdb-search-movie.json")
        .await;
    let lookup = "/v4/search/remoteid/91001";
    setup.tvdb.route(lookup, 200, "tvdb-remoteid.json").await;
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;

    for (id, date, days) in &dates {
        let kept = max_age(&relay, &format!("/film/tmdb/{id}")).await;
        assert_eq!(kept, days * DAY.as_secs(), "out {date}");
    }
    assert_eq!(max_age(&relay, "/search/film?q=a").await, DAY.as_secs());
    let show = max_age(&relay, "/show/tvdb/81001").await;
    assert_eq!(show, 180 * DAY.as_secs());
    let by_id = max_age(&relay, "/show/tmdb/91001").await;
    assert_eq!(by_id, 7 * DAY.as_secs(), "no longer than its id is known");

    // What is left of the row, not a new term.
    clock.advance(HOUR);
    let later = max_age(&relay, "/film/tmdb/1").await;
    assert_eq!(later, 180 * DAY.as_secs() - 3600);
}

#[tokio::test]
async fn an_answer_is_tagged_with_each_title_it_holds() {
    let setup = Setup::new(Options::default()).await;
    common::tvdb_show(&setup.tvdb).await;
    let lookup = "/v4/search/remoteid/91001";
    setup.tvdb.route(lookup, 200, "tvdb-remoteid.json").await;
    let found = json!({"results": [{"id": 1, "title": "a"}, {"id": 2, "title": "b"}]});
    answers(&setup.tmdb, "/3/search/movie", found).await;
    let slug = json!({"data": {"id": 81001}});
    answers(&setup.tvdb, "/v4/series/slug/swallows", slug).await;
    let listed = json!({"tv_results": [{"id": 5, "name": "Harbor"}]});
    answers(&setup.tmdb, "/3/find/7", listed).await;
    let show = json!({"id": 5, "name": "Harbor"});
    answers(&setup.tmdb, "/3/tv/5", show).await;
    let relay = setup.relay(clock()).await;

    for (target, tags) in [
        ("/search/film?q=a", "/film/tmdb/1,/film/tmdb/2"),
        ("/show/tvdb/81001", "/show/tvdb/81001"),
        ("/show/tmdb/91001", "/show/tvdb/81001,/show/tmdb/91001"),
        (
            "/show/slug/swallows",
            "/show/tvdb/81001,/show/slug/swallows",
        ),
        ("/tmdb-show/tvdb/7", "/tmdb-show/tmdb/5,/tmdb-show/tvdb/7"),
    ] {
        let first = relay.get(target).await;
        let stored = relay.get(target).await;
        assert_eq!(first.header("cache-tag"), Some(tags), "{target}");
        assert_eq!(stored.header("cache-tag"), Some(tags), "{target}, stored");
    }
}

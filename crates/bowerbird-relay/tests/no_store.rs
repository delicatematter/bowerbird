//! A refusal or an error answer must not be kept by a cache in front: it would outlive its
//! cause. `common::send` checks every one any test meets; this file meets each reason once.

#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use crate::common;

use common::{Options, Setup, clock, send};

#[tokio::test]
async fn every_refusal_and_error_answer_is_no_store() {
    let setup = Setup::new(Options {
        tmdb_rate: 0.000_001,
        tmdb_burst: 4,
        max_body_bytes: 1 << 10,
        ..Options::default()
    })
    .await;
    setup.tmdb.route("/3/movie/1", 404, "movie.json").await;
    setup
        .tmdb
        .body_route("/3/movie/2", vec![b' '; 2 << 10])
        .await;
    setup
        .tmdb
        .labelled_gzip_route("/3/movie/3", b"not gzip".to_vec())
        .await;
    setup
        .tmdb
        .route("/3/search/movie", 200, "search.json")
        .await;
    let relay = setup.relay(clock()).await;
    let bare = reqwest::Client::builder().no_gzip().build().unwrap();

    let answers = [
        ("unknown_path", relay.get("/nowhere/1").await),
        ("query", relay.get("/tmdb/movie/1?nope=1").await),
        (
            "method",
            send(common::client().post(relay.url("/tmdb/movie/1"))).await,
        ),
        (
            "client_too_old",
            send(bare.get(relay.url("/tmdb/movie/1"))).await,
        ),
        ("an upstream 404", relay.get("/tmdb/movie/1").await),
        ("too_large", relay.get("/tmdb/movie/2").await),
        ("upstream_error", relay.get("/tmdb/movie/3").await),
        ("search", relay.get("/tmdb/search/movie?query=a").await),
        (
            "search_budget",
            relay.get("/tmdb/search/movie?query=b").await,
        ),
        ("upstream_budget", relay.get("/tmdb/movie/4").await),
    ];

    let statuses: Vec<(&str, u16)> = answers.iter().map(|(w, g)| (*w, g.status)).collect();
    assert_eq!(
        statuses,
        [
            ("unknown_path", 404),
            ("query", 404),
            ("method", 405),
            ("client_too_old", 426),
            ("an upstream 404", 404),
            ("too_large", 502),
            ("upstream_error", 502),
            ("search", 200),
            ("search_budget", 503),
            ("upstream_budget", 503),
        ],
        "each reason met"
    );
    for (what, got) in answers.iter().filter(|(_, got)| got.status >= 400) {
        assert_eq!(got.header("cache-control"), Some("no-store"), "{what}");
    }
}

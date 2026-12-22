//! The design's pass-through and limits: gzip end to end, the query allowlist and the monthly
//! egress caps.

#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use crate::common;

use std::io::Read as _;
use std::time::Duration;

use common::{Options, Setup, TMDB_KEY, clock, fixture_bytes, gzip_bytes};

/// 2027-01-15T08:00Z to 2027-02-01T00:00Z.
const TO_NEXT_MONTH: u64 = 16 * 86_400 + 16 * 3600;

fn gunzip(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .read_to_end(&mut out)
        .unwrap();
    out
}

fn retry_after(got: &common::Got) -> u64 {
    got.header("retry-after").unwrap().parse().unwrap()
}

#[tokio::test]
async fn a_gzip_answer_stays_gzip_for_a_client_that_takes_it() {
    let setup = Setup::new(Options::default()).await;
    setup
        .tmdb
        .gzip_route("/3/movie/9100001", "movie.json")
        .await;
    let relay = setup.relay(clock()).await;
    let movie = fixture_bytes("movie.json").await;

    let gzip = relay.get_gzip("/tmdb/movie/9100001").await;
    let plain = relay.get("/tmdb/movie/9100001").await;

    assert_eq!(
        setup.tmdb.seen()[0].header("accept-encoding"),
        Some("gzip"),
        "the relay asks for gzip"
    );
    assert_eq!(
        gzip.header("content-encoding"),
        Some("gzip"),
        "kept compressed"
    );
    assert_eq!(gunzip(&gzip.body), movie, "the upstream's bytes inside");
    assert_eq!(plain.header("content-encoding"), None, "unpacked for curl");
    assert_eq!(plain.body, movie, "byte for byte");
    assert_eq!(
        plain.header("vary"),
        Some("accept-encoding, user-agent"),
        "caches told"
    );
    assert_eq!(setup.tmdb.calls(), 1, "one entry serves both");
}

#[tokio::test]
async fn a_gzip_answer_holding_the_key_is_refused() {
    let setup = Setup::new(Options::default()).await;
    setup.tmdb.gzip_echo_route("/3/find/tt0000001").await;
    let relay = setup.relay(clock()).await;

    let got = relay
        .get_gzip("/tmdb/find/tt0000001?external_source=imdb_id")
        .await;

    assert_eq!(got.status, 502, "the key was inside the gzip body");
    assert!(
        !String::from_utf8_lossy(&got.body).contains(TMDB_KEY),
        "and is not sent"
    );
}

#[tokio::test]
async fn a_query_off_the_allowlist_is_404_without_an_upstream_call() {
    let setup = Setup::new(Options::default()).await;
    setup
        .tmdb
        .route("/3/movie/9100001", 200, "movie.json")
        .await;
    let relay = setup.relay(clock()).await;

    for target in [
        "/tmdb/movie/9100001?language=en-US",
        "/tmdb/movie/9100001?append_to_response=credits",
        "/tmdb/movie/9100001?append_to_response=keywords,credits",
        "/tmdb/search/movie?query=x&include_adult=true",
        "/tmdb/find/tt1?external_source=freebase_mid",
    ] {
        let got = relay.get(target).await;
        assert_eq!(got.status, 404, "{target}");
        assert_eq!(got.body.as_ref(), br#"{"error":"query"}"#, "{target}");
    }
    assert!(setup.tmdb.seen().is_empty(), "nothing reached the upstream");

    let allowed = relay
        .get("/tmdb/movie/9100001?append_to_response=release_dates%2Ckeywords&api_key=own")
        .await;
    assert_eq!(
        allowed.status, 200,
        "listed values, and a client's key dropped"
    );
}

#[tokio::test]
async fn past_the_soft_egress_cap_only_the_cache_answers() {
    let setup = Setup::new(Options {
        egress_soft: 1,
        ..Options::default()
    })
    .await;
    setup
        .tmdb
        .route("/3/movie/9100001", 200, "movie.json")
        .await;
    setup
        .tmdb
        .route("/3/movie/9100002", 200, "movie.json")
        .await;
    let relay = setup.relay(clock()).await;

    assert_eq!(
        relay.get("/tmdb/movie/9100001").await.status,
        200,
        "under the cap"
    );
    assert_eq!(
        relay.get("/tmdb/movie/9100001").await.status,
        200,
        "past it, from the cache"
    );
    let miss = relay.get("/tmdb/movie/9100002").await;

    assert_eq!(miss.status, 503, "a miss is not asked upstream");
    assert_eq!(
        miss.body.as_ref(),
        br#"{"error":"egress_soft_cap"}"#,
        "says why"
    );
    assert_eq!(retry_after(&miss), TO_NEXT_MONTH, "until the month ends");
    assert_eq!(setup.tmdb.calls(), 1, "one upstream call");
}

#[tokio::test]
async fn past_the_hard_egress_cap_everything_is_503_until_the_month_ends() {
    let setup = Setup::new(Options {
        egress_hard: 1,
        ..Options::default()
    })
    .await;
    setup
        .tmdb
        .route("/3/movie/9100001", 200, "movie.json")
        .await;
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;

    relay.get("/tmdb/movie/9100001").await;
    let capped = relay.get("/tmdb/movie/9100001").await;

    assert_eq!(capped.status, 503, "even a cached answer");
    assert_eq!(
        capped.body.as_ref(),
        br#"{"error":"egress_hard_cap"}"#,
        "says why"
    );
    assert_eq!(retry_after(&capped), TO_NEXT_MONTH, "until the month ends");
    assert_eq!(
        relay.get("/health").await.status,
        200,
        "health still answers"
    );

    clock.advance(Duration::from_secs(TO_NEXT_MONTH));
    assert_eq!(
        relay.get("/tmdb/movie/9100001").await.status,
        200,
        "a new month"
    );
}

#[tokio::test]
async fn the_months_egress_survives_a_restart() {
    let setup = Setup::new(Options {
        egress_hard: 1,
        ..Options::default()
    })
    .await;
    setup
        .tmdb
        .route("/3/movie/9100001", 200, "movie.json")
        .await;
    let clock = clock();

    let first = setup.relay(clock.clone()).await;
    first.get("/tmdb/movie/9100001").await;
    first.relay.save_egress().await;
    drop(first);

    let second = setup.relay(clock).await;
    assert_eq!(
        second.get("/tmdb/movie/9100001").await.status,
        503,
        "the cap still holds"
    );
}

#[tokio::test]
async fn health_has_one_path() {
    let setup = Setup::new(Options::default()).await;
    let relay = setup.relay(clock()).await;

    assert_eq!(relay.get("/health").await.status, 200, "the design's path");
    assert_eq!(relay.get("/healthz").await.status, 404, "no second one");
}

#[tokio::test]
async fn a_gzip_answer_is_read_to_its_last_member() {
    let setup = Setup::new(Options::default()).await;
    let members = |a: &[u8], b: &[u8]| [gzip_bytes(a), gzip_bytes(b)].concat();
    setup
        .tmdb
        .labelled_gzip_route("/3/movie/9100001", members(br#"{"a":"#, b"1}"))
        .await;
    setup
        .tmdb
        .labelled_gzip_route("/3/movie/9100002", members(b"{}", TMDB_KEY.as_bytes()))
        .await;
    let relay = setup.relay(clock()).await;

    let plain = relay.get("/tmdb/movie/9100001").await;
    assert_eq!(plain.body.as_ref(), br#"{"a":1}"#, "both members unpacked");
    let keyed = relay.get_gzip("/tmdb/movie/9100002").await;
    assert_eq!(keyed.status, 502, "the key sat in the second member");
}

#[tokio::test]
async fn a_gzip_body_that_is_damaged_or_unpacks_too_large_is_refused() {
    let setup = Setup::new(Options {
        max_body_bytes: 1 << 16,
        ..Options::default()
    })
    .await;
    setup
        .tmdb
        .labelled_gzip_route("/3/movie/9100001", br#"{"plain":true}"#.to_vec())
        .await;
    setup
        .tmdb
        .labelled_gzip_route("/3/movie/9100002", gzip_bytes(&vec![b' '; 1 << 20]))
        .await;
    let relay = setup.relay(clock()).await;

    let damaged = relay.get_gzip("/tmdb/movie/9100001").await;
    assert_eq!(damaged.status, 502, "not gzip");
    assert_eq!(
        damaged.body.as_ref(),
        br#"{"error":"upstream_error"}"#,
        "says why"
    );
    let bomb = relay.get_gzip("/tmdb/movie/9100002").await;
    assert_eq!(bomb.status, 502, "unpacks past the body limit");
    assert_eq!(bomb.body.as_ref(), br#"{"error":"too_large"}"#, "says why");
}

#[tokio::test]
async fn a_damaged_egress_file_is_logged() {
    let setup = Setup::new(Options::default()).await;
    let cache = setup.dir.0.join("cache");
    tokio::fs::create_dir_all(&cache).await.unwrap();
    tokio::fs::write(cache.join("egress.json"), br#"{"month":"#)
        .await
        .unwrap();

    let relay = setup.relay(clock()).await;

    assert!(
        relay
            .log
            .lines()
            .iter()
            .any(|line| line.contains("egress.json is damaged")),
        "the reset to zero is not silent: {:?}",
        relay.log.lines()
    );
}

//! The design's limits: gzip from the upstream, and the monthly egress caps.

#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use crate::common;

use std::time::Duration;

use bowerbird_metadata_api::relay::decode;
use common::{Options, Setup, TMDB_KEY, clock, gzip_bytes};

/// 2027-01-15T08:00Z to 2027-02-01T00:00Z.
const TO_NEXT_MONTH: u64 = 16 * 86_400 + 16 * 3600;

fn retry_after(got: &common::Got) -> u64 {
    got.header("retry-after").unwrap().parse().unwrap()
}

#[tokio::test]
async fn an_upstreams_gzip_answer_is_read() {
    let setup = Setup::new(Options::default()).await;
    let film = "/3/movie/9200001";
    setup.tmdb.gzip_route(film, "tmdb-movie.json").await;
    let relay = setup.relay(clock()).await;

    let got = relay.get("/film/tmdb/9200001").await;

    let asked = &setup.tmdb.seen()[0];
    assert_eq!(asked.header("accept-encoding"), Some("gzip"));
    assert_eq!(decode(&got.body).unwrap().name, "The Lighthouse Keeper");
    assert_eq!(got.header("vary"), Some("accept-encoding, user-agent"));
}

#[tokio::test]
async fn a_gzip_answer_holding_the_key_is_refused() {
    let setup = Setup::new(Options::default()).await;
    setup.tmdb.gzip_echo_route("/3/movie/1").await;
    let relay = setup.relay(clock()).await;

    let got = relay.get("/film/tmdb/1").await;

    assert_eq!(got.status, 502, "the key was inside the gzip body");
    assert!(
        !String::from_utf8_lossy(&got.body).contains(TMDB_KEY),
        "and is not sent"
    );
}

#[tokio::test]
async fn past_the_soft_egress_cap_only_the_cache_answers() {
    let setup = Setup::new(Options {
        egress_soft: 1,
        ..Options::default()
    })
    .await;
    for id in [9200001, 9200002] {
        let path = format!("/3/movie/{id}");
        setup.tmdb.route(&path, 200, "tmdb-movie.json").await;
    }
    let relay = setup.relay(clock()).await;

    assert_eq!(
        relay.get("/film/tmdb/9200001").await.status,
        200,
        "under the cap"
    );
    assert_eq!(
        relay.get("/film/tmdb/9200001").await.status,
        200,
        "past it, from its row"
    );
    let miss = relay.get("/film/tmdb/9200002").await;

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
        .route("/3/movie/9200001", 200, "tmdb-movie.json")
        .await;
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;

    relay.get("/film/tmdb/9200001").await;
    let capped = relay.get("/film/tmdb/9200001").await;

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
        relay.get("/film/tmdb/9200001").await.status,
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
        .route("/3/movie/9200001", 200, "tmdb-movie.json")
        .await;
    let clock = clock();

    let first = setup.relay(clock.clone()).await;
    first.get("/film/tmdb/9200001").await;
    first.relay.save_egress().await;
    drop(first);

    let second = setup.relay(clock).await;
    assert_eq!(
        second.get("/film/tmdb/9200001").await.status,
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
        .labelled_gzip_route(
            "/3/movie/9100001",
            members(br#"{"id":9100001,"#, br#""title":"Keeper"}"#),
        )
        .await;
    setup
        .tmdb
        .labelled_gzip_route("/3/movie/9100002", members(b"{}", TMDB_KEY.as_bytes()))
        .await;
    let relay = setup.relay(clock()).await;

    let plain = relay.get("/film/tmdb/9100001").await;
    assert_eq!(decode(&plain.body).unwrap().name, "Keeper", "both members");
    let keyed = relay.get("/film/tmdb/9100002").await;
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

    let damaged = relay.get("/film/tmdb/9100001").await;
    assert_eq!(damaged.status, 502, "not gzip");
    assert_eq!(
        damaged.body.as_ref(),
        br#"{"error":"upstream_error"}"#,
        "says why"
    );
    let bomb = relay.get("/film/tmdb/9100002").await;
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

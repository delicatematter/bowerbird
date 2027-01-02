//! Gzip from the upstream, and the size of an answer.

#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use crate::common;

use bowerbird_metadata_api::relay::decode;
use common::{Options, Setup, TMDB_KEY, clock, gzip_bytes};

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

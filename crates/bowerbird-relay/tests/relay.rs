#![allow(clippy::unwrap_used, reason = "a failure should be loud")]
use crate::common;

use std::time::Duration;

use common::{Options, Setup, TMDB_KEY, TOKEN_PREFIX, TVDB_KEY, TVDB_PIN, clock, send};

#[tokio::test]
async fn no_answer_or_log_line_carries_a_key() {
    let setup = Setup::new(Options {
        tmdb_rate: 0.0001,
        tmdb_burst: 3,
        ..Options::default()
    })
    .await;
    setup
        .tmdb
        .route("/3/movie/9200001", 200, "tmdb-movie.json")
        .await;
    setup.tmdb.echo_route("/3/find/tt0000001").await;
    common::tvdb_show(&setup.tvdb).await;
    let relay = setup.relay(clock()).await;
    let client = common::client();

    let answers = vec![
        send(
            client
                .get(relay.url("/film/tmdb/9200001"))
                .header("authorization", "Bearer client-own-token")
                .header("cookie", "session=client-own-cookie"),
        )
        .await,
        // An upstream that repeats the address it was called with.
        relay.get("/film/imdb/tt0000001").await,
        relay.get("/film/tmdb/2").await,
        // The bucket is empty now: a refusal.
        relay.get("/film/tmdb/3").await,
        relay.get("/film/tmdb/9200001?api_key=client-own-key").await,
        relay.get("/show/tvdb/81001").await,
        relay.get("/about").await,
    ];
    let metrics = relay.metrics().await;

    assert_eq!(
        answers[1].status, 502,
        "an answer holding the key is refused"
    );
    assert_eq!(
        answers[3].status, 503,
        "the budget refusal is among the answers"
    );
    let secrets = [TMDB_KEY, TVDB_KEY, TVDB_PIN, TOKEN_PREFIX];
    for got in &answers {
        let all = got.everything();
        for secret in secrets {
            assert!(!all.contains(secret), "{secret} in an answer: {all}");
        }
    }
    let log = relay.log.lines().join("\n");
    assert!(!log.is_empty(), "the refused echo was logged");
    for secret in secrets {
        assert!(!log.contains(secret), "{secret} in the log: {log}");
        assert!(!metrics.contains(secret), "{secret} in the metrics");
    }
    for upstream_call in setup.tmdb.seen() {
        assert!(
            !upstream_call.target.contains("client-own"),
            "the client's key was forwarded: {}",
            upstream_call.target
        );
        assert_eq!(
            upstream_call.header("authorization"),
            Some(format!("Bearer {TMDB_KEY}").as_str()),
            "the relay's auth header, not the client's"
        );
        assert_eq!(upstream_call.header("cookie"), None, "no client cookie");
    }
}

#[tokio::test]
async fn concurrent_misses_make_one_upstream_call() {
    const CLIENTS: u64 = 8;
    let setup = Setup::new(Options::default()).await;
    setup
        .tmdb
        .route("/3/movie/9200001", 200, "tmdb-movie.json")
        .await;
    let relay = setup.relay(clock()).await;
    let gate = setup.tmdb.hold();

    let url = relay.url("/film/tmdb/9200001");
    let asks: Vec<_> = (0..CLIENTS)
        .map(|_| tokio::spawn(send(common::client().get(url.clone()))))
        .collect();
    setup.tmdb.arrived().await;
    while relay
        .metric(r#"relay_requests_total{upstream="tmdb"}"#)
        .await
        < CLIENTS
    {
        tokio::task::yield_now().await;
    }
    gate.add_permits(100);

    for ask in asks {
        assert_eq!(ask.await.unwrap().status, 200, "every client answered");
    }
    assert_eq!(
        setup.tmdb.calls(),
        1,
        "one upstream call for {CLIENTS} misses"
    );
}

#[tokio::test]
async fn an_empty_budget_still_answers_what_is_stored() {
    let setup = Setup::new(Options {
        tmdb_rate: 0.0001,
        tmdb_burst: 1,
        ..Options::default()
    })
    .await;
    for id in [9200001, 9200002] {
        let path = format!("/3/movie/{id}");
        setup.tmdb.route(&path, 200, "tmdb-movie.json").await;
    }
    let relay = setup.relay(clock()).await;

    relay.get("/film/tmdb/9200001").await;
    let stored = relay.get("/film/tmdb/9200001").await;
    let refused = relay.get("/film/tmdb/9200002").await;

    assert_eq!(stored.status, 200);
    assert_eq!(refused.status, 503, "not stored");
    let wait: u64 = refused.header("retry-after").unwrap().parse().unwrap();
    assert!(
        (1..=10_000).contains(&wait),
        "Retry-After {wait} is the bucket's wait"
    );
    assert_eq!(setup.tmdb.calls(), 1, "neither reached the upstream");
}

#[tokio::test]
async fn a_path_that_is_not_the_relays_is_404_without_an_upstream_call() {
    let setup = Setup::new(Options::default()).await;
    let relay = setup.relay(clock()).await;

    for target in [
        "/tmdb/movie/1",
        "/tmdb/search/movie?query=a",
        "/tvdb/series/1/extended",
        "/film/tmdb/../account/1",
        "/film/tmdb/1%2F..%2Faccount",
        "/tmdb-show/slug/a",
    ] {
        let got = relay.get(target).await;
        assert_eq!(got.status, 404, "{target}");
        assert_eq!(got.body, r#"{"error":"unknown_path"}"#, "{target}");
    }
    let posted = send(common::client().post(relay.url("/film/tmdb/1"))).await;
    assert_eq!(posted.status, 405, "GET only");
    let seen = setup.tmdb.seen().len() + setup.tvdb.seen().len();
    assert_eq!(seen, 0, "nothing reached an upstream");
}

#[tokio::test]
async fn an_upstream_error_is_cached_briefly() {
    let setup = Setup::new(Options::default()).await;
    let broken = "/3/movie/9100500";
    setup.tmdb.route(broken, 500, "not-found.json").await;
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;

    for _ in 0..3 {
        assert_eq!(relay.get("/film/tmdb/9100404").await.status, 404, "missing");
    }
    assert_eq!(setup.tmdb.calls(), 1, "asked once");
    for _ in 0..3 {
        let got = relay.get("/film/tmdb/9100500").await;
        assert_eq!(got.status, 502, "a server error");
    }
    assert_eq!(setup.tmdb.calls(), 2, "asked once too");

    clock.advance(Duration::from_secs(301));
    relay.get("/film/tmdb/9100404").await;
    relay.get("/film/tmdb/9100500").await;
    assert_eq!(
        setup.tmdb.calls(),
        4,
        "asked again after the error lifetime"
    );
}

#[tokio::test]
async fn thetvdb_signs_in_once_and_again_when_refused() {
    let setup = Setup::new(Options::default()).await;
    common::tvdb_show(&setup.tvdb).await;
    let relay = setup.relay(clock()).await;

    assert_eq!(relay.get("/show/tvdb/81001").await.status, 200);
    assert_eq!(setup.tvdb.logins(), 1, "one sign-in for four calls");
    let login = &setup.tvdb.seen()[0];
    let sent: serde_json::Value = serde_json::from_str(&login.body).unwrap();
    assert_eq!(sent["apikey"], TVDB_KEY, "the relay's key");
    assert_eq!(sent["pin"], TVDB_PIN, "and PIN");

    setup.tvdb.revoke_token();
    let after = relay.get("/show/tvdb/81002").await;
    assert_eq!(after.status, 404, "a refused token is replaced");
    assert_eq!(setup.tvdb.logins(), 2, "by one more sign-in");
    let last = setup.tvdb.seen().pop().unwrap();
    assert_eq!(
        last.header("authorization"),
        Some("Bearer standin-token-2"),
        "with the new token"
    );
}

#[tokio::test]
async fn a_restart_keeps_the_rows() {
    let setup = Setup::new(Options::default()).await;
    let film = "/3/movie/9200001";
    setup.tmdb.route(film, 200, "tmdb-movie.json").await;
    let clock = clock();

    let first = setup.relay(clock.clone()).await;
    let before = first.get("/film/tmdb/9200001").await;
    drop(first);

    let second = setup.relay(clock).await;
    let after = second.get("/film/tmdb/9200001").await;

    assert_eq!(after.body, before.body, "the stored answer");
    assert_eq!(setup.tmdb.calls(), 1, "no upstream call after the restart");
}

#[tokio::test]
async fn about_lists_attribution_and_metrics_stay_private() {
    let setup = Setup::new(Options::default()).await;
    let relay = setup.relay(clock()).await;

    let about: serde_json::Value = serde_json::from_slice(&relay.get("/about").await.body).unwrap();
    assert_eq!(about["upstreams"][0]["name"], "tmdb", "sorted by name");
    assert_eq!(
        about["upstreams"][0]["attribution"],
        "This product uses the TMDB API but is not endorsed or certified by TMDB.",
        "TMDB's required notice"
    );
    assert_eq!(
        about["upstreams"][1]["terms"], "https://thetvdb.com/tos",
        "terms link"
    );

    assert_eq!(
        relay.get("/metrics").await.status,
        404,
        "not on the public listener"
    );
    assert_eq!(relay.get("/health").await.status, 200, "health is public");
    assert!(
        relay.metrics().await.contains("relay_requests_total"),
        "on the private one"
    );
}

/// Sum of the cache files' sizes, as the disk sees them.
fn disk_bytes(dir: &std::path::Path) -> u64 {
    std::fs::read_dir(dir.join("cache/entries"))
        .unwrap()
        .map(|item| item.unwrap().metadata().unwrap().len())
        .sum()
}

#[tokio::test]
async fn the_cache_stays_under_its_size_on_disk() {
    let setup = Setup::new(Options {
        cache_max_bytes: 8_192,
        ..Options::default()
    })
    .await;
    let relay = setup.relay(clock()).await;

    for n in 0..40 {
        let path = format!("/3/movie/{n}");
        setup.tmdb.route(&path, 200, "tmdb-movie.json").await;
        relay.get(&format!("/film/tmdb/{n}")).await;
    }

    assert_eq!(setup.tmdb.calls(), 40, "each one a miss");
    let on_disk = disk_bytes(&setup.dir.0);
    assert!(
        (1..=8_192).contains(&on_disk),
        "{on_disk} bytes on disk in an 8 KiB cache"
    );
    assert_eq!(
        relay.metric("relay_cache_bytes").await,
        on_disk,
        "the gauge counts what the disk holds"
    );
}

#[tokio::test]
async fn a_damaged_cache_directory_drops_the_bad_entries_and_starts() {
    let setup = Setup::new(Options::default()).await;
    let film = "/3/movie/9200001";
    setup.tmdb.route(film, 200, "tmdb-movie.json").await;
    let clock = clock();
    let first = setup.relay(clock.clone()).await;
    first.get("/film/tmdb/9200001").await;
    drop(first);

    let entries = setup.dir.0.join("cache/entries");
    let good: Vec<_> = std::fs::read_dir(&entries)
        .unwrap()
        .map(|item| item.unwrap().path())
        .collect();
    assert_eq!(good.len(), 1, "one entry stored");
    let header = format!(
        r#"{{"key":"/film/tmdb/2","tags":[],"asked_at":0,"expires_at":0,"size":{}}}"#,
        u64::MAX
    );
    std::fs::write(entries.join("00000000000000aa"), format!("{header}\nbody")).unwrap();
    let older = r#"{"key":"tmdb /movie/2 ","status":200,"content_type":null,"etag":null,"last_modified":null,"stored_at":0,"fresh_until":0,"size":4}"#;
    std::fs::write(entries.join("00000000000000ff"), format!("{older}\nbody")).unwrap();
    std::fs::write(entries.join("00000000000000bb"), b"not a header\n").unwrap();
    std::fs::write(entries.join("00000000000000cc"), b"").unwrap();
    std::fs::write(entries.join("00000000000000dd.tmp"), b"{\"key\":").unwrap();
    std::fs::create_dir(entries.join("a-directory")).unwrap();
    let whole = std::fs::read(&good[0]).unwrap();
    let truncated = entries.join("00000000000000ee");
    std::fs::write(&truncated, &whole[..whole.len() - 1]).unwrap();

    let second = setup.relay(clock).await;
    let got = second.get("/film/tmdb/9200001").await;

    assert_eq!(got.status, 200, "the relay started and answers");
    assert_eq!(setup.tmdb.calls(), 1, "from the good entry");
    for bad in [
        "00000000000000aa",
        "00000000000000bb",
        "00000000000000cc",
        "00000000000000dd.tmp",
        "00000000000000ff",
    ] {
        assert!(!entries.join(bad).exists(), "{bad} is dropped");
    }
    assert!(!truncated.exists(), "a truncated entry is dropped");
}

#[tokio::test]
async fn an_answer_past_the_body_limit_is_refused_and_not_stored() {
    let setup = Setup::new(Options {
        max_body_bytes: 64,
        ..Options::default()
    })
    .await;
    setup
        .tmdb
        .route("/3/movie/9200001", 200, "tmdb-movie.json")
        .await;
    let relay = setup.relay(clock()).await;

    let got = relay.get("/film/tmdb/9200001").await;

    assert_eq!(got.status, 502, "larger than 64 bytes");
    assert_eq!(relay.metric("relay_cache_bytes").await, 0, "nothing stored");
}

#[tokio::test]
async fn a_search_the_budget_refuses_keeps_its_share() {
    // 1 call a second, burst 4: the search share refills a quarter a second, burst 1.
    let setup = Setup::new(Options {
        tmdb_rate: 1.0,
        tmdb_burst: 4,
        ..Options::default()
    })
    .await;
    for n in 0..4 {
        setup
            .tmdb
            .route(&format!("/3/movie/{n}"), 200, "tmdb-movie.json")
            .await;
    }
    setup
        .tmdb
        .route("/3/search/movie", 200, "tmdb-search-movie.json")
        .await;
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;

    for n in 0..4 {
        relay.get(&format!("/film/tmdb/{n}")).await;
    }
    let refused = relay.get("/search/film?q=a").await;
    clock.advance(Duration::from_secs(1));
    let later = relay.get("/search/film?q=a").await;

    assert_eq!(refused.status, 503, "the budget is spent");
    assert_eq!(
        later.status, 200,
        "a second on, its share still holds the token"
    );
}

#[tokio::test]
async fn an_answer_too_large_is_remembered_briefly() {
    let setup = Setup::new(Options {
        max_body_bytes: 100,
        ..Options::default()
    })
    .await;
    setup.tmdb.route("/3/movie/1", 200, "tmdb-movie.json").await;
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;

    let mut statuses = Vec::new();
    for _ in 0..3 {
        statuses.push(relay.get("/film/tmdb/1").await.status);
    }
    let calls_at_first = setup.tmdb.calls();
    clock.advance(Duration::from_secs(60));
    let later = relay.get("/film/tmdb/1").await;

    assert_eq!(statuses, [502, 502, 502], "too large each time");
    assert_eq!(calls_at_first, 1, "repeats answered from memory");
    assert_eq!(later.body, r#"{"error":"too_large"}"#, "asked again");
    assert_eq!(setup.tmdb.calls(), 2, "a minute on, one call more");
}

#[tokio::test]
async fn a_sign_in_answer_too_long_is_refused_and_not_asked_again() {
    let setup = Setup::new(Options::default()).await;
    common::tvdb_show(&setup.tvdb).await;
    setup.tvdb.lengthen_sign_ins();
    let relay = setup.relay(clock()).await;
    for id in [1, 2] {
        assert_eq!(relay.get(&format!("/show/tvdb/{id}")).await.status, 502);
    }
    assert_eq!(setup.tvdb.logins(), 1);
}

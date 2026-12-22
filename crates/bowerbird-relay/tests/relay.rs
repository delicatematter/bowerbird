#![allow(clippy::unwrap_used, reason = "a failure should be loud")]
use crate::common;

use std::time::Duration;

use common::{
    Options, Setup, TMDB_KEY, TOKEN_PREFIX, TVDB_KEY, TVDB_PIN, clock, fixture_bytes, send,
};

const DAY: u64 = 86_400;

#[tokio::test]
async fn an_answer_passes_through_byte_for_byte() {
    let setup = Setup::new(Options::default()).await;
    setup
        .tmdb
        .route("/3/movie/9100001", 200, "movie.json")
        .await;
    let relay = setup.relay(clock()).await;

    let got = relay
        .get("/tmdb/movie/9100001?append_to_response=keywords")
        .await;

    assert_eq!(got.status, 200, "status");
    assert_eq!(got.body, fixture_bytes("movie.json").await, "body");
    assert_eq!(
        got.header("content-type"),
        Some("application/json;charset=utf-8"),
        "the upstream's content type"
    );
    assert_eq!(
        got.header("x-standin"),
        None,
        "other upstream headers stay behind"
    );
    assert_eq!(
        got.header("etag"),
        Some("\"movie.json-v1\""),
        "the upstream's validator passes"
    );
    assert_eq!(
        got.header("last-modified"),
        Some("Wed, 01 Dec 2027 00:00:00 GMT"),
        "and its date"
    );
    let seen = setup.tmdb.seen();
    assert_eq!(
        seen[0].target, "/3/movie/9100001?append_to_response=keywords",
        "no key in the address"
    );
    assert_eq!(
        seen[0].header("authorization"),
        Some(format!("Bearer {TMDB_KEY}").as_str()),
        "the relay's key in a header"
    );

    let missing = relay.get("/tmdb/movie/9100099").await;
    assert_eq!(missing.status, 404, "an upstream refusal keeps its status");
    assert_eq!(
        missing.body,
        fixture_bytes("not-found.json").await,
        "and its body"
    );
}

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
        .route("/3/movie/9100001", 200, "movie.json")
        .await;
    setup.tmdb.echo_route("/3/find/tt0000001").await;
    setup
        .tvdb
        .route("/v4/series/8100001", 200, "series.json")
        .await;
    let relay = setup.relay(clock()).await;
    let client = common::client();

    let answers = vec![
        send(
            client
                .get(relay.url("/tmdb/movie/9100001?api_key=client-own-key"))
                .header("authorization", "Bearer client-own-token")
                .header("cookie", "session=client-own-cookie"),
        )
        .await,
        // An upstream that repeats the address it was called with.
        relay
            .get("/tmdb/find/tt0000001?external_source=imdb_id")
            .await,
        relay.get("/tmdb/movie/9100002").await,
        // The bucket is empty now: a refusal.
        relay.get("/tmdb/movie/9100003").await,
        relay.get("/tmdb/account/1").await,
        relay.get("/tvdb/series/8100001").await,
        send(
            client
                .post(relay.url("/tvdb/login"))
                .body(r#"{"apikey":"client-own"}"#),
        )
        .await,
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
async fn a_cached_answer_makes_no_upstream_call() {
    let setup = Setup::new(Options::default()).await;
    setup
        .tmdb
        .route("/3/search/movie", 200, "search.json")
        .await;
    let relay = setup.relay(clock()).await;

    let first = relay
        .get("/tmdb/search/movie?query=example&year=2001")
        .await;
    let second = relay
        .get("/tmdb/search/movie?year=2001&api_key=another-client&query=example")
        .await;

    assert_eq!(setup.tmdb.calls(), 1, "one upstream call for both");
    assert_eq!(first.body, second.body, "the same answer");
    assert_eq!(
        second.header("cache-control"),
        Some("max-age=3600"),
        "the remaining lifetime, for the client's cache"
    );
    assert_eq!(
        relay
            .metric(r#"relay_cache_hits_total{upstream="tmdb"}"#)
            .await,
        1,
        "counted as a hit"
    );
}

#[tokio::test]
async fn an_expired_answer_is_revalidated() {
    let setup = Setup::new(Options::default()).await;
    setup
        .tmdb
        .route("/3/movie/9100001", 200, "movie.json")
        .await;
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;

    relay.get("/tmdb/movie/9100001").await;
    clock.advance(Duration::from_secs(3599));
    relay.get("/tmdb/movie/9100001").await;
    assert_eq!(setup.tmdb.calls(), 1, "fresh within the lifetime");

    clock.advance(Duration::from_secs(2));
    let got = relay.get("/tmdb/movie/9100001").await;

    let seen = setup.tmdb.seen();
    assert_eq!(seen.len(), 2, "asked once more after the lifetime");
    assert_eq!(
        seen[1].header("if-none-match"),
        Some("\"movie.json-v1\""),
        "with the stored validator"
    );
    assert_eq!(got.status, 200, "the client gets the full answer");
    assert_eq!(
        got.body,
        fixture_bytes("movie.json").await,
        "from the cache"
    );
    assert_eq!(
        got.header("cache-control"),
        Some("max-age=3600"),
        "fresh again"
    );
    assert_eq!(
        relay
            .metric(r#"relay_cache_revalidated_total{upstream="tmdb"}"#)
            .await,
        1,
        "counted as revalidated"
    );
}

#[tokio::test]
async fn tmdb_answers_are_never_kept_past_six_months() {
    let setup = Setup::new(Options {
        tmdb_lifetime_secs: 400 * DAY,
        tmdb_rate: 0.000_000_001,
        tmdb_burst: 1,
        ..Options::default()
    })
    .await;
    setup
        .tmdb
        .route("/3/movie/9100001", 200, "movie.json")
        .await;
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;

    let got = relay.get("/tmdb/movie/9100001").await;
    assert_eq!(
        got.header("cache-control"),
        Some(format!("max-age={}", 180 * DAY).as_str()),
        "config asked for 400 days; the terms allow 180"
    );

    clock.advance(Duration::from_secs(180 * DAY));
    let past = relay.get("/tmdb/movie/9100001").await;
    assert_eq!(
        past.status, 503,
        "the budget is empty and the old answer may not be served stale"
    );
    assert_eq!(setup.tmdb.calls(), 1, "no call: the budget is empty");

    relay.relay.sweep().await;
    assert_eq!(
        relay.metric("relay_cache_bytes").await,
        0,
        "and it is gone from disk"
    );
}

#[tokio::test]
async fn concurrent_misses_make_one_upstream_call() {
    const CLIENTS: u64 = 8;
    let setup = Setup::new(Options::default()).await;
    setup
        .tmdb
        .route("/3/movie/9100001", 200, "movie.json")
        .await;
    let relay = setup.relay(clock()).await;
    let gate = setup.tmdb.hold();

    let url = relay.url("/tmdb/movie/9100001");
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

    let movie = fixture_bytes("movie.json").await;
    for ask in asks {
        let got = ask.await.unwrap();
        assert_eq!(got.status, 200, "every client answered");
        assert_eq!(got.body, movie, "with the one answer");
    }
    assert_eq!(
        setup.tmdb.calls(),
        1,
        "one upstream call for {CLIENTS} misses"
    );
}

#[tokio::test]
async fn an_empty_budget_serves_stale_or_answers_503() {
    let setup = Setup::new(Options {
        tmdb_rate: 0.0001,
        tmdb_burst: 1,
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
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;

    relay.get("/tmdb/movie/9100001").await;
    clock.advance(Duration::from_secs(3601));

    let stale = relay.get("/tmdb/movie/9100001").await;
    assert_eq!(stale.status, 200, "stale is better than nothing");
    assert_eq!(
        stale.body,
        fixture_bytes("movie.json").await,
        "the old answer"
    );
    assert_eq!(
        stale.header("cache-control"),
        Some("max-age=0"),
        "marked stale"
    );

    let refused = relay.get("/tmdb/movie/9100002").await;
    assert_eq!(refused.status, 503, "nothing cached to fall back on");
    let wait: u64 = refused.header("retry-after").unwrap().parse().unwrap();
    assert!(
        (1..=10_000).contains(&wait),
        "Retry-After {wait} is the bucket's wait"
    );
    assert_eq!(setup.tmdb.calls(), 1, "neither reached the upstream");
}

#[tokio::test]
async fn a_path_off_the_allowlist_is_404_without_an_upstream_call() {
    let setup = Setup::new(Options::default()).await;
    let relay = setup.relay(clock()).await;

    for target in [
        "/tmdb/account/1",
        "/tmdb/movies",
        "/tmdb/movie/../account/1",
        "/tmdb/movie/%2e%2e/account/1",
        "/tmdb/movie/1%2F..%2Faccount",
        "/nothing/movie/1",
        "/tmdb",
    ] {
        assert_eq!(relay.get(target).await.status, 404, "{target}");
    }
    let posted = send(common::client().post(relay.url("/tmdb/movie/1"))).await;
    assert_eq!(posted.status, 405, "GET only");
    assert!(setup.tmdb.seen().is_empty(), "nothing reached the upstream");
}

#[tokio::test]
async fn an_upstream_error_is_cached_briefly() {
    let setup = Setup::new(Options::default()).await;
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;

    for _ in 0..3 {
        assert_eq!(
            relay.get("/tmdb/movie/9100404").await.status,
            404,
            "missing"
        );
    }
    assert_eq!(setup.tmdb.calls(), 1, "asked once");

    clock.advance(Duration::from_secs(301));
    relay.get("/tmdb/movie/9100404").await;
    assert_eq!(
        setup.tmdb.calls(),
        2,
        "asked again after the error lifetime"
    );
}

#[tokio::test]
async fn thetvdb_signs_in_once_and_again_when_refused() {
    let setup = Setup::new(Options::default()).await;
    setup
        .tvdb
        .route("/v4/series/8100001", 200, "series.json")
        .await;
    setup
        .tvdb
        .route("/v4/series/8100002", 200, "series.json")
        .await;
    setup.tvdb.route("/v4/search", 200, "search.json").await;
    let relay = setup.relay(clock()).await;

    let signed_in = send(
        common::client()
            .post(relay.url("/tvdb/login"))
            .body(r#"{"apikey":"anything"}"#),
    )
    .await;
    assert_eq!(signed_in.status, 200, "the client's sign-in is answered");
    assert_eq!(setup.tvdb.logins(), 0, "by the relay itself");

    let first = relay.get("/tvdb/series/8100001").await;
    relay.get("/tvdb/search?query=example").await;
    assert_eq!(
        first.body,
        fixture_bytes("series.json").await,
        "passed through"
    );
    assert_eq!(setup.tvdb.logins(), 1, "one sign-in for two calls");
    let login = &setup.tvdb.seen()[0];
    let sent: serde_json::Value = serde_json::from_str(&login.body).unwrap();
    assert_eq!(sent["apikey"], TVDB_KEY, "the relay's key");
    assert_eq!(sent["pin"], TVDB_PIN, "and PIN");

    setup.tvdb.revoke_token();
    let after = relay.get("/tvdb/series/8100002").await;
    assert_eq!(after.status, 200, "a refused token is replaced");
    assert_eq!(setup.tvdb.logins(), 2, "by one more sign-in");
    let last = setup.tvdb.seen().pop().unwrap();
    assert_eq!(
        last.header("authorization"),
        Some("Bearer standin-token-2"),
        "with the new token"
    );
}

#[tokio::test]
async fn a_restart_keeps_the_cache() {
    let setup = Setup::new(Options::default()).await;
    setup
        .tmdb
        .route("/3/movie/9100001", 200, "movie.json")
        .await;
    let clock = clock();

    let first = setup.relay(clock.clone()).await;
    first.get("/tmdb/movie/9100001").await;
    drop(first);

    let second = setup.relay(clock).await;
    let got = second.get("/tmdb/movie/9100001").await;

    assert_eq!(
        got.body,
        fixture_bytes("movie.json").await,
        "the stored answer"
    );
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

#[tokio::test]
async fn a_stale_answer_stands_in_for_a_week_at_most() {
    let setup = Setup::new(Options {
        tmdb_rate: 0.000_000_001,
        tmdb_burst: 1,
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
    clock.advance(Duration::from_secs(3600 + 7 * DAY - 1));
    assert_eq!(
        relay.get("/tmdb/movie/9100001").await.status,
        200,
        "stale within the week"
    );

    clock.advance(Duration::from_secs(1));
    assert_eq!(
        relay.get("/tmdb/movie/9100001").await.status,
        503,
        "too old to stand in"
    );
    assert_eq!(setup.tmdb.calls(), 1, "the budget stayed empty");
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
        cache_max_bytes: 16_384,
        ..Options::default()
    })
    .await;
    let relay = setup.relay(clock()).await;

    // Small error answers under long, client-chosen queries: the key, not the body, is the bulk.
    let padding = "x".repeat(900);
    for n in 0..20 {
        relay
            .get(&format!("/tmdb/search/movie?query={padding}{n}"))
            .await;
    }

    assert_eq!(setup.tmdb.calls(), 20, "each one a miss");
    let on_disk = disk_bytes(&setup.dir.0);
    assert!(
        on_disk <= 16_384,
        "{on_disk} bytes on disk past a 16 KiB cache"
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
    setup
        .tmdb
        .route("/3/movie/9100001", 200, "movie.json")
        .await;
    let clock = clock();
    let first = setup.relay(clock.clone()).await;
    first.get("/tmdb/movie/9100001").await;
    drop(first);

    let entries = setup.dir.0.join("cache/entries");
    let good: Vec<_> = std::fs::read_dir(&entries)
        .unwrap()
        .map(|item| item.unwrap().path())
        .collect();
    assert_eq!(good.len(), 1, "one entry stored");
    let header = format!(
        r#"{{"key":"tmdb /movie/2 ","status":200,"content_type":null,"etag":null,"last_modified":null,"stored_at":0,"fresh_until":0,"size":{}}}"#,
        u64::MAX
    );
    std::fs::write(entries.join("00000000000000aa"), format!("{header}\nbody")).unwrap();
    std::fs::write(entries.join("00000000000000bb"), b"not a header\n").unwrap();
    std::fs::write(entries.join("00000000000000cc"), b"").unwrap();
    std::fs::write(entries.join("00000000000000dd.tmp"), b"{\"key\":").unwrap();
    std::fs::create_dir(entries.join("a-directory")).unwrap();
    let whole = std::fs::read(&good[0]).unwrap();
    let truncated = entries.join("00000000000000ee");
    std::fs::write(&truncated, &whole[..whole.len() - 1]).unwrap();

    let second = setup.relay(clock).await;
    let got = second.get("/tmdb/movie/9100001").await;

    assert_eq!(got.status, 200, "the relay started and answers");
    assert_eq!(setup.tmdb.calls(), 1, "from the good entry");
    for bad in [
        "00000000000000aa",
        "00000000000000bb",
        "00000000000000cc",
        "00000000000000dd.tmp",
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
        .route("/3/movie/9100001", 200, "movie.json")
        .await;
    let relay = setup.relay(clock()).await;

    let got = relay.get("/tmdb/movie/9100001").await;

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
            .route(&format!("/3/movie/{n}"), 200, "movie.json")
            .await;
    }
    setup
        .tmdb
        .route("/3/search/movie", 200, "search.json")
        .await;
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;

    for n in 0..4 {
        relay.get(&format!("/tmdb/movie/{n}")).await;
    }
    let refused = relay.get("/tmdb/search/movie?query=a").await;
    clock.advance(Duration::from_secs(1));
    let later = relay.get("/tmdb/search/movie?query=a").await;

    assert_eq!(refused.status, 503, "the budget is spent");
    assert_eq!(
        later.status, 200,
        "a second on, its share still holds the token"
    );
}

#[tokio::test]
async fn an_answer_too_large_is_remembered_briefly() {
    // movie.json is about 300 bytes.
    let setup = Setup::new(Options {
        max_body_bytes: 100,
        ..Options::default()
    })
    .await;
    setup.tmdb.route("/3/movie/1", 200, "movie.json").await;
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;

    let mut statuses = Vec::new();
    for _ in 0..3 {
        statuses.push(relay.get("/tmdb/movie/1").await.status);
    }
    let calls_at_first = setup.tmdb.calls();
    clock.advance(Duration::from_secs(60));
    let later = relay.get("/tmdb/movie/1").await;

    assert_eq!(statuses, [502, 502, 502], "too large each time");
    assert_eq!(calls_at_first, 1, "repeats answered from memory");
    assert_eq!(later.body, r#"{"error":"too_large"}"#, "asked again");
    assert_eq!(setup.tmdb.calls(), 2, "a minute on, one call more");
}

#[tokio::test]
async fn a_path_or_query_too_long_is_refused_and_asks_no_upstream() {
    let setup = Setup::new(Options::default()).await;
    let relay = setup.relay(clock()).await;
    let long = "a".repeat(1024);
    for target in [
        format!("/tmdb/movie/{long}"),
        format!("/tmdb/search/movie?query={long}"),
    ] {
        let got = relay.get(&target).await;
        assert_eq!(got.status, 414);
        assert_eq!(&got.body[..], br#"{"error":"too_long"}"#);
    }
    assert_eq!(setup.tmdb.calls(), 0);
}

#[tokio::test]
async fn a_sign_in_answer_too_long_is_refused_and_not_asked_again() {
    let setup = Setup::new(Options::default()).await;
    common::tvdb_show(&setup.tvdb).await;
    setup.tvdb.lengthen_sign_ins();
    let relay = setup.relay(clock()).await;
    for id in [1, 2] {
        assert_eq!(relay.get(&format!("/tvdb/series/{id}")).await.status, 502);
    }
    assert_eq!(setup.tvdb.logins(), 1);
}

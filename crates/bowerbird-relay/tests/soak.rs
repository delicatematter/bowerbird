//! Abuse against stand-in upstreams. Each scenario checks that a bound holds and prints what
//! it cost: `cargo test --test soak -- --nocapture --test-threads 1`. `SOAK_LONG=1` makes every
//! scenario 20 times larger. Nothing here calls a real upstream, and the clock moves only by
//! hand: a budget refills only with time, so a frozen clock leaves exactly the bursts.

#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_relay::clock::Clock as _;
use common::{Options, Setup, TestRelay, clock, gzip_bytes, noise};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

/// Requests in flight at once.
const CONCURRENCY: usize = 32;

fn scale() -> usize {
    if std::env::var_os("SOAK_LONG").is_some() {
        20
    } else {
        1
    }
}

async fn start(setup: &Setup) -> TestRelay {
    setup.relay(clock()).await
}

/// Film ids `0..count`, each answering `tmdb-movie.json`.
async fn films(setup: &Setup, count: usize) {
    for n in 0..count {
        let path = format!("/3/movie/{n}");
        setup.tmdb.route(&path, 200, "tmdb-movie.json").await;
    }
}

/// Sends every target with at most `concurrency` in flight; counts the statuses.
async fn fire(
    relay: &TestRelay,
    requests: Vec<String>,
    concurrency: usize,
) -> BTreeMap<u16, usize> {
    let client = reqwest::Client::builder()
        .no_gzip()
        .user_agent(common::AGENT)
        .build()
        .unwrap();
    let gate = Arc::new(Semaphore::new(concurrency));
    let mut running = JoinSet::new();
    for target in requests {
        let request = client.get(relay.url(&target));
        let permit = gate.clone().acquire_owned().await.unwrap();
        running.spawn(async move {
            let status = common::send(request).await.status;
            drop(permit);
            status
        });
    }
    let mut statuses = BTreeMap::new();
    while let Some(status) = running.join_next().await {
        *statuses.entry(status.unwrap()).or_default() += 1;
    }
    statuses
}

struct Report {
    scenario: &'static str,
    requests: usize,
    upstream_calls: usize,
    bytes_sent: u64,
    statuses: BTreeMap<u16, usize>,
}

impl Report {
    async fn new(
        scenario: &'static str,
        relay: &TestRelay,
        upstream_calls: usize,
        statuses: BTreeMap<u16, usize>,
    ) -> Self {
        Self {
            scenario,
            requests: statuses.values().sum(),
            upstream_calls,
            bytes_sent: relay
                .metric(r#"relay_bytes_out_total{upstream="tmdb"}"#)
                .await
                + relay
                    .metric(r#"relay_bytes_out_total{upstream="tvdb"}"#)
                    .await,
            statuses,
        }
    }

    fn status(&self, code: u16) -> usize {
        self.statuses.get(&code).copied().unwrap_or(0)
    }

    fn print(&self) {
        let seen: Vec<String> = self
            .statuses
            .iter()
            .map(|(code, n)| format!("{n}× {code}"))
            .collect();
        println!(
            "| scenario | requests | upstream calls | bytes sent | clients saw |\n| --- | --- | --- | --- | --- |\n| {} | {} | {} | {} | {} |",
            self.scenario,
            self.requests,
            self.upstream_calls,
            self.bytes_sent,
            seen.join(", ")
        );
    }
}

#[tokio::test]
async fn a_search_flood_leaves_lookups_their_budget() {
    let flood = 500 * scale();
    let refreshes = 20;
    // 40 calls: a quarter, 10, for searches; the frozen clock refills nothing.
    let setup = Setup::new(Options {
        tmdb_rate: 0.000_001,
        tmdb_burst: 40,
        ..Options::default()
    })
    .await;
    films(&setup, refreshes).await;
    setup
        .tmdb
        .route("/3/search/movie", 200, "tmdb-search-movie.json")
        .await;
    let relay = start(&setup).await;

    // A random query misses the cache every time.
    let searches = (0..flood).map(|i| format!("/search/film?q=r{i}")).collect();
    let flooded = fire(&relay, searches, CONCURRENCY).await;
    let lookups = (0..refreshes).map(|i| format!("/film/tmdb/{i}")).collect();
    let refreshed = fire(&relay, lookups, CONCURRENCY).await;
    let mut statuses = flooded.clone();
    for (code, n) in &refreshed {
        *statuses.entry(*code).or_default() += n;
    }
    let report = Report::new("search flood", &relay, setup.tmdb.calls(), statuses).await;
    report.print();

    assert_eq!(flooded.get(&200), Some(&10), "the search share");
    assert_eq!(flooded.get(&503), Some(&(flood - 10)), "the rest refused");
    assert_eq!(
        refreshed.get(&200),
        Some(&refreshes),
        "every lookup answered"
    );
}

#[tokio::test]
async fn many_clients_stop_at_the_upstream_budget() {
    let clients = 50 * scale();
    let setup = Setup::new(Options {
        tmdb_rate: 0.000_001,
        tmdb_burst: 20,
        ..Options::default()
    })
    .await;
    films(&setup, clients * 10).await;
    let relay = start(&setup).await;

    let requests = (0..clients * 10)
        .map(|i| format!("/film/tmdb/{i}"))
        .collect();
    let statuses = fire(&relay, requests, CONCURRENCY).await;
    let report = Report::new(
        "many clients, distinct lookups",
        &relay,
        setup.tmdb.calls(),
        statuses,
    )
    .await;
    report.print();

    assert_eq!(report.upstream_calls, 20, "the upstream budget's burst");
    assert_eq!(report.status(200), 20, "answered");
    assert_eq!(report.status(503), clients * 10 - 20, "budget spent");
}

#[tokio::test]
async fn varying_the_query_does_not_bust_the_cache() {
    let n = 200 * scale();
    let setup = Setup::new(Options {
        tmdb_rate: 0.000_001,
        tmdb_burst: 20,
        ..Options::default()
    })
    .await;
    setup
        .tmdb
        .route("/3/search/movie", 200, "tmdb-search-movie.json")
        .await;
    let relay = start(&setup).await;

    // Spellings of one question: one row.
    let spellings = ["q=same", "%71=Same", "q=+s%61me&"];
    let requests = (0..n)
        .map(|i| {
            let query = spellings[i % spellings.len()];
            format!("/search/film?{query}")
        })
        .collect();
    let keys = fire(&relay, requests, CONCURRENCY).await;
    let keys = Report::new("query: spellings", &relay, setup.tmdb.calls(), keys).await;
    keys.print();
    assert_eq!(keys.status(200), n, "all answered");
    assert_eq!(keys.upstream_calls, 1, "from one row");

    // Parameters off the allowlist: refused before the cache.
    let requests = (0..n)
        .map(|i| format!("/search/film?q=same&junk{i}=1"))
        .collect();
    let junk = fire(&relay, requests, CONCURRENCY).await;
    let junk = Report::new("query: unknown names", &relay, setup.tmdb.calls(), junk).await;
    junk.print();
    assert_eq!(junk.status(404), n, "refused");
    assert_eq!(junk.upstream_calls, 1, "no call");

    // Allowed values, every one new: each a miss, so the search share decides: a quarter of
    // the burst of 20, one spent on the first row.
    let requests = (0..n).map(|i| format!("/search/film?q=q{i}")).collect();
    let fresh = fire(&relay, requests, CONCURRENCY).await;
    let fresh = Report::new("query: new values", &relay, setup.tmdb.calls(), fresh).await;
    fresh.print();
    assert_eq!(fresh.upstream_calls, 5, "the search share of the burst");
    assert_eq!(fresh.status(200), 4, "answered");
    assert_eq!(fresh.status(503), n - 4, "search share spent");
}

#[tokio::test]
async fn oversized_answers_are_refused_within_the_budget() {
    let n = 100 * scale();
    let setup = Setup::new(Options {
        max_body_bytes: 64 << 10,
        tmdb_rate: 0.000_001,
        tmdb_burst: 20,
        ..Options::default()
    })
    .await;
    setup
        .tmdb
        // Unpacks to exactly the cap, so the relay's own check of the unpacked size passes it,
        // and only the upstream-side checks of the packed bytes can refuse it.
        .labelled_gzip_route("/3/movie/1", gzip_bytes(&noise(64 << 10)))
        .await;
    let relay = start(&setup).await;

    let requests = vec!["/film/tmdb/1".to_owned(); n];
    let statuses = fire(&relay, requests, CONCURRENCY).await;
    let report = Report::new("oversized answers", &relay, setup.tmdb.calls(), statuses).await;
    report.print();

    assert_eq!(report.bytes_sent, 0, "nothing of it reaches a client");
    assert_eq!(
        report.status(502) + report.status(503),
        n,
        "too large, then budget spent"
    );
}

#[tokio::test]
async fn a_show_costs_one_set_of_calls_then_none() {
    let asks = 200 * scale();
    let setup = Setup::new(Options::default()).await;
    common::tvdb_show(&setup.tvdb).await;
    let relay = start(&setup).await;

    let first = fire(
        &relay,
        vec!["/show/tvdb/81001".to_owned(); asks],
        CONCURRENCY,
    )
    .await;
    let calls = setup.tvdb.calls();
    let second = fire(
        &relay,
        vec!["/show/tvdb/81001".to_owned(); asks],
        CONCURRENCY,
    )
    .await;
    let mut statuses = first;
    for (code, n) in second {
        *statuses.entry(code).or_default() += n;
    }
    let report = Report::new("one show, many asks", &relay, setup.tvdb.calls(), statuses).await;
    report.print();

    assert_eq!(calls, 4, "record, two aired pages, one other order");
    assert_eq!(report.upstream_calls, 4, "then the cache");
    assert_eq!(report.status(200), 2 * asks, "every ask answered");
}

#[tokio::test]
async fn a_show_search_flood_draws_on_the_search_share() {
    let flood = 500 * scale();
    let setup = Setup::new(Options::default()).await;
    common::tvdb_show(&setup.tvdb).await;
    setup
        .tvdb
        .route("/v4/search", 200, "tvdb-search.json")
        .await;
    let relay = start(&setup).await;

    // TheTVDB's burst of 10 gives searches 2; the frozen clock refills nothing.
    let searches = (0..flood).map(|i| format!("/search/show?q=r{i}")).collect();
    let flooded = fire(&relay, searches, CONCURRENCY).await;
    let show = relay.get("/show/tvdb/81001").await;
    let report = Report::new(
        "show search flood",
        &relay,
        setup.tvdb.calls(),
        flooded.clone(),
    )
    .await;
    report.print();

    assert_eq!(flooded.get(&200), Some(&2), "the search share");
    assert_eq!(flooded.get(&503), Some(&(flood - 2)), "the rest refused");
    assert_eq!(show.status, 200, "a show still has the budget");
}

/// Show `id` with 10,000 episodes in 20 aired pages and 20 DVD pages: 41 calls.
async fn long_show(setup: &Setup, id: u64) {
    let show = format!("/v4/series/{id}");
    let series = serde_json::json!({"data": {"id": id, "name": "Daily Quiz",
        "seasons": [{"type": {"type": "official"}}, {"type": {"type": "dvd"}}]}});
    setup
        .tvdb
        .body_route(&format!("{show}/extended"), series.to_string().into_bytes())
        .await;
    for (order, path) in [("aired", "official/eng"), ("dvd", "dvd")] {
        for page in 0..20 {
            let episodes: Vec<serde_json::Value> = (0..500)
                .map(|i| {
                    let n = page * 500 + i;
                    serde_json::json!({"id": 9_000_000 + n, "seasonNumber": 1 + n / 250,
                        "number": 1 + n % 250, "name": format!("{order} {n}")})
                })
                .collect();
            let next = (page < 19).then(|| format!("{show}/episodes/{path}?page={}", page + 1));
            let body = serde_json::json!({"data": {"episodes": episodes}, "links": {"next": next}});
            setup
                .tvdb
                .body_route(
                    &format!("{show}/episodes/{path}?page={page}"),
                    body.to_string().into_bytes(),
                )
                .await;
        }
    }
}

fn merged(mut a: BTreeMap<u16, usize>, b: BTreeMap<u16, usize>) -> BTreeMap<u16, usize> {
    for (code, n) in b {
        *a.entry(code).or_default() += n;
    }
    a
}

#[tokio::test]
async fn a_long_show_waits_for_its_budget_and_is_built_once() {
    // TheTVDB's burst of 10 at 100 a second: the build waits under a second on the clock.
    let setup = Setup::new(Options::default()).await;
    long_show(&setup, 82000).await;
    let relay = start(&setup).await;

    let first = fire(&relay, vec!["/show/tvdb/82000".to_owned(); 2], 2).await;
    let calls = setup.tvdb.calls();
    let second = fire(&relay, vec!["/show/tvdb/82000".to_owned()], 1).await;
    let statuses = merged(first.clone(), second);
    let report = Report::new("10,000-episode show", &relay, setup.tvdb.calls(), statuses).await;
    report.print();

    assert_eq!(first.get(&200), Some(&2), "both asks answered");
    assert_eq!(calls, 41, "one build for both");
    assert_eq!(report.upstream_calls, 41, "then the cache");
}

#[tokio::test]
async fn a_long_build_leaves_lookups_their_budget() {
    let setup = Setup::new(Options::default()).await;
    long_show(&setup, 82000).await;
    let relay = start(&setup).await;

    let show = relay.get("/show/tvdb/82000").await;
    // At once, on the frozen clock: what the build left.
    let lookups = (1..=4).map(|n| format!("/show/tvdb/{n}")).collect();
    let looked = fire(&relay, lookups, 4).await;
    let statuses = merged(looked.clone(), [(show.status, 1)].into());
    let report = Report::new(
        "lookups after a long build",
        &relay,
        setup.tvdb.calls(),
        statuses,
    )
    .await;
    report.print();

    assert_eq!(show.status, 200);
    assert_eq!(looked.get(&503), None, "the build kept to its share");
}

#[tokio::test]
async fn a_build_that_cannot_end_in_time_is_refused_then_goes_on() {
    // 1 a second, half of it for builds: 41 calls take over a minute, a build gets 19 s
    // (30 s, less a second to answer and 10 s for a last call).
    let setup = Setup::new(Options {
        tvdb_rate: 1.0,
        ..Options::default()
    })
    .await;
    long_show(&setup, 82000).await;
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;

    let mut asks = vec![];
    loop {
        let began = clock.now();
        let got = relay.get("/show/tvdb/82000").await;
        let took = clock.now().saturating_sub(began);
        assert!(took <= Duration::from_secs(19), "{took:?}");
        asks.push(got.status);
        if got.status == 200 || asks.len() == 10 {
            break;
        }
        assert_eq!(got.status, 503);
        assert_eq!(got.body, r#"{"error":"unfinished"}"#);
        assert!(got.header("retry-after").is_some(), "says when");
    }
    let statuses = asks.iter().fold(BTreeMap::new(), |mut all, &code| {
        *all.entry(code).or_default() += 1;
        all
    });
    let report = Report::new(
        "a build past its time, asked again",
        &relay,
        setup.tvdb.calls(),
        statuses,
    )
    .await;
    report.print();

    assert!(asks.len() > 1, "the first ask could not end");
    assert_eq!(asks.last(), Some(&200), "asked again, it went on");
    assert_eq!(report.upstream_calls, 41, "no page fetched twice");
}

#[tokio::test]
async fn long_builds_at_once_take_turns_and_keep_their_pages() {
    // 13 a second, half of it for builds: one show takes about 5 s, four about 22 s, past the
    // 19 s each may take. Taking turns, three end in time.
    let setup = Setup::new(Options {
        tvdb_rate: 13.0,
        ..Options::default()
    })
    .await;
    let shows: Vec<String> = (82000..82004)
        .map(|id| format!("/show/tvdb/{id}"))
        .collect();
    for id in 82000..82004 {
        long_show(&setup, id).await;
    }
    let relay = start(&setup).await;

    let first = fire(&relay, shows.clone(), 4).await;
    let again = fire(&relay, shows, 4).await;
    let report = Report::new(
        "four long shows at once, then again",
        &relay,
        setup.tvdb.calls(),
        merged(first.clone(), again.clone()),
    )
    .await;
    report.print();

    assert_eq!(first.get(&200), Some(&3), "three in turn");
    assert_eq!(again.get(&200), Some(&4), "the fourth went on");
    assert_eq!(report.upstream_calls, 4 * 41, "no page fetched twice");
}

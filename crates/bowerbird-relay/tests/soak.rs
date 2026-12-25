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
use common::{Options, Setup, TestRelay, clock, fixture_bytes, gzip_bytes};
use tokio::io::AsyncWriteExt as _;
use tokio::net::{TcpSocket, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

const UNSENT: &str = "relay_unsent_bytes";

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

/// Movie ids `0..count`, each answering `movie.json`.
async fn movies(setup: &Setup, count: usize) {
    for n in 0..count {
        setup
            .tmdb
            .route(&format!("/3/movie/{n}"), 200, "movie.json")
            .await;
    }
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
    fire_with(
        relay,
        requests,
        concurrency,
        reqwest::header::HeaderMap::new(),
    )
    .await
}

async fn fire_with(
    relay: &TestRelay,
    requests: Vec<String>,
    concurrency: usize,
    headers: reqwest::header::HeaderMap,
) -> BTreeMap<u16, usize> {
    let client = reqwest::Client::builder()
        .no_gzip()
        .user_agent(common::AGENT)
        .default_headers(headers)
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
async fn an_unfinished_head_is_closed_at_its_deadline() {
    let heads = 20;
    let setup = Setup::new(Options::default()).await;
    let relay = start(&setup).await;

    let mut held = Vec::new();
    for _ in 0..heads {
        let mut sender = TcpStream::connect(relay.addr).await.unwrap();
        sender
            .write_all(b"GET /tmdb/movie/2 HTTP/1.1\r\nuser-agent: bowerbird/1.0.0\r\nho")
            .await
            .unwrap();
        held.push(sender);
    }
    // Connections are accepted in order, so an answer on a later one means every head above is
    // being read, its deadline set.
    let barrier = fire(&relay, vec![("/health".to_owned())], 1).await;
    assert_eq!(barrier.get(&200), Some(&1), "the barrier");
    // Paused time moves only by `advance`, as long as this task never waits: left to move on
    // its own when all tasks wait, it could pass a later deadline before the kernel delivers
    // a close.
    tokio::time::pause();
    let closed_after = |seconds: u64, held: &mut Vec<TcpStream>| {
        let mut count = 0;
        for sender in held.iter_mut() {
            count += usize::from(is_closed(sender));
        }
        println!("| unfinished heads | {heads} | {count} closed after {seconds} s |");
        count
    };
    advance_by(Duration::from_secs(9)).await;
    let early = closed_after(9, &mut held);
    advance_by(Duration::from_secs(2)).await;
    // A close is the kernel's to deliver: wait for it in real time, bounded.
    let since = std::time::Instant::now();
    let mut late = closed_after(11, &mut held);
    while late < heads && since.elapsed() < std::time::Duration::from_secs(10) {
        tokio::task::yield_now().await;
        late = held.iter_mut().map(|s| usize::from(is_closed(s))).sum();
    }

    assert_eq!(early, 0, "none before the 10 s deadline");
    assert_eq!(late, heads, "every one after it");
}

/// Moves paused time in steps, yielding between them, so each step's timers run.
async fn advance_by(total: Duration) {
    for _ in 0..total.as_secs() {
        tokio::time::advance(Duration::from_secs(1)).await;
        for _ in 0..100 {
            tokio::task::yield_now().await;
        }
    }
}

/// Without waiting: whether the relay has closed this connection. Reads past anything it sent.
fn is_closed(stream: &mut TcpStream) -> bool {
    let mut buffer = [0u8; 1024];
    loop {
        match stream.try_read(&mut buffer) {
            Ok(0) => return true,
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return false,
            Err(_) => return true,
        }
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
    movies(&setup, refreshes).await;
    setup
        .tmdb
        .route("/3/search/movie", 200, "search.json")
        .await;
    let relay = start(&setup).await;

    // A random query misses the cache every time.
    let searches = (0..flood)
        .map(|i| format!("/tmdb/search/movie?query=r{i}"))
        .collect();
    let flooded = fire(&relay, searches, CONCURRENCY).await;
    let lookups = (0..refreshes).map(|i| format!("/tmdb/movie/{i}")).collect();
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
    movies(&setup, clients * 10).await;
    let relay = start(&setup).await;

    let requests = (0..clients * 10)
        .map(|i| format!("/tmdb/movie/{i}"))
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

/// Bytes gzip cannot shrink, from a fixed xorshift seed.
fn noise(len: usize) -> Vec<u8> {
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_le_bytes()[0]
        })
        .collect()
}

#[tokio::test]
async fn slow_readers_hold_memory_up_to_the_bound_and_are_cut() {
    // max_body_bytes of 5 MiB: a bound of 64 × 5 MiB, so 79 answers of 4 MB fit. Not scaled:
    // past the bound every reader is refused alike.
    let readers = 85;
    let setup = Setup::new(Options {
        max_body_bytes: 5 << 20,
        ..Options::default()
    })
    .await;
    let big = gzip_bytes(&noise(4 << 20));
    let big_len = u64::try_from(big.len()).unwrap();
    setup.tmdb.labelled_gzip_route("/3/movie/1", big).await;
    setup.tmdb.route("/3/movie/2", 200, "movie.json").await;
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;
    let fit = (320 << 20) / big_len;

    let mut held = Vec::new();
    for _ in 0..readers {
        // Asks for 4 MB with a 4 KB window and never reads it.
        let socket = TcpSocket::new_v4().unwrap();
        socket.set_recv_buffer_size(4096).unwrap();
        let mut reader = socket.connect(relay.addr).await.unwrap();
        reader
            .write_all(
                b"GET /tmdb/movie/1 HTTP/1.1\r\nhost: relay\r\nuser-agent: bowerbird/1.0.0\r\naccept-encoding: gzip\r\n\r\n",
            )
            .await
            .unwrap();
        held.push(reader);
    }
    let refused = r#"relay_refusals_total{upstream="tmdb",reason="unread_answers"}"#;
    let over = u64::try_from(readers).unwrap() - fit;
    // Bounded, so a bug fails the asserts below instead of hanging.
    for _ in 0..100_000 {
        if relay.metric(UNSENT).await >= fit * big_len && relay.metric(refused).await >= over {
            break;
        }
        tokio::task::yield_now().await;
    }
    let unsent = relay.metric(UNSENT).await;
    let others = fire(
        &relay,
        vec!["/tmdb/movie/2".to_owned(), "/health".to_owned()],
        2,
    )
    .await;
    clock.advance(Duration::from_secs(30));
    relay.relay.cut_slow();
    let mut statuses = others.clone();
    statuses.insert(503, usize::try_from(relay.metric(refused).await).unwrap());
    statuses.insert(0, usize::try_from(fit).unwrap());
    let report = Report::new(
        "slow readers (0 = cut at the deadline)",
        &relay,
        setup.tmdb.calls(),
        statuses,
    )
    .await;
    report.print();

    assert_eq!(unsent, fit * big_len, "held unread up to the bound");
    assert_eq!(relay.metric(refused).await, over, "the rest refused 503");
    assert_eq!(others.get(&200), Some(&2), "small answers still fit");
    assert_eq!(relay.metric(UNSENT).await, 0, "freed at the deadline");
    drop(held);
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

    let requests = vec!["/tmdb/movie/1".to_owned(); n];
    // Gzip passes through untouched, so the upstream-side size checks are what refuse it, not
    // the relay's own gunzip for a client that cannot take gzip.
    let mut gzip = reqwest::header::HeaderMap::new();
    gzip.insert("accept-encoding", "gzip".parse().unwrap());
    let statuses = fire_with(&relay, requests, CONCURRENCY, gzip).await;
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
async fn the_egress_caps_hold_when_reached_mid_run() {
    let received = u64::try_from(fixture_bytes("tmdb-movie.json").await.len()).unwrap();
    let sent = {
        let setup = Setup::new(Options::default()).await;
        films(&setup, 1).await;
        let film = start(&setup).await.get("/film/tmdb/0").await;
        u64::try_from(film.body.len()).unwrap()
    };
    let k = scale();
    let soft = 10 * k;
    let n = u64::try_from(soft).unwrap();
    // A miss counts what it received and what it sent; a hit what it sent.
    let setup = Setup::new(Options {
        egress_soft: (received + sent) * n,
        egress_hard: (received + 2 * sent) * n,
        // The caps, not the budget, must be what stops it.
        tmdb_burst: 100_000,
        ..Options::default()
    })
    .await;
    films(&setup, 4 * soft).await;
    let relay = start(&setup).await;

    // One at a time, so the overshoot past a cap is exactly zero.
    let misses = (0..4 * soft).map(|i| format!("/film/tmdb/{i}")).collect();
    let first = fire(&relay, misses, 1).await;
    assert_eq!(first.get(&200), Some(&soft), "served up to the soft cap");
    assert_eq!(setup.tmdb.calls(), soft, "then no upstream call");

    let hits = (0..4 * soft)
        .map(|i| format!("/film/tmdb/{}", i % soft))
        .collect();
    let second = fire(&relay, hits, 1).await;
    assert_eq!(
        second.get(&200),
        Some(&soft),
        "cached answers up to the hard cap"
    );

    let all = (0..4 * soft).map(|i| format!("/film/tmdb/{i}")).collect();
    let third = fire(&relay, all, CONCURRENCY).await;
    assert_eq!(
        third.get(&503),
        Some(&(4 * soft)),
        "nothing past the hard cap"
    );

    let mut statuses = first;
    for (code, n) in second.into_iter().chain(third) {
        *statuses.entry(code).or_default() += n;
    }
    let report = Report::new("egress caps mid-run", &relay, setup.tmdb.calls(), statuses).await;
    report.print();
    assert_eq!(
        report.bytes_sent,
        sent * u64::try_from(2 * soft).unwrap(),
        "exactly the hard cap"
    );
}

#[tokio::test]
async fn the_daily_cap_counts_bytes_both_ways_and_lifts_at_midnight() {
    const BIG: usize = 1 << 20;
    let titles = 4 * scale();
    let setup = Setup::new(Options {
        // Two and a half misses: 1 MiB received and 1 MiB sent each.
        egress_daily_soft: 5 << 20,
        ..Options::default()
    })
    .await;
    let film = format!(
        r#"{{"id":1,"title":"Keeper","overview":"{}"}}"#,
        "x".repeat(BIG)
    );
    for i in 0..=titles {
        setup
            .tmdb
            .body_route(&format!("/3/movie/{i}"), film.clone().into_bytes())
            .await;
    }
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;

    let misses = (0..titles).map(|i| format!("/film/tmdb/{i}")).collect();
    let mut statuses = fire(&relay, misses, 1).await;
    let calls_today = setup.tmdb.calls();
    let in_force = relay
        .metric(r#"relay_egress_cap_in_force{cap="daily_soft"}"#)
        .await;
    let cached = relay.get("/film/tmdb/0").await;
    clock.advance(next_day(common::START));
    let tomorrow = relay.get(&format!("/film/tmdb/{titles}")).await;
    for got in [&cached, &tomorrow] {
        *statuses.entry(got.status).or_default() += 1;
    }
    let report = Report::new("daily cap", &relay, setup.tmdb.calls(), statuses).await;
    report.print();

    assert_eq!(calls_today, 3, "the third miss passes the cap");
    assert_eq!(report.status(503), titles - 3, "the rest wait for tomorrow");
    assert_eq!(in_force, 1, "/metrics names the cap");
    assert_eq!(cached.status, 200, "a stored film still answers");
    assert_eq!(tomorrow.status, 200, "a new day, a new allowance");
    assert_eq!(
        relay.metric("relay_day_egress_bytes").await,
        u64::try_from(film.len() + tomorrow.body.len()).unwrap(),
        "today's count starts from zero"
    );
}

fn next_day(now: Duration) -> Duration {
    Duration::from_secs(86_400 - now.as_secs() % 86_400)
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
    let lookups = (1..=4).map(|n| format!("/tvdb/series/{n}")).collect();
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

#[tokio::test]
async fn a_film_search_flood_draws_on_the_search_share() {
    let flood = 500 * scale();
    let setup = Setup::new(Options {
        tmdb_burst: 40,
        ..Options::default()
    })
    .await;
    setup
        .tmdb
        .route("/3/search/movie", 200, "tmdb-search-movie.json")
        .await;
    setup
        .tmdb
        .route("/3/movie/9200001", 200, "tmdb-movie.json")
        .await;
    let relay = start(&setup).await;

    // A burst of 40 gives searches 10; the frozen clock refills nothing.
    let searches = (0..flood).map(|i| format!("/search/film?q=r{i}")).collect();
    let flooded = fire(&relay, searches, CONCURRENCY).await;
    let film = relay.get("/film/tmdb/9200001").await;
    let report = Report::new(
        "film search flood",
        &relay,
        setup.tmdb.calls(),
        flooded.clone(),
    )
    .await;
    report.print();

    assert_eq!(flooded.get(&200), Some(&10), "the search share");
    assert_eq!(flooded.get(&503), Some(&(flood - 10)), "the rest refused");
    assert_eq!(film.status, 200, "a film still has the budget");
}

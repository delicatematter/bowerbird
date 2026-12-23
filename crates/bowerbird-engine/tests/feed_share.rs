//! Searches leave a Tracker's Feed the calls the day's polls still need, and a clean restart
//! keeps the day's count (#3151). Real Adapter Indexers and the real Rate limit against a
//! stand-in site, its clock an hour before the quota's reset.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::extract::State;
use axum::routing::get;
use bowerbird_core::id::{AdapterId, IndexerId};
use bowerbird_core::store::Store;
use bowerbird_core::{CallContext, Caller, PartState, Registry, date};
use bowerbird_engine::{Engine, Plugins, StoredFeedPaces};
use bowerbird_http::{HttpClient, RateLimitKey, RateLimitState, RateLimitStore};
use bowerbird_indexers::script::{ScriptHost, ScriptLimits};
use bowerbird_indexers::{Adapters, Indexers, StoredRateLimits, Tracker};
use common::{World, now};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::watch;

const DAY: i64 = 86_400;
/// 23:00:00 UTC: four Feed polls to go, one every 15 minutes.
const LAST_HOUR: i64 = 30_000 * DAY + 23 * 3600;
const PER_DAY: u32 = 120;

const ADAPTER: &str = r#"
fn feed_request(feed) { #{ url: url(feed.url, "latest") } }
fn search_request(search) { #{ url: url(search.url, "search") } }
fn parse(response) {
    #{ listings: json(response).map(|row| #{
        name: row.name, link: row.link, published_at: row.at }) }
}
"#;

#[derive(Clone, Default)]
struct Asked {
    feed: Arc<AtomicUsize>,
    searches: Arc<AtomicUsize>,
}

async fn site(asked: Asked) -> String {
    let app = Router::new()
        .route(
            "/latest",
            get(|State(asked): State<Asked>| async move {
                asked.feed.fetch_add(1, Ordering::SeqCst);
                "[]"
            }),
        )
        .route(
            "/search",
            get(|State(asked): State<Asked>| async move {
                asked.searches.fetch_add(1, Ordering::SeqCst);
                "[]"
            }),
        )
        .with_state(asked);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

/// One start of Bowerbird over `store`.
struct Started {
    engine: Engine,
    http: HttpClient,
    registry: Registry,
    _secrets: TempDir,
}

fn start(world: &World, url: &str, check_new_releases: bool) -> Started {
    let store: Store = world.store.clone();
    let tracker: Tracker = serde_json::from_value(json!({
        "adapter": "tracker",
        "url": url,
        "pages_per_search": 1, "check_new_releases": check_new_releases,
        "rate_limit": {"calls": "6000/m", "at_once": 100, "daily": format!("{PER_DAY}/d")},
    }))
    .unwrap();
    let adapter = serde_json::from_value(json!({"search": ["film"], "source": ADAPTER})).unwrap();
    let http = HttpClient::at_clock(Arc::new(|| LAST_HOUR)).unwrap();
    http.keep_rate_limits(Arc::new(StoredRateLimits::new(store.clone())));
    http.follow_feed_paces(Arc::new(StoredFeedPaces::new(store.clone())));
    let mut host = ScriptHost::new(ScriptLimits::default());
    bowerbird_indexers::register_host_functions(host.engine_mut());
    let (dir, secrets) = bowerbird_secrets::testing::secrets();
    let trackers = BTreeMap::from([(IndexerId::new("tracker"), tracker)]);
    let adapters = BTreeMap::from([(AdapterId::new("tracker"), adapter)]);
    let indexers = Arc::new(Indexers::new(
        watch::channel(Arc::new(trackers)).1,
        Adapters::new(watch::channel(Arc::new(adapters)).1),
        Arc::new(host),
        http.clone(),
        secrets,
        store,
        Arc::new(|| None),
    ));
    let plugins = Plugins {
        indexers: Arc::new(move || {
            (indexers.indexers().into_iter())
                .map(|(id, built)| (id, built as _))
                .collect()
        }),
        profiles: common::profiles(json!({"hd": {
            "levels": [{ "resolution": "any" }],
        }})),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins.clone());
    let registry = world.registry_with(&plugins.profiles, &engine);
    Started {
        engine,
        http,
        registry,
        _secrets: dir,
    }
}

impl Started {
    /// Calls made today, lost to a crash, and left.
    async fn quota(&self) -> (u32, u32, u32) {
        let key = RateLimitKey::Indexer(IndexerId::new("tracker"));
        let quota = self.http.quota(&key).await.unwrap();
        (quota.used, quota.reserved, quota.left())
    }

    async fn run(&self, rounds: i64) {
        for round in 0..rounds {
            self.engine.pace_at(now() + round * 60).await;
            self.engine.tick_at(now() + round * 60).await.unwrap();
        }
    }

    async fn want(&self, id: &str) -> Value {
        let caller = Caller::User(bowerbird_core::id::UserId::generate());
        let got = (self.registry)
            .call(CallContext { caller }, "want_get", json!({"want_id": id}))
            .await;
        got.unwrap()["want"].clone()
    }
}

/// The day's first `used` calls, made before the last hour.
async fn spent_before(world: &World, used: u32) {
    let state = RateLimitState {
        due_at: LAST_HOUR,
        paused_until: None,
        quota_day: LAST_HOUR / DAY,
        quota_used: used,
        quota_made: used,
    };
    let stored = StoredRateLimits::new(world.store.clone());
    let tracker = IndexerId::new("tracker");
    stored.save(&tracker, state).await.unwrap();
}

/// Eight calls left, four polls to go and more films wanted than calls: four searches go,
/// the other films wait for the reset, and all four polls are read.
#[tokio::test]
async fn searches_stop_with_exactly_the_feeds_share_left_and_the_next_poll_still_runs() {
    let world = World::new();
    let mut wants = Vec::new();
    for n in 0..10 {
        let film = format!("Birch Lane {n}");
        let missing = world.matched_film(&film, 2019, "hd", PartState::Missing, None);
        wants.push(missing.await.0.id);
    }
    spent_before(&world, PER_DAY - 8).await;
    let asked = Asked::default();
    let s = start(&world, &site(asked.clone()).await, true);

    s.run(12).await;
    assert_eq!(asked.searches.load(Ordering::SeqCst), 4);
    assert_eq!(s.quota().await, (PER_DAY - 4, 0, 4), "the Feed's share");
    let mut waiting = 0;
    for want in &wants {
        let want = s.want(want.as_str()).await;
        if want["last_attempt"] == Value::Null {
            assert_eq!(want["not_searched"], "quota_spent");
            assert_eq!(
                want["search_at"],
                date::timestamp((LAST_HOUR / DAY + 1) * DAY)
            );
            waiting += 1;
        }
    }
    assert_eq!(waiting, 6);

    for poll in 1..=4 {
        let polls = s.engine.follow(now() + poll * 900).await;
        assert_eq!((polls.read, polls.failed, polls.waiting), (1, 0, 0));
    }
    assert_eq!(asked.feed.load(Ordering::SeqCst), 4);
    assert_eq!(s.quota().await, (PER_DAY, 0, 0));
}

/// A Tracker whose Feed is not followed keeps nothing: its searches spend the whole quota.
#[tokio::test]
async fn searches_of_a_tracker_with_no_feed_spend_the_whole_quota() {
    let world = World::new();
    for n in 0..10 {
        let film = format!("Birch Lane {n}");
        let missing = world.matched_film(&film, 2019, "hd", PartState::Missing, None);
        missing.await;
    }
    spent_before(&world, PER_DAY - 8).await;
    let asked = Asked::default();
    let s = start(&world, &site(asked.clone()).await, false);
    s.run(12).await;
    assert_eq!(asked.searches.load(Ordering::SeqCst), 8);
    assert_eq!(s.quota().await, (PER_DAY, 0, 0));
}

/// A clean stop loses no call; a crash loses those counted ahead, and they stay lost.
#[tokio::test]
async fn a_clean_restart_keeps_the_count_and_a_crash_loses_the_calls_counted_ahead() {
    let world = World::new();
    let url = site(Asked::default()).await;
    let first = start(&world, &url, true);
    for poll in 0..3 {
        first.engine.follow(now() + poll * 900).await;
    }
    assert_eq!(first.quota().await, (3, 0, PER_DAY - 3));
    first.http.settle_rate_limits().await;

    let second = start(&world, &url, true);
    assert_eq!(second.quota().await, (3, 0, PER_DAY - 3), "a clean restart");
    second.engine.follow(now() + 2700).await;

    // Not settled: a crash.
    let third = start(&world, &url, true);
    assert_eq!(third.quota().await, (4, 5, PER_DAY - 9));
    third.http.settle_rate_limits().await;
    let fourth = start(&world, &url, true);
    assert_eq!(fourth.quota().await, (4, 5, PER_DAY - 9), "still lost");
}

/// A Want's next search asks each Tracker's Rate limit, which leaves the Feed its calls.
#[tokio::test]
async fn the_want_list_and_the_feeds_answer_while_the_writer_is_busy() {
    let world = World::new();
    let started = start(&world, &site(Asked::default()).await, true);
    let answers = async || {
        for name in ["want_list", "feed_list", "task_list"] {
            let context = CallContext {
                caller: Caller::User(bowerbird_core::id::UserId::generate()),
            };
            (started.registry.call(context, name, json!({})).await).unwrap();
        }
    };
    answers().await;
    let (entered, inside) = tokio::sync::oneshot::channel();
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let writer = tokio::spawn(world.store.call(move |_| {
        entered.send(()).unwrap();
        gate.recv().unwrap();
        Ok(())
    }));
    inside.await.unwrap();
    (tokio::time::timeout(std::time::Duration::from_secs(10), answers()).await)
        .expect("a page waits for no writer");
    release.send(()).unwrap();
    writer.await.unwrap().unwrap();
}

//! Searches wait per Tracker (#2940): a paced Tracker holds only its own line, and the
//! worker's round goes on while a search waits there. The paused tokio clock is the real
//! limiter's clock.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, WantId};
use bowerbird_core::plugin::{FeedPage, FetchedLink, IndexerProtocol, PageToken, SearchQuery};
use bowerbird_core::{Kind, OperationError, PartState, Release, Title};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_http::{HttpClient, RateLimit, RateLimitKey};
use common::World;
use futures::FutureExt;
use futures::future::BoxFuture;
use serde_json::json;
use tokio::task::JoinHandle;
use tokio::time::Instant;

const FILM: &str = "Birch.Lane.2019.1080p.WEB-DL-GRP";

/// A Tracker that finds [`FILM`] for "Birch Lane" and nothing else. Paced, each call first
/// takes its turn at the real limiter, one a minute with no burst past the first.
struct StandIn {
    id: &'static str,
    feed: Arc<FakeFeed>,
    paced: Option<HttpClient>,
    /// When each search went, and for which name and season.
    calls: Mutex<Vec<(Instant, String, Option<u32>)>>,
    refused: Mutex<Vec<String>>,
}

impl StandIn {
    fn new(id: &'static str, paced: bool, feed: Arc<FakeFeed>) -> Arc<Self> {
        let paced = paced.then(|| {
            let http = HttpClient::new().unwrap();
            let key = RateLimitKey::Indexer(IndexerId::new(id));
            http.set_rate_limit(&key, Some(RateLimit::per_minute(1, 1)));
            http
        });
        Arc::new(Self {
            id,
            feed,
            paced,
            calls: Mutex::default(),
            refused: Mutex::default(),
        })
    }

    fn calls(&self) -> Vec<(Instant, String, Option<u32>)> {
        self.calls.lock().unwrap().clone()
    }

    fn calls_for(&self, name: &str) -> usize {
        self.calls().iter().filter(|(_, of, _)| of == name).count()
    }
}

impl IndexerProtocol for StandIn {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        async move {
            if let Some(http) = &self.paced {
                let key = RateLimitKey::Indexer(IndexerId::new(self.id));
                if let Err(error) = http.turn(&key).await {
                    self.refused.lock().unwrap().push(error.to_string());
                    let kind = bowerbird_core::ErrorKind::Unavailable;
                    return Err(OperationError::new(kind, error.to_string()));
                }
            }
            let call = (Instant::now(), query.name.clone(), query.season);
            self.calls.lock().unwrap().push(call);
            Ok(if query.name == "Birch Lane" {
                vec![common::release_from(self.id, FILM)]
            } else {
                Vec::new()
            })
        }
        .boxed()
    }

    fn search_terms<'a>(&'a self, query: &'a SearchQuery) -> BoxFuture<'a, Option<String>> {
        self.feed.search_terms(query)
    }

    fn has_feed(&self) -> bool {
        self.feed.has_feed
    }

    fn priority(&self) -> Option<u32> {
        None
    }

    fn used_for(&self, title: &Title) -> bool {
        self.feed.used_for(title)
    }

    fn points(&self, kind: Kind) -> i64 {
        self.feed.points(kind)
    }

    fn feed_page<'a>(
        &'a self,
        next: Option<&'a PageToken>,
    ) -> BoxFuture<'a, Result<FeedPage, OperationError>> {
        self.feed.feed_page(next)
    }

    fn fetch_link<'a>(
        &'a self,
        release: &'a Release,
    ) -> BoxFuture<'a, Result<FetchedLink, OperationError>> {
        self.feed.fetch_link(release)
    }
}

struct Lib {
    world: World,
    paced: Arc<StandIn>,
    quick: [Arc<StandIn>; 2],
    engine: Engine,
}

impl Lib {
    /// One paced Tracker and two unpaced; the second unpaced one has a Feed.
    fn new() -> Self {
        let world = World::new();
        let paced = StandIn::new("paced", true, FakeFeed::new(false));
        let quick = [
            StandIn::new("quick", false, FakeFeed::new(false)),
            StandIn::new("quick-feed", false, FakeFeed::new(true)),
        ];
        let plugins = Plugins {
            profiles: common::profiles(json!({"hd": {
                "levels": [{"resolution": "any"}],
                "choose_after": "0s",
            }})),
            indexers: common::indexers(vec![
                ("paced", paced.clone()),
                ("quick", quick[0].clone()),
                ("quick-feed", quick[1].clone()),
            ]),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        Self {
            world,
            paced,
            quick,
            engine,
        }
    }

    /// "Tinker Comet" with `seasons` seasons of two missing episodes, searched: a Job each.
    async fn tinker_comet(&self, seasons: u32) {
        let episodes: Vec<(u32, u32)> = (1..=seasons).flat_map(|s| [(s, 1), (s, 2)]).collect();
        let want = (self.world)
            .matched_show("Tinker Comet", 2012, "hd", &episodes, None)
            .await;
        let jobs = self.engine.search(want.id).await.unwrap();
        assert_eq!(
            jobs.len(),
            usize::try_from(seasons).unwrap(),
            "a Job a season"
        );
    }

    async fn birch_lane(&self) -> WantId {
        let missing = PartState::Missing;
        let (want, _) = (self.world)
            .matched_film("Birch Lane", 2019, "hd", missing, None)
            .await;
        want.id
    }

    /// Waits until [`FILM`] went to the client, and answers when.
    async fn chosen(&self) -> Instant {
        let chosen = async {
            let mut every = tokio::time::interval(Duration::from_millis(100));
            loop {
                every.tick().await;
                if self.world.client.added().len() == 1 {
                    return Instant::now();
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(30 * 60), chosen)
            .await
            .expect("Birch Lane is chosen")
    }

    /// Waits until no Job is at Search.
    async fn ended(&self) {
        let ended = async {
            let mut every = tokio::time::interval(Duration::from_secs(1));
            loop {
                every.tick().await;
                let running: i64 = (self.world.store)
                    .call(|c| {
                        let sql = "SELECT count(*) FROM job
                                   WHERE json_extract(body, '$.state') = 'running'
                                       AND json_extract(body, '$.stage') = 'search'";
                        Ok(c.query_row(sql, [], |row| row.get(0))?)
                    })
                    .await
                    .unwrap();
                if running == 0 {
                    return;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(60 * 60), ended)
            .await
            .expect("every search ends");
    }
}

/// The worker's rounds, once a second, as `Engine::start` runs them.
fn work(engine: &Engine) -> JoinHandle<()> {
    let engine = engine.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(Duration::from_secs(1));
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            engine.round_at(common::now()).await.unwrap();
        }
    })
}

/// #2940: ten season searches of "Tinker Comet" wait on a Tracker
/// paced at one search a minute, and "Birch Lane" is queued behind them. Its searches at the
/// two unpaced Trackers answer at once. Its one search at the paced Tracker goes after at
/// most the Tinker Comet search holding the turn, not after all ten, and it is chosen as
/// soon as that search answers.
/// Mutations, each failing it: the round awaiting each search; `gather` asking its Trackers
/// in turn; no line, every search straight to the limiter.
#[tokio::test(start_paused = true)]
async fn tinker_comets_ten_seasons_at_a_paced_tracker_hold_no_other_titles_choice() {
    let lib = Lib::new();
    lib.tinker_comet(10).await;
    let birch_lane = lib.birch_lane().await;
    lib.engine.search(birch_lane).await.unwrap();
    let start = Instant::now();
    let worker = work(&lib.engine);
    let chosen = lib.chosen().await;
    for quick in &lib.quick {
        let asked = quick.calls();
        let birch = asked
            .iter()
            .find(|(_, name, _)| name == "Birch Lane")
            .unwrap();
        assert!(birch.0 - start < Duration::from_secs(5), "{asked:?}");
    }
    let paced = lib.paced.calls();
    let at = paced.iter().position(|(_, name, _)| name == "Birch Lane");
    assert!(at.is_some_and(|at| at <= 2), "{paced:?}");
    let answered = paced[at.unwrap()].0;
    assert!(chosen - answered < Duration::from_secs(2), "{paced:?}");
    lib.ended().await;
    worker.abort();
    assert_eq!(lib.paced.calls_for("Tinker Comet"), 10);
}

/// #2940: every search of 10 Tinker Comet seasons and 3 films, all asked at once, goes to
/// the paced Tracker one a minute: never two within a minute, and none refused for a queue
/// past the limiter's bound.
/// Mutation: no line, every search straight to the limiter: those past 5 minutes are refused.
#[tokio::test(start_paused = true)]
async fn the_paced_tracker_gets_one_search_a_minute_across_all_jobs() {
    let lib = Lib::new();
    lib.tinker_comet(10).await;
    for name in ["Amber Field", "Cedar Point", "Dune Road"] {
        let missing = PartState::Missing;
        let (want, _) = (lib.world)
            .matched_film(name, 2019, "hd", missing, None)
            .await;
        lib.engine.search(want.id).await.unwrap();
    }
    let worker = work(&lib.engine);
    lib.ended().await;
    worker.abort();

    assert_eq!(*lib.paced.refused.lock().unwrap(), Vec::<String>::new());
    let calls = lib.paced.calls();
    for film in ["Amber Field", "Cedar Point", "Dune Road"] {
        assert!(lib.paced.calls_for(film) > 0, "{calls:?}");
    }
    assert_eq!(lib.paced.calls_for("Tinker Comet"), 10, "{calls:?}");
    for pair in calls.windows(2) {
        let apart = pair[1].0 - pair[0].0;
        assert!(apart >= Duration::from_secs(60), "{calls:?}");
    }
}

/// #2940: while Tinker Comet's second season waits its minute at the paced Tracker, a
/// Feed poll brings Birch Lane, and the round chooses it at once.
/// Mutations, each failing it: the round awaiting each search; `gather` asking its Trackers
/// in turn.
#[tokio::test(start_paused = true)]
async fn a_feed_poll_is_chosen_while_a_search_waits_at_a_paced_tracker() {
    let lib = Lib::new();
    let start = Instant::now();
    lib.engine.follow(common::now()).await;
    lib.birch_lane().await;
    lib.tinker_comet(2).await;
    let worker = work(&lib.engine);
    let answered = async {
        let mut every = tokio::time::interval(Duration::from_millis(100));
        while lib.quick[0].calls_for("Tinker Comet") < 2 {
            every.tick().await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), answered)
        .await
        .expect("both seasons asked at once where unpaced");
    assert_eq!(lib.paced.calls_for("Tinker Comet"), 1, "the second waits");

    lib.quick[1]
        .feed
        .publish([common::release_from("quick-feed", FILM)]);
    let polls = lib.engine.follow(common::now()).await;
    assert_eq!((polls.feeds, polls.read), (1, 1));
    let chosen = lib.chosen().await;
    assert!(
        chosen - start < Duration::from_secs(60),
        "{:?}",
        chosen - start
    );
    assert_eq!(lib.paced.calls_for("Tinker Comet"), 1, "still waiting");
    assert_eq!(
        lib.paced.calls_for("Birch Lane"),
        0,
        "a Feed's find asks no Tracker"
    );
    worker.abort();
}

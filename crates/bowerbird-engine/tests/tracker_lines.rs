//! Searches wait per Tracker: a paced Tracker holds only its own line, and the
//! worker's round goes on while a search waits there. The paused tokio clock is the real
//! limiter's clock.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::ops::Deref;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, WantId};
use bowerbird_core::{ErrorKind, OperationError, PartState};
use bowerbird_engine::Engine;
use bowerbird_http::{HttpClient, RateLimit, RateLimitKey};
use common::{Answering, Rig, World, levels};
use futures::FutureExt;
use serde_json::json;
use tokio::task::JoinHandle;
use tokio::time::Instant;

const FILM: &str = "Birch.Lane.2019.1080p.WEB-DL-GRP";

/// When each search went, and for which name.
type Calls = Arc<Mutex<Vec<(Instant, String)>>>;

/// A Tracker that finds [`FILM`] for "Birch Lane" and nothing else. Paced, each call first
/// takes its turn at the real limiter, one a minute with no burst past the first.
struct StandIn {
    indexer: Arc<Answering>,
    calls: Calls,
    refused: Arc<Mutex<Vec<String>>>,
}

impl StandIn {
    fn new(id: &'static str, paced: bool, has_feed: bool) -> Self {
        let key = RateLimitKey::Indexer(IndexerId::new(id));
        let paced = paced.then(|| {
            let http = HttpClient::new().unwrap();
            http.set_rate_limit(&key, Some(RateLimit::per_minute(1, 1)));
            http
        });
        let (calls, refused) = (Calls::default(), Arc::<Mutex<Vec<String>>>::default());
        let (called, turned_away) = (Arc::clone(&calls), Arc::clone(&refused));
        let indexer = Answering::over(FakeFeed::new(has_feed), move |query| {
            let (http, key, name) = (paced.clone(), key.clone(), query.name.clone());
            let (called, turned_away) = (Arc::clone(&called), Arc::clone(&turned_away));
            async move {
                if let Some(http) = http
                    && let Err(error) = http.turn(&key).await
                {
                    turned_away.lock().unwrap().push(error.to_string());
                    let kind = ErrorKind::Unavailable;
                    return Err(OperationError::new(kind, error.to_string()));
                }
                let found = (name == "Birch Lane").then(|| common::release_from(id, FILM));
                called.lock().unwrap().push((Instant::now(), name));
                Ok(found.into_iter().collect())
            }
            .boxed()
        });
        Self {
            indexer,
            calls,
            refused,
        }
    }

    fn calls(&self) -> Vec<(Instant, String)> {
        self.calls.lock().unwrap().clone()
    }

    fn calls_for(&self, name: &str) -> usize {
        self.calls().iter().filter(|(_, of)| of == name).count()
    }
}

struct Lib {
    rig: Rig,
    paced: StandIn,
    quick: [StandIn; 2],
}

impl Deref for Lib {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Lib {
    /// One paced Tracker and two unpaced; the second unpaced one has a Feed.
    fn new() -> Self {
        let paced = StandIn::new("paced", true, false);
        let quick = [
            StandIn::new("quick", false, false),
            StandIn::new("quick-feed", false, true),
        ];
        let rig = Rig::with(World::new(), json!({ "hd": levels(&["any"]) }), |plugins| {
            plugins.indexers = common::indexers(vec![
                ("paced", paced.indexer.clone()),
                ("quick", quick[0].indexer.clone()),
                ("quick-feed", quick[1].indexer.clone()),
            ]);
        });
        Self { rig, paced, quick }
    }

    /// "Tinker Comet" with `seasons` seasons of two missing episodes, searched: a Job each.
    async fn tinker_comet(&self, seasons: u32) {
        let episodes: Vec<(u32, u32)> = (1..=seasons).flat_map(|s| [(s, 1), (s, 2)]).collect();
        let want = self
            .matched_show("Tinker Comet", 2012, "hd", &episodes, None)
            .await;
        let jobs = self.engine.search(want.id).await.unwrap();
        assert_eq!(
            jobs.len(),
            usize::try_from(seasons).unwrap(),
            "a job a season"
        );
    }

    async fn film(&self, name: &str) -> WantId {
        let missing = PartState::Missing;
        self.matched_film(name, 2019, "hd", missing, None)
            .await
            .0
            .id
    }

    /// Waits until [`FILM`] went to the client, and answers when.
    async fn chosen(&self) -> Instant {
        let chosen = async {
            let mut every = tokio::time::interval(Duration::from_millis(100));
            loop {
                every.tick().await;
                if self.client.added().len() == 1 {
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
                let running = "SELECT count(*) FROM job
                     WHERE json_extract(body, '$.state') = 'running'
                         AND json_extract(body, '$.stage') = 'search'";
                if self.count(running).await == 0 {
                    return;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(60 * 60), ended)
            .await
            .expect("every search ends");
    }
}

/// The worker's rounds, one each `seconds`; `Engine::start` runs one a second.
fn work(engine: &Engine, seconds: u64) -> JoinHandle<()> {
    let engine = engine.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(Duration::from_secs(seconds));
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            engine.round_at(common::now()).await.unwrap();
        }
    })
}

/// Four season searches of "Tinker Comet" wait on a Tracker
/// paced at one search a minute, and "Birch Lane" is queued behind them. Its searches at the
/// two unpaced Trackers answer at once. Its one search at the paced Tracker goes after at
/// most the Tinker Comet search holding the turn, not after all four, and it is chosen as
/// soon as that search answers.
#[tokio::test(start_paused = true)]
async fn tinker_comets_seasons_at_a_paced_tracker_hold_no_other_titles_choice() {
    let lib = Lib::new();
    lib.tinker_comet(4).await;
    let birch_lane = lib.film("Birch Lane").await;
    lib.engine.search(birch_lane).await.unwrap();
    let start = Instant::now();
    let worker = work(&lib.engine, 1);
    let chosen = lib.chosen().await;
    for quick in &lib.quick {
        let asked = quick.calls();
        let birch = asked.iter().find(|(_, name)| name == "Birch Lane").unwrap();
        assert!(birch.0 - start < Duration::from_secs(5), "{asked:?}");
    }
    let paced = lib.paced.calls();
    let at = paced.iter().position(|(_, name)| name == "Birch Lane");
    assert!(at.is_some_and(|at| at <= 2), "{paced:?}");
    let answered = paced[at.unwrap()].0;
    // A round chooses it, and the next one adds its link.
    assert!(chosen - answered < Duration::from_secs(3), "{paced:?}");
    lib.ended().await;
    worker.abort();
    assert_eq!(lib.paced.calls_for("Tinker Comet"), 4);
}

/// Every search of 10 Tinker Comet seasons and 3 films, all asked at once, goes to
/// the paced Tracker one a minute: never two within a minute, and none refused for a queue
/// past the limiter's bound.
#[tokio::test(start_paused = true)]
async fn the_paced_tracker_gets_one_search_a_minute_across_all_jobs() {
    let lib = Lib::new();
    lib.tinker_comet(10).await;
    for name in ["Amber Field", "Cedar Point", "Dune Road"] {
        let want = lib.film(name).await;
        lib.engine.search(want).await.unwrap();
    }
    // The limiter sets the pace, not the rounds.
    let worker = work(&lib.engine, 15);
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

/// While Tinker Comet's second season waits its minute at the paced Tracker, a
/// Feed poll brings Birch Lane, and the round chooses it at once.
#[tokio::test(start_paused = true)]
async fn a_feed_poll_is_chosen_while_a_search_waits_at_a_paced_tracker() {
    let lib = Lib::new();
    let start = Instant::now();
    lib.engine.follow(common::now()).await;
    lib.film("Birch Lane").await;
    lib.tinker_comet(2).await;
    let worker = work(&lib.engine, 1);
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
        .indexer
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
        "a feed's find asks no tracker"
    );
    worker.abort();
}

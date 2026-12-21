//! Following Feeds, searching and the backlog search, on a clock the tests move.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, TitleId, UserId, WantId};
use bowerbird_core::plugin::IndexerProtocol;
use bowerbird_core::{
    CallContext, Caller, ErrorKind, Event, OperationError, PartState, Release, RemoveWhen, Span,
    WantDetail,
};
use bowerbird_engine::{
    Engine, EngineSettings, Feed, Indexers, MissingSearch, Plugins, TrackerSettings,
};
use bowerbird_rules::Profiles;
use bowerbird_wants::want;
use common::{World, now};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

fn release(name: &str) -> Release {
    common::release_from("tracker", name)
}

struct Harness {
    world: World,
    indexer: Arc<FakeFeed>,
    engine: Engine,
}

impl std::ops::Deref for Harness {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

fn harness(indexer: Arc<FakeFeed>) -> Harness {
    harness_with(
        indexer,
        TrackerSettings {
            feed_max_pages: 3,
            ..TrackerSettings::default()
        },
    )
}

/// The backlog search off, so only a `missing_search` run searches again.
fn without_backlog_search(indexer: Arc<FakeFeed>) -> Harness {
    harness_with(
        indexer,
        TrackerSettings {
            backlog_search: Span::ZERO,
            ..TrackerSettings::default()
        },
    )
}

fn harness_with(indexer: Arc<FakeFeed>, indexer_settings: TrackerSettings) -> Harness {
    let mut world = World::new();
    world.indexer_settings = indexer_settings;
    let engine = engine(&world, &indexer);
    Harness {
        world,
        indexer,
        engine,
    }
}

/// A fresh Engine over the same store: a restart.
fn engine(world: &World, indexer: &Arc<FakeFeed>) -> Engine {
    engine_with(world, common::indexers(vec![("tracker", indexer.clone())]))
}

fn engine_with(world: &World, indexers: Arc<Indexers>) -> Engine {
    world.engine(world.settings(), plugins(world, indexers))
}

fn plugins(world: &World, indexers: Arc<Indexers>) -> Plugins {
    Plugins {
        indexers,
        profiles: profiles(),
        ..world.plugins()
    }
}

/// `hd`: any resolution, chosen at once.
fn profiles() -> Profiles {
    common::profiles(json!({"hd": {
        "levels": [{ "resolution": "any" }],
        "choose_after": "0s",
    }}))
}

impl Harness {
    /// Newest last in `names`, as they appear.
    fn publish(&self, names: &[impl AsRef<str>]) {
        self.indexer
            .publish(names.iter().map(|name| release(name.as_ref())));
    }

    /// A film Want, matched: one missing Part.
    async fn wanted(&self, name: &str, year: u16) -> WantId {
        let missing = PartState::Missing;
        let (want, _) = self.matched_film(name, year, "hd", missing, None).await;
        want.id
    }

    async fn run(&self, now: i64) {
        run(&self.engine, now).await;
    }

    async fn feed(&self) -> Feed {
        self.engine.feeds().await.unwrap().remove(0)
    }

    async fn jobs(&self) -> i64 {
        self.store
            .call(|c| Ok(c.query_row("SELECT count(*) FROM job", [], |r| r.get(0))?))
            .await
            .unwrap()
    }
}

/// Schedules and runs every Job as far as it goes at `now`.
async fn run(engine: &Engine, now: i64) {
    engine.pace_at(now).await;
    engine.tick_at(now).await.unwrap();
}

/// An Indexer removed from Config leaves the next scrape's gauges (#251): each scrape sets
/// them into a fresh recorder, as `/metrics` does.
#[tokio::test]
async fn a_removed_indexer_leaves_the_next_scrape() {
    let h = harness(FakeFeed::new(true));
    let configured: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(vec!["tracker", "gone"]));
    let (ids, indexer) = (Arc::clone(&configured), Arc::clone(&h.indexer));
    let indexers: Arc<Indexers> = Arc::new(move || {
        let ids = ids.lock().unwrap().clone();
        ids.into_iter()
            .map(|id| {
                let protocol: Arc<dyn IndexerProtocol> = indexer.clone();
                (IndexerId::new(id), protocol)
            })
            .collect::<BTreeMap<_, _>>()
    });
    let engine = engine_with(&h.world, indexers);
    let scrape = || async {
        let recorder = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
        let handle = recorder.handle();
        engine.set_gauges(Arc::new(recorder)).await.unwrap();
        handle.render()
    };

    let before = scrape().await;
    assert!(
        before.contains(r#"bowerbird_indexer_failing{indexer="gone"} 0"#),
        "{before}"
    );
    configured.lock().unwrap().retain(|id| *id != "gone");
    let after = scrape().await;
    assert!(
        after.contains(r#"bowerbird_indexer_failing{indexer="tracker"} 0"#),
        "{after}"
    );
    assert!(!after.contains(r#"indexer="gone""#), "{after}");
}

/// #742: a Job fetching shows in its Stage's oldest age; a Stage with none shows 0.
#[tokio::test]
async fn a_running_job_ages_in_its_stage() {
    let h = harness(FakeFeed::new(true));
    let start = now();
    h.engine.follow(start).await;
    h.wanted("Dune", 2021).await;
    h.run(start).await;
    h.publish(&["Dune.2021.1080p.WEB-DL-GROUP"]);
    h.engine.follow(start + 15 * MINUTE).await;
    h.engine.tick().await.unwrap();
    assert_eq!(h.client.added().len(), 1, "grabbed");

    let recorder = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
    let handle = recorder.handle();
    h.engine.set_gauges(Arc::new(recorder)).await.unwrap();
    let rendered = handle.render();
    let value = |series: &str| -> f64 {
        let line = rendered.lines().find(|l| l.starts_with(series)).unwrap();
        line.rsplit(' ').next().unwrap().parse().unwrap()
    };
    assert_eq!(value(r#"bowerbird_jobs_running{stage="fetch"}"#), 1.0);
    let age = value(r#"bowerbird_jobs_oldest_age_seconds{stage="fetch"}"#);
    assert!((0.0..60.0).contains(&age), "{rendered}");
    assert_eq!(
        value(r#"bowerbird_jobs_oldest_age_seconds{stage="place"}"#),
        0.0
    );
}

#[tokio::test]
async fn a_wanted_film_comes_from_the_feed_with_no_search() {
    let h = harness(FakeFeed::new(true));
    h.publish(&["Old.Film.2001.1080p.WEB-DL-X"]);
    let start = now();
    h.engine.follow(start).await;
    assert_eq!(h.feed().await.seen, 1, "the first poll reads the head");
    h.indexer.pages_read();

    h.wanted("Dune", 2021).await;
    h.run(start).await;
    assert_eq!(h.indexer.searches(), 1, "searched once, when wanted");

    h.publish(&[
        "Nobody.Asked.2020.1080p.WEB-DL-X",
        "Dune.2021.CAM-X",
        "Dune.2021.1080p.WEB-DL-GROUP",
    ]);
    h.engine.follow(start + 15 * MINUTE).await;
    let feed = h.feed().await;
    assert_eq!((feed.seen, feed.matched), (3, 1), "{feed:?}");
    h.engine.tick().await.unwrap();
    let added: Vec<String> = h.client.added().into_iter().map(|r| r.name).collect();
    assert_eq!(added, ["Dune.2021.1080p.WEB-DL-GROUP"]);
    assert_eq!(
        h.indexer.searches(),
        1,
        "the Feed's Releases were judged, not searched"
    );

    // The same Releases again, under a new head: none is judged twice.
    h.publish(&["Another.2019.1080p.WEB-DL-X"]);
    h.engine.follow(start + 30 * MINUTE).await;
    let feed = h.feed().await;
    assert_eq!((feed.seen, feed.matched), (1, 0));
    assert_eq!(h.jobs().await, 2, "the search and the Feed's Job");
}

/// #1297: what a Feed shows for a Title with an open Want and Decide turns down is kept,
/// so a comparison can judge it again; what it takes, and what names no wanted Title, is not.
#[tokio::test(start_paused = true)]
async fn a_feed_release_turned_down_for_a_wanted_title_is_kept() {
    let h = harness(FakeFeed::new(true));
    let start = now();
    h.engine.follow(start).await;
    let want = h.wanted("Dune", 2021).await;
    h.run(start).await;

    h.publish(&[
        "Nobody.Asked.2020.1080p.WEB-DL-X",
        "Dune.1984.1080p.WEB-DL-X",
        "Dune.2021.1080p.WEB-DL-GROUP",
    ]);
    h.engine.follow(start + 15 * MINUTE).await;
    let title_id = h
        .store
        .call(move |c| Ok(want::get(c, &want)?.title.id))
        .await
        .unwrap();
    let kept = h
        .store
        .call(move |c| bowerbird_core::store::feed_reject::for_title(c, &title_id))
        .await
        .unwrap();
    let names: Vec<&str> = kept.iter().map(|reject| reject.name.as_str()).collect();
    assert_eq!(names, ["Dune.1984.1080p.WEB-DL-X"]);
    assert_eq!(kept[0].indexer_id.as_str(), "tracker");
}

#[tokio::test]
async fn a_poll_pages_back_to_its_cursor_and_a_gap_opens_past_the_bound() {
    let h = harness(FakeFeed::new(true));
    let mut events = h.bus.subscribe();
    let names: Vec<String> = (0..500)
        .map(|n| format!("Filler.{n}.2020.720p-X"))
        .collect();
    let name = |n: usize| names[n].as_str();
    h.publish(&[name(0), name(1)]);
    let start = now();
    h.engine.follow(start).await;
    assert_eq!(
        h.indexer.pages_read(),
        [0],
        "a first poll has no Cursor to page to"
    );

    let batch: Vec<&str> = (2..17).map(name).collect();
    h.publish(&batch);
    h.engine.follow(start + 15 * MINUTE).await;
    assert_eq!(
        h.indexer.pages_read(),
        [0, 1],
        "15 new: back to the Cursor on page 2"
    );
    let feed = h.feed().await;
    assert_eq!((feed.seen, feed.gap_open), (15, false));

    let batch: Vec<&str> = (17..67).map(name).collect();
    h.publish(&batch);
    h.engine.follow(start + 30 * MINUTE).await;
    assert_eq!(h.indexer.pages_read(), [0, 1, 2], "stops at feed_max_pages");
    let feed = h.feed().await;
    assert_eq!((feed.seen, feed.gap_open), (30, true), "{feed:?}");
    let gap = std::iter::from_fn(|| events.try_recv().ok())
        .find(|logged| matches!(logged.event, Event::FeedGap { .. }));
    let Some(Event::FeedGap {
        indexer_id,
        pages,
        since,
    }) = gap.map(|l| l.event)
    else {
        panic!("no feed_gap Event");
    };
    assert_eq!((indexer_id.as_str(), pages), ("tracker", 3));
    assert!(since.is_some(), "the last complete poll");
}

#[tokio::test]
async fn without_a_feed_missing_parts_are_searched_daily() {
    let h = harness(FakeFeed::new(false));
    h.wanted("Dune", 2021).await;
    let start = now();
    h.run(start).await;
    assert_eq!(h.indexer.searches(), 1, "once when wanted");
    h.engine.follow(start).await;
    assert!(h.indexer.pages_read().is_empty(), "no Feed to poll");
    h.run(start + 23 * HOUR).await;
    assert_eq!(h.indexer.searches(), 1, "not again within the day");
    h.run(start + 24 * HOUR + MINUTE).await;
    assert_eq!(h.indexer.searches(), 2, "again after a day");
}

/// #2216: a `missing_search` run over 50 missing episodes in 12 seasons is 12 season
/// searches, one start a minute.
#[tokio::test(start_paused = true)]
async fn fifty_missing_episodes_in_twelve_seasons_are_a_search_a_season_a_minute_apart() {
    let mut world = World::new();
    world.indexer_settings = TrackerSettings {
        backlog_search: Span::ZERO,
        ..TrackerSettings::default()
    };
    let tracker = FakeFeed::new(false);
    let added = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (on, listed) = (Arc::clone(&added), tracker.clone());
    let indexers: Arc<Indexers> = Arc::new(move || {
        let mut all: BTreeMap<IndexerId, Arc<dyn IndexerProtocol>> = BTreeMap::new();
        if on.load(std::sync::atomic::Ordering::SeqCst) {
            all.insert(IndexerId::new("tracker"), listed.clone());
        }
        all
    });
    // The default spacing, not the World's one a second.
    let settings = EngineSettings {
        take_files_it_cannot_check: true,
        ..EngineSettings::default()
    };
    let engine = world.engine(settings, plugins(&world, indexers));
    let episodes: Vec<(u32, u32, &str)> = (1..=12u32)
        .flat_map(|season| {
            let count = if season <= 2 { 5 } else { 4 };
            (1..=count).map(move |number| (season, number, "2020-01-01"))
        })
        .collect();
    assert_eq!(episodes.len(), 50);
    let metadata = common::show(
        "Slow River",
        2216,
        bowerbird_core::plugin::ShowStatus::Ended,
        &episodes,
    );
    world.wanted_show(&metadata, "hd").await;
    let start = now();
    run(&engine, start).await;
    assert_eq!(
        engine.search_missing(start, false).await.unwrap(),
        MissingSearch::NoTracker
    );
    assert_eq!(tracker.searches(), 0, "no Tracker, no search");

    added.store(true, std::sync::atomic::Ordering::SeqCst);
    let ran = start + MINUTE;
    assert_eq!(
        engine.search_missing(ran, false).await.unwrap(),
        MissingSearch::Due { missing: 50 }
    );
    let mut each_minute = Vec::new();
    for minute in 0..14 {
        for half in [0, 30] {
            run(&engine, ran + minute * MINUTE + half).await;
        }
        each_minute.push(tracker.searches());
    }
    assert_eq!(
        each_minute,
        [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 12, 12],
        "a season each, one a minute"
    );
}

impl Harness {
    /// The `missing_search` run started at `since`, then ten minutes of the worker.
    async fn missing_search(&self, since: i64) -> MissingSearch {
        let searched = self.engine.search_missing(since, false).await.unwrap();
        for offset in (0..10 * MINUTE).step_by(30) {
            self.run(since + offset).await;
        }
        searched
    }
}

/// BEHAVIORS.md 3.1: without a Feed, the daily `missing_search` run searches each missing Part
/// once, one start a minute by default; between runs nothing does, with the backlog search off.
#[tokio::test(start_paused = true)]
async fn without_a_feed_each_missing_search_run_searches_every_missing_part_once() {
    let h = without_backlog_search(FakeFeed::new(false));
    h.wanted("Alien", 1979).await;
    h.wanted("Dune", 2021).await;
    let start = now();
    h.run(start).await;
    assert_eq!(h.indexer.searches(), 2, "each once when wanted");
    h.run(start + 2 * DAY).await;
    assert_eq!(
        h.indexer.searches(),
        2,
        "no backlog search, no run: no search"
    );

    let run = start + 2 * DAY + HOUR;
    assert_eq!(
        h.missing_search(run).await,
        MissingSearch::Due { missing: 2 }
    );
    assert_eq!(h.indexer.searches(), 4, "one search per missing Part");
    h.run(run + 23 * HOUR).await;
    assert_eq!(h.indexer.searches(), 4, "nothing until the next run");
    h.missing_search(run + DAY).await;
    assert_eq!(h.indexer.searches(), 6);
}

/// An Indexer whose Feed works is followed, not searched: the run does nothing.
#[tokio::test(start_paused = true)]
async fn with_a_working_feed_a_missing_search_run_searches_nothing() {
    let h = without_backlog_search(FakeFeed::new(true));
    h.wanted("Alien", 1979).await;
    let start = now();
    h.engine.follow(start).await;
    h.run(start).await;
    assert_eq!(h.indexer.searches(), 1, "once when wanted");
    assert_eq!(h.missing_search(start + DAY).await, MissingSearch::Fed);
    assert_eq!(h.indexer.searches(), 1);
}

/// #1436: a failed search counts for its Tracker; one that answers, even with nothing, does not.
#[tokio::test]
async fn a_failed_search_counts_for_its_tracker_only() {
    let recorder = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
    let counters = recorder.handle();
    let _recorder = metrics::set_default_local_recorder(&recorder);
    let world = World::new();
    let (good, down) = (FakeFeed::new(false), FakeFeed::new(false));
    *down.down.lock().unwrap() = true;
    let engine = engine_with(
        &world,
        common::indexers(vec![("good", good.clone()), ("down", down.clone())]),
    );
    let (want, _) = world
        .matched_film("Alien", 1979, "hd", PartState::Missing, None)
        .await;

    engine.search(want.id).await.unwrap();
    engine.tick().await.unwrap();

    assert_eq!((good.searches(), down.searches()), (1, 1));
    let scrape = counters.render();
    assert!(
        scrape.contains(r#"bowerbird_indexer_search_failures_total{indexer="down"} 1"#),
        "{scrape}"
    );
    assert!(
        !scrape.contains(r#"bowerbird_indexer_search_failures_total{indexer="good"}"#),
        "{scrape}"
    );
}

/// #1944: a failed poll shows its own counts, none, not the last good poll's.
#[tokio::test(start_paused = true)]
async fn a_failed_poll_shows_no_counts_from_the_poll_before() {
    let h = harness(FakeFeed::new(true));
    let start = now();
    h.engine.follow(start).await;
    h.wanted("Dune", 2021).await;
    h.run(start).await;
    h.publish(&[
        "Nobody.Asked.2020.1080p.WEB-DL-X",
        "Dune.2021.1080p.WEB-DL-GROUP",
    ]);
    h.engine.follow(start + 15 * MINUTE).await;
    let feed = h.feed().await;
    assert_eq!((feed.seen, feed.matched), (2, 1), "{feed:?}");

    h.publish(&["Another.2019.1080p.WEB-DL-X"]);
    *h.indexer.down.lock().unwrap() = true;
    h.engine.follow(start + 30 * MINUTE).await;
    let feed = h.feed().await;
    assert!(feed.error.is_some(), "the poll failed");
    assert_eq!((feed.seen, feed.matched), (0, 0), "{feed:?}");
}

/// A Feed whose last poll failed counts as no Feed: the run searches.
#[tokio::test(start_paused = true)]
async fn a_feed_whose_last_poll_failed_is_searched_by_the_missing_search_run() {
    let h = without_backlog_search(FakeFeed::new(true));
    h.wanted("Alien", 1979).await;
    let start = now();
    h.engine.follow(start).await;
    h.run(start).await;
    assert_eq!(h.indexer.searches(), 1, "once when wanted");
    *h.indexer.down.lock().unwrap() = true;
    h.engine.follow(start + HOUR).await;
    assert!(h.feed().await.error.is_some(), "the poll failed");
    *h.indexer.down.lock().unwrap() = false;

    let searched = h.missing_search(start + DAY).await;
    assert_eq!(searched, MissingSearch::Due { missing: 1 });
    assert_eq!(h.indexer.searches(), 2);
}

#[tokio::test]
async fn with_a_feed_the_backlog_search_goes_slowly_oldest_first() {
    let h = harness(FakeFeed::new(true));
    for (name, year) in [("Alien", 1979), ("Dune", 2021), ("Up", 2009)] {
        h.wanted(name, year).await;
    }
    let start = now();
    h.engine.follow(start).await;
    h.run(start).await;
    assert_eq!(h.indexer.searches(), 3, "each once, when wanted");

    // A day on: every Part is due for the backlog search, one per 15 minutes.
    let day = start + 24 * HOUR + MINUTE;
    for offset in (0..HOUR).step_by(30) {
        h.run(day + offset).await;
    }
    let searched = h.indexer.searches.lock().unwrap().clone();
    let backlogged: Vec<&str> = searched[3..].iter().map(|q| q.name.as_str()).collect();
    assert_eq!(
        backlogged,
        ["Alien", "Dune", "Up"],
        "oldest searched first, four an hour"
    );
    for offset in (HOUR..2 * HOUR).step_by(30) {
        h.run(day + offset).await;
    }
    assert_eq!(h.indexer.searches(), 6, "nothing more within its rest");
}

#[tokio::test]
async fn a_restart_after_a_long_gap_searches_everything_missing_soon_but_gradually() {
    let h = harness(FakeFeed::new(true));
    let names = ["Alien", "Arrival", "Dune", "Heat", "Up"];
    for name in names {
        h.wanted(name, 2000).await;
    }
    let start = now();
    h.run(start).await;
    assert_eq!(h.indexer.searches(), 5);
    h.publish(&["Head.2020.720p-X"]);
    h.engine.follow(start + MINUTE).await;

    // Down for a few hours while the Feed moved far past one poll's pages.
    let fillers: Vec<String> = (0..100)
        .map(|n| format!("Filler.{n}.2020.720p-X"))
        .collect();
    let fillers: Vec<&str> = fillers.iter().map(String::as_str).collect();
    h.publish(&fillers);
    let restarted = engine(&h.world, &h.indexer);
    let back = start + 5 * HOUR;
    restarted.follow(back).await;
    let feed = restarted.feeds().await.unwrap().remove(0);
    assert!(feed.gap_open, "{feed:?}");

    for offset in (0..10 * MINUTE).step_by(30) {
        run(&restarted, back + offset).await;
    }
    assert_eq!(
        h.indexer.searches(),
        10,
        "each again within ten minutes, one per two"
    );
    let searched = h.indexer.searches.lock().unwrap().clone();
    let times: Vec<&str> = searched[5..].iter().map(|q| q.name.as_str()).collect();
    assert_eq!(times, names, "oldest searched first");
}

/// #535: with no Indexer the worker starts no Job and marks no Part searched, so the
/// first Indexer saved searches every waiting Want at the start spacing, not the backlog search's.
#[tokio::test]
async fn wants_wait_for_the_first_indexer_then_are_searched_one_a_minute() {
    let h = harness(FakeFeed::new(true));
    let saved = Arc::new(Mutex::new(false));
    let (is_saved, indexer) = (Arc::clone(&saved), Arc::clone(&h.indexer));
    let indexers: Arc<Indexers> = Arc::new(move || {
        let protocol: Arc<dyn IndexerProtocol> = indexer.clone();
        let saved = *is_saved.lock().unwrap();
        saved
            .then(|| (IndexerId::new("tracker"), protocol))
            .into_iter()
            .collect()
    });
    let settings = EngineSettings {
        start_spacing_seconds: 60,
        ..h.settings()
    };
    let engine = h.engine(settings, plugins(&h.world, indexers));
    let mut wants = Vec::new();
    for (name, year) in [("Alien", 1979), ("Dune", 2021), ("Up", 2009)] {
        wants.push(h.wanted(name, year).await);
    }
    let mut events = h.bus.subscribe();
    let start = now();
    for offset in (0..10 * 30).step_by(30) {
        run(&engine, start + offset).await;
    }
    assert_eq!(h.jobs().await, 0, "no Job without an Indexer");
    for want in &wants {
        assert_eq!(h.searched_at(want).await, None, "not searched");
    }
    let said: Vec<Event> = std::iter::from_fn(|| events.try_recv().ok())
        .map(|logged| logged.event)
        .collect();
    assert!(said.is_empty(), "{said:?}");

    *saved.lock().unwrap() = true;
    let saved_at = start + HOUR;
    let mut searches = Vec::new();
    for offset in (0..3 * MINUTE).step_by(30) {
        run(&engine, saved_at + offset).await;
        searches.push(h.indexer.searches());
    }
    // The backlog search takes one never searched beside the first, as it would for new Wants.
    assert_eq!(
        searches,
        [2, 2, 3, 3, 3, 3],
        "one a minute, and the backlog search's"
    );
}

/// A Part nothing finds, one whose every Release is rejected, and both through a week of
/// the Indexer down, over thirty days of the backlog search: one Job each that counts its searches,
/// and the last search's time moves (#314).
#[tokio::test]
async fn a_month_of_finding_nothing_keeps_one_job_per_part() {
    let h = harness(FakeFeed::new(true));
    *h.indexer.found.lock().unwrap() = vec![release("Alien.1979.CAM-X")];
    let dune = h.wanted("Dune", 2021).await;
    let alien = h.wanted("Alien", 1979).await;
    let start = now();
    h.engine.follow(start).await;
    h.run(start).await;
    let mut last = None;
    for day in 1..=30 {
        *h.indexer.down.lock().unwrap() = (10..17).contains(&day);
        let at = start + day * 24 * HOUR + MINUTE;
        for offset in (0..HOUR).step_by(15 * 60) {
            h.run(at + offset).await;
        }
        let searched = h.searched_at(&dune).await;
        assert_ne!(searched, last, "day {day}: the last search moved");
        last = searched;
    }
    assert_eq!(h.indexer.searches(), 62, "each searched once a day");
    let jobs: Vec<(String, u32)> = h
        .store
        .call(|c| {
            let mut statement = c.prepare(
                "SELECT json_extract(body, '$.state'), json_extract(body, '$.searches')
                 FROM job ORDER BY id",
            )?;
            let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await
        .unwrap();
    assert_eq!(
        jobs,
        [("failed".to_owned(), 31), ("failed".to_owned(), 31)],
        "one Job per Part"
    );
    let steps: i64 = h
        .store
        .call(|c| Ok(c.query_row("SELECT count(*) FROM step_result", [], |r| r.get(0))?))
        .await
        .unwrap();
    assert!(steps <= 6, "only the last search's step results: {steps}");
    // The backlog search takes Dune, then Alien a spacing (15 minutes) later.
    let last = start + 30 * 24 * HOUR + MINUTE + 15 * MINUTE;
    assert_eq!(
        h.searched_at(&alien).await,
        Some(bowerbird_core::date::timestamp(last))
    );
}

impl Harness {
    /// The Want's `searched_at`, as `want_get` gives it.
    async fn searched_at(&self, want_id: &WantId) -> Option<String> {
        let id = want_id.clone();
        self.store
            .call(move |c| {
                let mut want = WantDetail::from(want::get(c, &id)?);
                want::with_searched_at(c, &mut want)?;
                Ok(want.searched_at)
            })
            .await
            .unwrap()
    }
}

/// #1459: two films share a name and differ by year, and both are wanted. A Release naming
/// no year could be either: it is taken for neither, so it is placed as neither.
#[tokio::test]
async fn a_release_naming_no_year_is_not_taken_for_two_same_named_films() {
    let h = harness(FakeFeed::new(true));
    let start = now();
    h.engine.follow(start).await;
    h.wanted("Glass Harbor", 1984).await;
    h.wanted("Glass Harbor", 2021).await;
    h.run(start).await;
    h.publish(&["Glass.Harbor.1080p.BluRay.x264-GRP"]);
    h.engine.follow(start + 15 * MINUTE).await;
    h.engine.tick().await.unwrap();
    h.engine.tick().await.unwrap();
    h.client.complete(
        &bowerbird_core::plugin::ClientDownloadId::new("fake-1"),
        vec![bowerbird_core::plugin::DownloadFile {
            path: "/downloads/Glass.Harbor.1080p.BluRay.x264-GRP/Glass.Harbor.1080p.BluRay.x264-GRP.mkv"
                .into(),
            bytes: 1000,
        }],
    );
    for _ in 0..3 {
        h.engine.tick().await.unwrap();
    }
    let live = h.live().await;
    assert!(live.is_empty(), "placed as one of the two: {live:#?}");
    assert!(h.client.added().is_empty(), "nothing is downloaded");
}

/// #1459: two Releases naming different years carry one torrent, so the client answers
/// both adds with one Download. The Job that comes second waits while the first runs with
/// it (#1528), then refuses it once the first placed from it: one Download is placed as
/// one Title.
#[tokio::test]
async fn one_download_is_never_placed_as_two_titles() {
    let h = harness(FakeFeed::new(true));
    let start = now();
    h.engine.follow(start).await;
    h.wanted("Glass Harbor", 1984).await;
    h.wanted("Glass Harbor", 2021).await;
    h.run(start).await;
    h.indexer.publish([
        carrying("Glass.Harbor.1984.1080p.BluRay.x264-OLD", 1),
        carrying("Glass.Harbor.2021.1080p.BluRay.x264-NEW", 1),
    ]);
    h.engine.follow(start + 15 * MINUTE).await;
    h.engine.tick().await.unwrap();
    h.engine.tick().await.unwrap();
    assert!(h.refusals().await.is_empty(), "the second Job waits");
    assert_eq!(
        h.waiting_steps().await,
        1,
        "the second Job says why it waits"
    );
    h.client.complete(
        &fake_1(),
        vec![video("Glass.Harbor.2021.1080p.BluRay.x264-NEW")],
    );
    for _ in 0..3 {
        h.engine.tick().await.unwrap();
    }
    let live = h.live().await;
    assert_eq!(live.len(), 1, "one Download placed as two films: {live:#?}");
    let reasons: Vec<String> = h.refusals().await.into_iter().map(|(_, r)| r).collect();
    assert_eq!(
        reasons.len(),
        1,
        "the second Job refuses the Download: {reasons:?}"
    );
    assert!(
        reasons[0].starts_with("its download was placed as Glass Harbor ("),
        "{reasons:?}"
    );
}

/// #1528: a Job of another Title running with the Download puts the Release off, not
/// refuses it. That Job refuses it as far too small for its own Release and seeds it out,
/// so the waiting Job takes the same Download and places it. While it waits it asks the
/// Tracker for nothing.
#[tokio::test]
async fn a_download_another_titles_job_lets_go_of_is_taken_after_the_wait() {
    let h = harness(FakeFeed::new(true));
    let start = now();
    h.engine.follow(start).await;
    h.wanted("Glass Harbor", 1984).await;
    h.wanted("Glass Harbor", 2021).await;
    h.run(start).await;
    let (old, new) = (
        "Glass.Harbor.1984.1080p.BluRay.x264-OLD",
        "Glass.Harbor.2021.1080p.BluRay.x264-NEW",
    );
    // Far larger than the file it holds: Process refuses it as short.
    h.indexer.publish([carrying(old, 8000)]);
    h.engine.follow(start + 15 * MINUTE).await;
    h.engine.tick().await.unwrap();
    h.engine.tick().await.unwrap();
    assert_eq!(h.client.added().len(), 1, "the 1984 Job fetched it");
    h.indexer.publish([carrying(new, 1)]);
    h.engine.follow(start + 30 * MINUTE).await;
    for _ in 0..4 {
        h.engine.tick().await.unwrap();
    }
    assert!(h.refusals().await.is_empty(), "the 2021 Job waits");
    assert_eq!(h.waiting_steps().await, 1);
    assert_eq!(h.fetched(new), 1, "waiting asks the Tracker for nothing");

    h.client.complete(&fake_1(), vec![video(new)]);
    for _ in 0..4 {
        h.engine.tick().await.unwrap();
    }
    let refusals = h.refusals().await;
    assert_eq!(refusals.len(), 1, "{refusals:?}");
    assert_eq!(
        refusals[0].0, old,
        "only the 1984 Job refuses: {refusals:?}"
    );
    assert!(h.client.removed().is_empty(), "it seeds out");
    assert_eq!(
        h.fetched(new),
        2,
        "the wait over, the 2021 Job adds it again"
    );
    let live = h.live().await;
    assert_eq!(live.len(), 1, "{live:#?}");
    assert!(
        live[0].contains("(2021)"),
        "placed as the 2021 film: {live:#?}"
    );
}

/// #1687: a wait survives a restart. The fresh Engine asks the Tracker for nothing and
/// writes no second waiting step, and still takes the Download once the wait is over.
/// Fails with the wait kept in memory: the link is fetched again after the restart.
#[tokio::test]
async fn a_wait_on_another_titles_download_survives_a_restart() {
    let h = harness(FakeFeed::new(true));
    let start = now();
    h.engine.follow(start).await;
    h.wanted("Glass Harbor", 1984).await;
    h.wanted("Glass Harbor", 2021).await;
    h.run(start).await;
    let (old, new) = (
        "Glass.Harbor.1984.1080p.BluRay.x264-OLD",
        "Glass.Harbor.2021.1080p.BluRay.x264-NEW",
    );
    h.indexer.publish([carrying(old, 8000)]);
    h.engine.follow(start + 15 * MINUTE).await;
    h.engine.tick().await.unwrap();
    h.engine.tick().await.unwrap();
    h.indexer.publish([carrying(new, 1)]);
    h.engine.follow(start + 30 * MINUTE).await;
    for _ in 0..4 {
        h.engine.tick().await.unwrap();
    }
    assert_eq!(h.waiting_steps().await, 1, "the 2021 Job waits");
    assert_eq!(h.fetched(new), 1);

    let h = Harness {
        engine: engine(&h.world, &h.indexer),
        ..h
    };
    for _ in 0..3 {
        h.engine.tick().await.unwrap();
    }
    assert_eq!(
        h.fetched(new),
        1,
        "the restart asks the Tracker for nothing"
    );
    assert_eq!(h.waiting_steps().await, 1, "no second waiting step");

    h.client.complete(&fake_1(), vec![video(new)]);
    for _ in 0..4 {
        h.engine.tick().await.unwrap();
    }
    assert_eq!(h.fetched(new), 2, "the wait over, it adds it again");
    let live = h.live().await;
    assert_eq!(live.len(), 1, "{live:#?}");
    assert!(live[0].contains("(2021)"), "{live:#?}");
}

/// #1679: the 1984 Job's Download never gets a byte, and nothing else is found for the
/// 1984 film, so it stays (5.2). The 2021 Job's best Release is the same torrent, so it
/// waits. The 2021 film has another Release. After a day without a byte, a Job holding that
/// torrent would replace it, and so does the waiting Job. The 1984 Job keeps its Download.
#[tokio::test(start_paused = true)]
async fn a_job_waiting_on_another_titles_stuck_download_moves_on() {
    let other = "Glass.Harbor.2021.720p.WEB-DL.x264-ELSE";
    let mut elsewhere = release(other);
    elsewhere.bytes = Some(1);
    let h = waiting_three_days_on_a_stuck_download(Some(elsewhere)).await;
    let added: Vec<String> = h.client.added().into_iter().map(|r| r.name).collect();
    assert!(
        added.iter().any(|name| name == other),
        "the 2021 Job takes its other Release after three days: {added:?}"
    );
    assert_eq!(
        h.refusals().await,
        [(
            "Glass.Harbor.2021.1080p.BluRay.x264-NEW".to_owned(),
            "did not start in 24 hours".to_owned()
        )],
        "refused for the 2021 film only, after a day"
    );
    assert!(h.client.removed().is_empty(), "the 1984 Job keeps it");
}

/// #1679: with nothing else for the 2021 film, the waiting Job refuses nothing and waits on,
/// as a Job holding the stuck torrent keeps it (5.2).
#[tokio::test(start_paused = true)]
async fn a_job_waiting_on_a_stuck_download_with_nothing_else_waits_on() {
    let h = waiting_three_days_on_a_stuck_download(None).await;
    assert!(h.refusals().await.is_empty(), "{:?}", h.refusals().await);
    assert_eq!(h.client.added().len(), 2, "nothing else is added");
    assert!(h.client.removed().is_empty());
    let downloading: i64 = h
        .store
        .call(|c| {
            Ok(c.query_row(
                "SELECT count(*) FROM part WHERE json_extract(body, '$.state') = 'downloading'",
                [],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(downloading, 1, "only the 1984 film downloads");
}

/// The 1984 Job holds a Download that gets no byte for three days; the 2021 Job waits on it,
/// `elsewhere` its only other Release.
async fn waiting_three_days_on_a_stuck_download(elsewhere: Option<Release>) -> Harness {
    let h = harness(FakeFeed::new(true));
    let start = now();
    h.engine.follow(start).await;
    h.wanted("Glass Harbor", 1984).await;
    h.wanted("Glass Harbor", 2021).await;
    h.run(start).await;
    let (old, new) = (
        "Glass.Harbor.1984.1080p.BluRay.x264-OLD",
        "Glass.Harbor.2021.1080p.BluRay.x264-NEW",
    );
    h.indexer.publish([carrying(old, 8000)]);
    h.engine.follow(start + 15 * MINUTE).await;
    h.engine.tick().await.unwrap();
    h.engine.tick().await.unwrap();
    assert_eq!(h.client.added().len(), 1, "the 1984 Job fetched it");
    h.indexer
        .publish(std::iter::once(carrying(new, 8000)).chain(elsewhere));
    h.engine.follow(start + 30 * MINUTE).await;
    for _ in 0..4 {
        h.engine.tick().await.unwrap();
    }
    assert_eq!(h.waiting_steps().await, 1, "the 2021 Job waits");
    let stuck = bowerbird_core::plugin::DownloadFigures {
        bytes: Some(8000),
        bytes_done: Some(0),
        ..Default::default()
    };
    h.client.set_status(
        &fake_1(),
        bowerbird_core::plugin::DownloadState::Downloading,
        0.0,
        stuck,
    );
    for hour in 1..=72 {
        tokio::time::advance(std::time::Duration::from_secs(3600)).await;
        h.engine.tick_at(start + hour * HOUR).await.unwrap();
    }
    h
}

/// #1528: the Job of another Title placed from the Download and its rule removed it at
/// once. The waiting Job refuses it from the Download it waited on and adds nothing: a
/// fresh copy would be placed as the second film.
#[tokio::test]
async fn a_download_placed_for_another_title_and_removed_is_refused_after_the_wait() {
    let world = World::new();
    let indexer = FakeFeed::new(true);
    let plugins = Plugins {
        seeding_rules: common::fixed(common::managed(None, Some(0), RemoveWhen::Any)),
        ..plugins(&world, common::indexers(vec![("tracker", indexer.clone())]))
    };
    let engine = world.engine(world.settings(), plugins);
    let h = Harness {
        world,
        indexer,
        engine,
    };
    let start = now();
    h.engine.follow(start).await;
    h.wanted("Glass Harbor", 1984).await;
    h.wanted("Glass Harbor", 2021).await;
    h.run(start).await;
    let (old, new) = (
        "Glass.Harbor.1984.1080p.BluRay.x264-OLD",
        "Glass.Harbor.2021.1080p.BluRay.x264-NEW",
    );
    h.indexer.publish([carrying(old, 1)]);
    h.engine.follow(start + 15 * MINUTE).await;
    h.engine.tick().await.unwrap();
    h.engine.tick().await.unwrap();
    h.indexer.publish([carrying(new, 1)]);
    h.engine.follow(start + 30 * MINUTE).await;
    h.engine.tick().await.unwrap();
    h.engine.tick().await.unwrap();
    assert_eq!(h.waiting_steps().await, 1, "the 2021 Job waits");

    h.client.complete(&fake_1(), vec![video(old)]);
    for _ in 0..4 {
        h.engine.tick().await.unwrap();
    }
    assert_eq!(h.client.removed(), [fake_1()], "0s removes it once placed");
    let live = h.live().await;
    assert_eq!(live.len(), 1, "{live:#?}");
    assert!(live[0].contains("(1984)"), "{live:#?}");
    let refusals = h.refusals().await;
    assert_eq!(
        refusals,
        [(
            new.to_owned(),
            "its download was placed as Glass Harbor (1984)".to_owned()
        )]
    );
    assert_eq!(h.client.added().len(), 2, "never added after the wait");
}

/// #1553: a Job placed two of a season's three episodes from a Download, ended Failed, and its
/// rule removed the Download at once. Another Title's Release carrying the same torrent is
/// refused: the client answers its add with the removed Download's id.
#[tokio::test]
async fn a_download_partly_placed_for_another_title_is_refused_after_its_removal() {
    let h = removing_at_once();
    let start = now();
    h.engine.follow(start).await;
    let season = [(1, 1), (1, 2), (1, 3)];
    h.matched_show("Glass Harbor", 1984, "hd", &season, None)
        .await;
    h.matched_show("Glass Harbor", 2021, "hd", &season, None)
        .await;
    h.run(start).await;
    let (pack, other) = (
        "Glass.Harbor.1984.S01.1080p.BluRay.x264-OLD",
        "Glass.Harbor.2021.S01.1080p.BluRay.x264-NEW",
    );
    h.indexer.publish([carrying(pack, 3)]);
    h.engine.follow(start + 15 * MINUTE).await;
    h.engine.tick().await.unwrap();
    // The third episode's file is missing: the Job places two and ends Failed.
    let episodes = vec![episode(pack, 1), episode(pack, 2)];
    h.client.complete(&fake_1(), episodes.clone());
    for _ in 0..4 {
        h.engine.tick().await.unwrap();
    }
    assert_eq!(h.client.removed(), [fake_1()], "0s removes it once placed");
    assert_eq!(h.live().await.len(), 2);

    h.indexer.publish([carrying(other, 3)]);
    h.engine.follow(start + 30 * MINUTE).await;
    h.engine.tick().await.unwrap();
    h.client.complete(&fake_1(), episodes);
    for _ in 0..4 {
        h.engine.tick().await.unwrap();
    }
    let live = h.live().await;
    assert_eq!(live.len(), 2, "{live:#?}");
    assert!(live.iter().all(|path| path.contains("(1984)")), "{live:#?}");
    let refusals = h.refusals().await;
    assert!(
        refusals.contains(&(
            other.to_owned(),
            "its download was placed as Glass Harbor (1984)".to_owned()
        )),
        "{refusals:?}"
    );
}

/// #1590
#[tokio::test]
async fn a_refused_add_of_a_download_placed_for_another_title_leaves_no_copy() {
    let h = removing_at_once();
    let start = now();
    h.engine.follow(start).await;
    h.wanted("Glass Harbor", 1984).await;
    h.wanted("Glass Harbor", 2021).await;
    h.run(start).await;
    let (old, new) = (
        "Glass.Harbor.1984.1080p.BluRay.x264-OLD",
        "Glass.Harbor.2021.1080p.BluRay.x264-NEW",
    );
    h.indexer.publish([carrying(old, 1)]);
    h.engine.follow(start + 15 * MINUTE).await;
    h.engine.tick().await.unwrap();
    h.client.complete(&fake_1(), vec![video(old)]);
    for _ in 0..4 {
        h.engine.tick().await.unwrap();
    }
    assert_eq!(h.client.removed(), [fake_1()], "0s removes it once placed");

    h.indexer.publish([carrying(new, 1)]);
    h.engine.follow(start + 30 * MINUTE).await;
    for _ in 0..2 {
        h.engine.tick().await.unwrap();
    }
    assert_eq!(h.client.added().len(), 2, "the 2021 Job added it again");
    assert_eq!(
        h.refusals().await,
        [(
            new.to_owned(),
            "its download was placed as Glass Harbor (1984)".to_owned()
        )]
    );
    assert_eq!(
        h.client.removed(),
        [fake_1(), fake_1()],
        "the fresh copy is removed"
    );
}

/// #1590
#[tokio::test]
async fn a_refused_add_keeps_a_download_another_title_still_seeds() {
    let h = harness(FakeFeed::new(true));
    let start = now();
    h.engine.follow(start).await;
    h.wanted("Glass Harbor", 1984).await;
    h.wanted("Glass Harbor", 2021).await;
    h.run(start).await;
    let (old, new) = (
        "Glass.Harbor.1984.1080p.BluRay.x264-OLD",
        "Glass.Harbor.2021.1080p.BluRay.x264-NEW",
    );
    h.indexer.publish([carrying(old, 1)]);
    h.engine.follow(start + 15 * MINUTE).await;
    h.engine.tick().await.unwrap();
    h.client.complete(&fake_1(), vec![video(old)]);
    for _ in 0..4 {
        h.engine.tick().await.unwrap();
    }
    assert_eq!(h.live().await.len(), 1, "the 1984 Job placed it");

    h.indexer.publish([carrying(new, 1)]);
    h.engine.follow(start + 30 * MINUTE).await;
    for _ in 0..2 {
        h.engine.tick().await.unwrap();
    }
    assert_eq!(h.client.added().len(), 2, "the 2021 Job added it again");
    assert_eq!(h.refusals().await.len(), 1);
    assert!(h.client.removed().is_empty(), "the 1984 Job seeds it");
}

/// The nearest case #1528 guards: a Job that placed nothing from a Download it let go of
/// does not hold it, after its rule removed it.
#[tokio::test]
async fn a_download_another_title_placed_nothing_from_is_taken_after_its_removal() {
    let h = removing_at_once();
    let start = now();
    h.engine.follow(start).await;
    h.wanted("Glass Harbor", 1984).await;
    h.wanted("Glass Harbor", 2021).await;
    h.run(start).await;
    let (old, new) = (
        "Glass.Harbor.1984.1080p.BluRay.x264-OLD",
        "Glass.Harbor.2021.1080p.BluRay.x264-NEW",
    );
    // Far larger than the file it holds: Process refuses it as short.
    h.indexer.publish([carrying(old, 8000)]);
    h.engine.follow(start + 15 * MINUTE).await;
    h.engine.tick().await.unwrap();
    h.client.complete(&fake_1(), vec![video(new)]);
    for _ in 0..4 {
        h.engine.tick().await.unwrap();
    }
    assert_eq!(h.client.removed(), [fake_1()], "0s removes it once refused");
    assert!(h.live().await.is_empty());

    h.indexer.publish([carrying(new, 1)]);
    h.engine.follow(start + 30 * MINUTE).await;
    h.engine.tick().await.unwrap();
    h.client.complete(&fake_1(), vec![video(new)]);
    for _ in 0..4 {
        h.engine.tick().await.unwrap();
    }
    let live = h.live().await;
    assert_eq!(live.len(), 1, "{live:#?}");
    assert!(live[0].contains("(2021)"), "{live:#?}");
}

/// Its Tracker's rule removes a Download as soon as nothing holds it (`seed_time: 0s`).
fn removing_at_once() -> Harness {
    let world = World::new();
    let indexer = FakeFeed::new(true);
    let plugins = Plugins {
        seeding_rules: common::fixed(common::managed(None, Some(0), RemoveWhen::Any)),
        ..plugins(&world, common::indexers(vec![("tracker", indexer.clone())]))
    };
    let engine = world.engine(world.settings(), plugins);
    Harness {
        world,
        indexer,
        engine,
    }
}

/// Episode `number` of the 1984 season pack `pack`, its name without the year as a pack's
/// files often are; 1000 bytes.
fn episode(pack: &str, number: u32) -> bowerbird_core::plugin::DownloadFile {
    let name = pack.replace(".1984.S01.", &format!(".S01E{number:02}."));
    bowerbird_core::plugin::DownloadFile {
        path: format!("/downloads/{pack}/{name}.mkv").into(),
        bytes: 1000,
    }
}

/// #1541: the 1984 Job refuses the Download and seeds it out under its Tracker's 72 hours.
/// The 2021 Job takes the same torrent from a Tracker whose rule removes it once placed.
/// The Download stays until the first Tracker's rule is met too.
#[tokio::test]
async fn a_download_another_job_seeds_out_stays_for_its_trackers_rule() {
    let world = World::new();
    let (indexer, quick) = (FakeFeed::new(true), FakeFeed::new(true));
    let plugins = Plugins {
        seeding_rules: Arc::new(|indexer: &IndexerId| match indexer.as_str() {
            "quick" => common::managed(None, Some(0), RemoveWhen::Any),
            _ => common::managed(None, Some(3), RemoveWhen::Any),
        }),
        ..plugins(
            &world,
            common::indexers(vec![("tracker", indexer.clone()), ("quick", quick.clone())]),
        )
    };
    let engine = world.engine(world.settings(), plugins);
    let h = Harness {
        world,
        indexer,
        engine,
    };
    let start = now();
    h.engine.follow(start).await;
    h.wanted("Glass Harbor", 1984).await;
    h.wanted("Glass Harbor", 2021).await;
    h.run(start).await;
    let (old, new) = (
        "Glass.Harbor.1984.1080p.BluRay.x264-OLD",
        "Glass.Harbor.2021.1080p.BluRay.x264-NEW",
    );
    // Far larger than the file it holds: Process refuses it as short.
    h.indexer.publish([carrying(old, 8000)]);
    h.engine.follow(start + 15 * MINUTE).await;
    h.engine.tick_at(start).await.unwrap();
    h.engine.tick_at(start).await.unwrap();
    quick.publish([Release {
        indexer_id: IndexerId::new("quick"),
        ..carrying(new, 1)
    }]);
    h.engine.follow(start + 30 * MINUTE).await;
    h.client.complete(&fake_1(), vec![video(new)]);
    for _ in 0..6 {
        h.engine.tick_at(start).await.unwrap();
    }
    let live = h.live().await;
    assert_eq!(live.len(), 1, "{live:#?}");
    assert!(live[0].contains("(2021)"), "{live:#?}");
    assert!(h.client.removed().is_empty(), "the 1984 Job seeds it out");
    h.engine.tick_at(start + 71 * HOUR).await.unwrap();
    assert!(h.client.removed().is_empty(), "71 of 72 hours");
    h.engine.tick_at(start + 3 * DAY).await.unwrap();
    assert_eq!(h.client.removed(), [fake_1()], "both rules met");
}

/// Names neither film's year: it fits both.
const YEARLESS: &str = "Glass.Harbor.1080p.BluRay.x264-GRP";

/// #1564: a pick names the Title, so it settles which of two same-named films a Release
/// naming no year is for. The list marks the Release `Same name`, and Best Release does not
/// take it. Picked for the 1984 film, it is placed for that film only.
/// Mutation: `ruled_out_words` and `not_pickable` treat `same_named` as `title_match`: the
/// row is not pickable and the pick is refused.
#[tokio::test]
async fn a_release_naming_no_year_picked_for_one_of_two_films_is_placed_for_that_one() {
    let h = harness(FakeFeed::new(true));
    let old = h.out_film(1984).await;
    let new = h.out_film(2021).await;
    h.indexer.find(vec![release(YEARLESS)]);
    let listed = h
        .call("release_list", json!({ "title_id": old }))
        .await
        .unwrap();
    let rows = listed["releases"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{listed:#}");
    assert_eq!(rows[0]["ruled_out"], "Same name", "{listed:#}");
    assert_eq!(rows[0]["pickable"], true, "{listed:#}");
    assert_eq!(rows[0]["best"], false, "Best Release takes neither");

    h.pick(&old, YEARLESS).await.unwrap();
    h.engine.tick().await.unwrap();
    assert_eq!(h.added(), [YEARLESS]);
    h.client.complete(&fake_1(), vec![video(YEARLESS)]);
    for _ in 0..3 {
        h.engine.tick().await.unwrap();
    }
    let live = h.live().await;
    assert_eq!(live.len(), 1, "{live:#?}");
    assert!(live[0].contains("(1984)"), "{live:#?}");
    assert_eq!(h.added(), [YEARLESS], "nothing fetched for the 2021 film");
    let state = h.part_state(&new).await;
    assert_eq!(state, PartState::Missing, "the 2021 film is still wanted");
}

/// #1564: the Release picked for the 1984 film is downloading. Picked for the 2021 film
/// too, it is refused with a reason: one Download is never placed as two Titles.
/// Mutation: `Engine::pick` skips `job::other_title_running`: the 2021 pick starts a Job.
#[tokio::test]
async fn a_release_picked_for_one_film_cannot_be_picked_for_its_namesake_while_it_runs() {
    let h = harness(FakeFeed::new(true));
    let old = h.out_film(1984).await;
    let new = h.out_film(2021).await;
    h.indexer.find(vec![release(YEARLESS)]);
    h.pick(&old, YEARLESS).await.unwrap();
    h.engine.tick().await.unwrap();
    assert_eq!(h.added(), [YEARLESS]);

    let refused = h.pick(&new, YEARLESS).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "{refused:?}");
    assert_eq!(
        refused.message, "Glass Harbor (1984) is downloading it",
        "{refused:?}"
    );
    assert_eq!(h.picked_jobs(&new).await, 0, "no pick for the 2021 film");
    h.engine.tick().await.unwrap();
    assert_eq!(h.added(), [YEARLESS]);
}

/// #1564: a pick settles only a Release that fits the Title it is for. One naming the other
/// film's year is still another film.
/// Mutation: `not_pickable` passes `title_match`: the 2021 Release is fetched for 1984.
#[tokio::test]
async fn a_release_naming_the_namesakes_year_cannot_be_picked() {
    let h = harness(FakeFeed::new(true));
    let old = h.out_film(1984).await;
    h.out_film(2021).await;
    let named = "Glass.Harbor.2021.1080p.BluRay.x264-NEW";
    h.indexer.find(vec![release(named)]);
    let refused = h.pick(&old, named).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "{refused:?}");
    assert!(refused.message.contains("Other Title"), "{refused:?}");
    h.engine.tick().await.unwrap();
    assert!(h.added().is_empty());
}

impl Harness {
    /// A film Want, matched and out: Pick Release lists it. Its Title.
    async fn out_film(&self, year: u16) -> TitleId {
        let missing = PartState::Missing;
        let (want, part) = self
            .matched_film("Glass Harbor", year, "hd", missing, None)
            .await;
        self.store
            .call(move |c| {
                c.execute(
                    "UPDATE part SET body = json_set(body, '$.release_dates.digital', '2019-06-01')
                     WHERE id = ?1",
                    [&part],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        want.title.id
    }

    async fn call(&self, name: &str, input: Value) -> Result<Value, OperationError> {
        let registry = self.world.registry_with(&profiles(), &self.engine);
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, name, input).await
    }

    /// Pick Release on the Title's page.
    async fn pick(&self, title: &TitleId, name: &str) -> Result<Value, OperationError> {
        let input = json!({ "title_id": title, "release_name": name });
        self.call("want_search", input).await
    }

    fn added(&self) -> Vec<String> {
        self.client.added().into_iter().map(|r| r.name).collect()
    }

    async fn part_state(&self, title: &TitleId) -> PartState {
        let title = title.clone();
        self.store
            .call(move |c| Ok(want::part(c, &want::film_part(c, &title)?)?.state))
            .await
            .unwrap()
    }

    async fn picked_jobs(&self, title: &TitleId) -> i64 {
        let title = title.clone();
        self.store
            .call(move |c| {
                Ok(c.query_row(
                    "SELECT count(*) FROM job
                     WHERE title_id = ?1 AND json_extract(body, '$.picked')",
                    [&title],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap()
    }
}

/// A Release carrying the one torrent the tests share, `bytes` large.
fn carrying(name: &str, bytes: u64) -> Release {
    let hash: bowerbird_core::InfoHash = format!("{:040x}", 7).parse().unwrap();
    Release {
        info_hash: Some(hash),
        bytes: Some(bytes),
        ..release(name)
    }
}

fn fake_1() -> bowerbird_core::plugin::ClientDownloadId {
    bowerbird_core::plugin::ClientDownloadId::new("fake-1")
}

/// The one video of a Download named `name`, 1000 bytes.
fn video(name: &str) -> bowerbird_core::plugin::DownloadFile {
    bowerbird_core::plugin::DownloadFile {
        path: format!("/downloads/{name}/{name}.mkv").into(),
        bytes: 1000,
    }
}

impl Harness {
    /// Each Refusal's Release name and reason, oldest first.
    async fn refusals(&self) -> Vec<(String, String)> {
        self.store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT json_extract(body, '$.release_name'), json_extract(body, '$.reason')
                     FROM refusal ORDER BY id",
                )?;
                let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
    }

    /// Step results saying a Job waits on another Title's Job.
    async fn waiting_steps(&self) -> i64 {
        self.store
            .call(|c| {
                Ok(c.query_row(
                    "SELECT count(*) FROM step_result
                     WHERE body LIKE '%waiting: its download runs as Glass Harbor (%'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap()
    }

    /// How often the Tracker was asked for the Release's link.
    fn fetched(&self, name: &str) -> usize {
        let fetched = self.indexer.fetched.lock().unwrap();
        fetched.iter().filter(|fetched| *fetched == name).count()
    }
}

/// Places every episode but the third, whose copy fails as on a full disk.
struct ThirdFails(Arc<bowerbird_core::fake::FakePlacer>);

impl bowerbird_core::plugin::Placer for ThirdFails {
    fn place(
        &self,
        source: bowerbird_core::plugin::SourcePath,
        destination: bowerbird_core::plugin::DestinationPath,
        job: &bowerbird_core::id::JobId,
        methods: &[bowerbird_core::plugin::PlacementMethod],
        retire: Option<bowerbird_core::plugin::Retire>,
    ) -> futures::future::BoxFuture<
        '_,
        Result<bowerbird_core::plugin::Placed, bowerbird_core::OperationError>,
    > {
        // File name only: the temp folder can hold the marker too (#1940).
        let name = destination.as_path().file_name().unwrap_or_default();
        if name.to_string_lossy().contains("E03") {
            let error = OperationError::new(ErrorKind::Internal, "no space left on the device");
            return Box::pin(std::future::ready(Err(error)));
        }
        self.0.place(source, destination, job, methods, retire)
    }

    fn probe(
        &self,
        dir: std::path::PathBuf,
    ) -> futures::future::BoxFuture<
        '_,
        Result<bowerbird_core::plugin::StorageProbe, bowerbird_core::OperationError>,
    > {
        self.0.probe(dir)
    }
}

/// A season pack places two of three episodes; the third's copy fails, so that episode
/// needs help. Its Tracker's seed time is 0s.
async fn partly_placed() -> (Harness, i64) {
    let world = World::new();
    let indexer = FakeFeed::new(true);
    let plugins = Plugins {
        seeding_rules: common::fixed(common::managed(None, Some(0), RemoveWhen::Any)),
        placer: Arc::new(ThirdFails(world.placer.clone())),
        ..plugins(&world, common::indexers(vec![("tracker", indexer.clone())]))
    };
    let engine = world.engine(world.settings(), plugins);
    let h = Harness {
        world,
        indexer,
        engine,
    };
    let start = now();
    h.engine.follow(start).await;
    let season = [(1, 1), (1, 2), (1, 3)];
    h.matched_show("Glass Harbor", 1984, "hd", &season, None)
        .await;
    h.run(start).await;
    let pack = "Glass.Harbor.1984.S01.1080p.BluRay.x264-OLD";
    h.indexer.publish([carrying(pack, 3)]);
    h.engine.follow(start + 15 * MINUTE).await;
    h.engine.tick().await.unwrap();
    let episodes = vec![episode(pack, 1), episode(pack, 2), episode(pack, 3)];
    h.client.complete(&fake_1(), episodes);
    for _ in 0..4 {
        h.engine.tick().await.unwrap();
    }
    assert_eq!(h.live().await.len(), 2, "two of three placed");
    (h, start)
}

impl Harness {
    async fn needing_help(&self) -> Vec<String> {
        self.store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT id FROM part WHERE json_extract(body, '$.state') = 'needs_help'",
                )?;
                let ids = statement.query_map([], |r| r.get(0))?;
                Ok(ids.collect::<Result<_, _>>()?)
            })
            .await
            .unwrap()
    }
}

/// The Download waits for the answer (5.8), so a retry can place the third from it.
#[tokio::test]
async fn a_partly_placed_pack_that_needs_help_waits_for_the_answer_under_0s() {
    let (h, start) = partly_placed().await;
    assert_eq!(h.needing_help().await.len(), 1, "the third needs help");
    assert!(h.client.removed().is_empty(), "the question is open");
    h.engine.tick_at(start + 60 * MINUTE).await.unwrap();
    assert!(h.client.removed().is_empty(), "the question is open");
}

#[tokio::test]
async fn a_partly_placed_pack_goes_after_the_answer_under_0s() {
    let (h, start) = partly_placed().await;
    let part_id = h.needing_help().await.remove(0);
    let input = json!({"part_id": part_id, "keep": true});
    let answered = h.call("refusal_clear", input).await.unwrap();
    assert!(answered["change"].is_string(), "{answered}");
    h.engine.tick_at(start + 60 * MINUTE).await.unwrap();
    assert_eq!(h.client.removed(), [fake_1()]);
}

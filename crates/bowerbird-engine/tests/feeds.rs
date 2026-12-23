//! Following Feeds, searching and the backlog search, on a clock the tests move.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::collections::BTreeMap;
use std::ops::Deref;
use std::sync::{Arc, Mutex};

use bowerbird_core::fake::{FakeFeed, FakePlacer};
use bowerbird_core::id::{IndexerId, JobId, TitleId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadFigures, DownloadFile, DownloadState,
    IndexerProtocol, Placed, PlacementMethod, Placer, Retire, ShowStatus, SourcePath, StorageProbe,
};
use bowerbird_core::prometheus::PrometheusRecorder;
use bowerbird_core::store::feed_reject;
use bowerbird_core::{
    ErrorKind, Event, OperationError, PartState, Release, RemoveWhen, Span, WantDetail,
};
use bowerbird_engine::{
    Engine, EngineSettings, Feed, Indexers, MissingSearch, Plugins, ScheduleSettings,
};
use bowerbird_wants::want;
use common::{DAY, Rig, World, levels, now};
use futures::future::BoxFuture;
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;

fn release(name: &str) -> Release {
    common::release_from("tracker", name)
}

struct Harness {
    rig: Rig,
    indexer: Arc<FakeFeed>,
}

impl Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

/// `hd`: any resolution, chosen at once.
fn hd() -> Value {
    json!({ "hd": levels(&["any"]) })
}

/// The one Tracker, with a Feed.
fn harness() -> Harness {
    harness_with(FakeFeed::new(true), |_| {})
}

/// [`harness`] on `indexer`, its Engine's plugins as `change` leaves them.
fn harness_with(indexer: Arc<FakeFeed>, change: impl FnOnce(&mut Plugins)) -> Harness {
    let schedules = ScheduleSettings {
        feed_max_pages: 3,
        ..ScheduleSettings::default()
    };
    scheduled(indexer, schedules, change)
}

/// The backlog search off, so only a `missing_search` run searches again.
fn without_backlog_search(indexer: Arc<FakeFeed>) -> Harness {
    let schedules = ScheduleSettings {
        search_every: Span::ZERO,
        ..ScheduleSettings::default()
    };
    scheduled(indexer, schedules, |_| {})
}

fn scheduled(
    indexer: Arc<FakeFeed>,
    schedules: ScheduleSettings,
    change: impl FnOnce(&mut Plugins),
) -> Harness {
    let mut world = World::new();
    world.schedule_settings = schedules;
    let rig = Rig::with(world, hd(), |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", indexer.clone())]);
        change(plugins);
    });
    Harness { rig, indexer }
}

/// The Tracker's rule removes a Download as soon as nothing holds it (`seed_time: 0s`).
fn removing_at_once(plugins: &mut Plugins) {
    plugins.seeding_rules = common::fixed(common::managed(None, Some(0), RemoveWhen::Any));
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

    async fn ticks(&self, rounds: usize) {
        for _ in 0..rounds {
            self.engine.tick().await.unwrap();
        }
    }

    async fn feed(&self) -> Feed {
        self.engine.feeds().await.unwrap().remove(0)
    }
}

/// An Indexer removed from Config leaves the next scrape's gauges (#251): each scrape sets
/// them into a fresh recorder, as `/metrics` does.
#[tokio::test]
async fn a_removed_indexer_leaves_the_next_scrape() {
    let h = harness();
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
    let engine = h.engine(
        h.settings(),
        Plugins {
            indexers,
            ..h.plugins.clone()
        },
    );
    let scrape = || async {
        let recorder = PrometheusRecorder::default();
        let handle = recorder.clone();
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

/// A film wanted after the first poll: what the Feed brings is judged with no search, what
/// Decide turns down for the wanted Title is kept so a comparison can judge it again (#1297),
/// the Job shows in its Stage's oldest age (#742), and a failed poll shows its own counts,
/// none, not the last good poll's (#1944).
#[tokio::test]
async fn a_wanted_film_comes_from_the_feed_with_no_search() {
    let h = harness();
    h.publish(&["Old.Film.2001.1080p.WEB-DL-X"]);
    let start = now();
    h.engine.follow(start).await;
    assert_eq!(h.feed().await.seen, 1, "the first poll reads the head");

    let want = h.wanted("Dune", 2021).await;
    h.pace(start).await;
    assert_eq!(h.indexer.searches(), 1, "searched once, when wanted");

    h.publish(&[
        "Nobody.Asked.2020.1080p.WEB-DL-X",
        "Dune.1984.1080p.WEB-DL-X",
        "Dune.2021.CAM-X",
        "Dune.2021.1080p.WEB-DL-GROUP",
    ]);
    h.engine.follow(start + 15 * MINUTE).await;
    let feed = h.feed().await;
    assert_eq!((feed.seen, feed.matched), (4, 1), "brought: {feed:?}");
    let kept = h.store.call(move |c| {
        let title_id = want::get(c, &want)?.title.id;
        feed_reject::for_title(c, &title_id)
    });
    let mut kept: Vec<_> = (kept.await.unwrap().into_iter())
        .map(|reject| (reject.indexer_id.to_string(), reject.name))
        .collect();
    kept.sort();
    let turned_down = ["Dune.1984.1080p.WEB-DL-X", "Dune.2021.CAM-X"]
        .map(|name| ("tracker".to_owned(), name.to_owned()));
    assert_eq!(
        kept, turned_down,
        "kept: neither the one taken nor nobody's"
    );

    h.ticks(1).await;
    assert_eq!(h.taken(), ["Dune.2021.1080p.WEB-DL-GROUP"]);
    let searches = h.indexer.searches();
    assert_eq!(searches, 1, "the Feed's Releases were judged, not searched");
    let recorder = PrometheusRecorder::default();
    let handle = recorder.clone();
    h.engine.set_gauges(Arc::new(recorder)).await.unwrap();
    let rendered = handle.render();
    let value = |series: &str| -> f64 {
        let line = rendered.lines().find(|l| l.starts_with(series)).unwrap();
        line.rsplit(' ').next().unwrap().parse().unwrap()
    };
    let running = value(r#"bowerbird_jobs_running{stage="fetch"}"#);
    assert_eq!(running, 1.0, "fetching");
    let age = value(r#"bowerbird_jobs_oldest_age_seconds{stage="fetch"}"#);
    assert!((0.0..60.0).contains(&age), "fetching: {rendered}");
    let age = value(r#"bowerbird_jobs_oldest_age_seconds{stage="place"}"#);
    assert_eq!(age, 0.0, "a Stage with no Job");

    // The same Releases again, under a new head: none is judged twice.
    h.publish(&["Another.2019.1080p.WEB-DL-X"]);
    h.engine.follow(start + 30 * MINUTE).await;
    let feed = h.feed().await;
    assert_eq!((feed.seen, feed.matched), (1, 0), "a new head: {feed:?}");
    assert_eq!(h.jobs_made().await, 2, "the search and the Feed's Job");

    h.publish(&["Later.2018.1080p.WEB-DL-X"]);
    *h.indexer.down.lock().unwrap() = true;
    h.engine.follow(start + 45 * MINUTE).await;
    let feed = h.feed().await;
    assert!(feed.error.is_some(), "the poll failed");
    assert_eq!((feed.seen, feed.matched), (0, 0), "failed: {feed:?}");
}

#[tokio::test]
async fn a_poll_pages_back_to_its_cursor_and_a_gap_opens_past_the_bound() {
    let h = harness();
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

/// #2216: a `missing_search` run over 50 missing episodes in 12 seasons is 12 season
/// searches, one start a minute.
#[tokio::test(start_paused = true)]
async fn fifty_missing_episodes_in_twelve_seasons_are_a_search_a_season_a_minute_apart() {
    let h = without_backlog_search(FakeFeed::new(false));
    let tracker = &h.indexer;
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
    let plugins = Plugins {
        indexers,
        ..h.plugins.clone()
    };
    let engine = h.engine(EngineSettings::default(), plugins);
    let episodes: Vec<(u32, u32, &str)> = (1..=12u32)
        .flat_map(|season| {
            let count = if season <= 2 { 5 } else { 4 };
            (1..=count).map(move |number| (season, number, "2020-01-01"))
        })
        .collect();
    assert_eq!(episodes.len(), 50);
    let metadata = common::show("Slow River", 2216, ShowStatus::Ended, &episodes);
    h.wanted_show(&metadata, "hd").await;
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
        engine.search_missing(ran, true).await.unwrap(),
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

/// [`Rig::pace`] of another Engine than the Harness's.
async fn run(engine: &Engine, at: i64) {
    engine.pace_at(at).await;
    engine.tick_at(at).await.unwrap();
}

impl Harness {
    /// The `missing_search` run started at `since`, then ten minutes of the worker.
    async fn missing_search(&self, since: i64) -> MissingSearch {
        let searched = self.engine.search_missing(since, false).await.unwrap();
        for offset in (0..10 * MINUTE).step_by(30) {
            self.pace(since + offset).await;
        }
        searched
    }
}

/// An Indexer whose Feed works is followed, not searched: the run does nothing. While its last
/// poll failed, it searches.
#[tokio::test(start_paused = true)]
async fn a_missing_search_run_searches_only_when_the_feed_does_not_work() {
    let h = without_backlog_search(FakeFeed::new(true));
    h.wanted("Alien", 1979).await;
    let start = now();
    h.engine.follow(start).await;
    h.pace(start).await;
    assert_eq!(h.indexer.searches(), 1, "once when wanted");
    let searched = h.missing_search(start + DAY).await;
    assert_eq!(searched, MissingSearch::Fed, "a working Feed");
    assert_eq!(h.indexer.searches(), 1, "a working Feed");

    *h.indexer.down.lock().unwrap() = true;
    h.engine.follow(start + DAY + HOUR).await;
    assert!(h.feed().await.error.is_some(), "the poll failed");
    *h.indexer.down.lock().unwrap() = false;
    let searched = h.missing_search(start + 2 * DAY).await;
    assert_eq!(searched, MissingSearch::Due { missing: 1 }, "a failed poll");
    assert_eq!(h.indexer.searches(), 2, "a failed poll");
}

/// #1436: a search that failed counts as a failure of its Tracker, and every search as made.
#[tokio::test]
async fn a_failed_search_counts_for_its_tracker_only() {
    let recorder = PrometheusRecorder::default();
    let _recorder = metrics::set_default_local_recorder(&recorder);
    let (good, down) = (FakeFeed::new(false), FakeFeed::new(false));
    *down.down.lock().unwrap() = true;
    let h = harness_with(good.clone(), |plugins| {
        plugins.indexers = common::indexers(vec![("good", good.clone()), ("down", down.clone())]);
    });
    let want = h.wanted("Alien", 1979).await;
    h.engine.search(want).await.unwrap();
    h.ticks(1).await;

    assert_eq!((good.searches(), down.searches()), (1, 1));
    let scrape = recorder.render();
    assert!(
        scrape.contains(r#"bowerbird_indexer_search_failures_total{indexer="down"} 1"#),
        "{scrape}"
    );
    assert!(
        !scrape.contains(r#"bowerbird_indexer_search_failures_total{indexer="good"}"#),
        "{scrape}"
    );
    for tracker in ["good", "down"] {
        let made = format!(r#"bowerbird_indexer_searches_total{{indexer="{tracker}"}} 1"#);
        assert!(scrape.contains(&made), "{tracker}: {scrape}");
    }
}

#[tokio::test]
async fn with_a_feed_the_backlog_search_goes_slowly_oldest_first() {
    let h = harness();
    for (name, year) in [("Alien", 1979), ("Dune", 2021), ("Up", 2009)] {
        h.wanted(name, year).await;
    }
    let start = now();
    h.engine.follow(start).await;
    h.pace(start).await;
    assert_eq!(h.indexer.searches(), 3, "each once, when wanted");

    // A day on: every Part is due for the backlog search, one per 15 minutes.
    let day = start + 24 * HOUR + MINUTE;
    for offset in (0..HOUR).step_by(5 * 60) {
        h.pace(day + offset).await;
    }
    let searched = h.indexer.searches.lock().unwrap().clone();
    let backlogged: Vec<&str> = searched[3..].iter().map(|q| q.name.as_str()).collect();
    assert_eq!(
        backlogged,
        ["Alien", "Dune", "Up"],
        "oldest searched first, four an hour"
    );
    for offset in (HOUR..2 * HOUR).step_by(5 * 60) {
        h.pace(day + offset).await;
    }
    assert_eq!(h.indexer.searches(), 6, "nothing more within its rest");
}

#[tokio::test]
async fn a_restart_after_a_long_gap_searches_everything_missing_soon_but_gradually() {
    let mut h = harness();
    let names = ["Alien", "Arrival", "Dune", "Heat", "Up"];
    for name in names {
        h.wanted(name, 2000).await;
    }
    let start = now();
    h.pace(start).await;
    assert_eq!(h.indexer.searches(), 5);
    h.publish(&["Head.2020.720p-X"]);
    h.engine.follow(start + MINUTE).await;

    // Down for a few hours while the Feed moved far past one poll's pages.
    let fillers: Vec<String> = (0..100)
        .map(|n| format!("Filler.{n}.2020.720p-X"))
        .collect();
    let fillers: Vec<&str> = fillers.iter().map(String::as_str).collect();
    h.publish(&fillers);
    h.rig.restart();
    let back = start + 5 * HOUR;
    h.engine.follow(back).await;
    let feed = h.feed().await;
    assert!(feed.gap_open, "{feed:?}");

    for offset in (0..10 * MINUTE).step_by(30) {
        h.pace(back + offset).await;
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
    let h = harness();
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
    let plugins = Plugins {
        indexers,
        ..h.plugins.clone()
    };
    let engine = h.engine(settings, plugins);
    let mut wants = Vec::new();
    for (name, year) in [("Alien", 1979), ("Dune", 2021), ("Up", 2009)] {
        wants.push(h.wanted(name, year).await);
    }
    let mut events = h.bus.subscribe();
    let start = now();
    for offset in (0..10 * 30).step_by(30) {
        run(&engine, start + offset).await;
    }
    assert_eq!(h.jobs_made().await, 0, "no Job without an Indexer");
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
    let h = harness();
    *h.indexer.found.lock().unwrap() = vec![release("Alien.1979.CAM-X")];
    let dune = h.wanted("Dune", 2021).await;
    let alien = h.wanted("Alien", 1979).await;
    let start = now();
    h.engine.follow(start).await;
    h.pace(start).await;
    let mut last = None;
    for day in 1..=30 {
        *h.indexer.down.lock().unwrap() = (10..17).contains(&day);
        let at = start + day * 24 * HOUR + MINUTE;
        for offset in (0..HOUR).step_by(15 * 60) {
            h.pace(at + offset).await;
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
    let steps = h.count("SELECT count(*) FROM step_result").await;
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

const OLD: &str = "Glass.Harbor.1984.1080p.BluRay.x264-OLD";
const NEW: &str = "Glass.Harbor.2021.1080p.BluRay.x264-NEW";
/// Names neither film's year: it fits both.
const YEARLESS: &str = "Glass.Harbor.1080p.BluRay.x264-GRP";
const PLACED_AS_1984: &str = "its download was placed as Glass Harbor (1984)";

/// A Release carrying the one torrent the tests share, `bytes` large.
fn carrying(name: &str, bytes: u64) -> Release {
    let hash: bowerbird_core::InfoHash = format!("{:040x}", 7).parse().unwrap();
    Release {
        info_hash: Some(hash),
        bytes: Some(bytes),
        ..release(name)
    }
}

fn fake_1() -> ClientDownloadId {
    ClientDownloadId::new("fake-1")
}

/// The one video of a Download named `name`, 1000 bytes.
fn video(name: &str) -> DownloadFile {
    DownloadFile {
        path: format!("/downloads/{name}/{name}.mkv").into(),
        bytes: 1000,
    }
}

/// Episode `number` of the 1984 season pack `pack`, its name without the year as a pack's
/// files often are; 1000 bytes.
fn episode(pack: &str, number: u32) -> DownloadFile {
    let name = pack.replace(".1984.S01.", &format!(".S01E{number:02}."));
    DownloadFile {
        path: format!("/downloads/{pack}/{name}.mkv").into(),
        bytes: 1000,
    }
}

impl Harness {
    /// Glass Harbor of 1984 and of 2021, both missing and searched once for nothing. When.
    async fn namesakes(&self) -> i64 {
        let start = now();
        self.engine.follow(start).await;
        self.wanted("Glass Harbor", 1984).await;
        self.wanted("Glass Harbor", 2021).await;
        self.pace(start).await;
        start
    }

    /// The Feed brings `release` at `at`, then `rounds` of the worker.
    async fn brings(&self, release: Release, at: i64, rounds: usize) {
        self.indexer.publish([release]);
        self.engine.follow(at).await;
        self.ticks(rounds).await;
    }

    /// The one Download completes with `files`, and is placed or refused.
    async fn completes(&self, files: Vec<DownloadFile>) {
        self.client.complete(&fake_1(), files);
        self.ticks(4).await;
    }

    /// Fails unless one file is placed, for the film of `year`.
    async fn placed_as(&self, year: u16, what: &str) {
        let live = self.live().await;
        assert_eq!(live.len(), 1, "{what}: {live:#?}");
        assert!(live[0].contains(&format!("({year})")), "{what}: {live:#?}");
    }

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
        self.count(
            "SELECT count(*) FROM step_result
             WHERE body LIKE '%waiting: its download runs as Glass Harbor (%'",
        )
        .await
    }

    /// How often the Tracker was asked for the Release's link.
    fn fetched(&self, name: &str) -> usize {
        let fetched = self.indexer.fetched.lock().unwrap();
        fetched.iter().filter(|fetched| *fetched == name).count()
    }

    /// The digital release of every film is past: Pick Release lists it.
    async fn all_out(&self) {
        self.store
            .call(|c| {
                c.execute(
                    "UPDATE part SET body = json_set(body, '$.release_dates.digital', '2019-06-01')",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }

    async fn title_of(&self, want: WantId) -> TitleId {
        let want = self.store.call(move |c| want::get(c, &want));
        want.await.unwrap().title.id
    }

    /// Pick Release on the Title's page.
    async fn pick(&self, title: &TitleId, name: &str) -> Result<Value, OperationError> {
        let input = json!({ "title_id": title, "release_name": name });
        self.try_call("want_search", input).await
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

/// Two wanted films share a name and differ by year. A Release naming no year could be either:
/// the Feed's is taken for neither (#1459), and the list marks it `Same name`. A pick names the
/// Title, so it settles which film the Release is for (#1564), but only a Release that fits
/// that film, and never one Download for both.
#[tokio::test]
async fn a_release_naming_no_year_is_placed_only_for_the_film_it_is_picked_for() {
    let h = harness();
    let start = now();
    h.engine.follow(start).await;
    let old = h.wanted("Glass Harbor", 1984).await;
    let new = h.wanted("Glass Harbor", 2021).await;
    let (old, new) = (h.title_of(old).await, h.title_of(new).await);
    h.all_out().await;
    h.pace(start).await;
    h.brings(release(YEARLESS), start + 15 * MINUTE, 2).await;
    assert_eq!(h.taken(), [""; 0], "from the Feed");

    h.indexer.find(vec![release(YEARLESS), release(NEW)]);
    let listed = h.call("release_list", json!({ "title_id": old })).await;
    let rows = listed["releases"].as_array().unwrap();
    let row = rows.iter().find(|row| row["name"] == YEARLESS).unwrap();
    assert_eq!(row["ruled_out"], "Same name", "listed: {row:#}");
    assert_eq!(row["pickable"], true, "listed: {row:#}");
    assert_eq!(row["best"], false, "listed: Best Release takes neither");

    let refused = h.pick(&old, NEW).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "the namesake's year");
    assert!(refused.message.contains("Other Title"), "{refused:?}");
    h.ticks(1).await;
    assert_eq!(h.taken(), [""; 0], "the namesake's year picked");

    h.pick(&old, YEARLESS).await.unwrap();
    h.ticks(1).await;
    assert_eq!(h.taken(), [YEARLESS], "picked for the 1984 film");

    let refused = h.pick(&new, YEARLESS).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "picked while it runs");
    let running = "Glass Harbor (1984) is downloading it";
    assert_eq!(refused.message, running, "picked while it runs");
    assert_eq!(h.picked_jobs(&new).await, 0, "picked while it runs");

    h.completes(vec![video(YEARLESS)]).await;
    h.placed_as(1984, "complete").await;
    assert_eq!(h.taken(), [YEARLESS], "nothing fetched for the 2021 film");
    let state = h.part_state(&new).await;
    assert_eq!(state, PartState::Missing, "the 2021 film is still wanted");
}

/// #1459: two Releases naming different years carry one torrent, so the client answers
/// both adds with one Download. The Job that comes second waits while the first runs with
/// it (#1528), then refuses it once the first placed from it: one Download is placed as
/// one Title.
#[tokio::test]
async fn one_download_is_never_placed_as_two_titles() {
    let h = harness();
    let start = h.namesakes().await;
    h.indexer.publish([carrying(OLD, 1)]);
    h.brings(carrying(NEW, 1), start + 15 * MINUTE, 2).await;
    assert_eq!(h.refusals().await, [], "the second Job waits");
    assert_eq!(h.waiting_steps().await, 1, "it says why it waits");

    h.completes(vec![video(NEW)]).await;
    let live = h.live().await;
    assert_eq!(live.len(), 1, "one Download placed as two films: {live:#?}");
    let refusals = h.refusals().await;
    assert_eq!(refusals.len(), 1, "the second Job refuses: {refusals:?}");
    let reason = &refusals[0].1;
    assert!(
        reason.starts_with("its download was placed as Glass Harbor ("),
        "{refusals:?}"
    );
}

/// #1528: a Job of another Title running with the Download puts the Release off, not
/// refuses it. That Job refuses it as far too small for its own Release and seeds it out,
/// so the waiting Job takes the same Download and places it. While it waits it asks the
/// Tracker for nothing, over a restart too (#1687), which writes no second waiting step.
#[tokio::test]
async fn a_download_another_titles_job_lets_go_of_is_taken_after_the_wait() {
    for restart in [false, true] {
        let what = format!("restart {restart}");
        let mut h = harness();
        let start = h.namesakes().await;
        // Far larger than the file it holds: Process refuses it as short.
        h.brings(carrying(OLD, 8000), start + 15 * MINUTE, 2).await;
        assert_eq!(h.client.added().len(), 1, "{what}: the 1984 Job fetched it");
        h.brings(carrying(NEW, 1), start + 30 * MINUTE, 4).await;
        if restart {
            h.rig.restart();
            h.ticks(3).await;
        }
        assert_eq!(h.refusals().await, [], "{what}: the 2021 Job waits");
        assert_eq!(h.waiting_steps().await, 1, "{what}: one waiting step");
        assert_eq!(h.fetched(NEW), 1, "{what}: waiting asks for nothing");

        h.completes(vec![video(NEW)]).await;
        let refusals = h.refusals().await;
        let refused: Vec<_> = refusals.iter().map(|(name, _)| name).collect();
        assert_eq!(refused, [OLD], "{what}: only the 1984 Job refuses");
        assert_eq!(h.client.removed(), [], "{what}: it seeds out");
        assert_eq!(h.fetched(NEW), 2, "{what}: the wait over, it adds it again");
        h.placed_as(2021, &what).await;
    }
}

/// #1679: the 1984 Job's Download never gets a byte, and nothing else is found for the
/// 1984 film, so it stays (5.2). The 2021 Job's best Release is the same torrent, so it
/// waits. After a day without a byte, a Job holding that torrent would replace it, and so does
/// the waiting Job when the 2021 film has another Release. With none it refuses nothing and
/// waits on.
#[tokio::test(start_paused = true)]
async fn a_job_waiting_on_another_titles_stuck_download_moves_on_when_it_can() {
    let other = "Glass.Harbor.2021.720p.WEB-DL.x264-ELSE";
    for elsewhere in [Some(release(other)), None] {
        let what = format!("elsewhere {}", elsewhere.is_some());
        let h = harness();
        let start = h.namesakes().await;
        h.brings(carrying(OLD, 8000), start + 15 * MINUTE, 2).await;
        assert_eq!(h.client.added().len(), 1, "{what}: the 1984 Job fetched it");
        let moves_on = elsewhere.is_some();
        h.indexer
            .publish(std::iter::once(carrying(NEW, 8000)).chain(elsewhere));
        h.engine.follow(start + 30 * MINUTE).await;
        h.ticks(4).await;
        assert_eq!(h.waiting_steps().await, 1, "{what}: the 2021 Job waits");

        let stuck = DownloadFigures {
            bytes: Some(8000),
            bytes_done: Some(0),
            ..DownloadFigures::default()
        };
        h.client
            .set_status(&fake_1(), DownloadState::Downloading, 0.0, stuck);
        for hour in 1..=72 {
            tokio::time::advance(std::time::Duration::from_secs(3600)).await;
            h.engine.tick_at(start + hour * HOUR).await.unwrap();
        }
        assert_eq!(h.client.removed(), [], "{what}: the 1984 Job keeps it");
        if moves_on {
            let taken = h.taken();
            assert!(taken.contains(&other.to_owned()), "{what}: {taken:?}");
            let refused = [(NEW.to_owned(), "did not start in 24 hrs".to_owned())];
            assert_eq!(
                h.refusals().await,
                refused,
                "{what}: for the 2021 film only"
            );
        } else {
            assert_eq!(h.refusals().await, [], "{what}");
            assert_eq!(h.client.added().len(), 2, "{what}: nothing else is added");
            let downloading = "SELECT count(*) FROM part
                 WHERE json_extract(body, '$.state') = 'downloading'";
            assert_eq!(h.count(downloading).await, 1, "{what}: only the 1984 film");
        }
    }
}

/// #1528: the Job of another Title placed from the Download and its rule removed it at
/// once. The waiting Job refuses it from the Download it waited on and adds nothing: a
/// fresh copy would be placed as the second film.
#[tokio::test]
async fn a_download_placed_for_another_title_and_removed_is_refused_after_the_wait() {
    let h = harness_with(FakeFeed::new(true), removing_at_once);
    let start = h.namesakes().await;
    h.brings(carrying(OLD, 1), start + 15 * MINUTE, 2).await;
    h.brings(carrying(NEW, 1), start + 30 * MINUTE, 2).await;
    assert_eq!(h.waiting_steps().await, 1, "the 2021 Job waits");

    h.completes(vec![video(OLD)]).await;
    assert_eq!(h.client.removed(), [fake_1()], "0s removes it once placed");
    h.placed_as(1984, "complete").await;
    let refused = [(NEW.to_owned(), PLACED_AS_1984.to_owned())];
    assert_eq!(h.refusals().await, refused);
    assert_eq!(h.client.added().len(), 2, "never added after the wait");
}

/// #1553: a Job placed two of a season's three episodes from a Download, ended Failed, and its
/// rule removed the Download at once. Another Title's Release carrying the same torrent is
/// refused: the client answers its add with the removed Download's id.
#[tokio::test]
async fn a_download_partly_placed_for_another_title_is_refused_after_its_removal() {
    let h = harness_with(FakeFeed::new(true), removing_at_once);
    let start = now();
    h.engine.follow(start).await;
    let season = [(1, 1), (1, 2), (1, 3)];
    for year in [1984, 2021] {
        h.matched_show("Glass Harbor", year, "hd", &season, None)
            .await;
    }
    h.pace(start).await;
    let (pack, other) = (
        "Glass.Harbor.1984.S01.1080p.BluRay.x264-OLD",
        "Glass.Harbor.2021.S01.1080p.BluRay.x264-NEW",
    );
    h.brings(carrying(pack, 3), start + 15 * MINUTE, 1).await;
    // The third episode's file is missing: the Job places two and ends Failed.
    let episodes = vec![episode(pack, 1), episode(pack, 2)];
    h.completes(episodes.clone()).await;
    assert_eq!(h.client.removed(), [fake_1()], "0s removes it once placed");
    assert_eq!(h.live().await.len(), 2, "two placed");

    h.brings(carrying(other, 3), start + 30 * MINUTE, 1).await;
    h.completes(episodes).await;
    let live = h.live().await;
    assert_eq!(live.len(), 2, "the other Title's: {live:#?}");
    assert!(live.iter().all(|path| path.contains("(1984)")), "{live:#?}");
    let refusals = h.refusals().await;
    let refused = (other.to_owned(), PLACED_AS_1984.to_owned());
    assert!(refusals.contains(&refused), "{refusals:?}");
}

/// #1590: the 1984 Job placed the Download before the 2021 Job adds the same torrent. The add
/// is refused. Its fresh copy is removed when the first was, and left when the 1984 Job still
/// seeds it.
#[tokio::test]
async fn a_refused_add_leaves_no_copy_and_keeps_a_download_another_title_seeds() {
    for removed in [true, false] {
        let what = format!("removed once placed: {removed}");
        let h = harness_with(FakeFeed::new(true), |plugins| {
            if removed {
                removing_at_once(plugins);
            }
        });
        let start = h.namesakes().await;
        h.brings(carrying(OLD, 1), start + 15 * MINUTE, 1).await;
        h.completes(vec![video(OLD)]).await;
        h.placed_as(1984, &what).await;
        let copies = usize::from(removed);
        assert_eq!(h.client.removed(), vec![fake_1(); copies], "{what}");

        h.brings(carrying(NEW, 1), start + 30 * MINUTE, 2).await;
        assert_eq!(h.client.added().len(), 2, "{what}: added again");
        let refused = [(NEW.to_owned(), PLACED_AS_1984.to_owned())];
        assert_eq!(h.refusals().await, refused, "{what}");
        let copies = vec![fake_1(); 2 * copies];
        assert_eq!(h.client.removed(), copies, "{what}: after the refusal");
    }
}

/// The nearest case #1528 guards: a Job that placed nothing from a Download it let go of
/// does not hold it, after its rule removed it.
#[tokio::test]
async fn a_download_another_title_placed_nothing_from_is_taken_after_its_removal() {
    let h = harness_with(FakeFeed::new(true), removing_at_once);
    let start = h.namesakes().await;
    // Far larger than the file it holds: Process refuses it as short.
    h.brings(carrying(OLD, 8000), start + 15 * MINUTE, 1).await;
    h.completes(vec![video(NEW)]).await;
    assert_eq!(h.client.removed(), [fake_1()], "0s removes it once refused");
    assert_eq!(h.live().await, [""; 0], "refused");

    h.brings(carrying(NEW, 1), start + 30 * MINUTE, 1).await;
    h.completes(vec![video(NEW)]).await;
    h.placed_as(2021, "taken again").await;
}

/// #1541: the 1984 Job refuses the Download and seeds it out under its Tracker's 72 hours.
/// The 2021 Job takes the same torrent from a Tracker whose rule removes it once placed.
/// The Download stays until the first Tracker's rule is met too.
#[tokio::test]
async fn a_download_another_job_seeds_out_stays_for_its_trackers_rule() {
    let (indexer, quick) = (FakeFeed::new(true), FakeFeed::new(true));
    let h = harness_with(indexer.clone(), |plugins| {
        plugins.seeding_rules = Arc::new(|indexer: &IndexerId| match indexer.as_str() {
            "quick" => common::managed(None, Some(0), RemoveWhen::Any),
            _ => common::managed(None, Some(3), RemoveWhen::Any),
        });
        plugins.indexers =
            common::indexers(vec![("tracker", indexer.clone()), ("quick", quick.clone())]);
    });
    let start = h.namesakes().await;
    // Far larger than the file it holds: Process refuses it as short.
    h.indexer.publish([carrying(OLD, 8000)]);
    h.engine.follow(start + 15 * MINUTE).await;
    h.engine.tick_at(start).await.unwrap();
    h.engine.tick_at(start).await.unwrap();
    quick.publish([Release {
        indexer_id: IndexerId::new("quick"),
        ..carrying(NEW, 1)
    }]);
    h.engine.follow(start + 30 * MINUTE).await;
    h.client.complete(&fake_1(), vec![video(NEW)]);
    for _ in 0..6 {
        h.engine.tick_at(start).await.unwrap();
    }
    h.placed_as(2021, "complete").await;
    assert_eq!(h.client.removed(), [], "the 1984 Job seeds it out");
    h.engine.tick_at(start + 71 * HOUR).await.unwrap();
    assert_eq!(h.client.removed(), [], "71 of 72 hours");
    h.engine.tick_at(start + 3 * DAY).await.unwrap();
    assert_eq!(h.client.removed(), [fake_1()], "both rules met");
}

/// Places every episode but the third, whose copy fails as on a full disk.
struct ThirdFails(Arc<FakePlacer>);

impl Placer for ThirdFails {
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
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
    ) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        self.0.probe(dir)
    }
}

/// A season pack places two of three episodes; the third's copy fails, so that episode is
/// left out and missing again, and the Download goes by its Tracker's rule, 0s (5.8).
#[tokio::test]
async fn a_partly_placed_pack_goes_by_its_rule_and_the_rest_is_missing() {
    let h = harness_with(FakeFeed::new(true), |plugins| {
        removing_at_once(plugins);
        plugins.placer = Arc::new(ThirdFails(Arc::default()));
    });
    let start = now();
    h.engine.follow(start).await;
    let season = [(1, 1), (1, 2), (1, 3)];
    h.matched_show("Glass Harbor", 1984, "hd", &season, None)
        .await;
    h.pace(start).await;
    let pack = "Glass.Harbor.1984.S01.1080p.BluRay.x264-OLD";
    h.brings(carrying(pack, 3), start + 15 * MINUTE, 1).await;
    h.completes((1..=3).map(|number| episode(pack, number)).collect())
        .await;
    assert_eq!(h.live().await.len(), 2, "two of three placed");
    let missing = "SELECT count(*) FROM part WHERE json_extract(body, '$.state') = 'missing'";
    assert_eq!(h.count(missing).await, 1, "the third");
    h.engine.tick_at(start + 60 * MINUTE).await.unwrap();
    assert_eq!(h.client.removed(), [fake_1()]);
}

//! Following Feeds and searching, on a clock the tests move.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::collections::BTreeMap;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use bowerbird_core::fake::{FakeFeed, FakePlacer};
use bowerbird_core::id::{IndexerId, JobId, TitleId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadFigures, DownloadFile, DownloadState,
    IndexerProtocol, Placed, PlacementMethod, Placer, Retire, SourcePath, StorageProbe,
};
use bowerbird_core::prometheus::PrometheusRecorder;
use bowerbird_core::store::feed_reject;
use bowerbird_core::{
    ErrorKind, Event, OperationError, PartState, Release, RemoveWhen, WantDetail,
};
use bowerbird_engine::{Engine, EngineSettings, Feed, Indexers, Plugins, ScheduleSettings};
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

/// `hd`: any resolution, chosen at once. `best`: 2160p over 1080p.
fn hd() -> Value {
    json!({ "hd": levels(&["any"]), "best": levels(&["2160p", "1080p"]) })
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

/// An Indexer removed from Config leaves the next scrape's gauges: each scrape sets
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
/// Decide turns down for the wanted Title is kept so a comparison can judge it again,
/// the Job shows in its Stage's oldest age, and a failed poll shows its own counts,
/// none, not the last good poll's.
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
    let gap_at = start + 15 * MINUTE + 2 * HOUR;
    h.engine.follow(gap_at).await;
    assert_eq!(h.indexer.pages_read(), [0, 1, 2], "stops at feed_max_pages");
    let feed = h.feed().await;
    assert_eq!((feed.seen, feed.gap_open), (30, true), "{feed:?}");
    let mut logged_gap = || {
        std::iter::from_fn(|| events.try_recv().ok())
            .find(|logged| matches!(logged.event, Event::FeedGap { .. }))
    };
    let Some(Event::FeedGap {
        indexer_id,
        pages,
        since,
    }) = logged_gap().map(|l| l.event)
    else {
        panic!("no feed_gap Event");
    };
    assert_eq!((indexer_id.as_str(), pages), ("tracker", 3));
    assert!(since.is_some(), "the last complete poll");

    let batch: Vec<&str> = (67..117).map(name).collect();
    h.publish(&batch);
    h.engine.follow(gap_at + 15 * MINUTE).await;
    assert!(h.feed().await.gap_open, "15 minutes: still a gap");
    assert!(logged_gap().is_none(), "15 minutes: not logged");

    h.publish(&[name(117)]);
    h.engine.follow(gap_at + 30 * MINUTE).await;
    let feed = h.feed().await;
    assert_eq!(
        (feed.seen, feed.gap_open),
        (1, false),
        "moved on: the next poll reads from there"
    );
}

/// A site sorting by date keeps a Release dated ahead on top until that date.
#[tokio::test]
async fn releases_below_one_dated_ahead_are_read_and_only_new_pages_asked_for() {
    let h = harness();
    let ahead = release("Ahead.2024.1080p.WEB-DL-X");
    h.indexer.ahead.lock().unwrap().insert(ahead.id.clone());
    let names: Vec<String> = (0..60).map(|n| format!("Filler.{n}.2020.720p-X")).collect();
    let mut start = now();
    let publish = |new: std::ops::Range<usize>| {
        let mut feed = h.indexer.feed.lock().unwrap();
        feed.retain(|one| one.id != ahead.id);
        for name in &names[new] {
            feed.insert(0, release(name));
        }
        feed.insert(0, ahead.clone());
    };
    for (case, new, seen, pages) in [
        ("the first poll", 0..12, 10, vec![0]),
        ("one new below it", 12..13, 1, vec![0]),
        ("nothing new", 13..13, 0, vec![0]),
        ("more than a page", 13..25, 12, vec![0, 1]),
    ] {
        publish(new);
        h.engine.follow(start).await;
        start += 15 * MINUTE;
        let feed = h.feed().await;
        assert_eq!((feed.seen, feed.gap_open), (seen, false), "{case}");
        assert_eq!(h.indexer.pages_read(), pages, "{case}");
    }
}

/// A site whose clock runs ahead dates every new Release so.
#[tokio::test]
async fn a_feed_dated_ahead_throughout_is_still_read_back_to_what_was_seen() {
    let h = harness();
    let names: Vec<String> = (0..60).map(|n| format!("Filler.{n}.2020.720p-X")).collect();
    let every = names.iter().map(|name| release(name).id);
    h.indexer.ahead.lock().unwrap().extend(every);
    let start = now();
    for (at, (case, new, seen, pages)) in [
        ("the first poll", 0..30, 10, vec![0]),
        ("nothing new", 30..30, 0, vec![0]),
        ("two new", 30..32, 2, vec![0]),
        ("more than a page", 32..44, 12, vec![0, 1]),
    ]
    .into_iter()
    .enumerate()
    {
        h.publish(&names[new]);
        h.engine.follow(start + at as i64 * 15 * MINUTE).await;
        let feed = h.feed().await;
        assert_eq!((feed.seen, feed.gap_open), (seen, false), "{case}");
        assert_eq!(h.indexer.pages_read(), pages, "{case}");
    }
}

/// [`Rig::pace`] of another Engine than the Harness's.
async fn run(engine: &Engine, at: i64) {
    engine.pace_at(at).await;
    engine.tick_at(at).await.unwrap();
}

/// A search that failed counts as a failure of its Tracker, and every search as made.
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

/// With no Indexer the worker starts no Job and marks no Part searched, so the
/// first Indexer saved searches every waiting Want at the start spacing.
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
    assert_eq!(searches, [1, 1, 2, 2, 3, 3], "one a minute");
}

/// A Part nothing finds, one whose every Release is rejected, and both through a week of
/// the Indexer down, asked for every day for thirty days: one Job each that counts its searches,
/// and the last search's time moves.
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
        for want in [&dune, &alien] {
            h.engine.search(want.clone()).await.unwrap();
        }
        h.pace(at).await;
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
    let last = start + 30 * 24 * HOUR + MINUTE;
    assert_eq!(
        h.searched_at(&alien).await,
        Some(bowerbird_core::date::timestamp(last))
    );
}

impl Harness {
    /// The Want's `searched_at`, as `title_read` gives it.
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
        self.try_call("title_set_pick", input).await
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
/// the Feed's is taken for neither, and the list marks it `Same name`. A pick names the
/// Title, so it settles which film the Release is for, but only a Release that fits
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
    let listed = h
        .call("title_list_releases", json!({ "title_id": old }))
        .await;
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

/// Two Releases naming different years carry one torrent, so the client answers
/// both adds with one Download. The Job that comes second waits while the first runs with
/// it, then refuses it once the first placed from it: one Download is placed as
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

/// A Job of another Title running with the Download puts the Release off, not
/// refuses it. That Job refuses it as far too small for its own Release and seeds it out,
/// so the waiting Job takes the same Download and places it. While it waits it asks the
/// Tracker for nothing, over a restart too, which writes no second waiting step.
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

/// The 1984 Job's Download never gets a byte, and the 2021 Job waits on it, as its best
/// Release is the same torrent. Once stuck, both give it up and neither adds it again. Past
/// the share its Tracker sets the 1984 Job keeps it, and the 2021 Job still moves on.
#[tokio::test(start_paused = true)]
async fn a_job_waiting_on_another_titles_stuck_download_gives_it_up_too() {
    let other = "Glass.Harbor.2021.720p.WEB-DL.x264-ELSE";
    for (elsewhere, share) in [
        (Some(release(other)), None),
        (None, None),
        (Some(release(other)), Some("0%")),
    ] {
        let what = format!("elsewhere {}, share {share:?}", elsewhere.is_some());
        let h = harness_with(FakeFeed::new(true), |plugins| {
            plugins.hit_and_run_threshold = Arc::new(move |_| {
                Some(bowerbird_engine::MustFinish {
                    at: share?.parse().unwrap(),
                    tracker: "Tracker One".to_owned(),
                })
            });
        });
        let start = h.namesakes().await;
        h.brings(carrying(OLD, 8000), start + 15 * MINUTE, 2).await;
        assert_eq!(h.client.added().len(), 1, "{what}: the 1984 Job fetched it");
        let moves_on = elsewhere.is_some();
        h.indexer.find(elsewhere.into_iter().collect());
        h.indexer.publish([carrying(NEW, 8000)]);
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
        for hour in 1..=8 * 24 {
            tokio::time::advance(std::time::Duration::from_secs(3600)).await;
            h.engine.tick_at(start + hour * HOUR).await.unwrap();
            h.engine.give_up_stuck().await.unwrap();
        }
        let kept = share.is_some();
        let removed = if kept { vec![] } else { vec![fake_1()] };
        assert_eq!(h.client.removed(), removed, "{what}: the 1984 Job's");
        let mut refused = h.refusals().await;
        refused.sort();
        let stuck = |name: &str| (name.to_owned(), "did not start in 7 days".to_owned());
        let both = if kept {
            vec![stuck(NEW)]
        } else {
            vec![stuck(OLD), stuck(NEW)]
        };
        assert_eq!(refused, both, "{what}");
        if moves_on {
            let taken = h.taken();
            assert!(taken.contains(&other.to_owned()), "{what}: {taken:?}");
        }
        let added = 2 + usize::from(moves_on);
        assert_eq!(h.client.added().len(), added, "{what}: not added again");
    }
}

/// The Job of another Title placed from the Download and its rule removed it at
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

/// A Job placed two of a season's three episodes from a Download, ended Failed, and its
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

/// The 1984 Job placed the Download before the 2021 Job adds the same torrent. The add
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

/// The nearest case: a Job that placed nothing from a Download it let go of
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

/// The 1984 Job refuses the Download and seeds it out under its Tracker's 72 hours.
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

/// Places the episodes of `fits`; the copy of any other fails while the disk is `full`.
struct Filling {
    placer: Arc<FakePlacer>,
    fits: &'static [&'static str],
    full: Arc<AtomicBool>,
}

impl Placer for Filling {
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        // File name only: the temp folder can hold the marker too.
        let name = destination.as_path().file_name().unwrap_or_default();
        let name = name.to_string_lossy();
        let fits = self.fits.iter().any(|episode| name.contains(episode));
        if !fits && self.full.load(Ordering::Relaxed) {
            let error = OperationError::new(ErrorKind::Internal, "no space left on the device");
            return Box::pin(std::future::ready(Err(error)));
        }
        self.placer.place(source, destination, job, methods, retire)
    }

    fn probe(
        &self,
        dir: std::path::PathBuf,
    ) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        self.placer.probe(dir)
    }
}

/// A season pack places one of three episodes and the disk is full: the other two are missing
/// again. The Download stays past its Tracker's rule, 0s, until a search has placed them from it
/// (5.8).
#[tokio::test]
async fn a_partly_placed_pack_stays_until_the_rest_is_placed_from_it() {
    let full = Arc::new(AtomicBool::new(true));
    let h = harness_with(FakeFeed::new(true), |plugins| {
        removing_at_once(plugins);
        plugins.placer = Arc::new(Filling {
            placer: Arc::default(),
            fits: &["E01"],
            full: Arc::clone(&full),
        });
    });
    let start = now();
    h.engine.follow(start).await;
    let season = [(1, 1), (1, 2), (1, 3)];
    let show = (h.matched_show("Glass Harbor", 1984, "hd", &season, None)).await;
    h.pace(start).await;
    let pack = "Glass.Harbor.1984.S01.1080p.BluRay.x264-OLD";
    h.brings(carrying(pack, 3), start + 15 * MINUTE, 1).await;
    h.completes((1..=3).map(|number| episode(pack, number)).collect())
        .await;
    assert_eq!(h.live().await.len(), 1, "one of three placed");
    let missing = "SELECT count(*) FROM part WHERE json_extract(body, '$.state') = 'missing'";
    assert_eq!(h.count(missing).await, 2, "the rest");
    h.engine.tick_at(start + 60 * MINUTE).await.unwrap();
    assert_eq!(h.client.removed(), [], "the rest is wanted");

    full.store(false, Ordering::Relaxed);
    h.indexer.find(vec![carrying(pack, 3)]);
    h.engine.search_title(show.title.id).await.unwrap();
    h.ticks(4).await;
    assert_eq!(h.live().await.len(), 3, "the rest placed");
    h.engine.tick_at(start + 120 * MINUTE).await.unwrap();
    assert_eq!(h.client.removed(), [fake_1()], "all placed");
}

/// The disk fills before a pack's last episodes. A search and a Feed find only an episode of its
/// own, and place from the pack in the client first; with the pack gone, or its file no longer in
/// it, that episode is downloaded (5.8).
#[tokio::test]
async fn missing_episodes_are_placed_from_the_download_in_the_client_before_a_new_one() {
    #[derive(Clone, Copy)]
    struct Case {
        name: &'static str,
        placed: &'static [&'static str],
        by_feed: bool,
        listed: bool,
        single: &'static str,
        still_full: bool,
        pack: Pack,
        downloads: usize,
    }
    #[derive(Clone, Copy)]
    enum Pack {
        Kept,
        Gone,
        Unfinished,
        WithoutTheRest,
    }
    let last = Case {
        name: "a search for the last one",
        placed: &["E01", "E02"],
        by_feed: false,
        listed: true,
        single: "Glass.Harbor.1984.S01E03.1080p.BluRay.x264-NEW",
        still_full: false,
        pack: Pack::Kept,
        downloads: 1,
    };
    let cases = [
        Case {
            name: "a Feed's Release of the last one",
            by_feed: true,
            ..last
        },
        Case {
            name: "a Feed's better Release, taken once the pack's is placed",
            by_feed: true,
            single: "Glass.Harbor.1984.S01E03.2160p.BluRay.x265-NEW",
            downloads: 2,
            ..last
        },
        Case {
            name: "a search for two",
            placed: &["E01"],
            ..last
        },
        Case {
            name: "a search no Tracker answers with anything",
            listed: false,
            ..last
        },
        Case {
            name: "a disk still full",
            still_full: true,
            ..last
        },
        Case {
            name: "the pack gone",
            pack: Pack::Gone,
            downloads: 2,
            ..last
        },
        Case {
            name: "the pack not finished",
            pack: Pack::Unfinished,
            downloads: 2,
            ..last
        },
        Case {
            name: "the pack without its file",
            pack: Pack::WithoutTheRest,
            downloads: 2,
            ..last
        },
        last,
    ];
    for case in cases {
        let name = case.name;
        let full = Arc::new(AtomicBool::new(true));
        let h = harness_with(FakeFeed::new(true), |plugins| {
            removing_at_once(plugins);
            plugins.placer = Arc::new(Filling {
                placer: Arc::default(),
                fits: case.placed,
                full: Arc::clone(&full),
            });
        });
        let start = now();
        h.engine.follow(start).await;
        let season = [(1, 1), (1, 2), (1, 3)];
        let show = (h.matched_show("Glass Harbor", 1984, "best", &season, None)).await;
        h.pace(start).await;
        let pack = "Glass.Harbor.1984.S01.1080p.BluRay.x264-OLD";
        h.brings(carrying(pack, 3), start + 15 * MINUTE, 1).await;
        let files: Vec<DownloadFile> = (1..=3).map(|number| episode(pack, number)).collect();
        h.completes(files.clone()).await;
        assert_eq!(h.live().await.len(), case.placed.len(), "{name}: placed");
        full.store(case.still_full, Ordering::Relaxed);
        match case.pack {
            Pack::Kept => {}
            Pack::Gone => {
                h.client.forget(&fake_1());
                h.ticks(1).await;
            }
            Pack::Unfinished => h.client.set_status(
                &fake_1(),
                DownloadState::Downloading,
                0.5,
                DownloadFigures::default(),
            ),
            Pack::WithoutTheRest => h.client.set_files(&fake_1(), files[..2].to_vec()),
        }

        let single = release(case.single);
        if case.listed {
            h.indexer.find(vec![single.clone()]);
        }
        if case.by_feed {
            h.brings(single, start + 30 * MINUTE, 4).await;
        } else {
            h.engine.search_title(show.title.id).await.unwrap();
            h.ticks(4).await;
        }
        assert_eq!(h.client.added().len(), case.downloads, "{name}: downloads");
        let every = (case.downloads == 1 && !case.still_full) || case.single.contains("2160p");
        let placed = if every { 3 } else { case.placed.len() };
        assert_eq!(h.live().await.len(), placed, "{name}: placed after");
    }
}

/// A search for three episodes, one of them unplaced in the client from a Tracker switched off
/// since: that one is placed, and the rest are searched for.
#[tokio::test]
async fn what_no_download_in_the_client_holds_is_searched_for() {
    let full = Arc::new(AtomicBool::new(true));
    let first_on = Arc::new(AtomicBool::new(true));
    let feed = FakeFeed::new(true);
    let h = harness_with(feed.clone(), |plugins| {
        plugins.placer = Arc::new(Filling {
            placer: Arc::default(),
            fits: &[],
            full: Arc::clone(&full),
        });
        let first_on = Arc::clone(&first_on);
        plugins.indexers = Arc::new(move || {
            let on = if first_on.load(Ordering::Relaxed) {
                "tracker"
            } else {
                "other"
            };
            let indexer: Arc<dyn IndexerProtocol> = feed.clone();
            BTreeMap::from([(IndexerId::new(on), indexer)])
        });
    });
    let start = now();
    h.engine.follow(start).await;
    let season = [(1, 1), (1, 2), (1, 3)];
    let show = (h.matched_show("Glass Harbor", 1984, "hd", &season, None)).await;
    h.pace(start).await;
    let second = "Glass.Harbor.1984.S01E02.1080p.BluRay.x264-OLD";
    h.brings(carrying(second, 1), start + 15 * MINUTE, 1).await;
    h.completes(vec![video(second)]).await;
    assert_eq!(h.live().await, [""; 0], "the disk is full");

    full.store(false, Ordering::Relaxed);
    first_on.store(false, Ordering::Relaxed);
    let third = "Glass.Harbor.1984.S01E03.1080p.BluRay.x264-NEW";
    h.indexer.find(vec![common::release_from("other", third)]);
    h.engine.search_title(show.title.id).await.unwrap();
    h.ticks(6).await;
    assert_eq!(h.live().await.len(), 1, "the one in the client is placed");
    let added = h.client.added();
    let added: Vec<&str> = added.iter().map(|release| release.name.as_str()).collect();
    assert_eq!(added, [second, third], "the rest searched for");
}

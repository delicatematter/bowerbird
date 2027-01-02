//! The staggered search of what is missing (BEHAVIORS.md 3.2): an added Tracker, or a stretch of
//! its Feed missed, queues one search a season or film, a minute apart, on the stored queue.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::collections::BTreeMap;
use std::ops::Deref;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bowerbird_core::date;
use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, TitleId};
use bowerbird_core::plugin::IndexerProtocol;
use bowerbird_core::{PartState, Release};
use bowerbird_engine::{EngineSettings, Indexers, SearchedFor};
use bowerbird_titles::want;
use common::{DAY, GB, Rig, World, hd, now};
use serde_json::{Value, json};
use tokio::task::JoinSet;
use tokio::time::Instant;

const MINUTE: u64 = 60;
const HOUR: i64 = 3600;
/// More than the pages one poll reads back.
const FLOOD: usize = 1000;

type Asked = (String, Option<u32>, Option<u32>);

/// Stopped once dropped.
struct Workers(JoinSet<()>);

impl Workers {
    async fn work(&self, seconds: u64) {
        assert_eq!(self.0.len(), 2, "both workers");
        tokio::time::sleep_until(Instant::now() + Duration::from_secs(seconds)).await;
    }
}

struct Harness {
    rig: Rig,
    /// Those in Config, as a person adds and removes them.
    trackers: Arc<Mutex<BTreeMap<&'static str, Arc<FakeFeed>>>>,
    published: usize,
}

impl Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Harness {
    fn new() -> Self {
        let world = World::with_media_paths(|dir| {
            vec![("films", dir.join("films")), ("shows", dir.join("shows"))]
        });
        // The default spacing, not the World's one a second.
        let settings = EngineSettings {
            start_spacing_seconds: MINUTE,
            ..world.settings()
        };
        let trackers = Arc::new(Mutex::new(BTreeMap::<&str, Arc<FakeFeed>>::new()));
        let added = Arc::clone(&trackers);
        let indexers: Arc<Indexers> = Arc::new(move || {
            (added.lock().unwrap().iter())
                .map(|(id, tracker)| {
                    let tracker: Arc<dyn IndexerProtocol> = tracker.clone();
                    (IndexerId::new(*id), tracker)
                })
                .collect()
        });
        let rig = Rig::with_settings(world, settings, hd(), |plugins| plugins.indexers = indexers);
        Self {
            rig,
            trackers,
            published: 0,
        }
    }

    fn add(&self, id: &'static str, has_feed: bool) -> Arc<FakeFeed> {
        let tracker = FakeFeed::new(has_feed);
        (self.trackers.lock().unwrap()).insert(id, tracker.clone());
        tracker
    }

    /// The Title's Parts missing, as an import or a scan found them: no first search is due.
    async fn found_missing(&self, title_id: &TitleId) {
        let id = title_id.clone();
        (self.store)
            .call(move |c| {
                let parts = want::parts(c, &id)?;
                want::found_missing(c, parts.iter().map(|part| &part.id))
            })
            .await
            .unwrap();
    }

    /// What a save of these Trackers says it starts.
    async fn first_read_searches(&self, trackers: &[&str]) -> usize {
        let every =
            |id: &&str| -> (IndexerId, SearchedFor) { (IndexerId::new(*id), Box::new(|_| true)) };
        let trackers = trackers.iter().map(every).collect();
        self.engine.first_read_searches(trackers).await.unwrap()
    }

    async fn film(&self, name: &str) -> TitleId {
        let missing = PartState::Missing;
        let (want, _) = self.matched_film(name, 2021, "hd", missing, None).await;
        self.found_missing(&want.title.id).await;
        want.title.id
    }

    /// A file for the film arrives.
    async fn hold(&self, title_id: &TitleId) {
        let id = title_id.clone();
        (self.store)
            .call(move |c| {
                let part = want::film_part(c, &id)?;
                want::set_part_state(c, &part, PartState::Available)?;
                let quality = r#"{"source":"web_dl","resolution":"1080p","modifier":null,"three_d":false,"interlaced":false}"#;
                common::hold(c, &part, "films", "A film.mkv", 6 * GB, quality)?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// Starts the Job and Task workers, side by side as in the app: a Task under way is never
    /// dropped, which would leave it running for good.
    fn start(&self) -> Workers {
        let (tasks, jobs) = (self.engine.clone(), self.engine.clone());
        let mut workers = JoinSet::new();
        workers.spawn(async move {
            let mut every = tokio::time::interval(Duration::from_secs(5));
            loop {
                every.tick().await;
                tasks.run_tasks().await;
            }
        });
        workers.spawn(async move {
            let mut every = tokio::time::interval(Duration::from_secs(5));
            loop {
                every.tick().await;
                jobs.pace_at(now()).await;
                jobs.tick().await.unwrap();
            }
        });
        Workers(workers)
    }

    /// `kind` and `not_before` of each queued Task, first to start first.
    async fn queued(&self) -> Vec<Value> {
        let listed = self.call("task_list", json!({ "limit": 100 })).await;
        let mut queued: Vec<Value> = (listed["items"].as_array().unwrap().iter())
            .filter(|task| task["state"] == "queued")
            .cloned()
            .collect();
        queued.sort_by_key(|task| task["not_before"].as_str().map(str::to_owned));
        queued
    }

    /// More Releases than one poll reads back, published at `at`.
    fn flood(&mut self, tracker: &FakeFeed, at: i64) {
        let from = self.published;
        self.published += FLOOD;
        tracker.publish((from..self.published).map(|n| {
            let name = format!("Filler.{n}.2020.720p-X");
            Release {
                published_at: Some(date::timestamp(at)),
                ..common::release_from("tracker", &name)
            }
        }));
    }
}

fn asked(tracker: &FakeFeed) -> Vec<Asked> {
    (tracker.queries().into_iter())
        .map(|query| (query.name, query.season, query.number))
        .collect()
}

/// Three seasons and two films, one held: a Tracker added is asked once a season and once for
/// the film missing, a minute apart, and the one there before is asked nothing. A season whose
/// search found nothing is not followed by its episodes. Restarted while all wait, the queue
/// still holds every search at its time.
#[tokio::test(start_paused = true)]
async fn an_added_tracker_is_asked_once_a_season_a_minute_apart() {
    let mut h = Harness::new();
    let before = h.add("before", true);
    h.engine.follow(now()).await;
    let episodes: Vec<(u32, u32)> = (1..=3).flat_map(|s| (1..=4).map(move |n| (s, n))).collect();
    let show = h
        .matched_show("Slow River", 2020, "hd", &episodes, None)
        .await;
    h.found_missing(&show.title.id).await;
    h.film("Arrow Lake").await;
    let held = h.film("Ember Road").await;
    h.hold(&held).await;

    let added = h.add("added", true);
    let feed_off = h.add("feed-off", false);
    assert_eq!(h.first_read_searches(&["before"]).await, 0, "read before");
    assert_eq!(h.first_read_searches(&["before", "added"]).await, 4);
    h.engine.follow(now()).await;
    let queued = h.queued().await;
    assert_eq!(queued.len(), 4, "{queued:#?}");
    h.rig.restart();
    h.engine.requeue_cut_short_tasks().await;
    assert_eq!(h.queued().await, queued, "a restart keeps them");

    let workers = h.start();
    let mut each_minute = Vec::new();
    for _ in 0..6 {
        workers.work(MINUTE).await;
        each_minute.push(added.searches());
    }
    assert_eq!(each_minute, [1, 2, 3, 4, 4, 4]);
    let mut all = asked(&added);
    all.sort();
    let season = |n| ("Slow River".to_owned(), Some(n), None);
    let film = ("Arrow Lake".to_owned(), None, None);
    assert_eq!(all, [film, season(1), season(2), season(3)]);

    workers.work(6 * 60 * MINUTE).await;
    let searches = [&added, &before, &feed_off].map(|tracker| tracker.searches());
    assert_eq!(searches, [4, 0, 0], "hours later");
}

/// A film that arrives before its turn is not searched.
#[tokio::test(start_paused = true)]
async fn a_film_no_longer_missing_at_its_turn_is_not_searched() {
    let h = Harness::new();
    h.film("Arrow Lake").await;
    let second = h.film("Ember Road").await;
    let tracker = h.add("added", true);
    h.engine.follow(now()).await;
    h.hold(&second).await;
    h.start().work(5 * MINUTE).await;
    assert_eq!(asked(&tracker), [("Arrow Lake".to_owned(), None, None)]);
    assert!(h.queued().await.is_empty());
}

/// Two Trackers added together share each search: it is queued once and asks both.
#[tokio::test(start_paused = true)]
async fn trackers_added_together_share_each_search() {
    let h = Harness::new();
    h.film("Arrow Lake").await;
    h.film("Ember Road").await;
    let trackers = [h.add("one", true), h.add("two", true)];
    assert_eq!(h.first_read_searches(&["one", "two"]).await, 2);
    h.engine.follow(now()).await;
    assert_eq!(h.queued().await.len(), 2);
    h.start().work(3 * MINUTE).await;
    assert_eq!(trackers.map(|tracker| tracker.searches()), [2, 2]);
}

/// A poll that misses 2 hours or more searches what is missing on that Tracker, once a day at
/// most. A shorter gap does not, however long ago the last poll was, and leaves the day's search
/// unused.
#[tokio::test(start_paused = true)]
async fn a_gap_of_two_hours_searches_what_is_missing_at_most_once_a_day() {
    let mut h = Harness::new();
    let tracker = h.add("tracker", true);
    let (start, clock) = (now(), Instant::now());
    h.flood(&tracker, start);
    h.engine.follow(start).await;
    h.film("Arrow Lake").await;
    h.engine.follow(start + 900).await;
    assert_eq!(h.queued().await.len(), 0, "read back: nothing missed");

    let mut last = start + 900;
    let polls = [
        ("just under 2 hours missed", DAY, 2 * HOUR - 1, 0),
        ("2 hours missed", DAY + 3 * HOUR, 2 * HOUR, 1),
        ("again the same day", DAY + 6 * HOUR, 2 * HOUR, 1),
        ("a day later", 2 * DAY + 3 * HOUR, 2 * HOUR, 2),
    ];
    for (case, at, missed, searches) in polls {
        h.flood(&tracker, last + missed);
        last = start + at;
        tokio::time::sleep_until(clock + Duration::from_secs(at.unsigned_abs())).await;
        h.engine.follow(start + at).await;
        h.start().work(2 * MINUTE).await;
        assert_eq!(tracker.searches(), searches, "{case}");
    }
}

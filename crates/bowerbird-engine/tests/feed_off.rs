//! A Tracker with its Feed off is asked only by a search a person, an agent or a new Want
//! starts; every other search asks the rest (BEHAVIORS.md 3.1).
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::WantId;
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_core::{PartState, Release, date};
use bowerbird_engine::{Engine, MissingSearch, Plugins};
use common::{World, now};
use serde_json::json;

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

struct Harness {
    world: World,
    /// Its Feed on.
    on: Arc<FakeFeed>,
    /// Its Feed off.
    off: Arc<FakeFeed>,
    engine: Engine,
}

impl Harness {
    fn new() -> Self {
        let world = World::new();
        let (on, off) = (FakeFeed::new(true), FakeFeed::new(false));
        let engine = engine(&world, vec![("on", &on), ("off", &off)]);
        Self {
            world,
            on,
            off,
            engine,
        }
    }

    async fn wanted(&self) -> WantId {
        wanted(&self.world).await
    }

    /// How often each was searched: the Tracker with its Feed on, then the other.
    fn asked(&self) -> (usize, usize) {
        (self.on.searches(), self.off.searches())
    }

    async fn run(&self, from: i64, seconds: i64) {
        run(&self.engine, from, seconds).await;
    }
}

fn engine(world: &World, trackers: Vec<(&str, &Arc<FakeFeed>)>) -> Engine {
    let trackers = trackers.into_iter().map(|(id, t)| (id, Arc::clone(t) as _));
    let plugins = Plugins {
        indexers: common::indexers(trackers.collect()),
        profiles: common::profiles(json!({"hd": { "levels": [{ "resolution": "any" }] }})),
        ..world.plugins()
    };
    world.engine(world.settings(), plugins)
}

/// A film with nothing on disk.
async fn wanted(world: &World) -> WantId {
    let missing = PartState::Missing;
    let (want, _) = (world.matched_film("Dune", 2021, "hd", missing, None)).await;
    want.id
}

/// The worker's rounds, five minutes apart.
async fn run(engine: &Engine, from: i64, seconds: i64) {
    for at in (from..=from + seconds).step_by(300) {
        engine.pace_at(at).await;
        engine.tick_at(at).await.unwrap();
    }
}

/// A new Want asks both. Days of the backlog search and the daily run then ask only the one
/// followed; a person's search, and a Run now, ask both again.
#[tokio::test(start_paused = true)]
async fn a_tracker_with_its_feed_off_is_asked_only_when_asked_for() {
    let h = Harness::new();
    let want = h.wanted().await;
    let start = now();
    h.engine.follow(start).await;
    h.run(start, 0).await;
    assert_eq!(h.asked(), (1, 1), "a new Want's first search");

    h.run(start + DAY + HOUR, HOUR).await;
    assert_eq!(h.asked(), (2, 1), "the backlog search");
    let daily = h.engine.search_missing(start + 2 * DAY, false).await;
    assert_eq!(
        daily.unwrap(),
        MissingSearch::Fed,
        "one Feed off fails none"
    );
    h.run(start + 2 * DAY, HOUR / 2).await;
    assert_eq!(h.asked(), (2, 1), "the daily run asks no other Tracker");

    h.engine.search(want).await.unwrap();
    h.run(start + 2 * DAY + 2 * HOUR, 0).await;
    assert_eq!(h.asked(), (3, 2), "Search now");
    let run_now = start + 2 * DAY + 3 * HOUR;
    h.engine.search_missing(run_now, true).await.unwrap();
    h.run(run_now, HOUR).await;
    assert_eq!(h.asked(), (4, 3), "Run now");
}

/// With every Feed off nothing follows the Want's first search, and none is foreseen.
#[tokio::test(start_paused = true)]
async fn with_every_feed_off_no_search_starts_by_itself() {
    let world = World::new();
    let off = FakeFeed::new(false);
    let engine = engine(&world, vec![("off", &off)]);
    wanted(&world).await;
    let start = now();
    run(&engine, start, 0).await;
    assert_eq!(off.searches(), 1, "a new Want's first search");

    let daily = engine.search_missing(start + DAY, false).await.unwrap();
    assert_eq!(daily, MissingSearch::NoFeed);
    run(&engine, start + DAY, DAY).await;
    assert_eq!(off.searches(), 1);
    let foreseen = (engine.search_at_of())().await.unwrap();
    assert!(foreseen.at.is_empty(), "{:?}", foreseen.at);
}

/// A failed poll, then a gap: what they start asks the Tracker with its Feed on alone. A gap in
/// a Feed since switched off hurries nothing.
#[tokio::test(start_paused = true)]
async fn a_failed_poll_or_a_gap_asks_no_tracker_with_its_feed_off() {
    let h = Harness::new();
    h.wanted().await;
    let start = now();
    h.engine.follow(start).await;
    h.run(start, 0).await;
    *h.on.down.lock().unwrap() = true;
    h.engine.follow(start + HOUR).await;
    *h.on.down.lock().unwrap() = false;
    let due = start + 2 * HOUR;
    assert_eq!(
        h.engine.search_missing(due, false).await.unwrap(),
        MissingSearch::Due { missing: 1 }
    );
    h.run(due, 0).await;
    assert_eq!(h.asked(), (2, 1), "after a failed poll");

    let opened = date::timestamp(due + HOUR);
    (h.world.store)
        .call(move |c| {
            let gap = "UPDATE feed SET body = json_set(body, '$.row.gap_opened_at', ?1)";
            Ok(c.execute(gap, [&opened])?)
        })
        .await
        .unwrap();
    let switched_off = FakeFeed::new(false);
    let other = FakeFeed::new(true);
    let engine = engine(&h.world, vec![("on", &switched_off), ("other", &other)]);
    run(&engine, due + HOUR, HOUR).await;
    assert_eq!((switched_off.searches(), other.searches()), (0, 0));

    h.run(due + HOUR, HOUR).await;
    assert_eq!(h.asked(), (3, 1), "after a gap");
}

/// A search the backlog search started, still running when a person asks, asks every Tracker.
#[tokio::test(start_paused = true)]
async fn a_person_asking_during_a_backlog_search_asks_every_tracker() {
    let h = Harness::new();
    let want = h.wanted().await;
    let start = now();
    h.run(start, 0).await;
    h.engine.pace_at(start + DAY + HOUR).await;
    h.engine.search(want).await.unwrap();
    h.run(start + DAY + HOUR, 0).await;
    assert_eq!(h.asked(), (2, 2));
}

/// A Feed's Release that turns out wrong: the search for another asks no Tracker with its Feed
/// off.
#[tokio::test(start_paused = true)]
async fn a_feeds_release_refused_is_looked_for_where_feeds_are_on() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    h.wanted().await;
    h.run(start, 0).await;
    let name = "Dune.2021.1080p.WEB-DL-GROUP";
    h.on.publish([Release {
        bytes: Some(8_000_000_000),
        ..common::release_from("on", name)
    }]);
    h.engine.follow(start + HOUR).await;
    for _ in 0..2 {
        h.engine.tick().await.unwrap();
    }
    assert_eq!(h.world.client.added().len(), 1);
    // Far smaller than the Release says: refused.
    let file = DownloadFile {
        path: format!("/downloads/{name}/{name}.mkv").into(),
        bytes: 1000,
    };
    (h.world.client).complete(&ClientDownloadId::new("fake-1"), vec![file]);
    for _ in 0..4 {
        h.engine.tick().await.unwrap();
    }
    assert_eq!(h.asked(), (2, 1));
}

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
use bowerbird_core::{PartState, Release, TitleFlag};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_titles::want;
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
        trackers: common::trackers(trackers.collect()),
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

/// A new Want asks both, and a person's search does again. Between them days of the worker, with
/// every other poll failing, ask neither, and no search is foreseen (BEHAVIORS.md 3.2).
#[tokio::test(start_paused = true)]
async fn a_tracker_is_searched_when_asked_and_never_by_a_timer() {
    let h = Harness::new();
    let want = h.wanted().await;
    let start = now();
    h.engine.follow(start).await;
    h.run(start, 0).await;
    assert_eq!(h.asked(), (1, 1), "a new want's first search");

    for day in 1..=3 {
        *h.on.down.lock().unwrap() = day % 2 == 1;
        h.engine.follow(start + day * DAY).await;
        h.run(start + day * DAY, 2 * HOUR).await;
    }
    assert_eq!(h.asked(), (1, 1), "days later");
    let foreseen = (h.engine.search_at_of())().await.unwrap();
    assert!(foreseen.at.is_empty(), "{:?}", foreseen.at);

    *h.on.down.lock().unwrap() = false;
    h.engine.search(want).await.unwrap();
    h.run(start + 4 * DAY, 0).await;
    assert_eq!(h.asked(), (2, 2), "Search now");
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

/// A film flagged `search_again` before its first search, as one passed over while its Media
/// path was not loaded, is left to that search: the one that asks a Tracker with its Feed off.
#[tokio::test]
async fn a_flagged_film_never_searched_is_left_to_its_first_search() {
    let h = Harness::new();
    let missing = PartState::Missing;
    let (want, part) = (h.world.matched_film("Dune", 2021, "hd", missing, None)).await;
    let flag = TitleFlag::SearchAgain;
    (h.world.store)
        .call(move |c| want::set_flag(c, &want.title.id, flag, &[part]))
        .await
        .unwrap();

    assert_eq!(h.engine.search_again().await.unwrap(), 0);
    h.run(now(), HOUR).await;
    assert_eq!(h.asked(), (1, 1));
    let flagged = h.world.store.call(move |c| want::flagged(c, flag)).await;
    assert_eq!(flagged.unwrap(), [], "both answered");
}

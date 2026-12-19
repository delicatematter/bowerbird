//! BEHAVIORS.md 3.35 (#2763): a season numbered by year is named `S1933` by its Releases,
//! never `S1933E23`, so it is asked for as a season only. An ordinary season's backlog search
//! still leaves its episodes to be asked alone (3.4).
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::Release;
use bowerbird_core::fake::FakeFeed;
use bowerbird_engine::{Engine, Plugins};
use common::{World, now};
use serde_json::json;

const HOUR: i64 = 3600;

struct Harness {
    world: World,
    tracker: Arc<FakeFeed>,
    engine: Engine,
}

impl Harness {
    /// A show missing `episodes`; the Tracker lists `found` for every search.
    async fn new(episodes: &[(u32, u32)], found: &[&str]) -> Self {
        let world = World::with_media_paths(|dir| vec![("shows", dir.join("shows"))]);
        let found = (found.iter())
            .map(|name| Release {
                bytes: None,
                ..common::release_from("tracker", name)
            })
            .collect();
        let tracker = FakeFeed::finding(found);
        let profiles = common::profiles(json!({
            "hd": { "levels": [{ "resolution": "1080p" }], "choose_after": "0s" },
        }));
        let plugins = Plugins {
            indexers: common::indexers(vec![("tracker", tracker.clone())]),
            profiles,
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        world
            .matched_show("Paper Parade", 1931, "hd", episodes, Some(7))
            .await;
        Self {
            world,
            tracker,
            engine,
        }
    }

    /// The first search, then the backlog search a day later, past its 24 hour interval.
    async fn search(&self) {
        let start = now();
        for at in (0..27 * HOUR).step_by(15 * 60) {
            self.engine.pace_at(start + at).await;
            self.engine.tick_at(start + at).await.unwrap();
        }
    }

    /// `(season, number)` of each search, in order.
    fn asked(&self) -> Vec<(Option<u32>, Option<u32>)> {
        (self.tracker.queries().into_iter())
            .map(|query| (query.season, query.number))
            .collect()
    }
}

/// Mutation: `backlog_pick` leaving a year season's Parts to `next_alone` asks the season
/// again for each.
#[tokio::test(start_paused = true)]
async fn three_missing_episodes_of_a_year_season_are_asked_as_the_season_only() {
    let h = Harness::new(&[(1933, 21), (1933, 22), (1933, 23)], &[]).await;
    h.search().await;
    assert_eq!(h.asked(), [(Some(1933), None), (Some(1933), None)]);
}

/// Mutation: `search_query` keeping a year season's number asks `S1933E22`.
#[tokio::test(start_paused = true)]
async fn one_missing_episode_of_a_year_season_is_asked_as_the_season() {
    let h = Harness::new(&[(1933, 22)], &[]).await;
    h.search().await;
    assert_eq!(h.asked(), [(Some(1933), None), (Some(1933), None)]);
}

/// Mutation: `by_year` true from season 1 asks no episode alone.
#[tokio::test(start_paused = true)]
async fn an_ordinary_season_still_asks_its_episodes_alone_after_the_season() {
    let h = Harness::new(&[(12, 1), (12, 2), (12, 3)], &[]).await;
    h.search().await;
    // Each episode alone finds nothing, so asks its season too (#2784).
    let asked = [
        (Some(12), None),
        (Some(12), None),
        (Some(12), Some(1)),
        (Some(12), None),
        (Some(12), Some(2)),
        (Some(12), None),
        (Some(12), Some(3)),
        (Some(12), None),
    ];
    assert_eq!(h.asked(), asked);
}

/// Mutation: the parser's season read to three digits takes nothing and asks again.
#[tokio::test(start_paused = true)]
async fn a_year_season_pack_is_taken() {
    let pack = "Paper.Parade.S1933.1080p.WEB-DL-GRP";
    let h = Harness::new(&[(1933, 21), (1933, 22), (1933, 23)], &[pack]).await;
    h.search().await;
    assert_eq!(h.asked(), [(Some(1933), None)]);
    let taken: Vec<String> = (h.world.client.added().into_iter())
        .map(|release| release.name)
        .collect();
    assert_eq!(taken, [pack]);
}

//! #1770: a Feed Release for a wanted show's season or episode its Title does not list looks
//! the Title up again, at most once an hour, and is judged against the fresh list.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use bowerbird_core::WantState;
use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{ShowStatus, TitleMetadata};
use bowerbird_core::store::feed_reject::{self, FeedReject};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_wants::want;
use common::{ChangingSource, World, now, show};
use serde_json::json;

const MINUTE: i64 = 60;

struct Harness {
    world: World,
    feed: Arc<FakeFeed>,
    source: Arc<ChangingSource>,
    engine: Engine,
    /// The show as the source answers at first: no episode listed.
    unlisted: TitleMetadata,
    title_id: TitleId,
}

/// A show wanted under `hd` before its source lists any episode.
async fn harness() -> Harness {
    let world = World::new();
    let feed = FakeFeed::new(true);
    let source = Arc::new(ChangingSource::default());
    let unlisted = show("Paper Lanterns", 900_301, ShowStatus::Continuing, &[]);
    source.set(unlisted.clone());
    let title_id = world.wanted_show(&unlisted, "hd").await;
    let plugins = Plugins {
        metadata_source: source.clone(),
        indexers: common::indexers(vec![("tracker", feed.clone())]),
        profiles: common::profiles(json!({"hd": {
            "levels": [{ "resolution": "any" }],
            "choose_after": "0s",
        }})),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    Harness {
        world,
        feed,
        source,
        engine,
        unlisted,
        title_id,
    }
}

impl Harness {
    fn publish(&self, name: &str) {
        self.feed.publish([common::release_from("tracker", name)]);
    }

    fn lookups(&self) -> u32 {
        self.source.lookups(&self.unlisted)
    }

    async fn want_state(&self) -> WantState {
        let id = self.title_id.clone();
        let want = self.world.store.call(move |c| want::of_title(c, &id));
        want.await.unwrap().unwrap().state
    }

    async fn rejects(&self) -> Vec<FeedReject> {
        let id = self.title_id.clone();
        let kept = self
            .world
            .store
            .call(move |c| feed_reject::for_title(c, &id));
        kept.await.unwrap()
    }
}

/// A show wanted with its new episodes before the source lists any reads Unreleased, not
/// Available. Once the source lists the season, the Feed poll that shows its pack looks the
/// show up and chooses the pack.
#[tokio::test(start_paused = true)]
async fn a_feed_release_for_a_season_not_listed_yet_looks_the_show_up_and_is_chosen() {
    let h = harness().await;
    assert_eq!(h.want_state().await, WantState::Unreleased);
    let start = now();
    h.engine.follow(start).await;

    h.source.set(show(
        "Paper Lanterns",
        900_301,
        ShowStatus::Continuing,
        &[
            (1, 1, "2025-03-01"),
            (1, 2, "2025-03-01"),
            (1, 3, "2025-03-01"),
        ],
    ));
    h.publish("Paper.Lanterns.S01.1080p.WEB-DL-GROUP");
    h.engine.follow(start + 15 * MINUTE).await;
    h.engine.tick_at(start + 15 * MINUTE).await.unwrap();

    assert_eq!(h.lookups(), 1, "looked up in the poll");
    let added: Vec<String> = h.world.client.added().into_iter().map(|a| a.name).collect();
    assert_eq!(added, ["Paper.Lanterns.S01.1080p.WEB-DL-GROUP"]);
    assert!(h.rejects().await.is_empty());
}

/// While the source still lists nothing, each such Release is kept as a Feed reject marked
/// unlisted, and the show is looked up at most once an hour.
#[tokio::test(start_paused = true)]
async fn a_release_the_source_still_does_not_list_is_kept_and_costs_one_lookup_an_hour() {
    let h = harness().await;
    let start = now();
    h.engine.follow(start).await;

    h.publish("Paper.Lanterns.S01E01.1080p.WEB-DL-GROUP");
    h.engine.follow(start + 15 * MINUTE).await;
    assert_eq!(h.lookups(), 1);
    h.publish("Paper.Lanterns.S01E02.1080p.WEB-DL-GROUP");
    h.engine.follow(start + 30 * MINUTE).await;
    assert_eq!(h.lookups(), 1, "once an hour, not once a poll");
    h.publish("Paper.Lanterns.S01E03.1080p.WEB-DL-GROUP");
    h.engine.follow(start + 76 * MINUTE).await;
    assert_eq!(h.lookups(), 2, "an hour on");
    let past = h.source.past_the_cache.load(Ordering::Relaxed);
    assert_eq!(past, 2, "the File cache holds the answer that lacked them");

    let kept: Vec<(String, bool)> = (h.rejects().await.into_iter())
        .map(|reject| (reject.name, reject.not_listed))
        .collect();
    assert_eq!(
        kept,
        [
            ("Paper.Lanterns.S01E03.1080p.WEB-DL-GROUP".to_owned(), true),
            ("Paper.Lanterns.S01E02.1080p.WEB-DL-GROUP".to_owned(), true),
            ("Paper.Lanterns.S01E01.1080p.WEB-DL-GROUP".to_owned(), true),
        ]
    );
    assert!(h.world.client.added().is_empty());
}

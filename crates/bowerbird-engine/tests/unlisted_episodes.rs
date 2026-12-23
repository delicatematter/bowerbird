//! #1770: a Feed Release for a wanted show's season or episode its Title does not list looks
//! the Title up again, at most once an hour, and is judged against the fresh list.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use bowerbird_core::WantState;
use bowerbird_core::fake::FakeFeed;
use bowerbird_core::plugin::ShowStatus;
use bowerbird_core::store::feed_reject;
use bowerbird_wants::want;
use common::{ChangingSource, Rig, World, levels, now, show};
use serde_json::json;

const MINUTE: i64 = 60;

/// A show wanted with its new episodes before the source lists any reads Unreleased, not
/// Available. While the source still lists nothing, each Feed Release for it is kept as a Feed
/// reject marked unlisted, and the show is looked up at most once an hour. Once the source
/// lists the season, the poll that shows its pack looks the show up and chooses the pack.
#[tokio::test(start_paused = true)]
async fn a_feed_release_not_listed_yet_looks_the_show_up_hourly_until_it_is_and_is_chosen() {
    let world = World::new();
    let feed = FakeFeed::new(true);
    let source = Arc::new(ChangingSource::default());
    let unlisted = show("Paper Lanterns", 900_301, ShowStatus::Continuing, &[]);
    source.set(unlisted.clone());
    let title_id = world.wanted_show(&unlisted, "hd").await;
    let rig = Rig::with(world, json!({ "hd": levels(&["any"]) }), |plugins| {
        plugins.metadata_source = source.clone();
        plugins.indexers = common::indexers(vec![("tracker", feed.clone())]);
    });
    let id = title_id.clone();
    let want = rig.store.call(move |c| want::of_title(c, &id)).await;
    assert_eq!(want.unwrap().unwrap().state, WantState::Unreleased);
    let rejects = async || -> Vec<(String, bool)> {
        let id = title_id.clone();
        let kept = rig.store.call(move |c| feed_reject::for_title(c, &id));
        (kept.await.unwrap().into_iter())
            .map(|reject| (reject.name, reject.not_listed))
            .collect()
    };
    let name = |what: &str| format!("Paper.Lanterns.{what}.1080p.WEB-DL-GROUP");
    let start = now();
    rig.engine.follow(start).await;

    for (minutes, episode, lookups, why) in [
        (15, "S01E01", 1, "looked up in the poll"),
        (30, "S01E02", 1, "once an hour, not once a poll"),
        (76, "S01E03", 2, "an hour on"),
    ] {
        feed.publish([common::release_from("tracker", &name(episode))]);
        rig.engine.follow(start + minutes * MINUTE).await;
        assert_eq!(source.lookups(&unlisted), lookups, "{why}");
    }
    let past = source.past_the_cache.load(Ordering::Relaxed);
    assert_eq!(past, 2, "the File cache holds the answer that lacked them");
    let kept = ["S01E03", "S01E02", "S01E01"].map(|episode| (name(episode), true));
    assert_eq!(rejects().await, kept, "still not listed");
    assert!(rig.taken().is_empty(), "still not listed");

    source.set(show(
        "Paper Lanterns",
        900_301,
        ShowStatus::Continuing,
        &[
            (1, 1, "2025-03-01"),
            (1, 2, "2025-03-01"),
            (1, 3, "2025-03-01"),
        ],
    ));
    feed.publish([common::release_from("tracker", &name("S01"))]);
    let listed = start + 140 * MINUTE;
    rig.engine.follow(listed).await;
    rig.engine.tick_at(listed).await.unwrap();
    assert_eq!(
        source.lookups(&unlisted),
        3,
        "listed: looked up in the poll"
    );
    assert_eq!(rig.taken(), [name("S01")], "listed");
    let refused = rejects().await.iter().any(|(kept, _)| *kept == name("S01"));
    assert!(!refused, "listed: the pack is no reject");
}

//! A Feed Release for a wanted show's season or episode its Title does not list looks
//! the Title up again, at most once an hour, and is judged against the fresh list.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::plugin::ShowStatus;
use bowerbird_core::store::feed_reject;
use bowerbird_core::{PartState, Scope, WantState};
use bowerbird_titles::want;
use common::{ChangingSource, Rig, World, levels, now, show};
use serde_json::{Value, json};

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
    assert_eq!(past, 2, "the file cache holds the answer that lacked them");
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

/// Two episodes of a season, one missing and one to come, leave the source's list and come back.
/// Nothing counts them meanwhile, on the show's page, in the list or by its filter, in step with
/// the request.
#[tokio::test(start_paused = true)]
async fn an_episode_off_the_sources_list_counts_nowhere_until_it_is_back() {
    let world = World::new();
    let source = Arc::new(ChangingSource::default());
    let episodes = [
        (1, 1, "2025-03-01"),
        (1, 2, "2025-03-08"),
        (1, 3, "2099-03-15"),
    ];
    let listing = |count: usize| {
        let status = ShowStatus::Continuing;
        show("Paper Lanterns", 900_301, status, &episodes[..count])
    };
    source.set(listing(3));
    let only_season_1 = Scope::seasons([1].into(), false);
    let title_id = world
        .wanted_show_scoped(&listing(3), "hd", only_season_1)
        .await;
    let first = title_id.clone();
    (world.store)
        .call(move |c| {
            let held = want::parts(c, &first)?.remove(0).id;
            common::hold(c, &held, "films", "Paper Lanterns.mkv", 1, common::NOT_READ)?;
            want::set_part_state(c, &held, PartState::Available)
        })
        .await
        .unwrap();
    let rig = Rig::with(world, json!({ "hd": levels(&["any"]) }), |plugins| {
        plugins.metadata_source = source.clone();
    });
    // Episodes listed; held, missing and to come, on the page, its season and in the list; and
    // whether the filter finds the show complete.
    let read = async || {
        let page = rig.call("title_read", json!({"title_id": title_id})).await;
        let list = async |complete: bool| {
            let filter = json!({"complete": complete});
            rig.call("title_list", filter).await["items"].clone()
        };
        let (whole, lacking) = (list(true).await, list(false).await);
        let complete = whole.as_array().unwrap().len() == 1;
        assert_ne!(complete, lacking.as_array().unwrap().len() == 1);
        let listed = if complete { &whole[0] } else { &lacking[0] };
        let counts = |of: &Value| {
            ["parts_available", "parts_missing", "parts_unreleased"]
                .map(|count| of[count].as_u64().unwrap())
        };
        let season = &page["seasons"][0];
        assert_eq!(counts(&page), counts(season), "{page}");
        assert_eq!(counts(&page), counts(listed), "{listed}");
        let wanted = &page["want"]["progress"];
        let of_want = ["available", "missing", "unreleased"].map(|of| wanted[of].as_u64().unwrap());
        assert_eq!(counts(&page), of_want, "{wanted}");
        let to_come = !page["want"]["out_date"].is_null();
        assert_eq!(to_come, counts(&page)[2] > 0, "{}", page["want"]);
        (season["parts_wanted"].clone(), counts(&page), complete)
    };
    assert_eq!(read().await, (json!(3), [1, 1, 1], false));
    let mut at = now();
    for (count, expected) in [
        (1, (json!(1), [1, 0, 0], true)),
        (3, (json!(3), [1, 1, 1], false)),
    ] {
        source.set(listing(count));
        at += 7 * 24 * 60 * MINUTE;
        rig.engine.refresh_titles_since(at).await.unwrap();
        rig.engine.work_background_at(at).await.unwrap();
        assert_eq!(read().await, expected, "{count} listed");
    }
}

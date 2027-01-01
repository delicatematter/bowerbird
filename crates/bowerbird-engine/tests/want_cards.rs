//! What `title_read` and `title_list_wanted` serve about a Want's searches: the best Release its last
//! search passed over, and the last attempt.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::{PartState, date};
use common::{Rig, World, levels, release_from};
use serde_json::{Value, json};

/// An Engine under `uhd` (2160p) whose Trackers find these Releases.
fn finding(trackers: &[(&'static str, &[&str])]) -> Rig {
    let profiles = json!({ "uhd": levels(&["2160p"]) });
    Rig::with(World::new(), profiles, |plugins| {
        let trackers = trackers.iter().map(|&(id, names)| {
            let found = names.iter().map(|name| release_from(id, name));
            (id, FakeFeed::finding(found.collect()) as _)
        });
        plugins.indexers = common::indexers(trackers.collect());
    })
}

/// The next search is due at once until searched, then none is: its Feeds bring it. A
/// search that takes nothing leaves the best Release it saw, the Trackers that had it and why
/// it was passed over.
#[tokio::test]
async fn a_missing_film_serves_its_next_search_and_the_best_release_the_last_one_saw() {
    let names = [
        "Salt.Meridian.2021.720p.WEB-DL-B",
        "Salt.Meridian.2021.1080p.WEB-DL-B",
    ];
    let rig = finding(&[("north", &names), ("south", &names[1..])]);
    let (want, _) = rig
        .matched_film("Salt Meridian", 2021, "uhd", PartState::Missing, None)
        .await;
    let input = json!({ "want_id": want.id });
    let at = |got: &Value, field: &str| date::seconds(got["want"][field].as_str().unwrap());
    let before = rig.call("title_read", input.clone()).await;
    let now = common::now();
    let due = at(&before, "search_at").unwrap();
    assert!(
        (now - 5..=now + 5).contains(&due),
        "never searched: due now, {before}"
    );

    rig.engine.search(want.id.clone()).await.unwrap();
    rig.engine.tick().await.unwrap();
    let after = rig.call("title_read", input).await;
    let searched = at(&after, "searched_at").unwrap();
    assert!(searched >= now, "{after}");
    assert_eq!(after["want"]["search_at"], Value::Null, "none to come");
    let got = &after["want"];
    let seen = &got["best_seen"];
    assert_eq!(seen.as_array().map(Vec::len), Some(1), "{got}");
    assert_eq!(seen[0]["season"], Value::Null);
    assert_eq!(seen[0]["release_name"], names[1], "the higher resolution");
    assert_eq!(seen[0]["quality"]["resolution"], "1080p");
    assert_eq!(seen[0]["indexers"], json!(["north", "south"]));
    assert_eq!(seen[0]["ruled_out"], "no_level");
    assert_eq!(seen[0]["why"], "Outside the profile");
    assert_eq!(got["last_attempt"]["outcome"], "none_fit", "{got}");
    assert_eq!(got["last_attempt"]["at"], got["searched_at"]);

    let listed = rig.call("title_list_wanted", json!({})).await;
    let listed = &listed["items"][0];
    assert_eq!(
        listed["best_seen"], *seen,
        "title_list_wanted serves the same"
    );
    assert_eq!(listed["last_attempt"], got["last_attempt"]);
}

#[tokio::test]
async fn a_show_serves_the_best_release_seen_only_for_seasons_with_nothing_held() {
    let packs = [
        "Glass.Harbour.S01.1080p.WEB-DL-B",
        "Glass.Harbour.S02.1080p.WEB-DL-B",
    ];
    let rig = finding(&[("north", &packs)]);
    let episodes = [(1, 1), (1, 2), (2, 1), (2, 2), (3, 1), (3, 2)];
    let want = rig
        .matched_show("Glass Harbour", 2020, "uhd", &episodes, None)
        .await;
    rig.engine.search(want.id.clone()).await.unwrap();
    rig.engine.tick().await.unwrap();
    let title_id = want.title.id.clone();
    rig.store
        .call(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.state', 'available')
                 WHERE title_id = ?1 AND json_extract(body, '$.season') = 1
                     AND json_extract(body, '$.number') = 1",
                [&title_id],
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let got = rig.call("title_read", json!({ "want_id": want.id })).await;
    let seen = got["want"]["best_seen"].as_array().unwrap();
    let seasons: Vec<&Value> = seen.iter().map(|seen| &seen["season"]).collect();
    assert_eq!(
        seasons,
        [2],
        "season 1 holds an episode; season 3 had nothing to judge: {got}"
    );
    assert_eq!(seen[0]["release_name"], packs[1]);
}

/// The Wants page draws the Library's card, so `title_list_wanted` serves each Want's
/// Title as `title_list` counts it, its Downloads too, queued ones included.
#[tokio::test]
async fn title_list_wanted_serves_each_wants_title_as_title_list_counts_it() {
    let rig = finding(&[]);
    let (want, part_id) = rig
        .matched_film("Paper Lantern", 2021, "uhd", PartState::Downloading, None)
        .await;
    let download = json!({
        "client_download_id": "lantern", "part_ids": [part_id], "state": "queued", "progress": 0.3,
        "message": null, "reported_state": "checkingDL", "reported_at": "2026-12-16T10:00:00Z",
        "stopping": false,
    });
    rig.store
        .call(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.download', json(?2)) WHERE id = ?1",
                (&part_id, download.to_string()),
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let listed = rig.call("title_list_wanted", json!({})).await;
    let titles = rig.call("title_list", json!({ "held": false })).await;
    let summary = &listed["items"][0]["summary"];
    assert_eq!(listed["items"][0]["id"], json!(want.id));
    // title_list adds what only its rows serve (`ListedTitle`).
    let mut listed_title = titles["items"][0].clone();
    for field in [
        "media_path_id",
        "added_at",
        "hdr",
        "per_hour",
        "target",
        "target_bytes",
        "wants_better",
        "warned",
        "findings",
    ] {
        listed_title.as_object_mut().unwrap().remove(field);
    }
    assert_eq!(*summary, listed_title, "{listed}");
    assert_eq!(summary["downloads"][0]["state"], "queued");
    assert_eq!(summary["want_state"], listed["items"][0]["state"]);
}

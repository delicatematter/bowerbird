//! What `want_get` and `want_list` serve about a Want's searches: the best Release its last
//! search passed over, and the last attempt.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use bowerbird_core::PartState;
use bowerbird_core::fake::FakeFeed;
use bowerbird_engine::Plugins;
use common::World;

/// Calls `name` on `registry` as a person.
async fn call(
    registry: &bowerbird_core::Registry,
    name: &str,
    input: serde_json::Value,
) -> serde_json::Value {
    let context = bowerbird_core::CallContext {
        caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
    };
    registry.call(context, name, input).await.unwrap()
}

fn uhd() -> bowerbird_profiles::Profiles {
    common::profiles(serde_json::json!({ "uhd": {
        "levels": [{ "resolution": "2160p" }],
    }}))
}

#[tokio::test]
async fn a_missing_film_serves_the_best_release_seen_its_trackers_and_why() {
    let world = World::new();
    let names = [
        "Salt.Meridian.2021.720p.WEB-DL-B",
        "Salt.Meridian.2021.1080p.WEB-DL-B",
    ];
    let offering = |indexer: &str, names: &[&str]| {
        let found = (names.iter()).map(|name| common::release_from(indexer, name));
        FakeFeed::finding(found.collect())
    };
    let profiles = uhd();
    let plugins = Plugins {
        indexers: common::indexers(vec![
            ("north", offering("north", &names)),
            ("south", offering("south", &names[1..])),
        ]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film("Salt Meridian", 2021, "uhd", PartState::Missing, None)
        .await;
    engine.search(want.id.clone()).await.unwrap();
    engine.tick().await.unwrap();

    let registry = world.registry(&profiles);
    let got = call(
        &registry,
        "want_get",
        serde_json::json!({ "want_id": want.id }),
    )
    .await;
    let got = &got["want"];
    let seen = &got["best_seen"];
    assert_eq!(seen.as_array().map(Vec::len), Some(1), "{got}");
    assert_eq!(seen[0]["season"], serde_json::Value::Null);
    assert_eq!(seen[0]["release_name"], names[1], "the higher resolution");
    assert_eq!(seen[0]["quality"]["resolution"], "1080p");
    assert_eq!(seen[0]["indexers"], serde_json::json!(["north", "south"]));
    assert_eq!(seen[0]["ruled_out"], "no_level");
    assert_eq!(seen[0]["why"], "Outside the Profile");
    assert_eq!(got["last_attempt"]["outcome"], "none_fit", "{got}");
    assert_eq!(got["last_attempt"]["at"], got["searched_at"]);

    let listed = call(&registry, "want_list", serde_json::json!({})).await;
    assert_eq!(
        listed["items"][0]["best_seen"], *seen,
        "want_list serves the same"
    );
    assert_eq!(listed["items"][0]["last_attempt"], got["last_attempt"]);
}

#[tokio::test]
async fn a_show_serves_the_best_release_seen_only_for_seasons_with_nothing_held() {
    let world = World::new();
    let packs = [
        "Glass.Harbour.S01.1080p.WEB-DL-B",
        "Glass.Harbour.S02.1080p.WEB-DL-B",
    ];
    let found = packs.iter().map(|name| common::release_from("north", name));
    let profiles = uhd();
    let plugins = Plugins {
        indexers: common::indexers(vec![("north", FakeFeed::finding(found.collect()))]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let want = world
        .matched_show(
            "Glass Harbour",
            2020,
            "uhd",
            &[(1, 1), (1, 2), (2, 1), (2, 2), (3, 1), (3, 2)],
            None,
        )
        .await;
    engine.search(want.id.clone()).await.unwrap();
    engine.tick().await.unwrap();
    let title_id = want.title.id.clone();
    world
        .store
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

    let registry = world.registry(&profiles);
    let got = call(
        &registry,
        "want_get",
        serde_json::json!({ "want_id": want.id }),
    )
    .await;
    let seen = got["want"]["best_seen"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let seasons: Vec<&serde_json::Value> = seen.iter().map(|seen| &seen["season"]).collect();
    assert_eq!(
        seasons,
        [2],
        "season 1 holds an episode; season 3 had nothing to judge: {got}"
    );
    assert_eq!(seen[0]["release_name"], packs[1]);
}

#[tokio::test]
async fn the_next_search_is_due_at_once_until_searched_then_after_the_backlog_rest() {
    let world = World::new();
    let profiles = uhd();
    let found = vec![common::release_from(
        "north",
        "Salt.Meridian.2021.1080p.WEB-DL-B",
    )];
    let plugins = Plugins {
        indexers: common::indexers(vec![("north", FakeFeed::finding(found))]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film("Salt Meridian", 2021, "uhd", PartState::Missing, None)
        .await;
    let registry = world.registry_with(&profiles, &engine);
    let at = |answer: &serde_json::Value, field: &str| {
        bowerbird_core::date::seconds(answer["want"][field].as_str().unwrap_or_default())
    };
    let input = serde_json::json!({ "want_id": want.id });
    let before = call(&registry, "want_get", input.clone()).await;
    let now = common::now();
    let due = at(&before, "search_at").unwrap();
    assert!(
        (now - 5..=now + 5).contains(&due),
        "never searched: due now, {before}"
    );

    engine.search(want.id.clone()).await.unwrap();
    engine.tick().await.unwrap();
    let after = call(&registry, "want_get", input).await;
    let searched = at(&after, "searched_at").unwrap();
    assert_eq!(
        at(&after, "search_at"),
        Some(searched + 24 * 3600),
        "the backlog search rests it a day: {after}"
    );
}

/// #1943, #1955: the Wants page draws the Library's card, so `want_list` serves each Want's
/// Title as `title_list` counts it, its Downloads too, queued ones included.
#[tokio::test]
async fn want_list_serves_each_wants_title_as_title_list_counts_it() {
    let world = World::new();
    let profiles = uhd();
    let (want, part_id) = world
        .matched_film("Paper Lantern", 2021, "uhd", PartState::Downloading, None)
        .await;
    let download = serde_json::json!({
        "client_download_id": "lantern", "part_ids": [part_id], "state": "queued", "progress": 0.3,
        "message": null, "reported_state": "checkingDL", "reported_at": "2026-12-16T10:00:00Z",
    });
    world
        .store
        .call(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.download', json(?2)) WHERE id = ?1",
                (&part_id, download.to_string()),
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let plugins = Plugins {
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let registry = world.registry_with(&profiles, &engine);
    let listed = call(&registry, "want_list", serde_json::json!({})).await;
    let titles = call(
        &registry,
        "title_list",
        serde_json::json!({ "held": false }),
    )
    .await;
    let summary = &listed["items"][0]["summary"];
    assert_eq!(listed["items"][0]["id"], serde_json::json!(want.id));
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

//! A held film whose file meets no Level of its Profile. Its Want is `available` (1.6), its
//! file wants better (2.6, 3.3), and asking for it again searches at once (2.8, 2.11).
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own library files"
)]

use crate::common;

use bowerbird_core::PartState;
use bowerbird_core::fake::FakeFeed;
use bowerbird_wants::want;
use common::{GB, Rig, World, levels, now};
use serde_json::{Value, json};

/// Each item's Title and whether it wants better, as `title_list` answers `input`.
async fn listed(rig: &Rig, input: Value) -> Vec<(Value, Value)> {
    let listed = rig.call("title_list", input).await;
    (listed["items"].as_array().unwrap().iter())
        .map(|item| (item["title"]["id"].clone(), item["wants_better"].clone()))
        .collect()
}

/// `wide` wants 2160p or 1080p, `full` 1080p alone: a 480p file meets neither.
#[tokio::test(start_paused = true)]
async fn a_done_film_below_its_profile_wants_better_and_each_new_ask_searches_at_once() {
    let mut world = World::new();
    world.storage.delete_files_of_removed_titles = false;
    let tracker = FakeFeed::new(true);
    let profiles = json!({ "wide": levels(&["2160p", "1080p"]), "full": levels(&["1080p"]) });
    let rig = Rig::with(world, profiles, |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
    });
    let (want, part_id) = rig
        .matched_film(
            "Mirror Hall Live",
            2007,
            "wide",
            PartState::Missing,
            Some(90),
        )
        .await;
    let path = "Mirror Hall Live (2007)/Mirror Hall Live (2007).mkv";
    let film = rig.path("films").join(path);
    std::fs::create_dir_all(film.parent().unwrap()).unwrap();
    std::fs::write(&film, b"video").unwrap();
    let title_id = want.title.id;
    let id = title_id.clone();
    rig.store
        .call(move |c| {
            let quality = r#"{"source": "web_dl", "resolution": "480p", "three_d": false, "interlaced": false}"#;
            common::hold(c, &part_id, "films", path, 2 * GB, quality)?;
            want::set_part_state(c, &part_id, PartState::Available)?;
            want::fulfill(c, &id)
        })
        .await
        .unwrap();
    let title = async || {
        rig.call("title_read", json!({ "title_id": title_id }))
            .await
    };
    let run = async || {
        let at = now();
        rig.pace(at).await;
        rig.pace(at + 60).await;
        tracker.searches()
    };

    let got = title().await;
    assert_eq!(got["want"]["state"], "available", "done: {got}");
    let file = &got["media_files"][0];
    assert_eq!(file["wants_better"], true, "done: {file}");
    assert_eq!(file["level"], Value::Null, "done: {file}");
    let row = [(json!(title_id), json!(true))];
    let better = listed(&rig, json!({ "wants_better": true })).await;
    assert_eq!(better, row, "done: the Wants better filter");
    // The Library filters in the page, so the plain row says it too.
    assert_eq!(listed(&rig, json!({})).await, row, "done: the plain list");

    // The reviewer's case: the kept file is the Want's at once, and what the Profile wants
    // better is searched at once.
    let input = json!({ "title_id": title_id, "deletes_files": false });
    rig.call("title_delete", input).await;
    let ask = json!({ "kind": "film", "name": "Mirror Hall Live", "year": 2007,
                      "profile_id": "wide" });
    let again = rig.call("title_create", ask).await;
    assert_eq!(again["existed"], true, "asked again: {again}");
    assert_eq!(run().await, 1, "asked again: searched at once");
    let state = title().await["want"]["state"].clone();
    assert_eq!(state, "available", "asked again");
    assert_eq!(run().await, 1, "asked again: searched once");

    let input = json!({ "title_id": title_id, "profile_id": "full" });
    rig.call("title_set_profile", input).await;
    assert_eq!(run().await, 2, "another profile: searched at once");
}

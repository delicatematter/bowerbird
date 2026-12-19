//! #2752 (BEHAVIORS 4.54): a miss's closest Release says a file the Title holds came from it, by
//! the name the Import stored, not by what the file is called now.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own Library files"
)]

mod common;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::UserId;
use bowerbird_core::{CallContext, Caller, PartState};
use bowerbird_engine::Plugins;
use bowerbird_wants::want;
use common::{World, now};
use serde_json::{Value, json};

const GB: u64 = 1_000_000_000;
const PATH: &str = "Mirror Hall Live (2007)/Mirror Hall Live (2007).mkv";
const CLOSEST: &str = "Mirror.Hall.Live.2007.720p.WEB-DL-GRP";
const OTHER: &str = "Mirror.Hall.Live.2007.480p.WEB-DL-OLD";

/// A 480p film file placed from `from` (none: a file nobody knows the Release of) under a
/// 1080p Profile, searched while a tracker offers [`CLOSEST`]; the closest Release it saw.
async fn closest(from: Option<&str>) -> Value {
    let world = World::new();
    let tracker = FakeFeed::finding(vec![common::release_from("tracker", CLOSEST)]);
    let profiles = common::profiles(json!({
        "full": { "levels": [{ "resolution": "1080p" }], "choose_after": "0s" },
    }));
    let plugins = Plugins {
        indexers: common::indexers(vec![("tracker", tracker.clone())]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let registry = world.registry_with(&profiles, &engine);
    let (want, part_id) = world
        .matched_film(
            "Mirror Hall Live",
            2007,
            "full",
            PartState::Missing,
            Some(90),
        )
        .await;
    let film = world.path("films").join(PATH);
    std::fs::create_dir_all(film.parent().unwrap()).unwrap();
    std::fs::write(&film, b"video").unwrap();
    let (title_id, from) = (want.title.id.clone(), from.map(str::to_owned));
    let id = title_id.clone();
    world
        .store
        .call(move |c| {
            let quality = r#"{"source": "web_dl", "resolution": "480p"}"#;
            common::hold(c, &part_id, "films", PATH, 2 * GB, quality)?;
            want::set_part_state(c, &part_id, PartState::Available)?;
            want::fulfill(c, &id)?;
            c.execute(
                "UPDATE media_file SET body = json_set(body, '$.release_name', ?1)",
                [from],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let call = |name: &'static str, input: Value| {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, name, input)
    };
    engine.search_title(title_id.clone()).await.unwrap();
    for at in [now(), now() + 60] {
        engine.pace_at(at).await;
        engine.tick_at(at).await.unwrap();
    }
    assert_eq!(tracker.searches(), 1, "searched");
    let jobs = call("job_list", json!({ "title_id": title_id }))
        .await
        .unwrap();
    let job_id = jobs["items"][0]["id"].clone();
    let got = call("job_get", json!({ "job_id": job_id })).await.unwrap();
    let missed = (got["steps"].as_array().unwrap().iter())
        .find(|step| step["detail"]["name"] == "missed")
        .unwrap_or_else(|| panic!("no miss: {got:#}"));
    missed["detail"]["missed"]["best"].clone()
}

/// Mutation: `held` always false in `decide::missed`, or `held_from` left empty in
/// `decide_inputs_at`: the Release the file came from reads not held.
#[tokio::test(start_paused = true)]
async fn the_closest_release_a_held_file_came_from_is_held() {
    let best = closest(Some(CLOSEST)).await;
    assert_eq!(best["release_name"], CLOSEST, "{best}");
    assert_eq!(best["held"], true, "{best}");
}

/// Mutation: `held` always true: a file from another Release, or from none, reads held.
#[tokio::test(start_paused = true)]
async fn the_closest_release_no_held_file_came_from_is_not() {
    for from in [Some(OTHER), None] {
        let best = closest(from).await;
        assert_eq!(best["release_name"], CLOSEST, "{best}");
        assert_eq!(best.get("held"), None, "{best}");
    }
}

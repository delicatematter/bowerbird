//! #2660: `title_list` serves what the Organizer sorts and filters by: the Media path a Title
//! is listed under, when its first file arrived, its HDR and its size per hour against its
//! Level's target.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use bowerbird_core::id::UserId;
use bowerbird_core::{CallContext, Caller, PartState};
use bowerbird_rules::Profiles;
use bowerbird_wants::want;
use common::World;
use serde_json::{Value, json};

const GB: u64 = 1_000_000_000;

/// One 1080p Level aiming at 4 GB an hour.
fn profiles() -> Profiles {
    common::profiles(json!({
        "full": { "levels": [{ "resolution": "1080p", "target": "4GB/h" }] },
    }))
}

#[tokio::test(start_paused = true)]
async fn a_held_film_lists_its_media_path_added_time_hdr_and_rate_against_target() {
    let world = World::new();
    let plugins = bowerbird_engine::Plugins {
        profiles: profiles(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let registry = world.registry_with(&profiles(), &engine);
    let (held, part_id) = world
        .matched_film("Glass Harbor", 2011, "full", PartState::Missing, Some(90))
        .await;
    // 7.5 GB over 90 minutes: 5 GB an hour.
    world
        .store
        .call(move |c| {
            let quality = r#"{"source": "blu_ray", "resolution": "1080p", "hdr": "dolby_vision"}"#;
            common::hold(
                c,
                &part_id,
                "films",
                "Glass Harbor (2011)/a.mkv",
                7_500_000_000,
                quality,
            )?;
            want::set_part_state(c, &part_id, PartState::Available)
        })
        .await
        .unwrap();
    let (wanted, _) = world
        .matched_film(
            "Paper Moon Road",
            1999,
            "full",
            PartState::Missing,
            Some(90),
        )
        .await;

    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    let listed = registry
        .call(context, "title_list", json!({ "held": null }))
        .await
        .unwrap();
    let row = |id: &str| -> Value {
        let items = listed["items"].as_array().unwrap();
        items
            .iter()
            .find(|item| item["title"]["id"] == id)
            .unwrap()
            .clone()
    };
    let film = row(held.title.id.as_str());
    assert_eq!(film["media_path_id"], "films", "{film}");
    assert!(
        film["added_at"]
            .as_str()
            .is_some_and(|at| at.ends_with('Z')),
        "{film}"
    );
    assert_eq!(film["hdr"], "dolby_vision", "{film}");
    assert_eq!(film["per_hour"], 5 * GB, "{film}");
    assert_eq!(film["target"], 4 * GB, "{film}");

    let nothing = row(wanted.title.id.as_str());
    for field in ["added_at", "hdr", "per_hour", "target"] {
        assert_eq!(nothing[field], Value::Null, "{field}: {nothing}");
    }
}

//! #2660: `title_list` serves what the Organizer sorts and filters by: the Media path a Title
//! is listed under, when its first file arrived, its HDR and its size per hour against its
//! Level's target.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use bowerbird_core::id::UserId;
use bowerbird_core::{CallContext, Caller, PartState, WarningKind};
use bowerbird_rules::Profiles;
use bowerbird_wants::{want, warning};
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

/// #2794: the Library lists from the store alone. With the Media path's folder gone, as a disk
/// not mounted, a held film is still listed under it, and its row says the Warning filter keeps it.
/// Mutations: a `read_dir` of each Media path in `title_list`: the call fails; `warned: false`: the
/// first row reads false.
#[tokio::test(start_paused = true)]
async fn the_list_reads_no_disk_and_says_which_filters_keep_a_row() {
    let world = World::new();
    let plugins = bowerbird_engine::Plugins {
        profiles: profiles(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let registry = world.registry_with(&profiles(), &engine);
    let (warned, part_id) = world
        .matched_film("Glass Harbor", 2011, "full", PartState::Missing, Some(90))
        .await;
    let (quiet, quiet_part) = world
        .matched_film(
            "Paper Moon Road",
            1999,
            "full",
            PartState::Missing,
            Some(90),
        )
        .await;
    let title_id = warned.title.id.clone();
    world
        .store
        .call(move |c| {
            let quality = r#"{"source": "blu_ray", "resolution": "1080p"}"#;
            for (part, path) in [
                (&part_id, "Glass Harbor (2011)/a.mkv"),
                (&quiet_part, "Paper Moon Road (1999)/a.mkv"),
            ] {
                common::hold(c, part, "films", path, 7 * GB, quality)?;
                want::set_part_state(c, part, PartState::Available)?;
            }
            warning::raise(
                c,
                &warning::NewWarning {
                    kind: WarningKind::FileGone,
                    subject: warning::Subject::Title(title_id),
                    want_id: None,
                    part_ids: vec![part_id],
                    paths: Vec::new(),
                    reason: None,
                    client: None,
                    release_id: None,
                    release_name: None,
                    message: "gone".into(),
                },
            )?;
            Ok(())
        })
        .await
        .unwrap();
    #[allow(
        clippy::disallowed_methods,
        reason = "the test unmounts its own Media path"
    )]
    std::fs::remove_dir_all(world.path("films")).unwrap();

    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    let listed = registry
        .call(context, "title_list", json!({}))
        .await
        .unwrap();
    let rows: Vec<(Value, Value, Value)> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["title"]["id"].clone(),
                item["media_path_id"].clone(),
                item["warned"].clone(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (json!(warned.title.id), json!("films"), json!(true)),
            (json!(quiet.title.id), json!("films"), json!(false)),
        ],
        "{listed}"
    );
}

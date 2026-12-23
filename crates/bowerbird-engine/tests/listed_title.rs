//! #2660: `title_list` serves what the Organizer sorts and filters by: the Media path a Title
//! is listed under, when its first file arrived, its HDR and its size per hour against its
//! Level's target.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use bowerbird_core::{PartState, WarningKind};
use bowerbird_wants::{want, warning};
use common::{GB, Rig, World};
use serde_json::{Value, json};

/// A film of 90 minutes held at 7.5 GB, 5 GB an hour, over a Level that aims at 4, beside one
/// only wanted. #2794: the list then reads the store alone. With both held and the Media path's
/// folder gone, as a disk not mounted, each is still listed under it, and a row says the Warning
/// filter keeps it.
#[tokio::test(start_paused = true)]
async fn a_film_lists_what_the_organizer_sorts_and_filters_by_from_the_store_alone() {
    let profiles = json!({
        "full": { "levels": [{ "resolution": "1080p", "target": "4GB/h" }] },
    });
    let rig = Rig::with(World::new(), profiles, |_| {});
    let missing = PartState::Missing;
    let (held, held_part) = rig
        .matched_film("Glass Harbor", 2011, "full", missing, Some(90))
        .await;
    let part = held_part.clone();
    rig.store
        .call(move |c| {
            let quality = r#"{"source": "blu_ray", "resolution": "1080p", "hdr": "dolby_vision"}"#;
            let path = "Glass Harbor (2011)/a.mkv";
            common::hold(c, &part, "films", path, 7_500_000_000, quality)?;
            want::set_part_state(c, &part, PartState::Available)
        })
        .await
        .unwrap();
    let (wanted, wanted_part) = rig
        .matched_film("Paper Moon Road", 1999, "full", missing, Some(90))
        .await;

    let listed = rig.call("title_list", json!({ "held": null })).await;
    let row = |id: &str| -> Value {
        let mut items = listed["items"].as_array().unwrap().iter();
        items
            .find(|item| item["title"]["id"] == id)
            .unwrap()
            .clone()
    };
    let film = row(held.title.id.as_str());
    assert_eq!(film["media_path_id"], "films", "held: {film}");
    let added = film["added_at"].as_str();
    assert!(added.is_some_and(|at| at.ends_with('Z')), "held: {film}");
    assert_eq!(film["hdr"], "dolby_vision", "held: {film}");
    assert_eq!(film["per_hour"], 5 * GB, "held: {film}");
    assert_eq!(film["target"], 4 * GB, "held: {film}");
    let nothing = row(wanted.title.id.as_str());
    for field in ["added_at", "hdr", "per_hour", "target"] {
        assert_eq!(nothing[field], Value::Null, "wanted: {field}: {nothing}");
    }

    let title_id = held.title.id.clone();
    rig.store
        .call(move |c| {
            let quality = r#"{"source": "blu_ray", "resolution": "1080p"}"#;
            let path = "Paper Moon Road (1999)/a.mkv";
            common::hold(c, &wanted_part, "films", path, 7 * GB, quality)?;
            want::set_part_state(c, &wanted_part, PartState::Available)?;
            warning::raise(
                c,
                &warning::NewWarning {
                    kind: WarningKind::FileGone,
                    subject: warning::Subject::Title(title_id),
                    want_id: None,
                    part_ids: vec![held_part],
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
    std::fs::remove_dir_all(rig.path("films")).unwrap();

    let listed = rig.call("title_list", json!({})).await;
    let rows: Vec<[&Value; 3]> = (listed["items"].as_array().unwrap().iter())
        .map(|item| {
            [
                &item["title"]["id"],
                &item["media_path_id"],
                &item["warned"],
            ]
        })
        .collect();
    assert_eq!(
        rows,
        [
            [&json!(held.title.id), &json!("films"), &json!(true)],
            [&json!(wanted.title.id), &json!("films"), &json!(false)],
        ],
        "the disk gone: {listed}"
    );
}

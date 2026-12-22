//! BEHAVIORS.md 2.7 (#2105): the shipped Profiles' size ranges, judged through `profile_check`
//! and `release_explain` as a person or an agent asks them.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::id::{ProfileId, UserId};
use bowerbird_core::{CallContext, Caller, ErrorKind, OperationError, Profile, Registry};
use bowerbird_rules::{ChainSettings, Profiles};
use serde_json::{Value, json};

const MB: u64 = 1_000_000;
const GB: u64 = 1_000_000_000;

/// The shipped and the older Profiles, with `stored` in place of those of the same id.
fn registry(stored: Value) -> Registry {
    let stored: BTreeMap<ProfileId, Profile> = serde_json::from_value(stored).unwrap();
    let mut saved = bowerbird_rules::older_profiles();
    saved.extend(bowerbird_rules::shipped_profiles());
    saved.extend(stored);
    let profiles = Profiles::new(tokio::sync::watch::channel(Arc::new(saved)).1);
    let mut registry = Registry::default();
    bowerbird_rules::register(
        &mut registry,
        &profiles,
        Arc::new(ChainSettings::default),
        // These tests give no `title_id`, so neither store read is called.
        Arc::new(|_| Box::pin(async { Err(OperationError::new(ErrorKind::NotFound, "no store")) })),
        Arc::new(|_, _, _| {
            Box::pin(async { Err(OperationError::new(ErrorKind::NotFound, "no store")) })
        }),
    )
    .unwrap();
    registry
}

async fn call(registry: &Registry, operation: &str, input: Value) -> Value {
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    (registry.call(context, operation, input).await)
        .unwrap_or_else(|error| panic!("{operation}: {}", error.message))
}

/// The Level `profile` puts a show's Release in, as `profile_check` answers.
async fn level(registry: &Registry, profile: &str, name: &str, bytes: u64, running: &str) -> Value {
    let input = json!({
        "profile_id": profile,
        "release_name": name,
        "bytes": bytes,
        "running": running,
        "kind": "show",
    });
    call(registry, "profile_check", input).await["level"].clone()
}

const WEB_EPISODE: &str = "Paper.Lanterns.S01E02.1080p.WEB-DL.DDP5.1.H.264-GRP";

#[tokio::test]
async fn under_the_default_a_half_hour_web_episode_of_600_mb_is_taken() {
    let registry = registry(json!({}));
    let at = |profile| level(&registry, profile, WEB_EPISODE, 600 * MB, "22m");
    assert_eq!(at("4k-web").await, json!(2));
    assert_eq!(at("1080p-web").await, json!(1));
    let explained = call(
        &registry,
        "release_explain",
        json!({
            "profile_id": "4k-web",
            "name": "Paper Lanterns",
            "kind": "show",
            "running": "22m",
            "releases": [{ "name": WEB_EPISODE, "bytes": 600 * MB }],
        }),
    )
    .await;
    let release = &explained["releases"][0];
    assert_eq!(release["level"], json!(2), "{release:#}");
    assert_eq!(release["per_hour"], "1.64GB/h");
}

#[tokio::test]
async fn a_1080p_re_encode_and_a_remux_stay_refused() {
    let registry = registry(json!({}));
    let re_encode = "Paper.Lanterns.S01E03.1080p.WEB.x265-GRP";
    let remux = "Glass.Orchard.2019.1080p.BluRay.REMUX.AVC.DTS-HD.MA.5.1-GRP";
    for profile in ["4k-web", "1080p-web", "1080p-bluray"] {
        for (name, bytes, running) in [(re_encode, 250 * MB, "22m"), (remux, 30 * GB, "2h")] {
            let level = level(&registry, profile, name, bytes, running).await;
            assert_eq!(level, Value::Null, "{profile} {name}");
        }
    }
}

/// `1080p-web` aims at web and `1080p-bluray` at an encode: each ranks its own first.
#[tokio::test]
async fn web_and_blu_ray_rank_first_each_under_its_own_profile() {
    let registry = registry(json!({}));
    let web = "Glass.Orchard.2019.1080p.WEB-DL.DDP5.1.H.264-GRP";
    let encode = "Glass.Orchard.2019.1080p.BluRay.DTS.x264-GRP";
    let first = |profile: &'static str| {
        let registry = &registry;
        async move {
            let explained = call(
                registry,
                "release_explain",
                json!({
                    "profile_id": profile,
                    "name": "Glass Orchard",
                    "year": 2019,
                    "running": "2h",
                    "releases": [
                        { "name": web, "bytes": 6 * GB },
                        { "name": encode, "bytes": 16 * GB },
                    ],
                }),
            )
            .await;
            explained["releases"][0]["name"]
                .as_str()
                .unwrap()
                .to_owned()
        }
    };
    assert_eq!(first("1080p-web").await, web);
    assert_eq!(first("1080p-bluray").await, encode);
    assert_eq!(
        level(&registry, "1080p-bluray", web, 600 * MB, "22m").await,
        Value::Null
    );
}

/// A Profile a person stored under a shipped one's id keeps its own numbers.
#[tokio::test]
async fn a_stored_profile_with_the_old_1080p_level_judges_as_before() {
    let registry = registry(json!({ "1080p-web": { "levels": [
        { "resolution": "1080p", "min": "1.8GB/h", "max": "10GB/h", "target": "5GB/h" },
        { "resolution": "720p", "min": "700MB/h", "max": "8GB/h", "target": "2GB/h" },
    ]}}));
    let checked = call(
        &registry,
        "profile_check",
        json!({
            "profile_id": "1080p-web",
            "release_name": WEB_EPISODE,
            "bytes": 600 * MB,
            "running": "22m",
            "kind": "show",
        }),
    )
    .await;
    assert_eq!(checked["level"], Value::Null, "{checked:#}");
    assert_eq!(
        level(&registry, "4k-web", WEB_EPISODE, 600 * MB, "22m").await,
        json!(2)
    );
}

/// #2642: `4k-bluray`'s three Levels, two of them 2160p.
fn bluray() -> Registry {
    registry(json!({}))
}

const UHD_DISC: &str = "Dune.2021.2160p.UHD.BluRay.HDR.x265-GRP";
const UHD_WEB: &str = "Dune.2021.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP";
const HD_DISC: &str = "Dune.2021.1080p.BluRay.DTS.x264-GRP";

/// `4k-bluray`'s Level for a two-hour 4K film of `gb`, and whether it is on target.
async fn bluray_level(gb: u64) -> (Value, Value) {
    let checked = call(
        &bluray(),
        "profile_check",
        json!({"profile_id": "4k-bluray", "release_name": UHD_DISC, "bytes": gb * GB}),
    )
    .await;
    (checked["level"].clone(), checked["on_target"].clone())
}

/// `release_explain` under `4k-bluray` for Dune, against `on_disk` when given.
async fn bluray_explain(releases: Value, on_disk: Option<(&str, u64)>) -> Value {
    let mut input = json!({
        "profile_id": "4k-bluray",
        "name": "Dune",
        "year": 2021,
        "running": "2h",
        "releases": releases,
    });
    if let Some((name, bytes)) = on_disk {
        input["on_disk_name"] = json!(name);
        input["on_disk"] = json!(format!("{bytes}B"));
    }
    call(&bluray(), "release_explain", input).await
}

#[tokio::test]
async fn a_4k_release_of_12_gb_an_hour_meets_4k_bluray_level_2() {
    assert_eq!(bluray_level(24).await, (json!(2), json!(true)));
}

#[tokio::test]
async fn a_4k_release_of_exactly_18_gb_an_hour_meets_4k_bluray_level_1() {
    assert_eq!(bluray_level(36).await.0, json!(1));
}

#[tokio::test]
async fn a_4k_release_of_30_gb_an_hour_meets_4k_bluray_level_1_on_target() {
    assert_eq!(bluray_level(60).await, (json!(1), json!(true)));
}

/// The Comparison names each side's Level, as Compare's table draws it.
#[tokio::test]
async fn a_4k_bluray_level_1_release_replaces_a_held_level_2_file() {
    let held = (UHD_WEB, 20 * GB);
    let explained = bluray_explain(json!([{"name": UHD_DISC, "bytes": 60 * GB}]), Some(held)).await;
    let release = &explained["releases"][0];
    assert_eq!(release["level"], json!(1), "{release:#}");
    let upgrade = &release["upgrade"];
    assert_eq!(upgrade["reason"], "level_up", "{upgrade:#}");
    assert_eq!(upgrade["better"], true);
    assert_eq!(
        (&upgrade["held"]["level"], &upgrade["release"]["level"]),
        (&json!(2), &json!(1))
    );
}

/// A Level 2 file on its target is kept against a Level 2 copy further from it: by score,
/// 375 against 1000 (#2756).
#[tokio::test]
async fn a_4k_bluray_level_2_file_on_target_is_kept_against_a_level_2_copy_scoring_less() {
    let held = (UHD_WEB, 20 * GB);
    let other_web = "Dune.2021.2160p.WEB-DL.DDP5.1.HDR.H.265-OTHER";
    let explained =
        bluray_explain(json!([{"name": other_web, "bytes": 30 * GB}]), Some(held)).await;
    let upgrade = &explained["releases"][0]["upgrade"];
    assert_eq!(upgrade["reason"], "score_short", "{upgrade:#}");
    assert_eq!(upgrade["better"], false);
}

/// Nothing at 4K is out: the 1080p disc is taken at Level 3. With a 4K web Release out
/// too, that ranks first.
#[tokio::test]
async fn under_4k_bluray_a_film_with_only_1080p_out_takes_it() {
    let only_hd = bluray_explain(json!([{"name": HD_DISC, "bytes": 16 * GB}]), None).await;
    let release = &only_hd["releases"][0];
    assert_eq!(release["level"], json!(3), "{release:#}");
    assert_eq!(release["verdict"], "accept", "{release:#}");
    let both = json!([{"name": HD_DISC, "bytes": 16 * GB}, {"name": UHD_WEB, "bytes": 20 * GB}]);
    let both = bluray_explain(both, None).await;
    assert_eq!(both["releases"][0]["name"], UHD_WEB, "{both:#}");
    assert_eq!(both["releases"][0]["level"], json!(2));
}

const REMUX: &str = "Oppenheimer.2023.2160p.UHD.Blu-ray.REMUX.HEVC.DV.HDR10.DTS-HD.MA.5.1-GRP";
const FULL_DISC: &str = "Oppenheimer.2023.COMPLETE.UHD.BLURAY-GRP";
const UHD_ENCODE: &str = "Oppenheimer.2023.2160p.UHD.BluRay.x265.10bit.HDR.DTS-HD.MA.5.1-GRP";
const HD_REMUX: &str = "Oppenheimer.2023.1080p.BluRay.REMUX.AVC.DTS-HD.MA.5.1-GRP";
const HD_DISC_AVC: &str = "Oppenheimer.2023.1080p.Blu-ray.AVC.DTS-HD.MA.5.1-GRP";
const HD_ENCODE: &str = "Oppenheimer.2023.1080p.BluRay.x264.DTS-GRP";
const HD_WEB: &str = "Oppenheimer.2023.1080p.WEB-DL.DDP5.1.H.264-GRP";
const HD_BARE: &str = "Oppenheimer.2023.1080p.x264-GRP";

/// The Level each shipped Profile puts a two-hour film of `gb` an hour in, best Profile first.
async fn levels_of(name: &str, gb: u64) -> [Value; 4] {
    let registry = registry(json!({}));
    let mut levels = Vec::new();
    for id in [
        "2160p-lossless",
        "2160p-compressed",
        "1080p-lossless",
        "1080p-compressed",
    ] {
        let input = json!({"profile_id": id, "release_name": name, "bytes": 2 * gb * GB});
        levels.push(call(&registry, "profile_check", input).await["level"].clone());
    }
    levels.try_into().unwrap()
}

/// A product decision. `UHD.BluRay` with an encoder's
/// codec is an encode, and a name with no source counts as compressed.
#[tokio::test]
async fn a_release_is_lossless_or_compressed_by_its_name_whatever_its_size() {
    for (name, gb, expected) in [
        (REMUX, 40, json!([1, null, null, null])),
        (FULL_DISC, 40, json!([1, null, null, null])),
        // The size of an encode, and still a remux.
        (REMUX, 20, json!([1, null, null, null])),
        (UHD_ENCODE, 20, json!([null, 1, null, null])),
        (HD_REMUX, 8, json!([null, null, 1, null])),
        (HD_DISC_AVC, 20, json!([null, null, 1, null])),
        (HD_ENCODE, 8, json!([null, null, null, 1])),
        (HD_WEB, 3, json!([null, null, null, 1])),
        (HD_BARE, 8, json!([null, null, null, 1])),
    ] {
        assert_eq!(json!(levels_of(name, gb).await), expected, "{name} at {gb}");
    }
}

#[tokio::test]
async fn a_release_of_the_other_compression_says_so() {
    let input =
        json!({"profile_id": "1080p-compressed", "release_name": HD_REMUX, "bytes": 16 * GB});
    let checked = call(&registry(json!({})), "profile_check", input).await;
    assert_eq!(
        checked["levels"][0]["why"], "lossless, not 1080p compressed",
        "{checked:#}"
    );
}

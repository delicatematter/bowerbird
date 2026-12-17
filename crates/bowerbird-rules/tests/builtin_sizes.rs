//! BEHAVIORS.md 2.7 (#2105): the built-in Profiles' size ranges, judged through `profile_check`
//! and `release_explain` as a person or an agent asks them.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::id::{ProfileId, UserId};
use bowerbird_core::{CallContext, Caller, ErrorKind, Language, OperationError, Profile, Registry};
use bowerbird_rules::Profiles;
use serde_json::{Value, json};

const MB: u64 = 1_000_000;
const GB: u64 = 1_000_000_000;

fn registry(stored: Value) -> Registry {
    let stored: BTreeMap<ProfileId, Profile> = serde_json::from_value(stored).unwrap();
    let profiles = Profiles::new(tokio::sync::watch::channel(Arc::new(stored)).1);
    let mut registry = Registry::default();
    bowerbird_rules::register(
        &mut registry,
        &profiles,
        Arc::new(|| vec![Language::Original]),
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

/// Mutation: 4k-preferred's 1080p floor back at 1.8GB/h fails the first assert.
#[tokio::test]
async fn under_the_default_a_half_hour_web_episode_of_600_mb_is_taken() {
    let registry = registry(json!({}));
    let at = |profile| level(&registry, profile, WEB_EPISODE, 600 * MB, "22m");
    assert_eq!(at("4k-preferred").await, json!(2));
    assert_eq!(at("1080p").await, json!(1));
    let explained = call(
        &registry,
        "release_explain",
        json!({
            "profile_id": "4k-preferred",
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

/// Mutation: the floor at 500MB/h fails on the re-encode.
#[tokio::test]
async fn a_1080p_re_encode_and_a_remux_stay_refused() {
    let registry = registry(json!({}));
    let re_encode = "Paper.Lanterns.S01E03.1080p.WEB.x265-GRP";
    let remux = "Glass.Orchard.2019.1080p.BluRay.REMUX.AVC.DTS-HD.MA.5.1-GRP";
    for profile in ["4k-preferred", "1080p", "1080p-bluray"] {
        for (name, bytes, running) in [(re_encode, 250 * MB, "22m"), (remux, 30 * GB, "2h")] {
            let level = level(&registry, profile, name, bytes, running).await;
            assert_eq!(level, Value::Null, "{profile} {name}");
        }
    }
}

/// `1080p` aims at web and `1080p-bluray` at an encode: each ranks its own first.
///
/// Mutation: 1080p's target back at 5GB/h ranks the encode first under it.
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
            let release = explained["releases"][0].clone();
            assert!(release["why"].as_str().unwrap().ends_with("on target"));
            release["name"].as_str().unwrap().to_owned()
        }
    };
    assert_eq!(first("1080p").await, web);
    assert_eq!(first("1080p-bluray").await, encode);
    assert_eq!(
        level(&registry, "1080p-bluray", web, 600 * MB, "22m").await,
        Value::Null
    );
}

/// A Profile a person stored under the built-in's id keeps its own numbers.
///
/// Mutation: `Profiles::get` reading the built-in first fails the stored assert.
#[tokio::test]
async fn a_stored_profile_with_the_old_1080p_level_judges_as_before() {
    let registry = registry(json!({ "1080p": { "levels": [
        { "resolution": "1080p", "min": "1.8GB/h", "max": "10GB/h", "target": "5GB/h" },
        { "resolution": "720p", "min": "700MB/h", "max": "8GB/h", "target": "2GB/h" },
    ]}}));
    let checked = call(
        &registry,
        "profile_check",
        json!({
            "profile_id": "1080p",
            "release_name": WEB_EPISODE,
            "bytes": 600 * MB,
            "running": "22m",
            "kind": "show",
        }),
    )
    .await;
    assert_eq!(checked["level"], Value::Null, "{checked:#}");
    assert_eq!(
        level(&registry, "4k-preferred", WEB_EPISODE, 600 * MB, "22m").await,
        json!(2)
    );
}

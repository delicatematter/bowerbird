//! BEHAVIORS.md 4.12 (#2761): a language code before the group is a language, so `-HUN-RLS`
//! is a Hungarian Release and an English film under the default `engine.languages` turns it
//! down.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use bowerbird_core::id::UserId;
use bowerbird_core::{CallContext, Caller};
use bowerbird_rules::LANGUAGES;
use common::World;
use serde_json::json;

/// Mutation: `is_group` refusing only `LANGUAGE_CODES` and five-letter names reads group
/// `HUN-RLS` and no language, so the Release is accepted.
#[tokio::test]
async fn a_hungarian_code_before_the_group_is_turned_down_for_an_english_film() {
    let world = World::new();
    let profiles = common::profiles(json!({"hd": {
        "levels": [{ "resolution": "1080p" }],
        "choose_after": "0s",
    }}));
    let engine = world.engine(world.settings(), world.plugins());
    let mut registry = world.registry_with(&profiles, &engine);
    let languages = bowerbird_wants::testing::default_languages();
    let title_of = bowerbird_wants::want::title_of(world.store.clone());
    bowerbird_rules::register(
        &mut registry,
        &profiles,
        (languages, engine.place_unchecked_of()),
        title_of,
        engine.decide_of(),
    )
    .unwrap();
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    let explained = registry
        .call(
            context,
            "release_explain",
            json!({
                "profile_id": "hd", "name": "Some Film", "year": 2000,
                "own_languages": ["english"],
                "releases": [{
                    "name": "Some.Film.2000.1080p.BluRay.x264.DTS-HUN-RLS",
                    "bytes": 8_000_000_000_u64,
                }],
            }),
        )
        .await
        .unwrap_or_else(|error| panic!("{}", error.message));
    let release = &explained["releases"][0];
    assert_eq!(release["verdict"], "reject", "{release:#}");
    let language = (release["rules"].as_array().unwrap().iter())
        .find(|rule| rule["rule"] == LANGUAGES)
        .unwrap();
    assert_eq!(language["verdict"], "reject", "{release:#}");
    assert_eq!(
        language["reason"], "Hungarian audio, not in languages",
        "{release:#}"
    );
}

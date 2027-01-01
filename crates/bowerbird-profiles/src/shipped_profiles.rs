use std::collections::BTreeMap;

use bowerbird_core::Profile;
use bowerbird_core::id::ProfileId;
use bowerbird_settings::config::ConfigPatch;

/// What a new install has in `profiles.yaml` (docs/architecture/rules.md). The first Level is the
/// Profile's own, and those under it are of the resolution below.
pub const SHIPPED: &[(&str, &str)] = &[
    (
        "2160p-lossless",
        include_str!("../profiles/2160p-lossless.yaml"),
    ),
    (
        "2160p-compressed",
        include_str!("../profiles/2160p-compressed.yaml"),
    ),
    (
        "1080p-lossless",
        include_str!("../profiles/1080p-lossless.yaml"),
    ),
    (
        "1080p-compressed",
        include_str!("../profiles/1080p-compressed.yaml"),
    ),
    ("any", include_str!("../profiles/any.yaml")),
];

/// How `profiles.yaml` changed since version 1. To change a shipped Profile, copy its file to
/// `profiles/before/<version>/` and edit the shipped one.
pub const PATCHES: &[ConfigPatch] = &[];

/// The New Want Profile of a user with none, or whose was deleted, and of a caller with no
/// user ([`crate::Profiles::default_profile`]).
pub const DEFAULT: &str = "2160p-compressed";

/// Each with its own Level alone, as the Tuner's Add offers them.
pub fn shipped_profiles() -> BTreeMap<ProfileId, Profile> {
    let mut profiles = profiles_at_setup();
    for profile in profiles.values_mut() {
        profile.levels.truncate(1);
    }
    profiles
}

/// What a new install has.
pub fn profiles_at_setup() -> BTreeMap<ProfileId, Profile> {
    (SHIPPED.iter())
        .map(|(id, yaml)| (ProfileId::new(*id), parsed(yaml)))
        .collect()
}

#[allow(
    clippy::expect_used,
    reason = "embedded at compile time; the tests parse every one"
)]
fn parsed(yaml: &str) -> Profile {
    serde_saphyr::from_str(yaml).expect("shipped profile is valid YAML")
}

use std::collections::BTreeMap;

use bowerbird_core::Profile;
use bowerbird_core::id::ProfileId;

/// Same shape as a Config item, so an agent can copy one into `config/profiles/` and edit it.
const PROFILES: &[(&str, &str)] = &[
    (
        "4k-preferred",
        include_str!("../profiles/4k-preferred.yaml"),
    ),
    ("1080p", include_str!("../profiles/1080p.yaml")),
    ("any", include_str!("../profiles/any.yaml")),
];

/// The Profiles that exist without any Config. A Config item with the same id replaces one.
pub fn builtin_profiles() -> BTreeMap<ProfileId, Profile> {
    PROFILES
        .iter()
        .map(|(id, yaml)| {
            #[allow(
                clippy::expect_used,
                reason = "embedded at compile time; the tests parse and build every one"
            )]
            let profile: Profile =
                serde_saphyr::from_str(yaml).expect("built-in Profile is valid YAML");
            (ProfileId::new(*id), profile)
        })
        .collect()
}

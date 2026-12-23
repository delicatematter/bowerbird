use std::collections::BTreeMap;

use bowerbird_core::id::ProfileId;
use bowerbird_core::{Level, Profile};

/// What a new install is set up with, as Config items (docs/architecture/rules.md).
const PROFILES: &[(&str, &str)] = &[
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
    ANY,
];

/// The Levels a Profile has under its own while the resolution below it is allowed.
const LOWER: [(&str, &str); 4] = [
    (
        "2160p-lossless",
        include_str!("../profiles/lower/2160p-lossless.yaml"),
    ),
    (
        "2160p-compressed",
        include_str!("../profiles/lower/2160p-compressed.yaml"),
    ),
    (
        "1080p-lossless",
        include_str!("../profiles/lower/1080p-lossless.yaml"),
    ),
    (
        "1080p-compressed",
        include_str!("../profiles/lower/1080p-compressed.yaml"),
    ),
];

const ANY: (&str, &str) = ("any", include_str!("../profiles/any.yaml"));

/// What builds before those held in their binary, so an install of one keeps them.
const OLDER: &[(&str, &str)] = &[
    ("4k-web", include_str!("../profiles/retired/4k-web.yaml")),
    (
        "4k-bluray",
        include_str!("../profiles/retired/4k-bluray.yaml"),
    ),
    ("1080p-web", WEB_1080P),
    (
        "1080p-bluray",
        include_str!("../profiles/retired/1080p-bluray.yaml"),
    ),
    ANY,
];

const WEB_1080P: &str = include_str!("../profiles/retired/1080p-web.yaml");

/// A Profile an older build held in its binary and setup no longer saves.
pub struct Retired {
    pub id: &'static str,
    /// The one it became, when it was only renamed.
    pub now: Option<&'static str>,
    yaml: &'static str,
}

impl Retired {
    pub fn profile(&self) -> Profile {
        parsed(self.yaml)
    }
}

pub const RETIRED: [Retired; 2] = [
    Retired {
        id: "1080p",
        now: Some("1080p-web"),
        yaml: WEB_1080P,
    },
    Retired {
        id: "4k",
        now: None,
        yaml: include_str!("../profiles/retired/4k.yaml"),
    },
];

/// The New Want Profile of a user with none, or whose was deleted, and of a caller with no
/// user: the first that exists ([`crate::Profiles::default_profile`]). The second is an
/// older install's.
pub const DEFAULTS: [&str; 2] = ["2160p-compressed", "4k-web"];

/// Each with its own Level alone, as the Tuner's Add offers them. Setup saves
/// [`profiles_at_setup`].
pub fn shipped_profiles() -> BTreeMap<ProfileId, Profile> {
    all_parsed(PROFILES)
}

/// Setup of an older install saves the ones it lacks: its Titles name them.
pub fn older_profiles() -> BTreeMap<ProfileId, Profile> {
    all_parsed(OLDER)
}

/// A shipped Profile setup asks about: whether it takes the resolution below too.
pub struct Asked {
    pub id: ProfileId,
    pub profile: Profile,
    /// The Levels a yes adds, in order.
    pub lower: Vec<Level>,
}

impl Asked {
    /// The Profile setup writes for the answer.
    pub fn answered(&self, lower: bool) -> Profile {
        let mut profile = self.profile.clone();
        if lower {
            profile.levels.extend(self.lower.iter().cloned());
        }
        profile
    }
}

/// In the order asked.
pub fn asked_at_setup() -> Vec<Asked> {
    let mut shipped = shipped_profiles();
    (LOWER.iter())
        .filter_map(|(id, yaml)| {
            let id = ProfileId::new(*id);
            let profile = shipped.remove(&id)?;
            let lower = parsed(yaml).levels;
            Some(Asked { id, profile, lower })
        })
        .collect()
}

/// What setup of a new install saves, once, each then a Profile like any other: until a person
/// answers, every one asked about takes the resolution below too.
pub fn profiles_at_setup() -> BTreeMap<ProfileId, Profile> {
    let mut profiles = shipped_profiles();
    profiles.extend(
        asked_at_setup()
            .into_iter()
            .map(|asked| (asked.id.clone(), asked.answered(true))),
    );
    profiles
}

fn all_parsed(profiles: &[(&str, &str)]) -> BTreeMap<ProfileId, Profile> {
    (profiles.iter())
        .map(|(id, yaml)| (ProfileId::new(*id), parsed(yaml)))
        .collect()
}

#[allow(
    clippy::expect_used,
    reason = "embedded at compile time; the tests parse every one"
)]
fn parsed(yaml: &str) -> Profile {
    serde_saphyr::from_str(yaml).expect("shipped Profile is valid YAML")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each Profile's Levels as builds before #1213 wrote them, under the ids of that
    /// time (`4k-preferred` is now `4k-web`), and one person's own.
    /// One added later has no such form, so needs no entry.
    const BEFORE: &[(&str, &str)] = &[
        (
            "4k-preferred",
            "levels:
  - {resolution: 2160p, min_gb_per_hour: 4, max_gb_per_hour: 45, target_gb_per_hour: 9}
  - {resolution: 1080p, min_gb_per_hour: 1.8, max_gb_per_hour: 10, target_gb_per_hour: 5}",
        ),
        (
            "4k",
            "levels:
  - {resolution: 2160p, min_gb_per_hour: 4, max_gb_per_hour: 45, target_gb_per_hour: 9}",
        ),
        (
            "4k-bluray",
            "levels:
  - {resolution: 2160p, min_gb_per_hour: 11, max_gb_per_hour: 28, target_gb_per_hour: 16}",
        ),
        (
            "1080p",
            "levels:
  - {resolution: 1080p, min_gb_per_hour: 1.8, max_gb_per_hour: 10, target_gb_per_hour: 5}
  - {resolution: 720p, min_gb_per_hour: 0.7, max_gb_per_hour: 8, target_gb_per_hour: 2}",
        ),
        (
            "any",
            "levels:
  - {resolution: any, min_gb_per_hour: 0, max_gb_per_hour: 200, target_gb_per_hour: 1000}",
        ),
        (
            "own",
            "tolerance_percent: 12.5
levels:
  - {resolution: 2160p, min_gb_per_hour: 13.333, max_gb_per_hour: 45.5, target_gb_per_hour: 22.22}
  - {resolution: 1080p, max_gb_per_hour: 2.123456789}
  - {resolution: 720p, target_gb_per_hour: 0.9}
  - {resolution: sd}",
        ),
    ];

    /// #1213: a saved Profile from before reads as the numbers it stated, one under a shipped name
    /// too. One that states no tolerance reads the default (#2378).
    #[test]
    fn a_profile_saved_before_judges_as_it_did() {
        use bowerbird_core::Rate;

        for (id, yaml) in BEFORE {
            let old: serde_json::Value = serde_saphyr::from_str(yaml).unwrap();
            let rewritten = bowerbird_core::profile::rewrite_older(&old).expect("rewritten");
            let profile: Profile = serde_json::from_value(rewritten).unwrap();
            let number = |level: &serde_json::Value, key: &str| level[key].as_f64();
            for (level, old) in profile.levels.iter().zip(old["levels"].as_array().unwrap()) {
                let target = number(old, "target_gb_per_hour");
                let min = number(old, "min_gb_per_hour").or(target.map(|t| t / 2.0));
                let max = number(old, "max_gb_per_hour").or(target.map(|t| t * 2.0));
                assert_eq!(level.range(), (min, max), "{id}");
                // One past the max asked for the largest, as none does.
                let reachable = target.filter(|t| max.is_none_or(|max| *t <= max));
                assert_eq!(level.target_gb(), reachable, "{id}");
                assert_eq!(
                    level.min.map(Rate::gb_per_hour),
                    number(old, "min_gb_per_hour")
                );
            }
            let tolerance = old["tolerance_percent"].as_f64();
            let tolerance = tolerance.unwrap_or(Profile::DEFAULT_TOLERANCE.value());
            assert_eq!(profile.tolerance().value(), tolerance, "{id}");
        }
    }
}

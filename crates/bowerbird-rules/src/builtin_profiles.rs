use std::collections::BTreeMap;

use bowerbird_core::Profile;
use bowerbird_core::id::ProfileId;

/// Same shape as a Config item, so a person can copy one into `config/profiles/` and edit it.
const PROFILES: &[(&str, &str)] = &[
    ("4k-web", include_str!("../profiles/4k-web.yaml")),
    ("4k", include_str!("../profiles/4k.yaml")),
    ("4k-bluray", include_str!("../profiles/4k-bluray.yaml")),
    ("1080p", include_str!("../profiles/1080p.yaml")),
    (
        "1080p-bluray",
        include_str!("../profiles/1080p-bluray.yaml"),
    ),
    ("any", include_str!("../profiles/any.yaml")),
];

/// The New Want Profile of a user with none, or whose was deleted, and of a caller with no
/// user. Built in, so it always exists.
pub fn default_profile() -> ProfileId {
    ProfileId::new("4k-web")
}

/// The Profiles that exist without any Config. A Config item with the same id replaces one.
pub fn builtin_profiles() -> BTreeMap<ProfileId, Profile> {
    PROFILES
        .iter()
        .map(|(id, yaml)| {
            #[allow(
                clippy::expect_used,
                reason = "embedded at compile time; the tests parse and compile every one"
            )]
            let profile: Profile =
                serde_saphyr::from_str(yaml).expect("built-in Profile is valid YAML");
            (ProfileId::new(*id), profile)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sizes a description names: `11 to 28 GB/h` gives 11 and 28 per hour, `22 to
    /// 56 GB` 22 and 56 for two hours.
    fn sizes_named(description: &str) -> (Vec<f64>, Vec<f64>) {
        let words: Vec<&str> = description
            .split_whitespace()
            .map(|word| word.trim_end_matches([',', '.', ')', ';']))
            .collect();
        let (mut per_hour, mut two_hours) = (Vec::new(), Vec::new());
        for (at, word) in words.iter().enumerate() {
            let into = match *word {
                "GB/h" => &mut per_hour,
                "GB" => &mut two_hours,
                _ => continue,
            };
            let number = |back: usize| {
                at.checked_sub(back)
                    .and_then(|i| words[i].parse::<f64>().ok())
            };
            into.extend(number(1));
            if at >= 2 && words[at - 2] == "to" {
                into.extend(number(3));
            }
        }
        (per_hour, two_hours)
    }

    /// So a description cannot drift from its Levels' numbers.
    #[test]
    fn each_description_names_only_its_levels_numbers() {
        for (id, profile) in builtin_profiles() {
            let description = profile.description.as_deref().unwrap_or_default();
            let numbers: Vec<f64> = (profile.levels.iter())
                .flat_map(|level| {
                    let (min, max) = level.range();
                    [min, max, level.target_gb()]
                })
                .flatten()
                .collect();
            let (per_hour, two_hours) = sizes_named(description);
            for gb in per_hour {
                assert!(numbers.contains(&gb), "{id}: {gb} GB/h in {description:?}");
            }
            for gb in two_hours {
                assert!(
                    numbers.iter().any(|n| (n * 2.0 - gb).abs() < 1e-9),
                    "{id}: {gb} GB for two hours in {description:?}"
                );
            }
        }
        let named = sizes_named("of 11 to 28 GB/h, about 22 to 56 GB, near 16 GB/h.");
        assert_eq!(named, (vec![28.0, 11.0, 16.0], vec![56.0, 22.0]));
    }

    /// Each built-in Profile's Levels as builds before #1213 wrote them, under the ids of that
    /// time (`4k-preferred` is now `4k-web`), and one person's own.
    /// A built-in added later has no such form, so needs no entry.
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

    /// #1213: a saved Profile from before reads as the numbers it stated, a saved copy of a
    /// built-in too. One that states no tolerance reads the default (#2378).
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

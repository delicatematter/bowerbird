use std::collections::BTreeMap;

use bowerbird_core::Profile;
use bowerbird_core::id::ProfileId;

/// Same shape as a Config item, so a person can copy one into `config/profiles/` and edit it.
const PROFILES: &[(&str, &str)] = &[
    (
        "4k-preferred",
        include_str!("../profiles/4k-preferred.yaml"),
    ),
    ("4k", include_str!("../profiles/4k.yaml")),
    ("4k-bluray", include_str!("../profiles/4k-bluray.yaml")),
    ("1080p", include_str!("../profiles/1080p.yaml")),
    ("any", include_str!("../profiles/any.yaml")),
];

/// The New Want Profile of a user with none, or whose was deleted, and of a caller with no
/// user. Built in, so it always exists.
pub fn default_profile() -> ProfileId {
    ProfileId::new("4k-preferred")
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
                    [min, max, level.target_gb_per_hour]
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
}

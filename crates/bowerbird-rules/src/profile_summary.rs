use bowerbird_core::config::ItemOrigin;
use bowerbird_core::id::ProfileId;
use bowerbird_core::{Level, Percent, Profile, Rate, Size, Span};
use schemars::JsonSchema;
use serde::Serialize;

use crate::profiles::Profiles;

#[derive(Debug, Serialize, JsonSchema)]
pub struct ProfileSummary {
    pub id: ProfileId,
    pub origin: ItemOrigin,
    /// In words: what it takes first and when it stops replacing.
    pub description: Option<String>,
    /// Best first, as written, each with what it comes to for a two-hour film.
    pub levels: Vec<LevelSummary>,
    /// With the default filled in.
    pub choose_after: Span,
    /// With the default filled in.
    pub tolerance: Percent,
    /// As its Config item holds it.
    pub item: Profile,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct LevelSummary {
    /// As written, so it can be copied into a Profile.
    #[serde(flatten)]
    pub level: Level,
    pub two_hours: TwoHours,
}

/// A Level's Rates as sizes for a two-hour film; absent for no limit or no target (a Level
/// that takes the largest in range has no target). Exact to the byte, not `Size::measured`:
/// a page halves them back into the Rates as saved (#828).
#[derive(Debug, Serialize, JsonSchema)]
pub struct TwoHours {
    pub min: Option<Size>,
    pub max: Option<Size>,
    pub target: Option<Size>,
    /// The on-target range around `target`.
    pub on_target_min: Option<Size>,
    pub on_target_max: Option<Size>,
}

impl TwoHours {
    fn of(level: &Level, tolerance_percent: f64) -> Self {
        let (min, max) = level.ends();
        let hours = |bytes: u64| Size::from_bytes(bytes.saturating_mul(2));
        let target = (level.target)
            .filter(|_| !level.takes_largest())
            .map(Rate::bytes);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "a Percent is finite and 0 or more, `as` saturates, exact to 2^53 bytes"
        )]
        let off = |target: u64| (target as f64 * tolerance_percent / 100.0).round() as u64;
        Self {
            min: min.map(|rate| hours(rate.bytes())),
            max: max.map(|rate| hours(rate.bytes())),
            target: target.map(hours),
            on_target_min: target.map(|t| hours(t.saturating_sub(off(t)))),
            on_target_max: target.map(|t| hours(t.saturating_add(off(t)))),
        }
    }
}

impl ProfileSummary {
    /// Every Profile by id, as `profile_list` lists them.
    pub fn all(profiles: &Profiles) -> Vec<Self> {
        profiles
            .list()
            .into_iter()
            .map(|(id, profile, origin)| {
                let tolerance = profile.tolerance();
                Self {
                    id,
                    origin,
                    choose_after: profile.choose_after(),
                    tolerance,
                    levels: (profile.levels.iter())
                        .map(|level| LevelSummary {
                            level: level.clone(),
                            two_hours: TwoHours::of(level, tolerance.value()),
                        })
                        .collect(),
                    description: profile.description.clone(),
                    item: profile,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn level(item: serde_json::Value) -> Level {
        serde_json::from_value(item).unwrap()
    }

    #[test]
    fn two_hours_doubles_each_rate_to_the_byte() {
        let two = TwoHours::of(
            &level(
                json!({"resolution": "1080p", "min": "1.8GB/h", "max": "2.123456789GB/h", "target": "2GB/h"}),
            ),
            10.0,
        );
        let text = |size: Option<Size>| size.map(|s| s.to_string());
        assert_eq!(text(two.min).as_deref(), Some("3.6GB"));
        assert_eq!(text(two.max).as_deref(), Some("4.246913578GB"));
        assert_eq!(text(two.target).as_deref(), Some("4GB"));
        assert_eq!(text(two.on_target_min).as_deref(), Some("3.6GB"));
        assert_eq!(text(two.on_target_max).as_deref(), Some("4.4GB"));
    }

    #[test]
    fn two_hours_fills_the_ends_from_the_target_and_has_none_for_the_largest() {
        let two = TwoHours::of(
            &level(json!({"resolution": "any", "target": "9GB/h"})),
            10.0,
        );
        assert_eq!(two.min, Some(Size::from_bytes(9_000_000_000)));
        assert_eq!(two.max, Some(Size::from_bytes(36_000_000_000)));
        let largest = TwoHours::of(&level(json!({"resolution": "any", "max": "8GB/h"})), 10.0);
        assert_eq!(
            (largest.min, largest.target, largest.on_target_min),
            (None, None, None)
        );
        assert_eq!(largest.max, Some(Size::from_bytes(16_000_000_000)));
    }
}

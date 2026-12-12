use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{ConfigKind, ValidationError};
use crate::id::ProfileId;
use crate::parsed_release::{Resolution, Source};
use crate::text_enum;

/// What we look for: Levels best first, and how long to collect releases before choosing.
/// No id field: as a Config item its id is the file name. See docs/architecture/choosing.md.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// In words, for people: what it takes first and when it stops replacing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Best first. A release meets the first Level whose resolution and size range it has;
    /// one that meets none is never taken.
    #[serde(default)]
    pub levels: Vec<Level>,
    /// How long after the publish time of the first better release to choose, collecting
    /// what else appears meanwhile. `0` takes the first that meets a Level. Default 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choose_after_hours: Option<f64>,
    /// How far from `target_gb_per_hour`, in percent, still counts as on target. Default 10.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance_percent: Option<f64>,
    /// A Rhai expression over `quality`; a release for which it is true is refused, e.g.
    /// `quality.hdr == "dolby_vision"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub except: Option<String>,
    /// The old form, read only to refuse it with a way out.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub tiers: Option<serde_json::Value>,
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub cutoff: Option<serde_json::Value>,
}

/// One rung of a Profile. Sizes are GB per hour of running time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Level {
    pub resolution: LevelResolution,
    /// Left out: half of `target_gb_per_hour`, or no limit without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_gb_per_hour: Option<f64>,
    /// Left out: double `target_gb_per_hour`, or no limit without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_gb_per_hour: Option<f64>,
    /// The sweet spot. Left out: no preference on size, and nothing is ever on target.
    /// Past the range, the closest in range is best and nothing is ever on target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_gb_per_hour: Option<f64>,
}

text_enum! {
    /// `sd` is 480p and 576p, and a DVD of unknown resolution; `any` is every resolution,
    /// unknown included.
    pub enum LevelResolution ("level resolution") {
        P2160 = "2160p",
        P1080 = "1080p",
        P720 = "720p",
        Sd = "sd",
        Any = "any",
    }
}

impl LevelResolution {
    pub fn takes(self, resolution: Option<Resolution>, source: Option<Source>) -> bool {
        match self {
            Self::Any => true,
            Self::P2160 => resolution == Some(Resolution::P2160),
            Self::P1080 => resolution == Some(Resolution::P1080),
            Self::P720 => resolution == Some(Resolution::P720),
            Self::Sd => match resolution {
                Some(resolution) => matches!(resolution, Resolution::P480 | Resolution::P576),
                None => source == Some(Source::Dvd),
            },
        }
    }
}

impl Level {
    /// The range in GB per hour, each end `None` for no limit.
    pub fn range(&self) -> (Option<f64>, Option<f64>) {
        let min = self
            .min_gb_per_hour
            .or(self.target_gb_per_hour.map(|t| t / 2.0));
        let max = self
            .max_gb_per_hour
            .or(self.target_gb_per_hour.map(|t| t * 2.0));
        (min, max)
    }

    /// A target past the max, as built-in `any` writes "the largest on offer": the closest
    /// in range is then the largest, so a person reads that and not the numbers.
    pub fn takes_largest(&self) -> bool {
        let (_, max) = self.range();
        matches!((self.target_gb_per_hour, max), (Some(target), Some(max)) if target > max)
    }

    /// False without a target, or when no size in range is within `tolerance_percent` of it.
    pub fn can_be_on_target(&self, tolerance_percent: f64) -> bool {
        let Some(target) = self.target_gb_per_hour else {
            return false;
        };
        let (min, max) = self.range();
        let spread = target * tolerance_percent / 100.0;
        min.is_none_or(|min| target + spread >= min) && max.is_none_or(|max| target - spread <= max)
    }
}

impl Profile {
    pub const DEFAULT_CHOOSE_AFTER_HOURS: f64 = 1.0;
    pub const DEFAULT_TOLERANCE_PERCENT: f64 = 10.0;

    pub fn choose_after_hours(&self) -> f64 {
        self.choose_after_hours
            .unwrap_or(Self::DEFAULT_CHOOSE_AFTER_HOURS)
    }

    pub fn tolerance_percent(&self) -> f64 {
        self.tolerance_percent
            .unwrap_or(Self::DEFAULT_TOLERANCE_PERCENT)
    }
}

/// How to write a Profile now, for one still in the old form.
pub const OLD_FORM: &str = "Profiles are levels now: write `levels:` best first, each \
    `{resolution: 2160p, min_gb_per_hour: 10, max_gb_per_hour: 30, target_gb_per_hour: 20}` \
    (resolution 2160p, 1080p, 720p, sd or any; sizes per hour of running time), with \
    `choose_after_hours` and `tolerance_percent` on the Profile and `except` for an odd case. \
    See docs/architecture/choosing.md";

/// Core cannot compile `except`; the rules crate checks it when Config is planned.
impl ConfigKind for Profile {
    const KEY: &'static str = "profile";
    const FOLDER: &'static str = "profiles";
    type Id = ProfileId;

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if self.tiers.is_some() {
            errors.push(ValidationError::new("tiers", OLD_FORM));
        }
        if self.cutoff.is_some() {
            errors.push(ValidationError::new(
                "cutoff",
                "there is no Cutoff: replacing stops at the first Level, or within a Level once \
                 a file is on target",
            ));
        }
        if self.levels.is_empty() && self.tiers.is_none() {
            errors.push(ValidationError::new(
                "levels",
                "must list at least one Level",
            ));
        }
        let mut number = |field: String, value: Option<f64>| {
            if value.is_some_and(|v| !v.is_finite() || v < 0.0) {
                errors.push(ValidationError::new(field, "must be a number, 0 or more"));
                false
            } else {
                true
            }
        };
        let mut sane = number("choose_after_hours".into(), self.choose_after_hours);
        sane &= number("tolerance_percent".into(), self.tolerance_percent);
        for (index, level) in self.levels.iter().enumerate() {
            for (name, value) in [
                ("min_gb_per_hour", level.min_gb_per_hour),
                ("max_gb_per_hour", level.max_gb_per_hour),
                ("target_gb_per_hour", level.target_gb_per_hour),
            ] {
                sane &= number(format!("levels.{index}.{name}"), value);
            }
        }
        if !sane {
            return errors;
        }
        if self.tolerance_percent.is_some_and(|t| t >= 100.0) {
            errors.push(ValidationError::new(
                "tolerance_percent",
                "must be under 100",
            ));
        }
        for (index, level) in self.levels.iter().enumerate() {
            let (min, max) = level.range();
            if let (Some(min), Some(max)) = (min, max)
                && min > max
            {
                errors.push(ValidationError::new(
                    format!("levels.{index}"),
                    format!("min_gb_per_hour {min} is over max_gb_per_hour {max}"),
                ));
            }
        }
        if self.except.as_deref().is_some_and(|e| e.trim().is_empty()) {
            errors.push(ValidationError::new("except", "is empty"));
        }
        errors
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn fields(profile: serde_json::Value) -> Vec<String> {
        let profile: Profile = serde_json::from_value(profile).unwrap();
        profile.validate().into_iter().map(|e| e.field).collect()
    }

    #[test]
    fn levels_need_sane_numbers() {
        assert_eq!(fields(json!({ "levels": [] })), ["levels"]);
        assert_eq!(
            fields(json!({ "levels": [
                { "resolution": "2160p", "min_gb_per_hour": 10, "max_gb_per_hour": 30 },
                { "resolution": "1080p", "min_gb_per_hour": 10, "max_gb_per_hour": 3 },
                { "resolution": "720p", "max_gb_per_hour": 3, "target_gb_per_hour": 4 },
                { "resolution": "sd", "target_gb_per_hour": 1 },
            ], "except": "", "tolerance_percent": 100 })),
            ["tolerance_percent", "levels.1", "except"]
        );
        assert_eq!(
            fields(
                json!({ "levels": [{ "resolution": "any", "min_gb_per_hour": -1 }],
                "choose_after_hours": -2 })
            ),
            ["choose_after_hours", "levels.0.min_gb_per_hour"]
        );
    }

    #[test]
    fn a_left_out_min_and_max_are_half_and_double_the_target() {
        let level: Level =
            serde_json::from_value(json!({ "resolution": "2160p", "target_gb_per_hour": 20 }))
                .unwrap();
        assert_eq!(level.range(), (Some(10.0), Some(40.0)));
        let open: Level = serde_json::from_value(json!({ "resolution": "any" })).unwrap();
        assert_eq!(open.range(), (None, None));
    }

    #[test]
    fn the_old_form_is_refused_with_a_way_out() {
        let old = json!({ "tiers": [{ "name": "a", "matches": "true" }], "cutoff": "true" });
        let profile: Profile = serde_json::from_value(old).unwrap();
        let errors = profile.validate();
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(errors[0].message.contains("levels"), "{errors:?}");
        let typo = json!({ "levels": [], "minimum": { "resolution": "720p" } });
        assert!(serde_json::from_value::<Profile>(typo).is_err());
    }
}

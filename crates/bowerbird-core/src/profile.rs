use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{ConfigKind, ValidationError};
use crate::id::ProfileId;
use crate::parsed_release::{Resolution, Source};
use crate::text_enum;

/// What we look for: Levels best first, and how long to collect releases before choosing.
/// No id field: as a Config item its id is the file name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// A note for people on what this Profile prefers and when it stops upgrading. Bowerbird only
    /// shows it and never acts on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The releases this Profile takes, best first, each Level a resolution and a size range. A
    /// release counts as the first Level it fits; one that fits none is never taken.
    #[serde(default)]
    pub levels: Vec<Level>,
    /// How many hours Bowerbird waits after the first better release appears, to see what else
    /// turns up before it chooses. 0 takes the first release that meets a Level; if empty, it
    /// waits 1 hour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choose_after_hours: Option<f64>,
    /// How far, in percent, a file may be from `target_gb_per_hour` and still count as on target. A
    /// file on target is never replaced by another of the same Level; if empty, 10%.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance_percent: Option<f64>,
}

/// One rung of a Profile. Sizes are GB per hour of running time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
// The editor's columns in the order a Level is read out ("1080p 2.5 to 10 GB/h, target 5"),
// not the schema's alphabetical one.
#[schemars(extend("x-order" = ["resolution", "min_gb_per_hour", "max_gb_per_hour", "target_gb_per_hour"]))]
pub struct Level {
    /// The picture resolution this Level takes. SD covers 480p, 576p and DVDs of unknown
    /// resolution; Any takes every resolution, unknown included.
    pub resolution: LevelResolution,
    /// The smallest file this Level takes, in GB per hour of running time. If empty, half of
    /// `target_gb_per_hour`, or no lower limit if that is empty too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_gb_per_hour: Option<f64>,
    /// The largest file this Level takes, in GB per hour of running time. If empty, double
    /// `target_gb_per_hour`, or no upper limit if that is empty too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_gb_per_hour: Option<f64>,
    /// The file size this Level prefers, in GB per hour of running time; the closer a release is,
    /// the better. If empty, the largest in range wins and a file in range is kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_gb_per_hour: Option<f64>,
}

text_enum! {
    /// `sd` is 480p and 576p, and a DVD of unknown resolution; `any` is every resolution,
    /// unknown included.
    #[derive(PartialOrd, Ord)]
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

    /// No target, or one past the max (as stored Profiles may write "the largest on offer"):
    /// either way the largest in range wins, so a person reads that and not a target.
    pub fn takes_largest(&self) -> bool {
        let (_, max) = self.range();
        self.target_gb_per_hour
            .is_none_or(|t| max.is_some_and(|m| t > m))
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

impl ConfigKind for Profile {
    const KEY: &'static str = "profile";
    const FOLDER: &'static str = "profiles";
    type Id = ProfileId;

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if self.levels.is_empty() {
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
            ], "tolerance_percent": 100 })),
            ["tolerance_percent", "levels.1"]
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
}

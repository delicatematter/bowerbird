use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{ConfigKind, ValidationError};
use crate::id::ProfileId;
use crate::parsed_release::{Resolution, Source};
use crate::span::Span;
use crate::text_enum;

/// What we look for: Levels best first, and how long to collect releases before choosing.
/// No id field: as a Config item its id is the file name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// A note for people, shown but never acted on.
    ///
    /// It says what this Profile prefers and when it stops upgrading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The releases to take, best first.
    ///
    /// Each Level is a resolution and a size range. A release counts as the first Level it fits.
    /// One that fits none is never taken.
    #[serde(default)]
    pub levels: Vec<Level>,
    /// How long to wait for better releases before choosing.
    ///
    /// Counted from the first better release. 0s takes the first release that meets a Level. If
    /// empty, 1h.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choose_after: Option<Span>,
    /// How far off target a file may be, in percent.
    ///
    /// Measured from `target_gb_per_hour`. A file on target is never replaced by another of the
    /// same Level. If empty, 10%.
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
    /// The resolution this Level takes.
    ///
    /// SD covers 480p, 576p and DVDs of unknown resolution. Any takes every resolution, unknown
    /// included.
    pub resolution: LevelResolution,
    /// The smallest file, in GB per hour of running time.
    ///
    /// If empty, half of `target_gb_per_hour`, or no lower limit if that is empty too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_gb_per_hour: Option<f64>,
    /// The largest file, in GB per hour of running time.
    ///
    /// If empty, double `target_gb_per_hour`, or no upper limit if that is empty too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_gb_per_hour: Option<f64>,
    /// Size to aim for, in GB per hour.
    ///
    /// The closer a release is, the better. If empty, the largest in range wins and a file in range
    /// is kept.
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
    /// either way the largest in range wins.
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
    pub const DEFAULT_CHOOSE_AFTER: Span = Span::hours(1);
    pub const DEFAULT_TOLERANCE_PERCENT: f64 = 10.0;

    pub fn choose_after(&self) -> Span {
        self.choose_after.unwrap_or(Self::DEFAULT_CHOOSE_AFTER)
    }

    pub fn tolerance_percent(&self) -> f64 {
        self.tolerance_percent
            .unwrap_or(Self::DEFAULT_TOLERANCE_PERCENT)
    }
}

/// A Profile item as builds before #1212 wrote it, `choose_after_hours: 2.5`, in the shape this
/// one reads: `choose_after: 2h30m`. `None` for any other item, and for a value that is not
/// a number of hours 0 or more, which Config then refuses by its key.
pub fn rewrite_choose_after_hours(item: &serde_json::Value) -> Option<serde_json::Value> {
    let hours = item.get("choose_after_hours")?.as_f64()?;
    if !hours.is_finite() || hours < 0.0 {
        return None;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "finite and 0 or more; `as` saturates"
    )]
    let seconds = (hours * 3600.0).round() as u64;
    let mut item = item.clone();
    let map = item.as_object_mut()?;
    map.remove("choose_after_hours");
    map.insert(
        "choose_after".to_owned(),
        Span::from_seconds(seconds).to_string().into(),
    );
    Some(item)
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
        let mut sane = number("tolerance_percent".into(), self.tolerance_percent);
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
                    "min_gb_per_hour is over max_gb_per_hour",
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
                "tolerance_percent": -2 })
            ),
            ["tolerance_percent", "levels.0.min_gb_per_hour"]
        );
    }

    #[test]
    fn an_older_profiles_hours_read_as_a_span() {
        let rewrite = |item| rewrite_choose_after_hours(&item);
        assert_eq!(
            rewrite(json!({"levels": [], "choose_after_hours": 2.5})),
            Some(json!({"levels": [], "choose_after": "2h30m"}))
        );
        assert_eq!(
            rewrite(json!({"choose_after_hours": 0})),
            Some(json!({"choose_after": "0s"}))
        );
        assert_eq!(rewrite(json!({"choose_after": "1h"})), None);
        assert_eq!(rewrite(json!({"choose_after_hours": -1})), None);
        assert_eq!(rewrite(json!({"choose_after_hours": "soon"})), None);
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

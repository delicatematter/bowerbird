use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{ConfigKind, ValidationError};
use crate::id::ProfileId;
use crate::parsed_release::{Resolution, Source};
use crate::size::{Percent, Rate, Size};
use crate::span::Span;
use crate::text_enum;

/// What we look for: Levels best first, and how long to collect releases before choosing.
/// No id field: as a Config item its id is the file name.
// #1919: its keys are bare under the item until the project rules on a prefix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["description", "levels", "choose_after", "tolerance"]))]
pub struct Profile {
    /// A note for people, shown but never acted on.
    ///
    /// It says what this Profile prefers and when it stops upgrading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = "Small files for the TV")]
    pub description: Option<String>,
    /// The Releases to take, best first.
    ///
    /// Each Level is a resolution and a size range. A release counts as the first Level it fits.
    /// One that fits none is never taken.
    #[serde(default)]
    pub levels: Vec<Level>,
    /// How long a Feed's Release waits for better before choosing.
    ///
    /// Counted from the first better release's publish time. A search never waits: it chooses
    /// at once. 0s takes the first release that meets a Level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    // Served, so a form shows the value in force and marks it default (#2008).
    #[schemars(extend("default" = "1h"))]
    pub choose_after: Option<Span>,
    /// How far off target a file may be.
    ///
    /// Measured from a Level's `target`. A file on target is never replaced by another of the
    /// same Level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("default" = "20%"))]
    pub tolerance: Option<Percent>,
}

/// One rung of a Profile. Sizes are per hour of running time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
// The editor's columns in the order a Level is read out
// ("1080p 2.5GB/h to 10GB/h, target 5GB/h"), not the schema's alphabetical one.
#[schemars(extend("x-order" = ["resolution", "min", "max", "target", "prefer_hdr"]))]
pub struct Level {
    /// The resolution this Level takes.
    ///
    /// SD covers 480p, 576p and DVDs of unknown resolution. Any takes every resolution, unknown
    /// included.
    pub resolution: LevelResolution,
    /// The smallest file, per hour of running time.
    ///
    /// If empty, half of `target`, or no lower limit if that is empty too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<Rate>,
    /// The largest file, per hour of running time.
    ///
    /// If empty, double `target`, or no upper limit if that is empty too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<Rate>,
    /// Size to aim for, per hour of running time.
    ///
    /// The closer a release is, the better. If empty, the largest in range wins and a file in range
    /// is kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Rate>,
    /// Take a Release with HDR before one without.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prefer_hdr: bool,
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
    /// The target in GB per hour.
    pub fn target_gb(&self) -> Option<f64> {
        self.target.map(Rate::gb_per_hour)
    }

    /// The range in GB per hour, each end `None` for no limit.
    pub fn range(&self) -> (Option<f64>, Option<f64>) {
        let (min, max) = self.ends();
        (min.map(Rate::gb_per_hour), max.map(Rate::gb_per_hour))
    }

    /// The ends as Rates, a missing one filled from the target: half it, or double it.
    pub fn ends(&self) -> (Option<Rate>, Option<Rate>) {
        let scaled = |by: fn(u64) -> u64| {
            (self.target).map(|t| Rate::per_hour(Size::from_bytes(by(t.bytes()))))
        };
        (
            self.min.or(scaled(|bytes| bytes / 2)),
            self.max.or(scaled(|bytes| bytes.saturating_mul(2))),
        )
    }

    /// No target, or one past the max (as stored Profiles may write "the largest on offer"):
    /// either way the largest in range wins.
    pub fn takes_largest(&self) -> bool {
        let (_, max) = self.range();
        self.target_gb().is_none_or(|t| max.is_some_and(|m| t > m))
    }

    /// False without a target, or when no size in range is within `tolerance_percent` of it.
    pub fn can_be_on_target(&self, tolerance_percent: f64) -> bool {
        let Some(target) = self.target_gb() else {
            return false;
        };
        let (min, max) = self.range();
        let spread = target * tolerance_percent / 100.0;
        min.is_none_or(|min| target + spread >= min) && max.is_none_or(|max| target - spread <= max)
    }
}

impl Profile {
    pub const DEFAULT_CHOOSE_AFTER: Span = Span::hours(1);
    pub const DEFAULT_TOLERANCE: Percent = Percent::whole(20);

    pub fn choose_after(&self) -> Span {
        self.choose_after.unwrap_or(Self::DEFAULT_CHOOSE_AFTER)
    }

    pub fn tolerance(&self) -> Percent {
        self.tolerance.unwrap_or(Self::DEFAULT_TOLERANCE)
    }
}

/// A Profile item as older builds wrote it, in the shape this one reads: #1212's
/// `choose_after_hours: 2.5` as `choose_after: 2h30m`, #1213's `tolerance_percent: 10` as
/// `tolerance: 10%` and a Level's `min_gb_per_hour: 1.8` (and `max_`, `target_`) as
/// `min: 1.8GB/h`, to the byte, so it judges as it did. `None` when it has no old key, or one
/// whose value is not a number 0 or more, which Config then refuses by its key.
pub fn rewrite_older(item: &serde_json::Value) -> Option<serde_json::Value> {
    let mut item = item.clone();
    let map = item.as_object_mut()?;
    let mut rewrote = false;
    if let Some(hours) = map.remove("choose_after_hours") {
        let hours = hours.as_f64().filter(|h| h.is_finite() && *h >= 0.0)?;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "finite and 0 or more; `as` saturates"
        )]
        let seconds = (hours * 3600.0).round() as u64;
        map.insert(
            "choose_after".to_owned(),
            Span::from_seconds(seconds).to_string().into(),
        );
        rewrote = true;
    }
    if let Some(percent) = map.remove("tolerance_percent") {
        let percent = percent.as_f64().and_then(Percent::new)?;
        map.insert("tolerance".to_owned(), percent.to_string().into());
        rewrote = true;
    }
    for level in map
        .get_mut("levels")
        .and_then(serde_json::Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let Some(level) = level.as_object_mut() else {
            continue;
        };
        for (old, new) in [
            ("min_gb_per_hour", "min"),
            ("max_gb_per_hour", "max"),
            ("target_gb_per_hour", "target"),
        ] {
            if let Some(gb) = level.remove(old) {
                let rate = gb.as_f64().and_then(Rate::from_gb_per_hour)?;
                level.insert(new.to_owned(), rate.to_string().into());
                rewrote = true;
            }
        }
    }
    rewrote.then_some(item)
}

impl ConfigKind for Profile {
    const KEY: &'static str = "profile";
    const FOLDER: &'static str = "profiles";
    type Id = ProfileId;

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if self.levels.is_empty() {
            errors.push(ValidationError::new("levels", "at least one Level"));
        }
        if self.tolerance.is_some_and(|t| t.value() >= 100.0) {
            errors.push(ValidationError::new(
                "tolerance",
                "a percentage under 100%, like 10%",
            ));
        }
        for (index, level) in self.levels.iter().enumerate() {
            let (min, max) = level.range();
            if let (Some(min), Some(max)) = (min, max)
                && min > max
            {
                errors.push(ValidationError::new(
                    format!("levels.{index}"),
                    "min over max",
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
    fn the_schema_serves_the_defaults_in_force() {
        let schema = schemars::schema_for!(Profile);
        let default = |key: &str| schema.as_value()["properties"][key]["default"].clone();
        assert_eq!(
            default("choose_after"),
            json!(Profile::DEFAULT_CHOOSE_AFTER.to_string())
        );
        assert_eq!(
            default("tolerance"),
            json!(Profile::DEFAULT_TOLERANCE.to_string())
        );
    }

    #[test]
    fn levels_need_sane_numbers() {
        assert_eq!(fields(json!({ "levels": [] })), ["levels"]);
        assert_eq!(
            fields(json!({ "levels": [
                { "resolution": "2160p", "min": "10GB/h", "max": "30GB/h" },
                { "resolution": "1080p", "min": "10GB/h", "max": "3GB/h" },
                { "resolution": "720p", "max": "3GB/h", "target": "4GB/h" },
                { "resolution": "sd", "target": "1GB/h" },
            ], "tolerance": "100%" })),
            ["tolerance", "levels.1"]
        );
    }

    #[test]
    fn an_older_profile_reads_in_this_shape() {
        let rewrite = |item| rewrite_older(&item);
        assert_eq!(
            rewrite(json!({"levels": [], "choose_after_hours": 2.5})),
            Some(json!({"levels": [], "choose_after": "2h30m"}))
        );
        assert_eq!(
            rewrite(json!({"choose_after_hours": 0})),
            Some(json!({"choose_after": "0s"}))
        );
        assert_eq!(
            rewrite(json!({"tolerance_percent": 12.5, "levels": [
                {"resolution": "1080p", "min_gb_per_hour": 0.7, "max_gb_per_hour": 10,
                 "target_gb_per_hour": 2.22},
                {"resolution": "any"},
            ]})),
            Some(json!({"tolerance": "12.5%", "levels": [
                {"resolution": "1080p", "min": "700MB/h", "max": "10GB/h", "target": "2.22GB/h"},
                {"resolution": "any"},
            ]}))
        );
        assert_eq!(rewrite(json!({"choose_after": "1h"})), None);
        assert_eq!(rewrite(json!({"choose_after_hours": -1})), None);
        assert_eq!(rewrite(json!({"choose_after_hours": "soon"})), None);
        assert_eq!(rewrite(json!({"tolerance_percent": -2})), None);
        assert_eq!(
            rewrite(json!({"levels": [{"resolution": "any", "min_gb_per_hour": -1}]})),
            None
        );
    }

    #[test]
    fn a_left_out_min_and_max_are_half_and_double_the_target() {
        let level: Level =
            serde_json::from_value(json!({ "resolution": "2160p", "target": "20GB/h" })).unwrap();
        assert_eq!(level.range(), (Some(10.0), Some(40.0)));
        let open: Level = serde_json::from_value(json!({ "resolution": "any" })).unwrap();
        assert_eq!(open.range(), (None, None));
    }
}

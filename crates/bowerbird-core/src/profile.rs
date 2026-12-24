use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{ConfigKind, ValidationError};
use crate::id::ProfileId;
use crate::parsed_release::{Modifier, Quality, Resolution, Source};
use crate::size::{Percent, Rate, Size};
use crate::text_enum;

/// What we look for: Levels, best first.
/// No id field: as a Config item its id is the file name.
// Its keys are bare under the item until a prefix is decided.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["description", "levels", "tolerance"]))]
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
    /// How far off target a file may be.
    ///
    /// Measured from a Level's `target`. A file further off wants better.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    // Served, so a form shows the value in force and marks it default.
    #[schemars(extend("default" = "20%"))]
    pub tolerance: Option<Percent>,
}

/// One rung of a Profile. Sizes are per hour of running time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
// The editor's columns in the order a Level is read out
// ("1080p 2.5GB/h to 10GB/h, target 5GB/h"), not the schema's alphabetical one.
#[schemars(extend("x-order" = ["resolution", "compression", "min", "max", "target", "prefer_hdr"]))]
pub struct Level {
    /// The resolution this Level takes.
    ///
    /// SD covers 480p, 576p and DVDs of unknown resolution. Any takes every resolution, unknown
    /// included.
    pub resolution: LevelResolution,
    /// A remux or a full disc, by its name, is lossless.
    ///
    /// If empty, both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compression: Option<Compression>,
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

text_enum! {
    /// Read from the name alone: some 1080p remuxes are as small as an encode, so a size
    /// cannot tell. A name that says neither is `compressed`.
    #[derive(PartialOrd, Ord)]
    pub enum Compression ("compression") {
        Lossless = "lossless",
        Compressed = "compressed",
    }
}

impl Compression {
    pub fn of(quality: &Quality) -> Self {
        match quality.modifier {
            Some(Modifier::Remux | Modifier::Disc) => Self::Lossless,
            _ => Self::Compressed,
        }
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
    /// Whether it takes `quality`, its size aside.
    pub fn takes(&self, quality: &Quality) -> bool {
        self.resolution.takes(quality.resolution, quality.source)
            && (self.compression).is_none_or(|one| one == Compression::of(quality))
    }

    /// `quality` with the resolution and compression this Level takes in place of any it does not.
    #[must_use]
    pub fn nearest(&self, quality: &Quality) -> Quality {
        let mut near = *quality;
        if !self.resolution.takes(near.resolution, near.source) {
            near.resolution = match self.resolution {
                LevelResolution::P2160 => Some(Resolution::P2160),
                LevelResolution::P1080 => Some(Resolution::P1080),
                LevelResolution::P720 => Some(Resolution::P720),
                LevelResolution::Sd => Some(Resolution::P576),
                LevelResolution::Any => near.resolution,
            };
        }
        if self
            .compression
            .is_some_and(|one| one != Compression::of(&near))
        {
            near.modifier = match self.compression {
                Some(Compression::Lossless) => Some(Modifier::Remux),
                _ => None,
            };
        }
        near
    }

    /// `2160p lossless`, or `2160p` when it takes both.
    pub fn kind(&self) -> String {
        match self.compression {
            Some(compression) => format!("{} {compression}", self.resolution),
            None => self.resolution.to_string(),
        }
    }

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

    /// No target: the largest in range wins.
    pub fn takes_largest(&self) -> bool {
        self.target.is_none()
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
    pub const DEFAULT_TOLERANCE: Percent = Percent::whole(20);

    pub fn tolerance(&self) -> Percent {
        self.tolerance.unwrap_or(Self::DEFAULT_TOLERANCE)
    }
}

/// A Profile item as older builds wrote it, in the shape this one reads:
/// `tolerance_percent: 10` as `tolerance: 10%` and a Level's `min_gb_per_hour: 1.8` (and `max_`, `target_`) as
/// `min: 1.8GB/h`, to the byte, so it judges as it did. A target past the max, once how to ask
/// for the largest, goes: no target asks for the same. `None` when nothing is old, or an old key's
/// value is not a number 0 or more, which Config then refuses by its key.
pub fn rewrite_older(item: &serde_json::Value) -> Option<serde_json::Value> {
    let mut item = item.clone();
    let map = item.as_object_mut()?;
    let mut rewrote = false;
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
        let rate = |end: &str| serde_json::from_value::<Rate>(level.get(end)?.clone()).ok();
        if let (Some(target), Some(max)) = (rate("target"), rate("max"))
            && target.bytes() > max.bytes()
        {
            level.remove("target");
            rewrote = true;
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
            // An end left out is half or double the target, so only what is written can clash.
            let over = |low: Option<Rate>, high: Option<Rate>| {
                low.zip(high)
                    .is_some_and(|(low, high)| low.bytes() > high.bytes())
            };
            let refusal = if over(level.min, level.max) {
                ("min", "over the largest")
            } else if over(level.min, level.target) {
                ("target", "under the smallest")
            } else if over(level.target, level.max) {
                ("target", "over the largest")
            } else {
                continue;
            };
            let (end, message) = refusal;
            errors.push(ValidationError::new(
                format!("levels.{index}.{end}"),
                message,
            ));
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
                { "resolution": "sd", "target": "1GB/h" },
            ], "tolerance": "100%" })),
            ["tolerance", "levels.1.min"]
        );
    }

    #[test]
    fn a_target_is_left_out_or_from_the_smallest_to_the_largest() {
        for (level, refused) in [
            (
                json!({"min": "2GB/h", "max": "2GB/h", "target": "2GB/h"}),
                None,
            ),
            (
                json!({"min": "2GB/h", "max": "8GB/h", "target": "2GB/h"}),
                None,
            ),
            (
                json!({"min": "2GB/h", "max": "8GB/h", "target": "8GB/h"}),
                None,
            ),
            (json!({"min": "2GB/h", "max": "8GB/h"}), None),
            // Compared as sizes, whatever unit each is written in.
            (
                json!({"min": "700MB/h", "max": "1TB/h", "target": "2GB/h"}),
                None,
            ),
            (
                json!({"min": "900MB/h", "target": "800MB/h"}),
                Some("target"),
            ),
            (
                json!({"min": "2GB/h", "max": "8GB/h", "target": "900MB/h"}),
                Some("target"),
            ),
            (json!({"max": "200GB/h", "target": "1TB/h"}), Some("target")),
            (
                json!({"min": "1TB/h", "max": "200GB/h", "target": "300GB/h"}),
                Some("min"),
            ),
        ] {
            let mut level = level;
            level["resolution"] = "1080p".into();
            let expected: Vec<String> = refused
                .iter()
                .map(|end| format!("levels.0.{end}"))
                .collect();
            assert_eq!(fields(json!({ "levels": [level] })), expected, "{level}");
        }
    }

    #[test]
    fn an_older_profile_reads_in_this_shape() {
        let rewrite = |item| rewrite_older(&item);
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
        assert_eq!(
            rewrite(json!({"levels": [
                {"resolution": "any", "max": "200GB/h", "target": "1TB/h"},
                {"resolution": "sd", "max": "2GB/h", "target": "2GB/h"},
            ]})),
            Some(json!({"levels": [
                {"resolution": "any", "max": "200GB/h"},
                {"resolution": "sd", "max": "2GB/h", "target": "2GB/h"},
            ]})),
            "a target past the max asked for the largest"
        );
        assert_eq!(rewrite(json!({"tolerance": "10%"})), None);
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

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{ConfigKind, ValidationError};
use crate::id::ProfileId;
use crate::parsed_release::Quality;
use crate::quality_ladder::{BUILTIN_LADDER, QualityLadder};

/// Named quality preferences, as data: the rule chain, the quality bounds and the upgrade
/// policy. No id field: as a Config item its id is the file name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub rules: Vec<RuleEntry>,
    /// Releases below the lowest rung this names are refused, e.g. `{ resolution: 720p }`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum: Option<Quality>,
    /// Releases above the highest rung this names are refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum: Option<Quality>,
    #[serde(default)]
    pub upgrade: UpgradePolicy,
    /// Rungs worst to best; the built-in ladder when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ladder: Option<Vec<Quality>>,
}

/// Whether a better Release replaces the media file in the Library, and where that stops.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpgradePolicy {
    #[serde(default)]
    pub allowed: bool,
    /// A file at or above the lowest rung this names is never upgraded again. Absent:
    /// upgrade to the top of the ladder or the maximum.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutoff: Option<Quality>,
}

/// One Rule in a Profile's chain: which Rule, and the arguments it is built with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleEntry {
    /// A built-in Rule's name, or `script` with the source in `arguments`.
    pub rule: String,
    /// Shaped by the Rule; it rejects what it cannot read when the rule chain is built.
    #[serde(default)]
    pub arguments: Value,
}

impl Profile {
    pub fn ladder(&self) -> QualityLadder<'_> {
        QualityLadder::new(self.ladder.as_deref().unwrap_or(BUILTIN_LADDER))
    }

    /// Why the Quality is outside `minimum` and `maximum`; `None` within them. A Quality
    /// on no rung is below any minimum.
    pub fn out_of_bounds(&self, quality: &Quality) -> Option<String> {
        let ladder = self.ladder();
        let Some(rank) = ladder.rank(quality) else {
            return self
                .minimum
                .is_some()
                .then(|| format!("{quality} is on no rung, below the minimum"));
        };
        if let Some(minimum) = &self.minimum
            && ladder.lowest(minimum).is_some_and(|lowest| rank < lowest)
        {
            return Some(format!("{quality} is below the minimum {minimum}"));
        }
        if let Some(maximum) = &self.maximum
            && ladder
                .highest(maximum)
                .is_some_and(|highest| rank > highest)
        {
            return Some(format!("{quality} is above the maximum {maximum}"));
        }
        None
    }
}

/// Core cannot see the Rules, so their arguments are checked when the rule chain is built.
impl ConfigKind for Profile {
    const KEY: &'static str = "profile";
    const FOLDER: &'static str = "profiles";
    type Id = ProfileId;

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if self.rules.is_empty() {
            errors.push(ValidationError::new("rules", "must name at least one Rule"));
        }
        if let Some(rungs) = &self.ladder {
            if rungs.is_empty() {
                errors.push(ValidationError::new(
                    "ladder",
                    "must list at least one rung",
                ));
            }
            for (index, rung) in rungs.iter().enumerate() {
                if rung.is_unknown() {
                    errors.push(ValidationError::new(
                        format!("ladder.{index}"),
                        "names no source, resolution or modifier",
                    ));
                } else if rungs[..index].contains(rung) {
                    errors.push(ValidationError::new(
                        format!("ladder.{index}"),
                        format!("{rung} is listed twice"),
                    ));
                }
            }
        }
        let ladder = self.ladder();
        let mut span = |field: &str, bound: Option<&Quality>| {
            let bound = bound?;
            let span = ladder.lowest(bound).zip(ladder.highest(bound));
            if bound.is_unknown() || span.is_none() {
                errors.push(ValidationError::new(
                    field,
                    format!("{bound} matches no rung of the ladder"),
                ));
            }
            span
        };
        let minimum = span("minimum", self.minimum.as_ref());
        let maximum = span("maximum", self.maximum.as_ref());
        let cutoff = span("upgrade.cutoff", self.upgrade.cutoff.as_ref());
        if let (Some((minimum, _)), Some((_, maximum))) = (minimum, maximum)
            && minimum > maximum
        {
            errors.push(ValidationError::new("maximum", "is below the minimum"));
        }
        if self.upgrade.cutoff.is_some() && !self.upgrade.allowed {
            errors.push(ValidationError::new(
                "upgrade.cutoff",
                "is set but upgrade.allowed is false",
            ));
        }
        if let Some((cutoff, _)) = cutoff {
            if minimum.is_some_and(|(minimum, _)| cutoff <= minimum) {
                errors.push(ValidationError::new(
                    "upgrade.cutoff",
                    "is at or below the minimum, so nothing would ever upgrade",
                ));
            }
            if maximum.is_some_and(|(_, maximum)| cutoff > maximum) {
                errors.push(ValidationError::new(
                    "upgrade.cutoff",
                    "is above the maximum, so no Release can reach it",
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

    fn fields(profile: Value) -> Vec<String> {
        let mut profile = profile;
        profile["rules"] = json!([{ "rule": "title_match" }]);
        let profile: Profile = serde_json::from_value(profile).unwrap();
        profile.validate().into_iter().map(|e| e.field).collect()
    }

    #[test]
    fn bounds_and_cutoff_are_checked_against_the_ladder() {
        assert!(
            fields(json!({
                "minimum": { "resolution": "720p" },
                "maximum": { "resolution": "1080p" },
                "upgrade": { "allowed": true, "cutoff": { "source": "blu_ray", "resolution": "1080p" } },
            }))
            .is_empty()
        );
        assert_eq!(
            fields(json!({
                "minimum": { "resolution": "1080p" },
                "maximum": { "resolution": "720p" },
            })),
            ["maximum"]
        );
        assert_eq!(
            fields(json!({
                "maximum": { "resolution": "720p" },
                "upgrade": { "cutoff": { "resolution": "1080p" } },
            })),
            ["upgrade.cutoff", "upgrade.cutoff"],
            "not allowed, and above the maximum"
        );
        assert_eq!(
            fields(json!({ "minimum": {}, "maximum": { "modifier": "screener" } })),
            ["minimum", "maximum"],
            "an empty bound, and one on no rung"
        );
        assert_eq!(
            fields(json!({ "ladder": [{ "resolution": "720p" }, {}, { "resolution": "720p" }] })),
            ["ladder.1", "ladder.2"]
        );
    }

    #[test]
    fn a_misspelt_bound_is_refused_when_read() {
        let profile = json!({ "rules": [], "minimum": { "resolutoin": "720p" } });
        assert!(serde_json::from_value::<Profile>(profile).is_err());
    }
}

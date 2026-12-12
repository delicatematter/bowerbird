use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{ConfigKind, ValidationError};
use crate::id::ProfileId;

/// What we look for: Tiers best first, and when upgrading stops. No id field: as a Config
/// item its id is the file name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// In words, for people: what it takes first and when it stops upgrading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Best first. A Release is acceptable when it matches one; its Tier is the first it
    /// matches, and only a higher Tier replaces a file on disk.
    pub tiers: Vec<Tier>,
    /// An expression over the `quality` on disk; once true, upgrading stops. Absent:
    /// upgrading stops at the top Tier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutoff: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Tier {
    pub name: String,
    /// A Rhai expression over `quality` that is true or false, e.g.
    /// `quality.source == "blu_ray" && quality.size > 22GB`.
    pub matches: String,
}

/// Core cannot compile the expressions; the rules crate checks them when Config is planned.
impl ConfigKind for Profile {
    const KEY: &'static str = "profile";
    const FOLDER: &'static str = "profiles";
    type Id = ProfileId;

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if self.tiers.is_empty() {
            errors.push(ValidationError::new("tiers", "must list at least one Tier"));
        }
        for (index, tier) in self.tiers.iter().enumerate() {
            if tier.name.trim().is_empty() {
                errors.push(ValidationError::new(
                    format!("tiers.{index}.name"),
                    "is empty",
                ));
            } else if self.tiers[..index].iter().any(|t| t.name == tier.name) {
                errors.push(ValidationError::new(
                    format!("tiers.{index}.name"),
                    format!("{:?} is listed twice", tier.name),
                ));
            }
            if tier.matches.trim().is_empty() {
                errors.push(ValidationError::new(
                    format!("tiers.{index}.matches"),
                    "is empty",
                ));
            }
        }
        if self.cutoff.as_deref().is_some_and(|c| c.trim().is_empty()) {
            errors.push(ValidationError::new("cutoff", "is empty"));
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
    fn tiers_need_a_unique_name_and_an_expression() {
        assert_eq!(fields(json!({ "tiers": [] })), ["tiers"]);
        assert_eq!(
            fields(json!({ "tiers": [
                { "name": "a", "matches": "true" },
                { "name": "a", "matches": " " },
                { "name": "", "matches": "true" },
            ], "cutoff": "" })),
            ["tiers.1.name", "tiers.1.matches", "tiers.2.name", "cutoff"]
        );
    }

    #[test]
    fn the_old_shape_is_refused_when_read() {
        let profile = json!({ "tiers": [], "minimum": { "resolution": "720p" } });
        assert!(serde_json::from_value::<Profile>(profile).is_err());
    }
}

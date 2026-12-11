use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{ConfigKind, ValidationError};
use crate::id::ProfileId;

/// Named quality preferences, as data: the rule chain, in order. No id field: as a Config
/// item its id is the file name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub rules: Vec<RuleEntry>,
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

/// Core cannot see the Rules, so their arguments are checked when the rule chain is built.
impl ConfigKind for Profile {
    const KEY: &'static str = "profile";
    const FOLDER: &'static str = "profiles";
    type Id = ProfileId;

    fn validate(&self) -> Vec<ValidationError> {
        if self.rules.is_empty() {
            vec![ValidationError::new("rules", "must name at least one Rule")]
        } else {
            Vec::new()
        }
    }
}

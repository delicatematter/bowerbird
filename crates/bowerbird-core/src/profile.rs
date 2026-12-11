use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
    /// A built-in Rule's name, or a Script's.
    pub rule: String,
    /// Shaped by the Rule; it rejects what it cannot read when the Profile is loaded.
    #[serde(default)]
    pub arguments: Value,
}

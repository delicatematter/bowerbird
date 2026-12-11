use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Limits every Script runs under.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ScriptSettings {
    /// Rhai operations per call; the main guard against runaway loops, and the only bound on
    /// a map grown by `map[key] = value` until it is returned or assigned.
    pub max_operations: u64,
    /// Nested function calls, so recursion cannot exhaust the native stack.
    pub max_call_depth: usize,
    /// Nesting of expressions and statements at compile time.
    pub max_expression_depth: usize,
    /// Bytes of string in one value, nested strings included.
    pub max_string_size: usize,
    /// Array elements in one value, nested arrays included.
    pub max_array_size: usize,
    /// Map entries in one value, nested maps included.
    pub max_map_size: usize,
    /// Wall-clock time per call, in milliseconds. Checked between operations, so it cannot cut
    /// short a host function that blocks.
    pub max_wall_time_ms: u64,
}

impl Default for ScriptSettings {
    fn default() -> Self {
        Self {
            max_operations: 1_000_000,
            max_call_depth: 32,
            max_expression_depth: 64,
            max_string_size: 4 * 1024 * 1024,
            max_array_size: 100_000,
            max_map_size: 100_000,
            max_wall_time_ms: 2_000,
        }
    }
}

impl bowerbird_settings::SettingsSection for ScriptSettings {
    const KEY: &'static str = "script";
}

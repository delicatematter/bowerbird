use bowerbird_core::{Size, Span};

/// Limits every Script runs under.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
pub struct ScriptLimits {
    /// Rhai operations per call; the main guard against runaway loops, and the only bound on
    /// a map grown by `map[key] = value` until it is returned or assigned.
    pub max_operations: u64,
    /// Nested function calls, so recursion cannot exhaust the native stack.
    pub max_call_depth: usize,
    /// Nesting of expressions and statements at compile time.
    pub max_expression_depth: usize,
    /// Of one string value, nested strings included.
    pub max_string_size: Size,
    /// Array elements in one value, nested arrays included.
    pub max_array_size: usize,
    /// Map entries in one value, nested maps included.
    pub max_map_size: usize,
    /// Wall-clock time per call. Checked between operations, so it cannot cut short a host
    /// function that blocks.
    pub max_wall_time: Span,
}

impl ScriptLimits {
    /// [`Self::max_string_size`] as Rhai and a body reader count it. Saturates only on a
    /// 32-bit target.
    pub fn string_bytes(&self) -> usize {
        usize::try_from(self.max_string_size.bytes()).unwrap_or(usize::MAX)
    }
}

impl Default for ScriptLimits {
    fn default() -> Self {
        Self {
            max_operations: 1_000_000,
            max_call_depth: 32,
            max_expression_depth: 64,
            max_string_size: Size::from_bytes(4 * 1024 * 1024),
            max_array_size: 100_000,
            max_map_size: 100_000,
            max_wall_time: Span::from_seconds(2),
        }
    }
}

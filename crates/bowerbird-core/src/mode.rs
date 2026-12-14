//! Which mode Bowerbird runs in: read once at start and passed by value (invariant 7).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The run mode, not `CollectMode`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Active,
    Shadow,
}

impl Mode {
    /// Every place that asks is listed in `the_mode_is_asked_only_where_listed`.
    pub fn is_shadow(self) -> bool {
        self == Self::Shadow
    }
}

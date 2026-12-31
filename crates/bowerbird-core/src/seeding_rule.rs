use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Span, ValidationError};

// In core so the engine reads it without depending on the Indexers crate.
// The type has no doc, to keep `tools/list` small; the field docs are for agents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["enabled", "ratio", "seed_time", "remove_when"]))]
pub struct SeedingRule {
    /// Remove finished downloads at this `ratio` or `seed_time`.
    ///
    /// Off, unmanaged: Bowerbird removes none, and the client's own limits apply. On or off, the
    /// client seeds them.
    pub enabled: bool,
    /// Removed once its upload ratio reaches this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = 2.0)]
    pub ratio: Option<f64>,
    /// Removed once it has seeded this long.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = "7d")]
    pub seed_time: Option<Span>,
    /// Remove when any condition is met, or only when all are.
    #[serde(default, skip_serializing_if = "RemoveWhen::is_any")]
    pub remove_when: RemoveWhen,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RemoveWhen {
    #[default]
    Any,
    All,
}

impl RemoveWhen {
    fn is_any(&self) -> bool {
        *self == Self::Any
    }
}

impl SeedingRule {
    pub const UNMANAGED: Self = Self {
        enabled: false,
        ratio: None,
        seed_time: None,
        remove_when: RemoveWhen::Any,
    };

    pub fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if let Some(ratio) = self.ratio
            && !(ratio.is_finite() && ratio > 0.0)
        {
            errors.push(ValidationError::new(
                "remove_seeded.ratio",
                "a number above 0, like 2",
            ));
        }
        // Managed with nothing checked would remove every
        // download at once; who wants that says `seed_time: 0s`.
        if self.enabled && self.ratio.is_none() && self.seed_time.is_none() {
            errors.push(ValidationError::new(
                "remove_seeded.enabled",
                "needs a ratio or a seed_time",
            ));
        }
        errors
    }
}

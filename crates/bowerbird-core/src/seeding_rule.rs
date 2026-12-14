use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Span, ValidationError};

// In core so the engine reads it without depending on the Indexers crate.
// The field docs are the Seeding section's tooltips; the type has none, to keep `tools/list` small.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SeedingRule {
    /// Bowerbird removes this Tracker's placed downloads.
    ///
    /// Off, Unmanaged: the client's own limits apply.
    pub managed: bool,
    /// Removed once its ratio reaches this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratio: Option<f64>,
    /// Removed once it has seeded this long.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed_time: Option<Span>,
    /// Removed once any one condition is met, or all of them.
    #[serde(default, skip_serializing_if = "SeedingWhen::is_any")]
    pub when: SeedingWhen,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SeedingWhen {
    #[default]
    Any,
    All,
}

impl SeedingWhen {
    fn is_any(&self) -> bool {
        *self == Self::Any
    }
}

impl SeedingRule {
    pub const UNMANAGED: Self = Self {
        managed: false,
        ratio: None,
        seed_time: None,
        when: SeedingWhen::Any,
    };

    pub fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if let Some(ratio) = self.ratio
            && !(ratio.is_finite() && ratio > 0.0)
        {
            errors.push(ValidationError::new(
                "seeding.ratio",
                "must be a number above 0, like 2",
            ));
        }
        // #1217: Managed with nothing checked would remove every
        // download at once; who wants that says `seed_time: 0s`.
        if self.managed && self.ratio.is_none() && self.seed_time.is_none() {
            errors.push(ValidationError::new(
                "seeding.managed",
                "needs a ratio or a seed_time",
            ));
        }
        errors
    }
}

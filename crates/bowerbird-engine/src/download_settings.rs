use bowerbird_core::{Span, ValidationError};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::stall::Limits;

/// Bowerbird only ever removes a Download it added, in its own client category.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["replace_not_started_after", "replace_stalled_after"]))]
pub struct DownloadSettings {
    /// How long to wait for data before trying another Release.
    pub replace_not_started_after: Span,
    /// How long a download can stall before trying another Release.
    pub replace_stalled_after: Span,
}

impl Default for DownloadSettings {
    fn default() -> Self {
        Self {
            replace_not_started_after: Span::days(1),
            replace_stalled_after: Span::days(7),
        }
    }
}

impl SettingsSection for DownloadSettings {
    const KEY: &'static str = "downloads";

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        for (key, span) in [
            (
                "downloads.replace_not_started_after",
                self.replace_not_started_after,
            ),
            (
                "downloads.replace_stalled_after",
                self.replace_stalled_after,
            ),
        ] {
            if span.is_zero() {
                errors.push(ValidationError::new(
                    key,
                    "a length of time over 0s, like 6h",
                ));
            }
        }
        errors
    }
}

impl DownloadSettings {
    pub(crate) fn replace_limits(&self) -> Limits {
        Limits {
            not_started: self.replace_not_started_after.to_std(),
            stalled: self.replace_stalled_after.to_std(),
        }
    }
}

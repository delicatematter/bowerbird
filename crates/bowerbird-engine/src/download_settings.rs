use bowerbird_core::{Span, ValidationError};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::stall::Limits;

/// Bowerbird only ever removes a Download it added, in its own client category.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct DownloadSettings {
    /// How long with no byte before looking for another release.
    pub replace_not_started_after: Span,
    /// How long stalled before looking for another release.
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
    const RESTART: &'static [(&'static str, &'static str)] = &[
        ("replace_not_started_after", "Read once at start (#1304)"),
        ("replace_stalled_after", "Read once at start (#1304)"),
    ];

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
                errors.push(ValidationError::new(key, "must be longer than 0s"));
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

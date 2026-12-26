use bowerbird_core::plugin::DownloadClientKind;
use bowerbird_core::{Percent, Span, ValidationError};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::stall::Limits;

/// Bowerbird only ever removes a Download it added, in its own client category.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["client", "stuck_after", "least_daily_progress"]))]
pub struct DownloadSettings {
    /// The program that does the downloads.
    ///
    /// Bowerbird uses one at a time.
    pub client: DownloadClientKind,
    /// How long a download may be stuck before it is canceled.
    pub stuck_after: Span,
    /// A download gaining less of its size a day is stuck.
    #[schemars(extend("maximum" = 100))]
    pub least_daily_progress: Percent,
}

impl Default for DownloadSettings {
    fn default() -> Self {
        Self {
            client: DownloadClientKind::default(),
            stuck_after: Span::days(7),
            least_daily_progress: Percent::whole(1),
        }
    }
}

impl SettingsSection for DownloadSettings {
    const KEY: &'static str = "downloads";

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if self.stuck_after.is_zero() {
            errors.push(ValidationError::new(
                "downloads.stuck_after",
                "a length of time over 0s, like 6h",
            ));
        }
        if self.least_daily_progress > Percent::whole(100) {
            errors.push(ValidationError::new(
                "downloads.least_daily_progress",
                "a percentage, at most 100%",
            ));
        }
        errors
    }
}

impl DownloadSettings {
    pub(crate) fn stuck(&self) -> Limits {
        Limits {
            after: self.stuck_after.to_std(),
            least: self.least_daily_progress,
        }
    }
}

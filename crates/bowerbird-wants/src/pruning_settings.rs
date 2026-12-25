use bowerbird_core::Span;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["keep_activity", "keep_jobs"]))]
pub struct PruningSettings {
    /// How long to keep Activity, or 0s to keep it forever.
    ///
    /// At least 1d. Entries an open Want, an open Warning or a refused release still needs stay
    /// longer, as do those not yet sent to Jellyfin or Plex.
    pub keep_activity: Span,
    /// How long to keep finished Jobs, or 0s to keep them forever.
    ///
    /// Jobs still seeding or needed by an open Want, Warning or refused release stay. So does each
    /// film's or episode's latest Job, without the releases it compared.
    pub keep_jobs: Span,
}

impl Default for PruningSettings {
    fn default() -> Self {
        Self {
            keep_activity: Span::days(365),
            keep_jobs: Span::days(90),
        }
    }
}

impl bowerbird_settings::SettingsSection for PruningSettings {
    const KEY: &'static str = "pruning";

    // The event table's trigger refuses to delete an Event younger than a day.
    fn validate(&self) -> Vec<bowerbird_core::ValidationError> {
        if self.keep_activity.is_zero() || self.keep_activity >= Span::days(1) {
            return Vec::new();
        }
        vec![bowerbird_core::ValidationError::new(
            "pruning.keep_activity",
            "0s, or a length of time of at least 1d",
        )]
    }
}

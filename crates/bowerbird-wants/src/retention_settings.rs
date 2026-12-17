use bowerbird_core::Span;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["events", "jobs"]))]
pub struct RetentionSettings {
    /// How long to keep Activity, or 0s to keep it forever.
    ///
    /// At least 1d. Entries an open Want, an open Warning or a refused release still needs stay
    /// longer, as do those not yet sent to Jellyfin.
    pub events: Span,
    /// How long to keep finished Jobs, or 0s to keep them forever.
    ///
    /// Jobs still seeding or needed by an open Want, Warning or refused release stay. So does each
    /// film's or episode's latest Job, without the releases it compared.
    pub jobs: Span,
}

impl Default for RetentionSettings {
    fn default() -> Self {
        Self {
            events: Span::days(365),
            jobs: Span::days(90),
        }
    }
}

impl bowerbird_settings::SettingsSection for RetentionSettings {
    const KEY: &'static str = "retention";

    // The event table's trigger refuses to delete an Event younger than a day.
    fn validate(&self) -> Vec<bowerbird_core::ValidationError> {
        if self.events.is_zero() || self.events >= Span::days(1) {
            return Vec::new();
        }
        vec![bowerbird_core::ValidationError::new(
            "retention.events",
            "0s, or a length of time of at least 1d",
        )]
    }
}

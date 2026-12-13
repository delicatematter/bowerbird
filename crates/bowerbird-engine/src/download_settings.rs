use std::time::Duration;

use bowerbird_core::{ValidationError, text_enum};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

text_enum! {
    /// What happens to a Download once its files are in the Library.
    #[derive(Default)]
    pub enum AfterPlacing ("after placing") {
        /// Left in the client to seed. Costs nothing where the Library shares blocks or
        /// hardlinks with it; on a Media path that copies, it doubles the space until removed.
        #[default]
        Keep = "keep",
        /// Removed from the client with its files at once.
        Remove = "remove",
    }
}

/// Bowerbird only ever removes a Download it added, in its own client category.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct DownloadSettings {
    /// What happens to a Download once its files are in the Library: `keep` leaves it seeding in
    /// the download client, `remove` removes it and its files from the client.
    pub after_placing: AfterPlacing,
    /// While Downloads are kept: Bowerbird removes a placed one, with its files, once its share
    /// ratio reaches this. Unset: never for its ratio.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remove_at_ratio: Option<f64>,
    /// While Downloads are kept: Bowerbird removes a placed one, with its files, after it has
    /// seeded this long since placing. Unset: never for its age.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remove_after_days: Option<f64>,
    /// How long a Download may make no progress while the client says it is downloading before
    /// Bowerbird removes it, refuses its Release and tries the next. Time queued or paused in the
    /// client does not count.
    pub give_up_after_minutes: f64,
}

impl Default for DownloadSettings {
    fn default() -> Self {
        Self {
            after_placing: AfterPlacing::Keep,
            remove_at_ratio: None,
            remove_after_days: None,
            give_up_after_minutes: 60.0,
        }
    }
}

impl SettingsSection for DownloadSettings {
    const KEY: &'static str = "downloads";

    fn validate(&self) -> Vec<ValidationError> {
        self.invalid()
    }
}

impl DownloadSettings {
    pub(crate) fn removes(&self) -> bool {
        self.after_placing == AfterPlacing::Remove
            || self.remove_at_ratio.is_some()
            || self.remove_after_days.is_some()
    }

    /// Valid once `validate` passed; anything else reads as never giving up.
    pub(crate) fn give_up_after(&self) -> Duration {
        Duration::try_from_secs_f64(self.give_up_after_minutes * 60.0).unwrap_or(Duration::MAX)
    }

    fn invalid(&self) -> Vec<ValidationError> {
        let positive = |value: f64| value.is_finite() && value > 0.0;
        let checks = [
            (
                "downloads.give_up_after_minutes",
                Some(self.give_up_after_minutes),
            ),
            ("downloads.remove_at_ratio", self.remove_at_ratio),
            ("downloads.remove_after_days", self.remove_after_days),
        ];
        let mut errors = Vec::new();
        for (key, value) in checks {
            if value.is_some_and(|value| !positive(value)) {
                errors.push(ValidationError::new(key, "must be a number above 0"));
            }
        }
        errors
    }
}

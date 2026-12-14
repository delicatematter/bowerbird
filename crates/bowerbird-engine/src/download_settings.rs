use std::time::Duration;

use bowerbird_core::{ValidationError, text_enum};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::stall::Limits;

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
    /// What happens to a download once its files are in the library. Keep leaves it seeding in
    /// qBittorrent, which costs no extra space unless its Media path copies files; Remove deletes
    /// it and its downloaded files from qBittorrent at once.
    pub after_placing: AfterPlacing,
    /// When `after_placing` is Keep, Bowerbird deletes a download and its downloaded files once it
    /// has uploaded this many times its own size. If empty, how much it uploaded never removes
    /// it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remove_at_ratio: Option<f64>,
    /// When `after_placing` is Keep, Bowerbird deletes a download and its downloaded files once it
    /// has seeded this many days since its files reached the library. If empty, age never removes
    /// it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remove_after_days: Option<f64>,
    /// Days with no byte before looking for another release.
    pub replace_not_started_after_days: f64,
    /// Days stalled before looking for another release.
    pub replace_stalled_after_days: f64,
}

impl Default for DownloadSettings {
    fn default() -> Self {
        Self {
            after_placing: AfterPlacing::Keep,
            remove_at_ratio: None,
            remove_after_days: None,
            replace_not_started_after_days: 1.0,
            replace_stalled_after_days: 7.0,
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

    /// Valid once `validate` passed; anything else reads as never replacing.
    pub(crate) fn replace_limits(&self) -> Limits {
        Limits {
            not_started: days(self.replace_not_started_after_days),
            stalled: days(self.replace_stalled_after_days),
        }
    }

    fn invalid(&self) -> Vec<ValidationError> {
        let positive = |value: f64| value.is_finite() && value > 0.0;
        let checks = [
            (
                "downloads.replace_not_started_after_days",
                Some(self.replace_not_started_after_days),
            ),
            (
                "downloads.replace_stalled_after_days",
                Some(self.replace_stalled_after_days),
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

fn days(days: f64) -> Duration {
    Duration::try_from_secs_f64(days * 86_400.0).unwrap_or(Duration::MAX)
}

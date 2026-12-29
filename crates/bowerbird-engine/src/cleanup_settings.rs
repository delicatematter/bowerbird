use bowerbird_core::{Per, Size, SizePer, Span};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What happens to what an automation marked for cleanup.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["auto_approve", "free_space_below", "delete_at_most"]))]
pub struct CleanupSettings {
    /// Approving what is marked, with no person.
    pub auto_approve: AutoApproveSettings,
    /// Deletes what is approved while a disk has less free.
    pub free_space_below: Size,
    /// The most to delete, on all disks together.
    ///
    /// A film or season larger than what is left of it stays.
    pub delete_at_most: SizePer,
}

impl Default for CleanupSettings {
    fn default() -> Self {
        const GB: u64 = 1_000_000_000;
        Self {
            auto_approve: AutoApproveSettings::default(),
            free_space_below: Size::from_bytes(100 * GB),
            delete_at_most: SizePer {
                size: Size::from_bytes(500 * GB),
                per: Per::Day,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["enabled", "after"]))]
pub struct AutoApproveSettings {
    /// Approve what is marked, with no person.
    ///
    /// Off, a mark waits for a person. What is approved stays approved.
    pub enabled: bool,
    /// How long after its mark.
    pub after: Span,
}

impl Default for AutoApproveSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            after: Span::days(14),
        }
    }
}

impl CleanupSettings {
    /// The timer's wait in seconds; `None` while it is off.
    pub(crate) fn approves_after(&self) -> Option<i64> {
        let AutoApproveSettings { enabled, after } = self.auto_approve;
        enabled.then(|| after.as_i64())
    }
}

impl SettingsSection for CleanupSettings {
    const KEY: &'static str = "cleanup";
}

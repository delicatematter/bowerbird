use bowerbird_core::Span;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What happens to what an Automation marked for cleanup.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["auto_approve"]))]
pub struct CleanupSettings {
    /// Approving what is marked, with no person.
    pub auto_approve: AutoApproveSettings,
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
    ///
    /// Taking Keep off starts it over.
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

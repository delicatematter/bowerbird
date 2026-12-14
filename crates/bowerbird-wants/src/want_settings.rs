use bowerbird_core::Span;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct WantSettings {
    /// How long without a find before asking if you still want it.
    ///
    /// For a wanted film or episode that is out, a Warning asks. If you keep it, the Warning asks
    /// again after as long. Counted in whole days: part of one counts as one.
    pub ask_after: Span,
}

impl Default for WantSettings {
    fn default() -> Self {
        Self {
            ask_after: Span::days(180),
        }
    }
}

impl WantSettings {
    /// For the check by date.
    pub fn ask_after_days(&self) -> u32 {
        u32::try_from(self.ask_after.seconds().div_ceil(86_400)).unwrap_or(u32::MAX)
    }
}

impl bowerbird_settings::SettingsSection for WantSettings {
    const KEY: &'static str = "wants";
    const RESTART: &'static [(&'static str, &'static str)] =
        &[("ask_after", "Read once at start (#1304)")];
}

use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct StoreSettings {
    /// The SQLite file; created with its directory on first use. Relative paths start in
    /// the working directory.
    pub path: PathBuf,
}

impl Default for StoreSettings {
    fn default() -> Self {
        Self {
            path: PathBuf::from("bowerbird.db"),
        }
    }
}

impl bowerbird_settings::SettingsSection for StoreSettings {
    const KEY: &'static str = "store";
}

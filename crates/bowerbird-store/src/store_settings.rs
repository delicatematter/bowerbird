use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct StoreSettings {
    /// The SQLite file; created with its directory on first use. Relative to paths.data_dir.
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
    const LOCKED: &'static [(&'static str, &'static str)] = &[("path", "points at another store")];

    fn resolve_paths(&mut self, data_dir: &Path) {
        self.path = data_dir.join(&self.path);
    }
}

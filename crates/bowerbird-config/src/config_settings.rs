use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ConfigSettings {
    /// The folder Config is kept in, one folder per kind (Indexers, Profiles, the Library). A
    /// relative path starts at `paths.data_dir`.
    pub dir: PathBuf,
}

impl Default for ConfigSettings {
    fn default() -> Self {
        Self {
            dir: PathBuf::from("config"),
        }
    }
}

impl bowerbird_settings::SettingsSection for ConfigSettings {
    const KEY: &'static str = "config";
    const LOCKED: &'static [(&'static str, &'static str)] = &[("dir", "points at other Config")];

    fn resolve_paths(&mut self, data_dir: &Path) {
        self.dir = data_dir.join(&self.dir);
    }
}

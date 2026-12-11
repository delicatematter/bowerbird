use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ConfigSettings {
    /// Holds one folder per Config kind, e.g. `libraries/films.yaml`. Relative paths
    /// start in the working directory.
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
}

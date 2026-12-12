use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct BackupSettings {
    /// Holds one folder per Backup. Relative to paths.data_dir.
    pub dir: PathBuf,
    /// Hours between two Backups Housekeeping makes; 0 makes none.
    pub every_hours: f64,
    /// How many Backups to keep, newest first, those made by hand too; 0 keeps all.
    pub keep: u32,
}

impl Default for BackupSettings {
    fn default() -> Self {
        Self {
            dir: PathBuf::from("backups"),
            every_hours: 24.0,
            keep: 7,
        }
    }
}

impl bowerbird_settings::SettingsSection for BackupSettings {
    const KEY: &'static str = "backups";

    fn resolve_paths(&mut self, data_dir: &Path) {
        self.dir = data_dir.join(&self.dir);
    }
}

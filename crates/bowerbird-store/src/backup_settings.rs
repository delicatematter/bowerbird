use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct BackupSettings {
    /// Holds one folder per Backup. Relative to paths.data_dir.
    pub dir: PathBuf,
    /// How many Backups to keep, newest first, those made by hand too; 0 keeps all.
    pub keep: u32,
}

impl Default for BackupSettings {
    fn default() -> Self {
        Self {
            dir: PathBuf::from("backups"),
            keep: 7,
        }
    }
}

impl bowerbird_settings::SettingsSection for BackupSettings {
    const KEY: &'static str = "backups";
    const MOVED: &'static [(&'static str, &'static str)] = &[(
        "every_hours",
        "moved to the backup Schedule: set it with schedule_set, or its default with \
         schedules.defaults.backup",
    )];

    fn resolve_paths(&mut self, data_dir: &Path) {
        self.dir = data_dir.join(&self.dir);
    }
}

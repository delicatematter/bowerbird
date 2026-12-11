use std::path::{Path, PathBuf};

use bowerbird_core::Storage;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct EngineSettings {
    /// Shadow mode: Search and Decide run and the decision is recorded, nothing is
    /// grabbed. Read when a Job starts.
    pub shadow: bool,
    /// How often the worker looks at unfinished Jobs: Downloads in progress, and Jobs
    /// another process started.
    pub poll_interval_seconds: u64,
    /// Where Workspaces are made, one directory per Job. Relative to paths.data_dir.
    /// Must be on the Download's filesystem for block sharing to work.
    pub workspace_dir: PathBuf,
    /// How `workspace_dir` behaves, as a Library's `storage` does.
    pub workspace_storage: Storage,
}

impl Default for EngineSettings {
    fn default() -> Self {
        Self {
            shadow: true,
            poll_interval_seconds: 30,
            workspace_dir: PathBuf::from("workspaces"),
            workspace_storage: Storage::default(),
        }
    }
}

impl SettingsSection for EngineSettings {
    const KEY: &'static str = "engine";

    fn resolve_paths(&mut self, data_dir: &Path) {
        self.workspace_dir = data_dir.join(&self.workspace_dir);
    }
}

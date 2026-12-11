use std::path::{Path, PathBuf};

use bowerbird_core::plugin::PlacementMethod;
use bowerbird_core::{Storage, ValidationError};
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
    /// How `workspace_dir` behaves, as a Library's `storage` does, except that a Workspace
    /// never hardlinks.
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

impl EngineSettings {
    /// A hardlinked Workspace file is the seeding file: a Processor changing it would
    /// change the Download.
    pub fn workspace_methods(&self) -> Vec<PlacementMethod> {
        let methods = self.workspace_storage.methods().iter().copied();
        methods
            .filter(|m| *m != PlacementMethod::Hardlink)
            .collect()
    }

    /// Settings sections have no validate hook, so `main.rs` calls this at startup.
    pub fn validate(&self) -> Vec<ValidationError> {
        const KEY: &str = "engine.workspace_storage";
        let mut errors = self.workspace_storage.validate(KEY);
        let explicit = self.workspace_storage.placement_methods.as_deref();
        if explicit.is_some_and(|methods| methods.contains(&PlacementMethod::Hardlink)) {
            errors.push(ValidationError::new(
                format!("{KEY}.placement_methods"),
                "a Workspace never hardlinks: a Processor would change the seeding file",
            ));
        }
        errors
    }
}

impl SettingsSection for EngineSettings {
    const KEY: &'static str = "engine";

    fn resolve_paths(&mut self, data_dir: &Path) {
        self.workspace_dir = data_dir.join(&self.workspace_dir);
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::FilesystemPreset;
    use bowerbird_core::plugin::PlacementMethod::{BlockShare, Copy, Hardlink};

    use super::*;

    fn settings(
        filesystem: FilesystemPreset,
        explicit: Option<Vec<PlacementMethod>>,
    ) -> EngineSettings {
        EngineSettings {
            workspace_storage: Storage {
                filesystem,
                placement_methods: explicit,
            },
            ..EngineSettings::default()
        }
    }

    #[test]
    fn a_workspace_never_hardlinks() {
        assert_eq!(
            settings(FilesystemPreset::Plain, None).workspace_methods(),
            [Copy]
        );
        assert_eq!(
            settings(FilesystemPreset::Zfs, None).workspace_methods(),
            [BlockShare, Copy]
        );
        let explicit = settings(FilesystemPreset::Zfs, Some(vec![Hardlink, Copy])).validate();
        let fields: Vec<&str> = explicit.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(fields, ["engine.workspace_storage.placement_methods"]);
    }
}

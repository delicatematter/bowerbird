use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::SettingsSection;

/// Claimed by [`crate::Settings`] itself, before any other section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PathsSettings {
    /// The folder Bowerbird keeps its state in: the database, caches and saved settings. Every
    /// relative path in other settings starts here; a relative one here starts in the working
    /// directory.
    pub data_dir: PathBuf,
}

impl Default for PathsSettings {
    fn default() -> Self {
        Self {
            data_dir: PathBuf::from("."),
        }
    }
}

impl SettingsSection for PathsSettings {
    const KEY: &'static str = "paths";
}

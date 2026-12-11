use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{ConfigKind, ValidationError};
use crate::id::LibraryId;

/// A destination directory tree for placed files, defined in `config/libraries/<id>.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Library {
    /// Absolute path of the tree's root.
    pub path: PathBuf,
}

impl ConfigKind for Library {
    const KEY: &'static str = "library";
    const FOLDER: &'static str = "libraries";
    type Id = LibraryId;

    fn validate(&self) -> Vec<ValidationError> {
        // Relative to what would depend on the working directory of whoever applied it.
        if self.path.is_absolute() {
            Vec::new()
        } else {
            vec![ValidationError::new("path", "must be absolute")]
        }
    }
}

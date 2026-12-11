use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::ValidationError;
use crate::plugin::PlacementMethod;
use crate::text_enum;

/// How a storage path behaves: the Placement methods tried there, in order.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Storage {
    pub filesystem: FilesystemPreset,
    /// Wins over `filesystem`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placement_methods: Option<Vec<PlacementMethod>>,
}

impl Storage {
    pub fn methods(&self) -> &[PlacementMethod] {
        self.placement_methods
            .as_deref()
            .unwrap_or(self.filesystem.methods())
    }

    /// Errors name fields below `prefix`, e.g. `storage`.
    pub fn validate(&self, prefix: &str) -> Vec<ValidationError> {
        let Some(methods) = &self.placement_methods else {
            return Vec::new();
        };
        let field = format!("{prefix}.placement_methods");
        if methods.is_empty() {
            return vec![ValidationError::new(field, "must name at least one method")];
        }
        let mut errors = Vec::new();
        for (index, method) in methods.iter().enumerate() {
            if methods[..index].contains(method) {
                errors.push(ValidationError::new(
                    field.clone(),
                    format!("names {method} twice"),
                ));
            }
        }
        errors
    }
}

text_enum! {
    /// The filesystem under a storage path, standing for its order of Placement methods.
    #[derive(Default)]
    pub enum FilesystemPreset ("filesystem preset") {
        /// `copy_file_range` shares blocks across datasets; `FICLONE` fails there.
        #[default]
        Zfs = "zfs",
        Btrfs = "btrfs",
        Xfs = "xfs",
        /// No block sharing, e.g. ext4.
        Plain = "plain",
    }
}

impl FilesystemPreset {
    /// Independent files first: a hardlinked Library file is the seeding file.
    pub const fn methods(self) -> &'static [PlacementMethod] {
        use PlacementMethod::{BlockShare, Copy, Hardlink, Reflink};
        match self {
            Self::Zfs => &[BlockShare, Hardlink, Copy],
            Self::Btrfs | Self::Xfs => &[Reflink, Hardlink, Copy],
            // A copy doubles the space; hardlink is the only saving left.
            Self::Plain => &[Hardlink, Copy],
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use PlacementMethod::{BlockShare, Copy, Hardlink, Reflink};

    fn storage(json: serde_json::Value) -> Storage {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn zfs_is_the_default() {
        assert_eq!(storage(json!({})).methods(), [BlockShare, Hardlink, Copy]);
    }

    #[test]
    fn presets_name_their_order() {
        assert_eq!(
            storage(json!({"filesystem": "btrfs"})).methods(),
            [Reflink, Hardlink, Copy]
        );
        assert_eq!(
            storage(json!({"filesystem": "xfs"})).methods(),
            [Reflink, Hardlink, Copy]
        );
        assert_eq!(
            storage(json!({"filesystem": "plain"})).methods(),
            [Hardlink, Copy]
        );
    }

    #[test]
    fn explicit_list_wins_over_preset() {
        let explicit =
            storage(json!({"filesystem": "btrfs", "placement_methods": ["block_share", "copy"]}));
        assert_eq!(explicit.methods(), [BlockShare, Copy]);
        assert!(explicit.validate("storage").is_empty());
    }

    #[test]
    fn rejects_empty_and_repeated_lists() {
        let empty = storage(json!({"placement_methods": []})).validate("storage");
        assert_eq!(empty.len(), 1, "{empty:?}");
        let repeated =
            storage(json!({"placement_methods": ["copy", "reflink", "copy"]})).validate("storage");
        assert_eq!(repeated.len(), 1, "{repeated:?}");
    }
}

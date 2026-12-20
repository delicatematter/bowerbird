use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::plugin::PlacementMethod;
use crate::text_enum;

/// How a storage path behaves: the Placement methods tried there, in order.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Storage {
    /// The filesystem this path is on.
    ///
    /// It decides how files are put here: sharing blocks, a reflink or a hard link where it can,
    /// which take no extra space, else a copy.
    #[serde(skip_serializing_if = "Option::is_none")]
    // Unset is Plain (#2946): served, so the form shows it and marks it default.
    #[schemars(extend("default" = "plain"))]
    pub filesystem: Option<FilesystemPreset>,
}

impl Storage {
    /// The saved preset's, else Plain's: a probe never picks them (#2946).
    pub fn methods(&self) -> &'static [PlacementMethod] {
        self.filesystem.unwrap_or_default().methods()
    }
}

text_enum! {
    /// The filesystem under a storage path, standing for its order of Placement methods.
    #[derive(Default)]
    pub enum FilesystemPreset ("filesystem preset") {
        /// `copy_file_range` shares blocks across datasets; `FICLONE` fails there.
        Zfs = "zfs",
        Btrfs = "btrfs",
        Xfs = "xfs",
        /// No block sharing, e.g. ext4. Safe on any filesystem.
        #[default]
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

    /// The preset for a filesystem `statfs` names; `None` for one it cannot stand for, such as
    /// `nfs` or `unknown`.
    pub fn of_filesystem(name: &str) -> Option<Self> {
        match name {
            "zfs" => Some(Self::Zfs),
            "btrfs" => Some(Self::Btrfs),
            "xfs" => Some(Self::Xfs),
            "ext4" => Some(Self::Plain),
            _ => None,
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
    fn an_unset_kind_places_by_plain() {
        assert_eq!(storage(json!({})).methods(), [Hardlink, Copy]);
        assert_eq!(
            storage(json!({"filesystem": null})).methods(),
            [Hardlink, Copy]
        );
    }

    #[test]
    fn a_saved_kind_places_by_its_own() {
        assert_eq!(
            storage(json!({"filesystem": "zfs"})).methods(),
            [BlockShare, Hardlink, Copy]
        );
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
    fn only_known_filesystems_name_a_preset() {
        assert_eq!(
            FilesystemPreset::of_filesystem("zfs"),
            Some(FilesystemPreset::Zfs)
        );
        assert_eq!(
            FilesystemPreset::of_filesystem("ext4"),
            Some(FilesystemPreset::Plain)
        );
        for unsure in ["nfs", "tmpfs", "unknown", "unknown (0x1234)"] {
            assert_eq!(FilesystemPreset::of_filesystem(unsure), None, "{unsure}");
        }
    }
}

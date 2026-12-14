use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::plugin::PlacementMethod;
use crate::text_enum;

/// How a storage path behaves: the Placement methods tried there, in order.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Storage {
    /// The filesystem this path is on, or Probe to check.
    ///
    /// It decides how files are put here: sharing blocks, a reflink or a hard link where it can,
    /// which take no extra space, else a copy. Probe checks the path itself, and assumes ZFS if it
    /// cannot tell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filesystem: Option<FilesystemPreset>,
}

impl Storage {
    pub fn methods(&self) -> &[PlacementMethod] {
        self.methods_with(None)
    }

    /// Config's preset wins, then what a probe found, then `zfs`.
    pub fn methods_with<'a>(
        &'a self,
        detected: Option<&'a [PlacementMethod]>,
    ) -> &'a [PlacementMethod] {
        match (self.filesystem, detected) {
            (Some(preset), _) => preset.methods(),
            (None, Some(detected)) if !detected.is_empty() => detected,
            (None, _) => FilesystemPreset::default().methods(),
        }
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
    fn a_probe_counts_only_when_config_is_silent() {
        let probed = [Hardlink, Copy];
        assert_eq!(storage(json!({})).methods_with(Some(&probed)), probed);
        assert_eq!(
            storage(json!({"filesystem": "zfs"})).methods_with(Some(&probed)),
            [BlockShare, Hardlink, Copy]
        );
        assert_eq!(
            storage(json!({})).methods_with(Some(&[])),
            [BlockShare, Hardlink, Copy]
        );
    }
}

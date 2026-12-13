//! The four folders Bowerbird writes in. Each has a fixed path, the one the image
//! declares, and one flag to move it; nothing in settings places them.

use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Folders {
    pub(crate) state: PathBuf,
    pub(crate) secrets: PathBuf,
    pub(crate) cache: PathBuf,
    pub(crate) key: PathBuf,
}

/// Each folder's flag, default and help, in [`Folders`] order.
pub(crate) const FLAGS: [(&str, &str, &str); 4] = [
    (
        "state-folder",
        "/state",
        "The database, Config, settings.yaml and the saved settings",
    ),
    (
        "secrets-folder",
        "/secrets",
        "One <name>.age file per Secret",
    ),
    ("cache-folder", "/cache", "What can be fetched again"),
    ("key-folder", "/key", "The key that opens the Secrets"),
];

impl Folders {
    /// The four as folders of `dir`, made.
    #[cfg(test)]
    pub(crate) fn under(dir: &std::path::Path) -> Self {
        let folders = Self {
            state: dir.join("state"),
            secrets: dir.join("secrets"),
            cache: dir.join("cache"),
            key: dir.join("key"),
        };
        for folder in [
            &folders.state,
            &folders.secrets,
            &folders.cache,
            &folders.key,
        ] {
            #[allow(clippy::expect_used, reason = "test setup")]
            std::fs::create_dir_all(folder).expect("a test folder");
        }
        folders
    }
}

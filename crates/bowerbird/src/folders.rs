//! The three folders Bowerbird writes in. Each has a fixed path, the one the image
//! declares, and one flag to move it; nothing in settings places them.

use std::io;
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use bowerbird_library::owner;
use rustix::fs::Access;
use rustix::io::Errno;

use crate::start::DATABASE;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Folders {
    pub(crate) config: PathBuf,
    pub(crate) cache: PathBuf,
    pub(crate) key: PathBuf,
}

/// Each folder's flag, default and help, in [`Folders`] order.
pub(crate) const FLAGS: [(&str, &str, &str); 3] = [
    (
        "config-folder",
        "/config",
        "The database, the config files and the secrets",
    ),
    ("cache-folder", "/cache", "What can be fetched again"),
    ("key-folder", "/key", "The key that opens the secrets"),
];

impl Folders {
    /// One `<name>.sealed` file per secret.
    pub(crate) fn secrets(&self) -> PathBuf {
        self.config.join("secrets")
    }

    pub(crate) fn is_new_install(&self) -> io::Result<bool> {
        Ok(!self.config.join(DATABASE).try_exists()?)
    }

    /// For a new install: the secrets folder, its owner's alone. In any other a missing one refuses
    /// the start, since its secrets are gone.
    pub(crate) fn make_secrets(&self) -> anyhow::Result<()> {
        let folder = self.secrets();
        match std::fs::DirBuilder::new().mode(0o700).create(&folder) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error)
                .with_context(|| format!("making the secrets folder {}", folder.display())),
            _ => Ok(()),
        }
    }

    /// Refuses a start that cannot work: the config folder is written at once, and so is a key
    /// folder with no key yet. The others that cannot be written are returned, to be logged.
    /// It only asks the kernel. A folder that is not there is for whoever opens it to say.
    pub(crate) fn check_writable(&self) -> anyhow::Result<Vec<String>> {
        if let Some(why) = unwritable("config", &self.config) {
            anyhow::bail!(why);
        }
        let key = unwritable("key", &self.key);
        if let Some(why) = key.filter(|_| !self.key.join(bowerbird_secrets::KEY_FILE).exists()) {
            anyhow::bail!(why);
        }
        Ok([("secrets", &self.secrets()), ("cache", &self.cache)]
            .into_iter()
            .filter_map(|(name, folder)| unwritable(name, folder))
            .collect())
    }

    /// The three as folders of `dir`, made.
    #[cfg(test)]
    pub(crate) fn under(dir: &std::path::Path) -> Self {
        let folders = Self {
            config: dir.join("config"),
            cache: dir.join("cache"),
            key: dir.join("key"),
        };
        for folder in [&folders.secrets(), &folders.cache, &folders.key] {
            #[allow(clippy::expect_used, reason = "test setup")]
            std::fs::create_dir_all(folder).expect("a test folder");
        }
        folders
    }
}

/// Why this process may not write `folder`, and what to do: its owner, or a read-only mount.
fn unwritable(name: &str, folder: &Path) -> Option<String> {
    let refused = rustix::fs::access(folder, Access::WRITE_OK | Access::EXEC_OK).err()?;
    refusal(name, folder, refused)
}

fn refusal(name: &str, folder: &Path, refused: Errno) -> Option<String> {
    let at = folder.display();
    match refused {
        Errno::ROFS => Some(format!(
            "the {name} folder {at} is mounted read-only: mount it so that it can be written"
        )),
        Errno::ACCESS | Errno::PERM => {
            let fix = if owner::is_ours(folder) {
                "chmod -R u+rwX".to_owned()
            } else {
                format!("chown -R {}", owner::runs_as())
            };
            Some(format!(
                "Bowerbird may not write the {name} folder {at}: {}. Run `{fix}` on that folder \
                 on the host",
                owner::denied(folder)
            ))
        }
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests")]
mod tests {
    use super::*;

    /// The refusal is given, since root, which CI runs as, is never refused.
    #[test]
    fn a_wrong_owner_is_told_from_a_read_only_mount() {
        let dir = tempfile::tempdir().unwrap();
        let said = |refused| refusal("config", dir.path(), refused);
        let owner = said(Errno::ACCESS).unwrap();
        assert!(owner.contains(&owner::runs_as()), "{owner}");
        let mount = said(Errno::ROFS).unwrap();
        assert!(!mount.contains(&owner::runs_as()), "{mount}");
        assert_eq!(said(Errno::NOENT), None, "whoever opens it says so");
    }

    #[test]
    fn only_a_folder_the_start_writes_stops_it() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::under(dir.path());
        assert_eq!(folders.check_writable().unwrap(), Vec::<String>::new());
        let mode = |folder: &Path, mode| {
            std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(&folders.cache, 0o555);
        // Root writes through any mode: nothing to check there.
        if unwritable("cache", &folders.cache).is_none() {
            return;
        }
        assert_eq!(folders.check_writable().unwrap().len(), 1, "cache");
        mode(&folders.key, 0o555);
        assert!(folders.check_writable().is_err(), "no key yet");
        mode(&folders.key, 0o755);
        std::fs::write(folders.key.join(bowerbird_secrets::KEY_FILE), "key").unwrap();
        mode(&folders.key, 0o555);
        assert_eq!(folders.check_writable().unwrap().len(), 1, "a key is there");
        mode(&folders.config, 0o555);
        assert!(folders.check_writable().is_err(), "config");
        for folder in [&folders.config, &folders.key, &folders.cache] {
            mode(folder, 0o755);
        }
    }
}

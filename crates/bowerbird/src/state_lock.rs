//! One Bowerbird per state folder: an exclusive lock on a file beside the database. The
//! system drops it when the process ends, however it ends.

use std::fs::{File, TryLockError};
use std::path::Path;

use anyhow::Context as _;

const FILE: &str = "bowerbird.lock";

/// Held until dropped or the process ends. std opens the file close-on-exec, so a child
/// process does not inherit the lock.
#[derive(Debug)]
pub(crate) struct StateLock(#[allow(dead_code, reason = "held for its lock")] File);

impl StateLock {
    /// Fails at once when another process holds the folder.
    pub(crate) fn take(state: &Path) -> anyhow::Result<Self> {
        std::fs::create_dir_all(state)
            .with_context(|| format!("making the state folder {}", state.display()))?;
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(state.join(FILE))
            .with_context(|| format!("opening the lock in the state folder {}", state.display()))?;
        match file.try_lock() {
            Ok(()) => Ok(Self(file)),
            Err(TryLockError::WouldBlock) => anyhow::bail!(
                "another Bowerbird is running on the state folder {}",
                state.display()
            ),
            Err(TryLockError::Error(error)) => {
                Err(error).with_context(|| format!("locking the state folder {}", state.display()))
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests")]
mod tests {
    use super::*;

    #[test]
    fn a_second_lock_on_one_folder_fails_naming_it_and_another_folder_does_not() {
        let one = tempfile::tempdir().unwrap();
        let two = tempfile::tempdir().unwrap();
        let held = StateLock::take(one.path()).unwrap();
        let error = StateLock::take(one.path()).unwrap_err().to_string();
        assert!(error.contains(&one.path().display().to_string()), "{error}");
        let beside = StateLock::take(two.path()).unwrap();
        drop(held);
        StateLock::take(one.path()).unwrap();
        drop(beside);
    }
}

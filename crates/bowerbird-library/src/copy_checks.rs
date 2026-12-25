//! What placing a file from each Media path's download folder into it makes, as the last copy
//! check found it. Kept in memory: a start checks again.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bowerbird_core::Library;
use bowerbird_core::id::MediaPathId;
use bowerbird_core::plugin::PlacedAs;

#[derive(Debug, Clone, Default)]
pub struct CopyChecks(Arc<Mutex<HashMap<MediaPathId, CopyCheck>>>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyCheck {
    pub path: PathBuf,
    pub download_folder: PathBuf,
    /// `None` when a folder could not be written.
    pub placed: Option<PlacedAs>,
}

impl CopyCheck {
    fn copies(&self) -> bool {
        self.placed == Some(PlacedAs::Copy)
    }
}

impl CopyChecks {
    fn lock(&self) -> MutexGuard<'_, HashMap<MediaPathId, CopyCheck>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether these two folders were checked for the Media path.
    pub fn has(&self, id: &MediaPathId, path: &Path, folder: &Path) -> bool {
        (self.lock().get(id))
            .is_some_and(|last| last.path == *path && last.download_folder == *folder)
    }

    pub fn set(&self, id: MediaPathId, found: CopyCheck) {
        self.lock().insert(id, found);
    }

    /// Whether there was one.
    pub fn remove(&self, id: &MediaPathId) -> bool {
        self.lock().remove(id).is_some()
    }

    /// Drops those of a Media path gone or moved. Whether any went.
    pub fn retain(&self, library: &Library) -> bool {
        let mut checks = self.lock();
        let before = checks.len();
        checks.retain(|id, check| {
            (library.media_path(id)).is_some_and(|media_path| media_path.path == check.path)
        });
        checks.len() != before
    }

    /// What a file placed from `folder` into `path` becomes, where that was checked.
    pub fn placed(&self, id: &MediaPathId, path: &Path, folder: &Path) -> Option<PlacedAs> {
        (self.lock().get(id))
            .filter(|last| last.path == *path && last.download_folder == *folder)?
            .placed
    }

    /// Whether files are copied into the Media path.
    pub fn copies(&self, id: &MediaPathId) -> bool {
        self.lock().get(id).is_some_and(CopyCheck::copies)
    }

    /// The Media paths files are copied into.
    pub fn copying(&self) -> BTreeSet<MediaPathId> {
        let checks = self.lock();
        (checks.iter())
            .filter(|(_, check)| check.copies())
            .map(|(id, _)| id.clone())
            .collect()
    }
}

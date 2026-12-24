//! Whether a Media path is loaded: the one rule for a disk that may not be mounted. The scan,
//! the Guard, an Import and the Engine all ask it.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bowerbird_core::id::MediaPathId;
use bowerbird_core::{LibraryPath, MediaPath};

/// How long an answer stands for placing, moving and deleting.
pub const STANDS: Duration = Duration::from_secs(30);

/// How long an answer stands for starting a download: a sleeping disk is not woken for it.
pub const STANDS_TO_START: Duration = Duration::from_secs(60 * 60);

/// How often a Media path that is not loaded is looked at again.
pub const LOOK_AGAIN: Duration = Duration::from_secs(10 * 60);

/// How many recorded files looking again tries.
const FEW: usize = 10;

/// Why a Media path is not loaded: its disk may not be mounted. The scan's refusal gives each
/// variant as the [`ScanRefusalCause`](crate::ScanRefusalCause) of the same name. The UI knows a Warning by these
/// words (`NOT_LOADED_REASON` in `ui/src/words.ts`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Absent {
    #[error("{} does not exist", path.display())]
    Missing { path: PathBuf },
    #[error("{} does not read: {error}", path.display())]
    Unreadable { path: PathBuf, error: String },
    #[error(
        "{} holds none of the {recorded} media file{} recorded there",
        path.display(),
        if *recorded == 1 { "" } else { "s" }
    )]
    NoneFound { path: PathBuf, recorded: usize },
}

/// Why the Media path at `path` is not loaded: loaded, its folder reads and one of the files
/// `recorded` there is on disk, or none is recorded. An Import gives the count of files its
/// source holds there, `held`: with none recorded, a folder that lists nothing is not loaded
/// either. Blocks on file I/O.
pub fn absent(path: &Path, recorded: &[LibraryPath], held: usize) -> Option<Absent> {
    let Ok(answer) = look(
        path,
        None,
        || Ok::<_, Infallible>(recorded.to_vec()),
        on_disk,
    );
    match answer {
        Err(absent) => Some(absent),
        Ok(None) if held > 0 && !lists_something(path).unwrap_or(false) => {
            Some(none_found(path, held))
        }
        Ok(_) => None,
    }
}

/// The recorded file found, `None` when none is recorded.
type Answer = Result<Option<LibraryPath>, Absent>;

/// `last`, the file found the last time, is tried first: while it is there, nothing else is
/// read.
fn look<E>(
    path: &Path,
    last: Option<&LibraryPath>,
    recorded: impl FnOnce() -> Result<Vec<LibraryPath>, E>,
    on_disk: impl Fn(&Path) -> bool,
) -> Result<Answer, E> {
    let there = |file: &LibraryPath| on_disk(&path.join(file.as_str()));
    if let Some(last) = last.filter(|last| there(last)) {
        return Ok(Ok(Some(last.clone())));
    }
    let lists_something = match lists_something(path) {
        Ok(lists_something) => lists_something,
        Err(error) => return Ok(Err(unreadable(path, &error))),
    };
    let recorded = recorded()?;
    if recorded.is_empty() {
        return Ok(Ok(None));
    }
    let count = recorded.len();
    // An empty folder holds none of them: no need to try each.
    let found = (recorded.into_iter()).find(|file| lists_something && there(file));
    Ok(match found {
        Some(found) => Ok(Some(found)),
        None => Err(none_found(path, count)),
    })
}

fn on_disk(path: &Path) -> bool {
    fs::metadata(path).is_ok()
}

/// The last look at each Media path. Every clone shares it.
#[derive(Debug, Clone, Default)]
pub struct Looks(Arc<Mutex<BTreeMap<MediaPathId, Look>>>);

#[derive(Debug, Clone)]
struct Look {
    path: PathBuf,
    at: Instant,
    /// The recorded file last found, kept while the Media path is not loaded.
    last: Option<LibraryPath>,
    absent: Option<Absent>,
}

impl Looks {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<MediaPathId, Look>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn last(&self, media_path: &MediaPath) -> Option<Look> {
        (self.lock().get(&media_path.id).cloned()).filter(|look| look.path == media_path.path)
    }

    fn keep(&self, media_path: &MediaPath, last: Option<LibraryPath>, absent: Option<Absent>) {
        let look = Look {
            path: media_path.path.clone(),
            at: Instant::now(),
            last,
            absent,
        };
        self.lock().insert(media_path.id.clone(), look);
    }

    /// Why the Media path is not loaded, by the last look while it is no older than `stands`,
    /// else by a new one. `recorded`, its live media files, is asked only when the file found
    /// last is not there. Blocks on file I/O.
    pub fn absent<E>(
        &self,
        media_path: &MediaPath,
        stands: Duration,
        recorded: impl FnOnce() -> Result<Vec<LibraryPath>, E>,
    ) -> Result<Option<Absent>, E> {
        if let Some(known) = self.known(media_path, stands) {
            return Ok(known);
        }
        let last = self.last(media_path).and_then(|look| look.last);
        let answer = look(&media_path.path, last.as_ref(), recorded, on_disk)?;
        Ok(self.answered(media_path, last, answer))
    }

    fn answered(
        &self,
        media_path: &MediaPath,
        last: Option<LibraryPath>,
        answer: Answer,
    ) -> Option<Absent> {
        let (last, absent) = match answer {
            Ok(found) => (found, None),
            Err(absent) => (last, Some(absent)),
        };
        self.keep(media_path, last, absent.clone());
        absent
    }

    /// The last look's answer while it is no older than `stands`.
    pub fn known(&self, media_path: &MediaPath, stands: Duration) -> Option<Option<Absent>> {
        let look = self.last(media_path)?;
        (look.at.elapsed() <= stands).then_some(look.absent)
    }

    /// Whether the recorded file the last look found is still there: a fresh answer, for one
    /// existence check. Blocks on file I/O.
    pub fn last_is_there(&self, media_path: &MediaPath) -> bool {
        let there = (self.last(media_path).and_then(|look| look.last))
            .filter(|last| on_disk(&media_path.path.join(last.as_str())));
        let found = there.is_some();
        if found {
            self.keep(media_path, there, None);
        }
        found
    }

    /// Looks now, whatever the last answer. Blocks on file I/O.
    pub fn look(&self, media_path: &MediaPath, recorded: Vec<LibraryPath>) -> Option<Absent> {
        let last = self.last(media_path).and_then(|look| look.last);
        let recorded = || Ok::<_, Infallible>(recorded);
        let Ok(answer) = look(&media_path.path, last.as_ref(), recorded, on_disk);
        self.answered(media_path, last, answer)
    }

    /// Something else found the Media path not loaded: a fresh answer.
    pub fn not_loaded(&self, media_path: &MediaPath, absent: Absent) {
        let last = self.last(media_path).and_then(|look| look.last);
        self.keep(media_path, last, Some(absent));
    }

    /// Whether what the last look found is there now: one existence check, or one folder read
    /// while nothing is recorded. Blocks on file I/O.
    pub fn still_loaded(&self, media_path: &MediaPath) -> bool {
        let Some(look) = self.last(media_path) else {
            return false;
        };
        let there = look.absent.is_none()
            && match &look.last {
                Some(last) => on_disk(&media_path.path.join(last.as_str())),
                None => fs::read_dir(&media_path.path).is_ok(),
            };
        if there {
            self.keep(media_path, look.last, None);
        }
        there
    }

    /// Looks again at a Media path that was not loaded, trying a few of the files `recorded`
    /// there. `None` for one with nothing recorded that lists nothing, as an Import finds an
    /// unmounted one: it says neither. Blocks on file I/O.
    pub fn look_again(
        &self,
        media_path: &MediaPath,
        recorded: &[LibraryPath],
    ) -> Option<Option<Absent>> {
        let path = &media_path.path;
        if recorded.is_empty() && matches!(lists_something(path), Ok(false)) {
            return None;
        }
        let last = self.last(media_path).and_then(|look| look.last);
        let apart = recorded.len().div_ceil(FEW).max(1);
        let few = recorded.iter().step_by(apart).cloned().collect();
        let Ok(mut answer) = look(path, last.as_ref(), || Ok::<_, Infallible>(few), on_disk);
        if let Err(Absent::NoneFound { recorded: said, .. }) = &mut answer {
            *said = recorded.len();
        }
        Some(self.answered(media_path, last, answer))
    }

    /// A scan of the Media path succeeded, and found the recorded file `found`: a fresh answer.
    pub(crate) fn scanned(&self, media_path: &MediaPath, found: Option<LibraryPath>) {
        match found {
            Some(found) => self.keep(media_path, Some(found), None),
            None => {
                self.lock().remove(&media_path.id);
            }
        }
    }

    /// The Media paths the last look found not loaded, and why.
    pub fn all_absent(&self) -> Vec<(MediaPathId, Absent)> {
        (self.lock().iter())
            .filter_map(|(id, look)| Some((id.clone(), look.absent.clone()?)))
            .collect()
    }

    /// Makes every look `by` older.
    #[cfg(feature = "testing")]
    pub fn age(&self, by: Duration) {
        for look in self.lock().values_mut() {
            look.at = look.at.checked_sub(by).unwrap_or(look.at);
        }
    }
}

/// Stops at the first entry [`entries`] would list: not hidden, and its metadata reads.
fn lists_something(path: &Path) -> io::Result<bool> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if !entry.file_name().as_encoded_bytes().starts_with(b".")
            && fs::metadata(entry.path()).is_ok()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn unreadable(path: &Path, error: &io::Error) -> Absent {
    match error.kind() {
        io::ErrorKind::NotFound => Absent::Missing {
            path: path.to_owned(),
        },
        _ => Absent::Unreadable {
            path: path.to_owned(),
            error: error.to_string(),
        },
    }
}

pub(crate) fn none_found(path: &Path, recorded: usize) -> Absent {
    Absent::NoneFound {
        path: path.to_owned(),
        recorded,
    }
}

#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "tests set up and remove their own files"
)]
mod tests {
    use std::cell::Cell;
    use std::os::unix::fs::symlink;

    use super::*;

    fn files(names: &[&str]) -> Vec<LibraryPath> {
        names.iter().map(|name| LibraryPath::new(*name)).collect()
    }

    #[test]
    fn a_media_path_is_loaded_while_one_recorded_file_is_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let recorded = files(&["Alien (1979)/a.mkv", "Heat (1995)/b.mkv"]);

        let missing = absent(&root.join("films"), &[], 0);
        assert!(matches!(missing, Some(Absent::Missing { .. })), "no folder");
        assert_eq!(absent(root, &[], 0), None, "nothing recorded");

        fs::write(root.join(".zfs"), b"").unwrap();
        symlink(root.join("gone"), root.join("Dune (2021)")).unwrap();
        let none = Some(none_found(root, 2));
        assert_eq!(
            absent(root, &recorded, 0),
            none,
            "nothing but a hidden name"
        );
        assert_eq!(absent(root, &[], 2), none, "an Import's files");

        fs::write(root.join("stray.txt"), b"").unwrap();
        assert_eq!(absent(root, &recorded, 0), none, "a stray entry");
        assert_eq!(absent(root, &[], 2), None, "nothing recorded beside a file");

        fs::create_dir(root.join("Heat (1995)")).unwrap();
        fs::write(root.join("Heat (1995)/b.mkv"), b"").unwrap();
        assert_eq!(absent(root, &recorded, 0), None, "one of two");
    }

    #[test]
    fn a_healthy_media_path_costs_one_existence_check() {
        let dir = tempfile::tempdir().unwrap();
        let last = LibraryPath::new("a.mkv");
        let checks = Cell::new(0);
        let there = |_: &Path| {
            checks.set(checks.get() + 1);
            true
        };
        let not_asked = || -> Result<Vec<LibraryPath>, &str> { Err("the store was read") };
        let found = look(dir.path(), Some(&last), not_asked, there).unwrap();
        assert_eq!((found, checks.get()), (Ok(Some(last)), 1));
    }
}

//! The one rule for a Media path that may not be mounted, which the scan, the Guard and title
//! removal all ask.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::library_scan::{Entry, ReadCount, entries};

/// Why a Media path's folder may be a drive not mounted. The scan's refusal gives each variant
/// as the [`ScanRefusalCause`](crate::ScanRefusalCause) of the same name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Absent {
    #[error("{} does not exist", path.display())]
    Missing { path: PathBuf },
    #[error("{} does not read: {error}", path.display())]
    Unreadable { path: PathBuf, error: String },
    #[error(
        "{} is empty but {recorded} media file{} recorded there",
        path.display(),
        if *recorded == 1 { " is" } else { "s are" }
    )]
    Empty { path: PathBuf, recorded: usize },
}

/// Why the Media path is absent. `recorded` counts its live media files and is asked only when
/// the folder lists nothing, so a mounted Media path costs one entry read. Blocks on file I/O.
pub fn absent<E>(
    path: &Path,
    recorded: impl FnOnce() -> Result<usize, E>,
) -> Result<Option<Absent>, E> {
    Ok(match lists_something(path) {
        Err(error) => Some(unreadable(path, &error)),
        Ok(true) => None,
        Ok(false) => empty(path, recorded()?),
    })
}

/// The Media path's top folder as the scan's walk reads it, unless it is absent.
pub(crate) fn top(path: &Path, recorded: usize, reads: &ReadCount) -> Result<Vec<Entry>, Absent> {
    let top = entries(path, path, reads).map_err(|error| unreadable(path, &error))?;
    if top.is_empty()
        && let Some(absent) = empty(path, recorded)
    {
        return Err(absent);
    }
    Ok(top)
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

fn unreadable(path: &Path, error: &io::Error) -> Absent {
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

fn empty(path: &Path, recorded: usize) -> Option<Absent> {
    (recorded > 0).then(|| Absent::Empty {
        path: path.to_owned(),
        recorded,
    })
}

#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "tests set up and remove their own files"
)]
mod tests {
    use std::convert::Infallible;
    use std::os::unix::fs::symlink;

    use super::*;

    fn with(path: &Path, recorded: usize) -> Option<Absent> {
        let absent = absent(path, || Ok::<_, Infallible>(recorded)).unwrap();
        let top = top(path, recorded, &ReadCount::default()).err();
        assert_eq!(absent, top, "the Guard and the scan agree");
        absent
    }

    #[test]
    fn missing_or_empty_with_files_recorded_is_absent() {
        let dir = tempfile::tempdir().unwrap();
        let missing = with(&dir.path().join("films"), 0).unwrap();
        assert!(matches!(missing, Absent::Missing { .. }), "{missing}");

        assert_eq!(with(dir.path(), 0), None, "a new Media path");
        fs::write(dir.path().join(".zfs"), b"").unwrap();
        symlink(dir.path().join("gone"), dir.path().join("Dune (2021)")).unwrap();
        let empty = with(dir.path(), 3).unwrap();
        assert!(
            empty.to_string().contains("empty but 3 media files are"),
            "{empty}"
        );
        let one = with(dir.path(), 1).unwrap();
        assert!(one.to_string().contains("1 media file is"), "{one}");

        fs::write(dir.path().join("a.mkv"), b"").unwrap();
        assert_eq!(with(dir.path(), 3), None);
    }
}

//! The table `placing`: a placement's placing file in the Library, recorded before it is
//! written so that one left behind can be removed. See docs/architecture/file-safety.md.

use std::ffi::OsStr;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use bowerbird_core::confined;
use bowerbird_core::id::{JobId, MediaPathId};
use bowerbird_core::plugin::is_placing_name;
use bowerbird_core::store::StoreError;
use bowerbird_library::{FileAt, Files, in_flight};
use rusqlite::Connection;

/// Removes `temp` if its name is `job`'s placing file: false when nothing is there. A folder, or a
/// name not of that shape, is refused and left.
pub(crate) fn remove(job: &JobId, temp: &Path) -> io::Result<bool> {
    let refused = |why: &str| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} {why}; left in place", temp.display()),
        )
    };
    let (Some(folder), Some(name)) = (temp.parent(), temp.file_name()) else {
        return Err(refused("has no folder"));
    };
    if !is_placing_name(name, job) {
        return Err(refused("is not a placing file of its job"));
    }
    match std::fs::symlink_metadata(temp) {
        Ok(metadata) if metadata.is_dir() => Err(refused("is a folder")),
        Ok(_) => confined::remove_file(folder, temp).map(|()| true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Whether `temp`, `job`'s placing file, belongs to a placement in flight.
pub(crate) fn in_use(
    connection: &Connection,
    files: &Files,
    media_path_id: &MediaPathId,
    job: &JobId,
    temp: &Path,
) -> Result<bool, StoreError> {
    let destinations = in_flight::paths(connection, media_path_id)?;
    Ok(destinations.into_iter().any(|path| {
        let media_path_id = media_path_id.clone();
        let placing = Files::placing_name(
            job,
            &FileAt {
                media_path_id,
                path,
            },
        );
        placing.and_then(|at| files.named(&at)).as_deref() == Some(temp)
    }))
}

/// `job` names the placing file.
pub(crate) fn record(connection: &Connection, job: &JobId, temp: &Path) -> Result<(), StoreError> {
    connection.execute(
        "INSERT OR REPLACE INTO placing (path, job_id) VALUES (?1, ?2)",
        (temp.as_os_str().as_bytes(), job),
    )?;
    Ok(())
}

pub(crate) fn forget(connection: &Connection, temp: &Path) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM placing WHERE path = ?1",
        [temp.as_os_str().as_bytes()],
    )?;
    Ok(())
}

pub(crate) fn all(connection: &Connection) -> Result<Vec<(JobId, PathBuf)>, StoreError> {
    let mut statement = connection.prepare("SELECT job_id, path FROM placing ORDER BY path")?;
    let rows = statement.query_map([], |row| {
        let path: Vec<u8> = row.get(1)?;
        Ok((
            row.get::<_, JobId>(0)?,
            PathBuf::from(OsStr::from_bytes(&path)),
        ))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

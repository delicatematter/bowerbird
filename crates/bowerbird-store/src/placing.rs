//! The table `placing`: a placement's placing file in the Library, recorded before it is
//! written so a restart can remove what a crash left. See docs/architecture/file-safety.md.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use bowerbird_core::id::JobId;
use rusqlite::Connection;

use crate::StoreError;

/// `job` names the placing file: a Job's id, or a fresh one for `place_file`.
pub fn record(connection: &Connection, job: &JobId, temp: &Path) -> Result<(), StoreError> {
    connection.execute(
        "INSERT OR REPLACE INTO placing (path, job_id) VALUES (?1, ?2)",
        (temp.as_os_str().as_bytes(), job),
    )?;
    Ok(())
}

pub fn forget(connection: &Connection, temp: &Path) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM placing WHERE path = ?1",
        [temp.as_os_str().as_bytes()],
    )?;
    Ok(())
}

pub fn all(connection: &Connection) -> Result<Vec<(JobId, PathBuf)>, StoreError> {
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

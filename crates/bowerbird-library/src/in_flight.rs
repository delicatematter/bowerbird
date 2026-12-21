//! Table `in_flight`: destinations a Job or a move's Task has named and not yet recorded. Stored, not in
//! memory, so a scan after a crash leaves them to the Job too (#1285). See
//! docs/architecture/library.md.

use std::collections::HashSet;

use bowerbird_core::LibraryPath;
use bowerbird_core::id::MediaPathId;
use bowerbird_core::store::StoreError;
use rusqlite::{Connection, OptionalExtension};

/// Before anything is placed at `path`. `owner` is the Job's or Task's id.
pub fn record(
    connection: &Connection,
    owner: &str,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<(), StoreError> {
    connection.execute(
        "INSERT OR REPLACE INTO in_flight (media_path_id, path, job_id) VALUES (?1, ?2, ?3)",
        (media_path_id.as_str(), path.as_str(), owner),
    )?;
    Ok(())
}

/// Whether `owner` named `path` before and has not moved on since: a run of it a restart
/// cut short.
pub fn named_by(
    connection: &Connection,
    owner: &str,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<bool, StoreError> {
    Ok(connection
        .query_row(
            "SELECT 1 FROM in_flight WHERE media_path_id = ?1 AND path = ?2 AND job_id = ?3",
            (media_path_id.as_str(), path.as_str(), owner),
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// In the transaction of `owner`'s next transition: it placed, or will not.
pub fn forget(connection: &Connection, owner: &str) -> Result<(), StoreError> {
    connection.execute("DELETE FROM in_flight WHERE job_id = ?1", [owner])?;
    Ok(())
}

/// Asked under the store's lock, where a placement's record is written and a scan's
/// adoption decided.
pub(crate) fn paths(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<HashSet<LibraryPath>, StoreError> {
    let mut statement =
        connection.prepare("SELECT path FROM in_flight WHERE media_path_id = ?1")?;
    let rows = statement.query_map([media_path_id.as_str()], |row| {
        row.get::<_, String>(0).map(LibraryPath::new)
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Whether `path` is in flight; asked under the store's lock, like [`paths`].
pub(crate) fn contains(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<bool, StoreError> {
    Ok(connection
        .query_row(
            "SELECT 1 FROM in_flight WHERE media_path_id = ?1 AND path = ?2",
            (media_path_id.as_str(), path.as_str()),
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

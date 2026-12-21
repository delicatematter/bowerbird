//! A folder added again as a Media path under a new id takes over what the removed one
//! recorded there (#1855), so its files are never a second video of their own Titles and a
//! Title placed on it stays placed (#1926).

use bowerbird_core::Library;
use bowerbird_core::id::MediaPathId;
use bowerbird_core::store::StoreError;
use bowerbird_wants::want;
use rusqlite::Connection;

use crate::{gauges, media_file};

/// One take-over that moved something.
#[derive(Debug)]
pub(crate) struct TakenOver {
    pub from: MediaPathId,
    pub to: MediaPathId,
    pub rows: usize,
}

/// Gives each configured Media path the media files, ignores and Titles' picks of every Media
/// path no longer in `library` whose last scan was of the same folder, and drops that Media path's
/// unmatched list and last scan. A row the new Media path already has at that path stays
/// behind. Run it in a transaction.
pub(crate) fn take_over(
    connection: &Connection,
    library: &Library,
) -> Result<Vec<TakenOver>, StoreError> {
    let mut taken = Vec::new();
    for (old, scanned) in gauges::all(connection)? {
        if library.media_path(&old).is_some() {
            continue;
        }
        let Some(new) = library.media_paths.iter().find(|m| m.path == scanned.path) else {
            continue;
        };
        let mut rows = media_file::move_media_path(connection, &old, &new.id)?;
        rows += connection.execute(
            "UPDATE OR IGNORE library_ignored SET media_path_id = ?2 WHERE media_path_id = ?1",
            (old.as_str(), new.id.as_str()),
        )?;
        rows += want::move_picked_media_path(connection, &old, &new.id)?;
        for table in ["library_unmatched", "library_last_scan"] {
            connection.execute(
                &format!("DELETE FROM {table} WHERE media_path_id = ?1"),
                [old.as_str()],
            )?;
        }
        if rows > 0 {
            taken.push(TakenOver {
                from: old,
                to: new.id.clone(),
                rows,
            });
        }
    }
    Ok(taken)
}

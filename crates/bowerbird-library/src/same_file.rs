//! A video found on disk that is a file a Title holds already, by device and inode: a hard link
//! of it in another folder, such as a download still seeding. It waits on nobody.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

use bowerbird_core::id::MediaPathId;
use bowerbird_core::store::{Store, StoreError};
use bowerbird_core::{ErrorKind, Library, LibraryPath, OperationError};
use rusqlite::Connection;

use crate::gauges;

/// A file by its Media path and its path there.
pub(crate) type At = (MediaPathId, LibraryPath);

/// Those of `files` that are a held file at another place, each with that place. A place in
/// `library` wins over one in a removed Media path.
pub(crate) async fn held_elsewhere(
    store: &Store,
    library: &Library,
    files: Vec<At>,
) -> Result<HashMap<At, At>, OperationError> {
    let removed = store.call(|connection| gauges::all(connection)).await?;
    let mut folders: BTreeMap<MediaPathId, PathBuf> = (removed.into_iter())
        .map(|(id, scanned)| (id, scanned.path))
        .collect();
    folders.extend((library.media_paths.iter()).map(|m| (m.id.clone(), m.path.clone())));
    let (files, folders) = blocking(move || (inodes(&folders, files), folders)).await?;
    if files.is_empty() {
        return Ok(HashMap::new());
    }
    let sizes: HashSet<u64> = files.iter().map(|(_, inode)| inode.bytes).collect();
    let mut held = (store.call(move |connection| held_of_sizes(connection, &sizes))).await?;
    held.sort_by_key(|(id, _)| library.media_path(id).is_some());
    blocking(move || {
        let held: HashMap<Inode, At> = (inodes(&folders, held).into_iter())
            .map(|(at, inode)| (inode, at))
            .collect();
        (files.into_iter())
            .filter_map(|(at, inode)| {
                let place = held.get(&inode).filter(|place| **place != at)?;
                Some((at, place.clone()))
            })
            .collect()
    })
    .await
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, OperationError> {
    (tokio::task::spawn_blocking(work).await)
        .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))
}

#[derive(PartialEq, Eq, Hash)]
struct Inode {
    device: u64,
    inode: u64,
    bytes: u64,
}

fn inodes(folders: &BTreeMap<MediaPathId, PathBuf>, files: Vec<At>) -> Vec<(At, Inode)> {
    (files.into_iter())
        .filter_map(|at| {
            let found = fs::metadata(folders.get(&at.0)?.join(at.1.as_str())).ok()?;
            let inode = Inode {
                device: found.dev(),
                inode: found.ino(),
                bytes: found.len(),
            };
            found.is_file().then_some((at, inode))
        })
        .collect()
}

/// The live files of Titles not removed, recorded at one of `sizes`.
fn held_of_sizes(connection: &Connection, sizes: &HashSet<u64>) -> Result<Vec<At>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT media_file.media_path_id, media_file.path
         FROM media_file JOIN part ON part.id = media_file.part_id
             JOIN title ON title.id = part.title_id
         WHERE json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(media_file.body, '$.gone_at') IS NULL
             AND json_extract(media_file.body, '$.bytes') IN (SELECT value FROM json_each(?1))
             AND json_extract(title.body, '$.removed_at') IS NULL",
    )?;
    let held = statement.query_map([serde_json::to_string(sizes)?], |row| {
        Ok((
            MediaPathId::new(row.get::<_, String>(0)?),
            LibraryPath::new(row.get::<_, String>(1)?),
        ))
    })?;
    Ok(held.collect::<Result<_, _>>()?)
}

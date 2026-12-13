//! The Guard: the one way a file under a Media path is deleted or overwritten. The table of
//! every path that can is docs/architecture/file-safety.md.
#![allow(
    clippy::disallowed_methods,
    reason = "the one place that deletes a Library file"
)]

use std::fmt;
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

use bowerbird_core::Library;
use bowerbird_core::id::{MediaFileId, MediaPathId, PartId, TitleId};
use bowerbird_store::{StoreError, record};
use rusqlite::{Connection, OptionalExtension};

use crate::media_file::{LibraryPath, MediaFile};

/// What the Guard decided about deleting one media file's file.
#[derive(Debug)]
pub enum Clearance {
    /// Delete it with [`delete`] once the change that retires its row has committed.
    Delete(Cleared),
    /// Nothing to delete: no file there, or it is still the file of a live row of the
    /// same Title (a multi-episode file, or the new file under another spelling).
    Keep,
    /// Not provably this Part's file. The Part needs help; the file stays.
    Refused(String),
}

/// A file the Guard cleared for deletion, as it was when checked.
#[derive(Debug)]
pub struct Cleared {
    /// Resolved: no symlink in its folders.
    path: PathBuf,
    media_path: PathBuf,
    identity: Identity,
}

impl Cleared {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// What is at a Library path a placement means to put a file at. A placement never
/// replaces a file: it retires the Parts' own first.
#[derive(Debug)]
pub enum Overwrite {
    /// Nothing there.
    Free,
    /// A copy of the source: this placement's own, left by a run a restart cut short.
    /// Nothing is left to place.
    AlreadyPlaced {
        bytes: u64,
    },
    /// The Parts' own file under the same name: delete it with [`delete`] once the new file
    /// is written, then place.
    Retire(Cleared),
    Refused(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Identity {
    dev: u64,
    ino: u64,
}

impl From<&Metadata> for Identity {
    fn from(metadata: &Metadata) -> Self {
        Self {
            dev: metadata.dev(),
            ino: metadata.ino(),
        }
    }
}

/// Checks, in the caller's transaction and before it marks the row, that the live row
/// `file_id` of `part_id` may have its file deleted: inside its Media path once symlinks and `..`
/// are resolved, a regular file, and not the file of a live row of another Title under any
/// Media path or spelling. `going` are the rows this change retires with it.
pub fn clear(
    connection: &Connection,
    library: &Library,
    file_id: &MediaFileId,
    part_id: &PartId,
    going: &[MediaFileId],
) -> Result<Clearance, StoreError> {
    let row = connection
        .query_row(
            "SELECT media_file.body, part.title_id
             FROM media_file JOIN part ON part.id = media_file.part_id
             WHERE media_file.id = ?1 AND json_extract(media_file.body, '$.replaced_by') IS NULL
                 AND json_extract(media_file.body, '$.gone_at') IS NULL",
            [file_id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, TitleId>(1)?)),
        )
        .optional()?;
    let Some((body, title_id)) = row else {
        return Ok(Clearance::Refused(format!(
            "{file_id} is not a live media file"
        )));
    };
    let MediaFile {
        part_id: owner,
        media_path_id,
        path,
        ..
    } = record::decode("media_file", file_id.as_str(), &body)?;
    if owner != *part_id {
        return Ok(Clearance::Refused(format!(
            "{path} is not a file of {part_id}"
        )));
    }
    let located = match locate(library, &media_path_id, &path) {
        Ok(located) => located,
        Err(reason) => return Ok(Clearance::Refused(reason)),
    };
    let metadata = match fs::symlink_metadata(&located.path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Clearance::Keep),
        Err(error) => return Ok(Clearance::Refused(format!("{path}: {error}"))),
    };
    if let Some(reason) = not_a_file(&path, &metadata) {
        return Ok(Clearance::Refused(reason));
    }
    let identity = Identity::from(&metadata);
    let mut excluded = going.to_vec();
    excluded.push(file_id.clone());
    let mut shared = false;
    for (other_title, other) in same_file(connection, library, &path, identity, &excluded)? {
        if other_title != title_id {
            return Ok(Clearance::Refused(format!(
                "{path} is also {other}, a file of another Title"
            )));
        }
        shared = true;
    }
    if shared {
        return Ok(Clearance::Keep);
    }
    Ok(Clearance::Delete(Cleared {
        path: located.path,
        media_path: located.media_path,
        identity,
    }))
}

/// Deletes a cleared file, if it is still the one cleared and still inside its Media path.
/// `Ok(false)` when it is already gone.
pub fn delete(cleared: &Cleared) -> io::Result<bool> {
    let changed = || {
        io::Error::other(format!(
            "{} changed since it was checked; left in place",
            cleared.path.display()
        ))
    };
    let parent = cleared.path.parent().ok_or_else(changed)?;
    match fs::canonicalize(parent) {
        Ok(now) if now == parent && now.starts_with(&cleared.media_path) => {}
        Ok(_) => return Err(changed()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    }
    let metadata = match fs::symlink_metadata(&cleared.path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    if !metadata.is_file() || Identity::from(&metadata) != cleared.identity {
        return Err(changed());
    }
    fs::remove_file(&cleared.path)?;
    Ok(true)
}

/// What placing `source` at `path` in the Media path finds there. Only the Parts' own file may
/// be retired; a copy of `source` itself is a placement a restart cut short.
pub fn overwrite(
    connection: &Connection,
    library: &Library,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
    title_id: &TitleId,
    parts: &[PartId],
    source: &Path,
) -> Result<Overwrite, StoreError> {
    let located = match locate(library, media_path_id, path) {
        Ok(located) => located,
        Err(reason) => return Ok(Overwrite::Refused(reason)),
    };
    let metadata = match fs::symlink_metadata(&located.path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Overwrite::Free),
        Err(error) => return Ok(Overwrite::Refused(format!("{path}: {error}"))),
    };
    if let Some(reason) = not_a_file(path, &metadata) {
        return Ok(Overwrite::Refused(reason));
    }
    let identity = Identity::from(&metadata);
    let holders = same_file(connection, library, path, identity, &[])?;
    for (holder_title, holder) in &holders {
        if holder_title != title_id || !parts.contains(&holder.part_id) {
            return Ok(Overwrite::Refused(format!(
                "{path} is already in the Library as {holder}, which this placement does \
                 not replace; move it, then retry"
            )));
        }
    }
    if is_copy_of(source, &located.path, &metadata) {
        return Ok(Overwrite::AlreadyPlaced {
            bytes: metadata.len(),
        });
    }
    if !holders.is_empty() {
        return Ok(Overwrite::Retire(Cleared {
            path: located.path,
            media_path: located.media_path,
            identity,
        }));
    }
    Ok(Overwrite::Refused(format!(
        "{path} is already in the Library and is not this Title's file; move it, then retry"
    )))
}

/// Why the files of a Download must not be deleted with it, if they must not: one lies in
/// a Media path once symlinks are resolved, so it may be, or become, a Library file.
pub fn inside_library<'a>(
    library: &Library,
    files: impl IntoIterator<Item = &'a Path>,
) -> Option<String> {
    let media_paths: Vec<(&MediaPathId, PathBuf)> = library
        .media_paths
        .iter()
        .filter_map(|(id, media_path)| Some((id, fs::canonicalize(&media_path.path).ok()?)))
        .collect();
    for file in files {
        let resolved = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
        if let Some((id, _)) = media_paths
            .iter()
            .find(|(_, media_path)| resolved.starts_with(media_path))
        {
            return Some(format!(
                "{} is inside Media path {id}: the download client saves into the Library",
                file.display()
            ));
        }
    }
    None
}

struct Located {
    /// Its folders resolved.
    path: PathBuf,
    media_path: PathBuf,
}

/// Where a Library path is on disk, if it stays inside its Media path. Folders that do not
/// exist yet are fine: they cannot be symlinks.
fn locate(
    library: &Library,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<Located, String> {
    let Some(media_path) = library.media_path(media_path_id) else {
        return Err(format!(
            "{path}: its Media path {media_path_id} is not in config"
        ));
    };
    let relative = Path::new(path.as_str());
    let normal = relative
        .components()
        .all(|component| matches!(component, Component::Normal(_)));
    let Some(name) = relative.file_name().filter(|_| normal) else {
        return Err(format!("{path} is not a plain path inside a Media path"));
    };
    let media_path_dir = fs::canonicalize(&media_path.path).map_err(|error| {
        format!(
            "Media path {media_path_id} at {}: {error}",
            media_path.path.display()
        )
    })?;
    let joined = media_path.path.join(relative);
    let mut parent = joined.parent().unwrap_or(&media_path.path).to_path_buf();
    let mut missing = Vec::new();
    let resolved = loop {
        match fs::canonicalize(&parent) {
            Ok(resolved) => break resolved,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let Some(folder) = parent.file_name() else {
                    return Err(format!("{path}: {error}"));
                };
                missing.push(folder.to_owned());
                if !parent.pop() {
                    return Err(format!("{path}: {error}"));
                }
            }
            Err(error) => return Err(format!("{path}: {error}")),
        }
    };
    if !resolved.starts_with(&media_path_dir) {
        return Err(format!(
            "{path} leads out of Media path {media_path_id} to {}",
            resolved.display()
        ));
    }
    let mut located = resolved;
    for folder in missing.iter().rev() {
        located.push(folder);
    }
    located.push(name);
    Ok(Located {
        path: located,
        media_path: media_path_dir,
    })
}

fn not_a_file(path: &LibraryPath, metadata: &Metadata) -> Option<String> {
    let kind = metadata.file_type();
    if kind.is_symlink() {
        Some(format!(
            "{path} is a symlink; only a file itself is replaced"
        ))
    } else if kind.is_dir() {
        Some(format!("{path} is a folder"))
    } else if !kind.is_file() {
        Some(format!("{path} is not a regular file"))
    } else {
        None
    }
}

/// A live row other than `excluded`, of any Media path, whose file is the one at `identity`:
/// by inode, so another spelling on a case-insensitive filesystem, a Media path inside another
/// or a symlinked folder still counts. Only rows with the same file name, ignoring ASCII
/// case, are looked at.
fn same_file(
    connection: &Connection,
    library: &Library,
    path: &LibraryPath,
    identity: Identity,
    excluded: &[MediaFileId],
) -> Result<Vec<(TitleId, Holder)>, StoreError> {
    let name = path.as_str().rsplit('/').next().unwrap_or(path.as_str());
    let mut statement = connection.prepare(
        "SELECT media_file.id, media_file.part_id, media_path_id, path, part.title_id
         FROM media_file JOIN part ON part.id = media_file.part_id
         WHERE lower(substr(path, -length(?1))) = lower(?1)
             AND (length(path) = length(?1) OR substr(path, -length(?1) - 1, 1) = '/')
             AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(media_file.body, '$.gone_at') IS NULL",
    )?;
    let rows = statement.query_map([name], |row| {
        Ok((
            row.get::<_, MediaFileId>(0)?,
            row.get::<_, PartId>(1)?,
            MediaPathId::new(row.get::<_, String>(2)?),
            LibraryPath::new(row.get::<_, String>(3)?),
            row.get::<_, TitleId>(4)?,
        ))
    })?;
    let mut found = Vec::new();
    for row in rows {
        let (id, part_id, media_path_id, other, title_id) = row?;
        if excluded.contains(&id) {
            continue;
        }
        let Some(media_path) = library.media_path(&media_path_id) else {
            continue;
        };
        let Ok(metadata) = fs::metadata(media_path.path.join(other.as_str())) else {
            continue;
        };
        if Identity::from(&metadata) == identity {
            found.push((
                title_id,
                Holder {
                    part_id,
                    media_path_id,
                    path: other,
                },
            ));
        }
    }
    Ok(found)
}

struct Holder {
    part_id: PartId,
    media_path_id: MediaPathId,
    path: LibraryPath,
}

impl fmt::Display for Holder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} in Media path {}", self.path, self.media_path_id)
    }
}

/// The same file, or the same size with the same first and last bytes: a placement of
/// `source` cut short after its rename. A hash of every byte would cost a read of the
/// whole film for a case a restart rarely leaves.
fn is_copy_of(source: &Path, there: &Path, metadata: &Metadata) -> bool {
    const SPAN: u64 = 1 << 20;
    let Ok(source_metadata) = fs::metadata(source) else {
        return false;
    };
    if Identity::from(&source_metadata) == Identity::from(metadata) {
        return true;
    }
    if source_metadata.len() != metadata.len() {
        return false;
    }
    let read = |path: &Path, from: u64| -> io::Result<Vec<u8>> {
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(from))?;
        let mut bytes = Vec::new();
        file.take(SPAN).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    [0, metadata.len().saturating_sub(SPAN)]
        .iter()
        .all(|&from| match (read(source, from), read(there, from)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        })
}

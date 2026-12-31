//! The Guard: the one way a file under a Media path is deleted or overwritten. The table of
//! every path that can is docs/architecture/file-safety.md.
#![allow(
    clippy::disallowed_methods,
    reason = "the one place that deletes a library file"
)]

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

use bowerbird_core::id::{MediaFileId, MediaPathId, PartId, TitleId};
use bowerbird_core::store::{StoreError, record};
use bowerbird_core::{Library, LibraryPath, NO_SAFE_MOVE, no_safe_rename};
use rusqlite::{Connection, OptionalExtension};

use crate::absent::{self, Looks};
use crate::library_config::LibraryConfig;
use crate::media_file::{self, MediaFile, NewMediaFile};

/// The Library as the disk is now, and the Media paths nothing may be written to or deleted
/// from: one overlapping another or one of Bowerbird's own folders (BEHAVIORS.md 8.10), and one that is
/// [`Absent`](crate::Absent), so not loaded (8.4). [`Cleared`] comes only from [`clear`] and
/// [`overwrite`], which take one; placing asks [`Guard::refused`] first.
#[derive(Debug, Clone)]
pub struct Guard {
    library: Library,
    overlaps: BTreeMap<MediaPathId, String>,
    absent: BTreeMap<MediaPathId, String>,
    looks: Looks,
}

impl Guard {
    /// Asks whether each Media path is loaded; an answer stands for [`absent::STANDS`]. Blocks
    /// on file I/O.
    pub fn new(
        connection: &Connection,
        library: Library,
        library_config: &LibraryConfig,
    ) -> Result<Self, StoreError> {
        let overlaps = library_config.own_folders().overlaps(&library);
        let looks = library_config.looks().clone();
        let mut absent = BTreeMap::new();
        for media_path in &library.media_paths {
            let id = &media_path.id;
            if overlaps.contains_key(id) {
                continue;
            }
            let recorded = || media_file::live_paths(connection, id);
            if let Some(why) = looks.absent(media_path, absent::STANDS, recorded)? {
                absent.insert(id.clone(), format!("Media path {id}: {why}"));
            }
        }
        Ok(Self {
            library,
            overlaps,
            absent,
            looks,
        })
    }

    /// Whether the file may be on disk: one in a Media path not loaded may.
    pub fn there(&self, file: &MediaFile) -> bool {
        let Some(media_path) = self.library.media_path(&file.media_path_id) else {
            return false;
        };
        let at = media_path.path.join(file.path.as_str());
        self.absent.contains_key(&file.media_path_id)
            || !fs::symlink_metadata(at).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
    }

    /// The file `path` names as it is now; none when it is not there. Blocks on file I/O.
    fn version_at(&self, media_path_id: &MediaPathId, path: &LibraryPath) -> Option<Version> {
        let media_path = self.library.media_path(media_path_id)?;
        let metadata = fs::symlink_metadata(media_path.path.join(path.as_str())).ok()?;
        Some(Version::from(&metadata))
    }

    /// Whether `old` is on disk, and not as another name of a file in `new`.
    pub fn there_beside(&self, old: &MediaFile, new: &[NewMediaFile]) -> bool {
        self.version_at(&old.media_path_id, &old.path)
            .is_some_and(|old| {
                !new.iter()
                    .filter_map(|new| self.version_at(&new.media_path_id, &new.path))
                    .any(|new| new.identity == old.identity)
            })
    }

    /// Whether the Media path is loaded now, whatever the last answer was: asked right before a
    /// file takes its name there. Blocks on file I/O.
    pub fn still_loaded(&self, media_path_id: &MediaPathId) -> bool {
        (self.library.media_path(media_path_id))
            .is_some_and(|media_path| self.looks.still_loaded(media_path))
    }

    /// Why nothing may be written to or deleted from the Media path, if so.
    pub fn refused(&self, media_path_id: &MediaPathId) -> Option<&str> {
        self.overlaps
            .get(media_path_id)
            .or_else(|| self.absent.get(media_path_id))
            .map(String::as_str)
    }

    /// Why the Media path is [`Absent`](crate::Absent), if it is.
    pub fn absent(&self, media_path_id: &MediaPathId) -> Option<&str> {
        self.absent.get(media_path_id).map(String::as_str)
    }
}

/// What the Guard decided about deleting one media file's file.
#[derive(Debug)]
pub enum Clearance {
    /// Delete it with [`delete`] once the change that retires its row has committed.
    Delete(Cleared),
    /// Nothing to delete: no file there, or it is still the file of a live row of the
    /// same Title (a multi-episode file, or the new file under another spelling).
    Keep,
    /// Not provably this Part's file; it stays.
    Refused(String),
}

/// A file the Guard cleared for deletion, as it was when checked.
#[derive(Debug)]
pub struct Cleared {
    /// Resolved: no symlink in its folders.
    path: PathBuf,
    media_path: PathBuf,
    version: Version,
    media_path_id: MediaPathId,
    looks: Looks,
}

impl Cleared {
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether the file now has `bytes`, its recorded size.
    pub fn has_size(&self, bytes: u64) -> bool {
        fs::symlink_metadata(&self.path).is_ok_and(|metadata| metadata.len() == bytes)
    }

    /// Whether this process may take the file's name out of its folder. Changes nothing.
    pub fn is_deletable(&self) -> bool {
        use rustix::fs::{Access, access};
        (self.path.parent())
            .is_some_and(|folder| access(folder, Access::WRITE_OK | Access::EXEC_OK).is_ok())
    }
}

/// What is at a Library path a placement means to put a file at. A placement replaces
/// only the Parts' own file there.
#[derive(Debug)]
pub enum Overwrite {
    /// Nothing there.
    Free,
    /// A copy of the source: left by a run a restart cut short, or the held file of a
    /// repeat take. Nothing is left to place.
    AlreadyPlaced {
        bytes: u64,
    },
    /// The Parts' own file under the same name: rename the new file over it with
    /// [`replace`] once the new file is written.
    Retire(Cleared),
    Refused(String),
}

/// A file's or folder's device and inode. A move records it of each file it copies and of the
/// folder it renames, so a later step, after a restart too, acts on that one and nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Identity {
    dev: u64,
    ino: u64,
}

impl Identity {
    /// Of what is at `path` itself: a symlink is not followed.
    pub fn of(path: &Path) -> io::Result<Self> {
        fs::symlink_metadata(path).map(|metadata| Self::from(&metadata))
    }
}

impl From<&Metadata> for Identity {
    fn from(metadata: &Metadata) -> Self {
        Self {
            dev: metadata.dev(),
            ino: metadata.ino(),
        }
    }
}

/// A file as one look found it. Rewritten in place, as `cp` does, it keeps its [`Identity`] and is
/// another Version: what was decided about the old bytes does not hold for the new ones.
#[derive(Debug, Clone, Copy)]
pub struct Version {
    pub identity: Identity,
    pub bytes: u64,
    /// In nanoseconds since the Unix epoch; none in a record made before it was kept, which
    /// then goes by the rest.
    pub modified: Option<i64>,
}

impl Version {
    /// Whether the file is still as this look found it.
    pub fn is(&self, now: &Metadata) -> bool {
        self.matches(&Self::from(now))
    }

    fn matches(&self, now: &Self) -> bool {
        self.identity == now.identity
            && self.bytes == now.bytes
            && (self.modified.is_none() || self.modified == now.modified)
    }
}

impl From<&Metadata> for Version {
    fn from(metadata: &Metadata) -> Self {
        let seconds = metadata.mtime().saturating_mul(1_000_000_000);
        Self {
            identity: Identity::from(metadata),
            bytes: metadata.len(),
            modified: Some(seconds.saturating_add(metadata.mtime_nsec())),
        }
    }
}

/// The held files a placement judged its new file against, each as it was then: the only ones it
/// may delete or replace. A scan can take in another while the new file is copied.
#[derive(Debug, Clone, Default)]
pub struct JudgedFiles(HashMap<MediaFileId, Version>);

impl JudgedFiles {
    /// The live files of `parts`, read with what they are judged by. One that is not its recorded
    /// size is left out: the record tells of other bytes. Blocks on file I/O.
    pub fn read(
        connection: &Connection,
        guard: &Guard,
        parts: &[PartId],
    ) -> Result<Self, StoreError> {
        let mut judged = HashMap::new();
        for part_id in parts {
            for file in media_file::live(connection, part_id)? {
                let version = guard
                    .version_at(&file.media_path_id, &file.path)
                    .filter(|version| version.bytes == file.bytes);
                if let Some(version) = version {
                    judged.insert(file.id, version);
                }
            }
        }
        Ok(Self(judged))
    }

    /// Whether `file` is one of these, unchanged. Asked after [`clear`]: a change since is one
    /// [`delete`] refuses. Blocks on file I/O.
    pub fn holds(&self, guard: &Guard, file: &MediaFile) -> bool {
        guard
            .version_at(&file.media_path_id, &file.path)
            .is_some_and(|now| self.has(&file.id, &now))
    }

    fn has(&self, id: &MediaFileId, now: &Version) -> bool {
        self.0.get(id).is_some_and(|judged| judged.matches(now))
    }
}

/// Checks, in the caller's transaction and before it marks the row, that the live row
/// `file_id` of `part_id` may have its file deleted: its Media path not refused, inside it once
/// symlinks and `..` are resolved, a regular file, and not the file of a live row of another
/// Title under any Media path or spelling. `going` are the rows this change retires with it.
pub fn clear(
    connection: &Connection,
    guard: &Guard,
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
    let located = match locate(guard, &media_path_id, &path) {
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
    let version = Version::from(&metadata);
    let mut excluded = going.to_vec();
    excluded.push(file_id.clone());
    let mut shared = false;
    let library = &guard.library;
    for (other_title, other) in same_file(
        connection,
        library,
        &path,
        version.identity,
        &excluded,
        std::slice::from_ref(part_id),
    )? {
        if other_title != title_id {
            return Ok(Clearance::Refused(format!(
                "{path} is also {other}, a file of another title"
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
        version,
        media_path_id: media_path_id.clone(),
        looks: guard.looks.clone(),
    }))
}

/// Deletes a cleared file, if it is still the one cleared and still inside its Media path.
/// `Ok(false)` when it is already gone.
pub fn delete(cleared: &Cleared) -> io::Result<bool> {
    if !still_there(cleared)? {
        return Ok(false);
    }
    fs::remove_file(&cleared.path)?;
    cleared.looks.deleted(&cleared.media_path_id);
    Ok(true)
}

/// Renames `with` over a cleared file, if it is still the one cleared and still inside its
/// Media path: one rename, so the path holds the old file or the new one, never neither.
/// `Ok(false)`, renaming nothing, when the cleared file is already gone. The disk confirms `with`
/// first: a hard link of a download may not be written yet, and a power cut would leave neither.
pub fn replace(cleared: &Cleared, with: &Path) -> io::Result<bool> {
    sync(with)?;
    if !still_there(cleared)? {
        return Ok(false);
    }
    fs::rename(with, &cleared.path)?;
    Ok(true)
}

/// [`replace`] for a film's pieces: each `(cleared, with)` once the disk has confirmed every
/// `with` and every cleared file is checked still there, so a changed or missing one renames nothing. A missing one
/// is an `AlreadyExists` error too: a set with a piece gone is not the set checked.
pub fn replace_all(pieces: &[(Cleared, PathBuf)]) -> io::Result<()> {
    for (_, with) in pieces {
        sync(with)?;
    }
    for (cleared, _) in pieces {
        if !still_there(cleared)? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "{} went since it was checked; no piece was replaced",
                    cleared.path.display()
                ),
            ));
        }
    }
    // A failed rename leaves the pieces before it replaced; the caller records none, and
    // the next scan finds those files at their old rows' paths.
    for (cleared, with) in pieces {
        fs::rename(with, &cleared.path)?;
    }
    Ok(())
}

/// Where `path` of a Media path is on disk, its folders resolved, while the Media path is not
/// refused and the path stays inside it.
pub fn path_of(
    guard: &Guard,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<PathBuf, String> {
    locate(guard, media_path_id, path).map(|located| located.path)
}

/// Renames the file `from` to `path` in the Media path, in one rename that never replaces
/// anything there. `from` is a file [`path_of`] gave, or a move's copy of one. Where
/// the filesystem has no rename that refuses to replace, nothing is renamed, and the error is
/// `Unsupported` and says [`NO_SAFE_MOVE`]. A failure removes the folders this call made for
/// `path`, while they are empty.
pub fn move_file(
    guard: &Guard,
    from: &Path,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> io::Result<()> {
    move_file_with(guard, from, media_path_id, path, |from, to| {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
    })
}

fn move_file_with(
    guard: &Guard,
    from: &Path,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
    rename: impl Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    let to = locate(guard, media_path_id, path)
        .map_err(|reason| io::Error::new(io::ErrorKind::PermissionDenied, reason))?;
    if !fs::symlink_metadata(from)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a file", from.display()),
        ));
    }
    let mut made = Vec::new();
    let moved = match to.path.parent() {
        Some(parent) => make_folders(parent, &mut made),
        None => Ok(()),
    }
    .and_then(|()| rename(from, &to.path));
    moved.map_err(|error| {
        for folder in made.iter().rev() {
            // `remove_dir` fails while anything is in it, and then its parents stay too.
            if fs::remove_dir(folder).is_err() {
                break;
            }
        }
        if no_safe_rename(&error) {
            io::Error::new(io::ErrorKind::Unsupported, NO_SAFE_MOVE)
        } else {
            error
        }
    })
}

/// Makes `folder` and the folders above it that are missing. `made` gets only those this call
/// made, topmost first: one that something else made in the meantime is not in it.
fn make_folders(folder: &Path, made: &mut Vec<PathBuf>) -> io::Result<()> {
    let missing: Vec<&Path> = folder.ancestors().take_while(|at| !at.is_dir()).collect();
    for at in missing.into_iter().rev() {
        match fs::create_dir(at) {
            Ok(()) => made.push(at.to_path_buf()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && at.is_dir() => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Waits until the disk has confirmed `file` and the name of every folder down to it from
/// `root`, its Media path's folder. Until then a power cut can undo the rename that put it there,
/// and its old file may not go. An error when the file is not there or the disk does not confirm.
/// Blocks for as long as the disk writes: call it outside the store.
pub fn confirm(root: &Path, file: &Path) -> io::Result<()> {
    let (root, file) = (fs::canonicalize(root)?, fs::canonicalize(file)?);
    for at in file.ancestors().take_while(|at| at.starts_with(&root)) {
        sync(at)?;
    }
    Ok(())
}

/// Waits until the disk has written the file or folder. A Mac's full sync, which `sync_all` asks
/// for, is refused by an SMB mount for every folder, and there a plain one is the most it gives.
fn sync(at: &Path) -> io::Result<()> {
    let file = File::open(at)?;
    match file.sync_all() {
        Err(error) if error.kind() == io::ErrorKind::Unsupported => Ok(rustix::fs::fsync(&file)?),
        synced => synced,
    }
}

/// After a move has recorded a copied file in its new place: whether the old file at `path`
/// may be deleted. Only while it is still the file copied, a regular file inside its Media path,
/// and the file of no live row.
pub fn clear_copied(
    connection: &Connection,
    guard: &Guard,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
    copied: Version,
) -> Result<Clearance, StoreError> {
    let located = match locate(guard, media_path_id, path) {
        Ok(located) => located,
        Err(reason) => return Ok(Clearance::Refused(reason)),
    };
    let metadata = match fs::symlink_metadata(&located.path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Clearance::Keep),
        Err(error) => return Ok(Clearance::Refused(format!("{path}: {error}"))),
    };
    if let Some(reason) = not_a_file(path, &metadata) {
        return Ok(Clearance::Refused(reason));
    }
    let version = Version::from(&metadata);
    if !copied.matches(&version) {
        return Ok(Clearance::Refused(format!(
            "{path} changed since it was copied"
        )));
    }
    if let Some((_, holder)) =
        same_file(connection, &guard.library, path, version.identity, &[], &[])?
            .into_iter()
            .next()
    {
        return Ok(Clearance::Refused(format!(
            "{path} is the file of {holder}"
        )));
    }
    Ok(Clearance::Delete(Cleared {
        path: located.path,
        media_path: located.media_path,
        version,
        media_path_id: media_path_id.clone(),
        looks: guard.looks.clone(),
    }))
}

/// Whether a video the Library does not hold, one a person dropped with `file.keep`, may be
/// deleted: a regular file inside its Media path, and the file of no live row.
pub fn clear_unrecorded(
    connection: &Connection,
    guard: &Guard,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<Clearance, StoreError> {
    let located = match locate(guard, media_path_id, path) {
        Ok(located) => located,
        Err(reason) => return Ok(Clearance::Refused(reason)),
    };
    let metadata = match fs::symlink_metadata(&located.path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Clearance::Keep),
        Err(error) => return Ok(Clearance::Refused(format!("{path}: {error}"))),
    };
    if let Some(reason) = not_a_file(path, &metadata) {
        return Ok(Clearance::Refused(reason));
    }
    let version = Version::from(&metadata);
    if let Some((_, holder)) =
        same_file(connection, &guard.library, path, version.identity, &[], &[])?
            .into_iter()
            .next()
    {
        return Ok(Clearance::Refused(format!(
            "{path} is the file of {holder}"
        )));
    }
    Ok(Clearance::Delete(Cleared {
        path: located.path,
        media_path: located.media_path,
        version,
        media_path_id: media_path_id.clone(),
        looks: guard.looks.clone(),
    }))
}

/// Removes the folder `folder` of a Media path once a move emptied it: `remove_dir`, which fails
/// while anything is left in it. A symlink is never removed.
pub fn remove_emptied_folder(
    guard: &Guard,
    media_path_id: &MediaPathId,
    folder: &LibraryPath,
) -> io::Result<()> {
    let located = locate(guard, media_path_id, folder)
        .map_err(|reason| io::Error::new(io::ErrorKind::PermissionDenied, reason))?;
    if !fs::symlink_metadata(&located.path)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{folder} is not a folder"),
        ));
    }
    fs::remove_dir(&located.path)
}

/// Whether the cleared file is still there, unchanged. Anything else at its path, or its
/// folder resolving elsewhere, is an `AlreadyExists` error: that file is kept. The placer
/// maps that kind to `Conflict`.
fn still_there(cleared: &Cleared) -> io::Result<bool> {
    let changed = || {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "{} changed since it was checked, and was kept",
                cleared.path.display()
            ),
        )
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
    if !metadata.is_file() || !cleared.version.is(&metadata) {
        return Err(changed());
    }
    Ok(true)
}

/// What placing `source` at `path` in the Media path finds there. Only the Parts' own file may
/// be retired, as `judged` holds it; a copy of `source` itself is already placed.
pub fn overwrite(
    connection: &Connection,
    guard: &Guard,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
    title_id: &TitleId,
    (parts, judged): (&[PartId], &JudgedFiles),
    source: &Path,
) -> Result<Overwrite, StoreError> {
    let located = match locate(guard, media_path_id, path) {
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
    let version = Version::from(&metadata);
    let holders = same_file(
        connection,
        &guard.library,
        path,
        version.identity,
        &[],
        parts,
    )?;
    for (holder_title, holder) in &holders {
        if holder_title != title_id || !parts.contains(&holder.part_id) {
            return Ok(Overwrite::Refused(format!(
                "{path} is already in the library as {holder}, which this placement does \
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
        if !(holders.iter()).all(|(_, holder)| judged.has(&holder.id, &version)) {
            return Ok(Overwrite::Refused(format!(
                "{path} changed since the new file was compared with it, and was kept"
            )));
        }
        return Ok(Overwrite::Retire(Cleared {
            path: located.path,
            media_path: located.media_path,
            version,
            media_path_id: media_path_id.clone(),
            looks: guard.looks.clone(),
        }));
    }
    Ok(Overwrite::Refused(format!(
        "{path} is already in the library and is not this title's file; move it, then retry"
    )))
}

/// Whether the gone row `file` of `title_id` may be live again: its Media path not refused,
/// and at its path, inside the Media path once symlinks and `..` are resolved, a regular
/// file of the size recorded that no live row of another Title holds. Anything else there
/// is a stranger's, which [`overwrite`] refuses.
pub fn still_its_file(
    connection: &Connection,
    guard: &Guard,
    file: &MediaFile,
    title_id: &TitleId,
) -> Result<bool, StoreError> {
    let Ok(located) = locate(guard, &file.media_path_id, &file.path) else {
        return Ok(false);
    };
    let Ok(metadata) = fs::symlink_metadata(&located.path) else {
        return Ok(false);
    };
    if not_a_file(&file.path, &metadata).is_some() || metadata.len() != file.bytes {
        return Ok(false);
    }
    let holders = same_file(
        connection,
        &guard.library,
        &file.path,
        Identity::from(&metadata),
        &[],
        &[],
    )?;
    Ok(holders.iter().all(|(holder, _)| holder == title_id))
}

/// Why Process must not place from a Download, if it must not: a file of it lies in a Media
/// path, so a scan would adopt it. Files and Media paths that do not resolve are passed over:
/// placing from them fails on its own.
pub fn inside_library<'a>(
    library: &Library,
    files: impl IntoIterator<Item = &'a Path>,
) -> Option<String> {
    let media_paths: Vec<_> = media_path_identities(library)
        .into_iter()
        .filter_map(Result::ok)
        .collect();
    files.into_iter().find_map(|file| {
        let resolved = fs::canonicalize(file).ok()?;
        lies_in(&resolved, &media_paths)
            .ok()?
            .map(|id| inside(file, id))
    })
}

/// What Transmission and qBittorrent add to the name of a file they have not finished.
const UNFINISHED: [&str; 2] = [".part", ".!qB"];

/// `file` where it is on disk, whole or unfinished.
pub fn on_disk(file: &Path) -> io::Result<PathBuf> {
    let whole = fs::canonicalize(file);
    match &whole {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        _ => return whole,
    }
    let unfinished = UNFINISHED.iter().find_map(|added| {
        let mut name = file.as_os_str().to_owned();
        name.push(added);
        fs::canonicalize(PathBuf::from(name)).ok()
    });
    unfinished.map_or(whole, Ok)
}

/// Why removing a Download must keep its files, if it must. A file hardlinked into the Library
/// is deleted all the same: it is another link, and the Library's keeps the data. A file not
/// there keeps nothing while another of the Download is: the client has not begun it.
pub fn keep_files<'a>(
    library: &Library,
    files: impl IntoIterator<Item = &'a Path>,
) -> Option<String> {
    let mut media_paths = Vec::new();
    for media_path in media_path_identities(library) {
        match media_path {
            Ok(media_path) => media_paths.push(media_path),
            Err(reason) => return Some(reason),
        }
    }
    let (mut found, mut missing) = (false, None);
    for file in files {
        if !file.is_absolute() {
            return Some(format!("{} is not an absolute path", file.display()));
        }
        let resolved = match on_disk(file) {
            Ok(resolved) => resolved,
            Err(error) => {
                let why = format!("{} is not found here: {error}", file.display());
                if error.kind() != io::ErrorKind::NotFound {
                    return Some(why);
                }
                missing.get_or_insert(why);
                continue;
            }
        };
        found = true;
        match lies_in(&resolved, &media_paths) {
            Ok(None) => {}
            Ok(Some(id)) => return Some(inside(file, id)),
            Err(error) => return Some(format!("{}: {error}", file.display())),
        }
    }
    missing.filter(|_| !found)
}

fn inside(file: &Path, id: &MediaPathId) -> String {
    format!("{} is inside media path {id}", file.display())
}

/// Each Media path's folder, or why it does not resolve.
fn media_path_identities(library: &Library) -> Vec<Result<(&MediaPathId, Identity), String>> {
    library
        .media_paths
        .iter()
        .map(|media_path| {
            let id = &media_path.id;
            fs::metadata(&media_path.path)
                .map(|metadata| (id, Identity::from(&metadata)))
                .map_err(|error| {
                    format!("Media path {id} at {}: {error}", media_path.path.display())
                })
        })
        .collect()
}

/// The Media path whose folder is `resolved` or one of its folders.
fn lies_in<'a>(
    resolved: &Path,
    media_paths: &[(&'a MediaPathId, Identity)],
) -> io::Result<Option<&'a MediaPathId>> {
    for folder in resolved.ancestors() {
        let identity = Identity::from(&fs::metadata(folder)?);
        if let Some((id, _)) = media_paths.iter().find(|(_, media)| *media == identity) {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

struct Located {
    /// Its folders resolved.
    path: PathBuf,
    media_path: PathBuf,
}

/// Where a Library path is on disk, if its Media path is not refused and it stays inside it.
/// Folders that do not exist yet are fine: they cannot be symlinks.
fn locate(
    guard: &Guard,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<Located, String> {
    if let Some(why) = guard.refused(media_path_id) {
        return Err(format!("{path}: {why}"));
    }
    let Some(media_path) = guard.library.media_path(media_path_id) else {
        return Err(format!(
            "{path}: its media path {media_path_id} is not in config"
        ));
    };
    let relative = Path::new(path.as_str());
    let normal = relative
        .components()
        .all(|component| matches!(component, Component::Normal(_)));
    let Some(name) = relative.file_name().filter(|_| normal) else {
        return Err(format!("{path} is not a plain path inside a media path"));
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
            "{path} leads out of media path {media_path_id} to {}",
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
/// case, are looked at, and every one of `parts`: which other spellings name one file is the
/// filesystem's to say, as `É` and `é` on a Mac.
fn same_file(
    connection: &Connection,
    library: &Library,
    path: &LibraryPath,
    identity: Identity,
    excluded: &[MediaFileId],
    parts: &[PartId],
) -> Result<Vec<(TitleId, Holder)>, StoreError> {
    let name = path.as_str().rsplit('/').next().unwrap_or(path.as_str());
    let mut statement = connection.prepare(
        "SELECT media_file.id, media_file.part_id, media_path_id, path, part.title_id
         FROM media_file JOIN part ON part.id = media_file.part_id
         WHERE (part.id IN (SELECT value FROM json_each(?2))
             OR lower(substr(path, -length(?1))) = lower(?1)
             AND (length(path) = length(?1) OR substr(path, -length(?1) - 1, 1) = '/'))
             AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(media_file.body, '$.gone_at') IS NULL",
    )?;
    let rows = statement.query_map((name, serde_json::json!(parts).to_string()), |row| {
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
                    id,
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
    id: MediaFileId,
    part_id: PartId,
    media_path_id: MediaPathId,
    path: LibraryPath,
}

impl fmt::Display for Holder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} in media path {}", self.path, self.media_path_id)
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

#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "tests set up and remove their own files"
)]
mod tests {
    use std::os::unix::fs::symlink;

    use bowerbird_core::MediaPath;

    use super::*;

    fn library(media_paths: &[(&str, PathBuf)]) -> Library {
        Library {
            media_paths: media_paths
                .iter()
                .map(|(id, path)| MediaPath {
                    id: MediaPathId::new(*id),
                    path: path.clone(),
                    download_folder: None,
                    films: false,
                    shows: false,
                    tags: Vec::new(),
                })
                .collect(),
        }
    }

    /// `films/` and `downloads/Dune/dune.mkv` in a fresh folder.
    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let films = dir.path().join("films");
        fs::create_dir_all(&films).unwrap();
        fs::create_dir_all(dir.path().join("downloads/Dune")).unwrap();
        let file = dir.path().join("downloads/Dune/dune.mkv");
        fs::write(&file, b"film").unwrap();
        (dir, films, file)
    }

    /// As exFAT on macOS: no fallback, so the file stays where it was, whole.
    #[test]
    fn a_disk_without_a_noreplace_rename_moves_nothing() {
        use rustix::io::Errno;
        let (_dir, films, file) = setup();
        let guard = Guard {
            library: library(&[("films", films.clone())]),
            overlaps: BTreeMap::new(),
            absent: BTreeMap::new(),
            looks: Looks::default(),
        };
        let (id, path) = (MediaPathId::new("films"), LibraryPath::new("Dune/dune.mkv"));
        for (errno, unsafe_there) in [
            (Errno::NOTSUP, true),
            (Errno::INVAL, true),
            (Errno::NOSYS, true),
            (Errno::EXIST, false),
            (Errno::IO, false),
        ] {
            let error =
                move_file_with(&guard, &file, &id, &path, |_, _| Err(errno.into())).unwrap_err();
            let said =
                error.kind() == io::ErrorKind::Unsupported && error.to_string() == NO_SAFE_MOVE;
            assert_eq!(said, unsafe_there, "{errno}: {error}");
            assert_eq!(fs::read(&file).unwrap(), b"film", "{errno}");
            assert!(!films.join("Dune/dune.mkv").exists(), "{errno}");
        }
        move_file(&guard, &file, &id, &path).unwrap();
        assert_eq!(fs::read(films.join("Dune/dune.mkv")).unwrap(), b"film");
    }

    #[test]
    fn a_failed_move_removes_only_the_folders_it_made() {
        let (show, season) = ("Dune", "Dune/Season 1");
        for (case, before, arrives, left) in [
            ("both made", &[][..], false, &[][..]),
            ("an empty show folder was there", &[show], false, &[show]),
            ("both were there", &[show, season], false, &[show, season]),
            ("a file arrived meanwhile", &[], true, &[show, season]),
        ] {
            let (_dir, films, file) = setup();
            let guard = Guard {
                library: library(&[("films", films.clone())]),
                overlaps: BTreeMap::new(),
                absent: BTreeMap::new(),
                looks: Looks::default(),
            };
            for folder in before {
                fs::create_dir(films.join(folder)).unwrap();
            }
            let path = LibraryPath::new("Dune/Season 1/dune.mkv");
            move_file_with(&guard, &file, &MediaPathId::new("films"), &path, |_, to| {
                assert!(to.parent().unwrap().is_dir(), "{case}");
                if arrives {
                    fs::write(to.with_file_name("other.mkv"), b"other")?;
                }
                Err(rustix::io::Errno::NOTSUP.into())
            })
            .unwrap_err();
            for folder in [show, season] {
                let there = films.join(folder).exists();
                assert_eq!(there, left.contains(&folder), "{case}: {folder}");
            }
            let other = films.join(season).join("other.mkv");
            assert_eq!(other.exists(), arrives, "{case}");
            assert_eq!(fs::read(&file).unwrap(), b"film", "{case}");
        }
    }

    /// A folder that cannot be opened stands in for one the disk does not confirm.
    #[test]
    fn a_moved_file_is_confirmed_with_every_folder_down_to_it() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, films, _) = setup();
        let season = films.join("Dune/Season 1");
        fs::create_dir_all(&season).unwrap();
        let file = season.join("dune.mkv");
        assert!(confirm(&films, &file).is_err(), "no file there");
        fs::write(&file, b"film").unwrap();
        confirm(&films, &file).unwrap();
        for at in [&file, &season, &films.join("Dune"), &films] {
            let before = fs::metadata(at).unwrap().permissions();
            fs::set_permissions(at, fs::Permissions::from_mode(0o300)).unwrap();
            let confirmed = confirm(&films, &file);
            fs::set_permissions(at, before).unwrap();
            assert!(confirmed.is_err(), "{}", at.display());
        }
    }

    /// A new file that cannot be opened stands in for one the disk does not confirm.
    #[test]
    fn a_new_file_the_disk_does_not_confirm_replaces_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, films, _) = setup();
        let piece = |n: u8| {
            let (path, with) = (films.join(format!("cd{n}")), films.join(format!("new{n}")));
            fs::write(&path, b"old").unwrap();
            fs::write(&with, b"new").unwrap();
            let cleared = Cleared {
                version: Version::from(&fs::symlink_metadata(&path).unwrap()),
                path: fs::canonicalize(&path).unwrap(),
                media_path: fs::canonicalize(&films).unwrap(),
                media_path_id: MediaPathId::new("films"),
                looks: Looks::default(),
            };
            (cleared, with)
        };
        let pieces = [piece(1), piece(2)];
        let (cleared, with) = &pieces[1];
        let bytes = || [1, 2].map(|n| fs::read(films.join(format!("cd{n}"))).unwrap());

        fs::set_permissions(with, fs::Permissions::from_mode(0o000)).unwrap();
        assert!(replace(cleared, with).is_err());
        assert!(replace_all(&pieces).is_err());
        assert_eq!(bytes(), [b"old", b"old"]);

        fs::set_permissions(with, fs::Permissions::from_mode(0o600)).unwrap();
        replace_all(&pieces).unwrap();
        assert_eq!(bytes(), [b"new", b"new"]);
    }

    #[test]
    fn a_download_outside_every_media_path_may_be_deleted() {
        let (_dir, films, file) = setup();
        let library = library(&[("films", films)]);
        assert_eq!(keep_files(&library, [file.as_path()]), None);
    }

    #[test]
    fn a_missing_media_path_keeps_the_files() {
        let (dir, films, file) = setup();
        let unmounted = dir.path().join("shows");
        let library = library(&[("films", films), ("shows", unmounted)]);
        let kept = keep_files(&library, [file.as_path()]).unwrap();
        assert!(kept.contains("Media path shows"), "{kept}");
        // Process still places from it: one Media path's lost mount stops no other.
        assert_eq!(inside_library(&library, [file.as_path()]), None);
    }

    /// The client's own folder with no path mapping for it: the name does not resolve here.
    #[test]
    fn a_path_bowerbird_cannot_see_keeps_the_files() {
        let (dir, films, _) = setup();
        let unmapped = dir.path().join("client-only/Dune/dune.mkv");
        let library = library(&[("films", films)]);
        let kept = keep_files(&library, [unmapped.as_path()]).unwrap();
        assert!(kept.contains("not found here"), "{kept}");
        assert!(keep_files(&library, [Path::new("Dune/dune.mkv")]).is_some());
    }

    /// A running Download: one file unfinished under the client's name for it, one not begun.
    #[test]
    fn an_unfinished_download_may_be_deleted_unless_it_lies_in_a_media_path() {
        for added in UNFINISHED {
            let (dir, films, _) = setup();
            let library = library(&[("films", films.clone())]);
            for (folder, kept) in [(dir.path().join("downloads"), false), (films, true)] {
                let [begun, not_begun] = ["a.mkv", "b.mkv"].map(|name| folder.join(name));
                fs::write(folder.join(format!("a.mkv{added}")), b"fi").unwrap();
                let files = [not_begun.as_path(), begun.as_path()];
                assert_eq!(keep_files(&library, files).is_some(), kept, "{folder:?}");
            }
        }
    }

    #[test]
    fn a_file_inside_a_media_path_keeps_the_files() {
        let (_dir, films, _) = setup();
        let saved = films.join("incoming/dune.mkv");
        fs::create_dir_all(films.join("incoming")).unwrap();
        fs::write(&saved, b"film").unwrap();
        let library = library(&[("films", films)]);
        assert!(keep_files(&library, [saved.as_path()]).is_some());
        assert!(inside_library(&library, [saved.as_path()]).is_some());
    }

    /// A second name for the Media path's folder, as a bind or second mount gives it: here a
    /// symlink, with the Media path itself configured through another.
    #[test]
    fn a_second_name_for_a_media_path_keeps_the_files() {
        let (dir, films, _) = setup();
        fs::write(films.join("dune.mkv"), b"film").unwrap();
        let alias = dir.path().join("downloads/alias");
        symlink(&films, &alias).unwrap();
        let configured = dir.path().join("media-films");
        symlink(&films, &configured).unwrap();
        let through_alias = alias.join("dune.mkv");
        let library = library(&[("films", configured)]);
        assert!(keep_files(&library, [through_alias.as_path()]).is_some());
        assert!(inside_library(&library, [through_alias.as_path()]).is_some());
    }

    /// A Download's folder that is a symlink into the Library.
    #[test]
    fn a_download_folder_symlinked_into_the_library_keeps_the_files() {
        let (dir, films, _) = setup();
        fs::create_dir_all(films.join("Arrival")).unwrap();
        fs::write(films.join("Arrival/arrival.mkv"), b"film").unwrap();
        symlink(films.join("Arrival"), dir.path().join("downloads/Arrival")).unwrap();
        let file = dir.path().join("downloads/Arrival/arrival.mkv");
        assert!(keep_files(&library(&[("films", films)]), [file.as_path()]).is_some());
    }

    /// A placement hardlinks the download into the Library: deleting the download's link
    /// leaves the Library's.
    #[test]
    fn a_download_hardlinked_into_the_library_may_be_deleted() {
        let (_dir, films, file) = setup();
        fs::create_dir_all(films.join("Dune (2021)")).unwrap();
        let placed = films.join("Dune (2021)/Dune (2021).mkv");
        fs::hard_link(&file, &placed).unwrap();
        let library = library(&[("films", films)]);
        assert_eq!(keep_files(&library, [file.as_path()]), None);
        assert_eq!(inside_library(&library, [file.as_path()]), None);
    }
}

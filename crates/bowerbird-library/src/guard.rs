//! The Guard: answers from the records whether a media file is still needed. The table of every
//! path that deletes or overwrites one is docs/architecture/file-safety.md.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bowerbird_core::id::{MediaFileId, MediaPathId, PartId, TitleId};
use bowerbird_core::store::StoreError;
use bowerbird_core::{FileFault, Library, LibraryPath, OperationError, PartState};
use bowerbird_titles::want;
use rusqlite::{Connection, Transaction};

use crate::files::{self, Confirmed, FileAt, Identity, To, Version, Why};
use crate::live_library::LiveLibrary;
use crate::media_file::{self, MediaFile};
use crate::{absent, in_flight};

/// The Library as the disk is now, and the Media paths nothing may be written to or deleted
/// from: one overlapping another or one of Bowerbird's own folders (BEHAVIORS.md 8.10), and one that is
/// [`Absent`](crate::Absent), so not loaded (8.4). [`Cleared`] comes only from [`clear`],
/// [`clear_unheld`] and [`may_place`], which take one.
#[derive(Debug, Clone)]
pub struct Guard {
    library: Library,
    overlaps: BTreeMap<MediaPathId, String>,
    absent: BTreeMap<MediaPathId, String>,
}

impl Guard {
    /// Asks whether each Media path is loaded; an answer stands for [`absent::STANDS`]. Blocks
    /// on file I/O.
    pub fn new(
        connection: &Connection,
        library: Library,
        live_library: &LiveLibrary,
    ) -> Result<Self, StoreError> {
        let overlaps = live_library.own_folders().overlaps(&library);
        let looks = live_library.looks();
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
    /// [`commit`] gives its receipt.
    Delete(Cleared),
    /// No file is there.
    Gone,
    /// A live row of the same Title still has the file: one of two episodes, or another spelling.
    Shared(OperationError),
    /// Not provably this Part's file; it stays.
    Refused(OperationError),
}

/// The records let this file go, once their change is committed.
#[derive(Debug)]
pub struct Cleared {
    at: FileAt,
    /// Resolved: no symlink in its folders.
    path: PathBuf,
    version: Version,
    /// The rows at its path that go with it; none for a file without a row.
    rows: Vec<(MediaFileId, PartId)>,
}

impl Cleared {
    #[cfg(test)]
    pub(crate) fn of(at: FileAt, path: PathBuf, version: Version) -> Self {
        Self {
            at,
            path,
            version,
            rows: Vec::new(),
        }
    }

    pub fn at(&self) -> &FileAt {
        &self.at
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn version(&self) -> &Version {
        &self.version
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

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether the file of row `id` is one of these, unchanged.
    pub fn holds(&self, id: &MediaFileId, file: &Cleared) -> bool {
        self.has(id, &file.version)
    }

    fn has(&self, id: &MediaFileId, now: &Version) -> bool {
        self.0.get(id).is_some_and(|judged| judged.matches(now))
    }
}

/// Checks, in the transaction that read the live row `file` and before it marks the row, that its
/// file may be deleted: its Media path not refused, inside it once symlinks and `..` are resolved,
/// a regular file, and not the file of a live row of another Title under any Media path or
/// spelling. `going` are the rows this change retires with it.
pub fn clear(
    connection: &Connection,
    guard: &Guard,
    file: &MediaFile,
    going: &[MediaFileId],
) -> Result<Clearance, StoreError> {
    let at = FileAt {
        media_path_id: file.media_path_id.clone(),
        path: file.path.clone(),
    };
    let (located, version) = match found(guard, &at, FileFault::Changed) {
        Ok(Some(found)) => found,
        Ok(None) => return Ok(Clearance::Gone),
        Err(error) => return Ok(Clearance::Refused(error)),
    };
    let title_id = want::part(connection, &file.part_id)?.title_id;
    let mut excluded = going.to_vec();
    excluded.push(file.id.clone());
    let parts = std::slice::from_ref(&file.part_id);
    let holders = same_file(
        connection,
        guard,
        &at.path,
        version.identity,
        &excluded,
        parts,
    )?;
    let other = holders.iter().find(|(title, _)| *title != title_id);
    if let Some((_, holder)) = other.or(holders.first()) {
        let error = refused(FileFault::StillNeeded, &at, holder);
        return Ok(match other {
            Some(_) => Clearance::Refused(error),
            None => Clearance::Shared(error),
        });
    }
    let rows = media_file::at_path_among(connection, &at.media_path_id, &at.path, &excluded)?;
    Ok(Clearance::Delete(Cleared {
        at,
        path: located,
        version,
        rows,
    }))
}

/// A file that may be deleted now. [`commit`] makes one, and for Keep this
/// [`receipts_before_commit`].
#[derive(Debug)]
pub struct Receipt {
    file: Cleared,
}

impl Receipt {
    pub fn at(&self) -> &FileAt {
        &self.file.at
    }

    pub(crate) fn file(&self) -> &Cleared {
        &self.file
    }
}

/// Commits, then gives each file's receipt for [`Files::delete`](crate::Files), with what the caller
/// calls it. Delete in the same store call: a receipt kept past a scan may name a file taken in
/// again.
pub fn commit<T>(
    transaction: Transaction<'_>,
    files: Vec<(Cleared, Why, T)>,
) -> Result<Vec<(Receipt, T)>, StoreError> {
    let receipts = receipts_before_commit(&transaction, files)?;
    transaction.commit()?;
    Ok(receipts)
}

/// [`commit`]'s receipts with nothing committed, for Keep this alone: it is undone when a file
/// stays. An error when the records still need a cleared file, which is a bug.
pub fn receipts_before_commit<T>(
    connection: &Connection,
    files: Vec<(Cleared, Why, T)>,
) -> Result<Vec<(Receipt, T)>, StoreError> {
    let mut receipts = Vec::with_capacity(files.len());
    for (file, why, named) in files {
        if !lets_go(connection, &file, &why)? {
            let path = file.path.display();
            let error = format!("the records still need {path}, cleared for {why:?}");
            return Err(StoreError::Conflict(error));
        }
        receipts.push((Receipt { file }, named));
    }
    Ok(receipts)
}

/// Whether the records agree that the file is not needed: none of its rows is live, and each of
/// their Parts is skipped or holds a file instead. By row id: an old row at the same path can name
/// a replacement from years ago.
fn lets_go(connection: &Connection, file: &Cleared, why: &Why) -> Result<bool, StoreError> {
    match why {
        Why::Replaced(by) if by.is_empty() => return Ok(false),
        // Nothing to ask, in the records or on the disk.
        Why::NotWanted if file.rows.is_empty() => return Ok(false),
        Why::Kept(at)
            if media_file::live_at(connection, &at.media_path_id, &at.path)?.is_empty() =>
        {
            return Ok(false);
        }
        _ => {}
    }
    for (id, part_id) in &file.rows {
        let row = media_file::of_ids(connection, std::slice::from_ref(id))?.pop();
        if let Some(row) = row
            && (row.gone_at.is_none() && row.replaced_by.is_none()
                || matches!(why, Why::NotWanted) && row.replaced_by.is_some())
        {
            return Ok(false);
        }
        if want::part(connection, part_id)?.state == PartState::Skipped {
            continue;
        }
        let holds = (media_file::live(connection, part_id)?.iter()).any(|held| match why {
            Why::NotWanted => true,
            Why::Kept(at) => at.media_path_id == held.media_path_id && at.path == held.path,
            Why::Replaced(by) => (by.iter().map(Confirmed::at))
                .any(|new| new.media_path_id == held.media_path_id && new.path == held.path),
        });
        if !holds {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Where `path` of a Media path is on disk, its folders resolved, while the Media path is not
/// refused and the path stays inside it.
pub fn path_of(
    guard: &Guard,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<PathBuf, String> {
    let at = FileAt {
        media_path_id: media_path_id.clone(),
        path: path.clone(),
    };
    locate(guard, &at).map_err(|error| error.message)
}

/// Whether a file no row holds may be deleted: a regular file inside its Media path and the file
/// of no live row, and still `was` where that is given. For a move's old file once its copy is
/// recorded, and a video beside a held one that a person dropped with `file.keep`.
pub fn clear_unheld(
    connection: &Connection,
    guard: &Guard,
    at: &FileAt,
    was: Option<Version>,
) -> Result<Clearance, StoreError> {
    let (located, version) = match found(guard, at, FileFault::Changed) {
        Ok(Some(found)) => found,
        Ok(None) => return Ok(Clearance::Gone),
        Err(error) => return Ok(Clearance::Refused(error)),
    };
    if was.is_some_and(|was| !was.matches(&version)) {
        let error = OperationError::file(FileFault::Changed, &at.path, &at.media_path_id, None);
        return Ok(Clearance::Refused(error));
    }
    let holders = same_file(connection, guard, &at.path, version.identity, &[], &[])?;
    if let Some((_, holder)) = holders.first() {
        let error = refused(FileFault::StillNeeded, at, holder);
        return Ok(Clearance::Refused(error));
    }
    Ok(Clearance::Delete(Cleared {
        at: at.clone(),
        path: located,
        version,
        rows: Vec::new(),
    }))
}

/// Whether `owner`, a Job or a move's Task, may place a file at `at`, and over what. Only the
/// Parts' own file may be replaced, as `judged` holds it. Any other file there is one `owner` placed
/// in a run that did not record it, if it named the path then: it names one only once nothing else
/// is in the way.
pub fn may_place(
    connection: &Connection,
    guard: &Guard,
    at: &FileAt,
    title_id: &TitleId,
    parts: &[PartId],
    judged: &JudgedFiles,
    owner: &str,
) -> Result<Result<To, OperationError>, StoreError> {
    let (located, version) = match found(guard, at, FileFault::Taken) {
        Ok(Some(found)) => found,
        Ok(None) => return Ok(Ok(To::New(at.clone()))),
        Err(error) => return Ok(Err(error)),
    };
    let holders = same_file(connection, guard, &at.path, version.identity, &[], parts)?;
    for (holder_title, holder) in &holders {
        if holder_title != title_id || !parts.contains(&holder.part_id) {
            return Ok(Err(refused(FileFault::Taken, at, holder)));
        }
    }
    let held = !holders.is_empty();
    if held && (holders.iter()).all(|(_, holder)| judged.has(&holder.id, &version))
        || in_flight::named_by(connection, owner, at)?
    {
        let rows = holders.into_iter().map(|(_, held)| (held.id, held.part_id));
        return Ok(Ok(To::Over(Cleared {
            at: at.clone(),
            path: located,
            version,
            rows: rows.collect(),
        })));
    }
    let fault = if held {
        FileFault::Changed
    } else {
        FileFault::Taken
    };
    let error = OperationError::file(fault, &at.path, &at.media_path_id, None);
    Ok(Err(error))
}

/// Whether the gone row `file` of `title_id` may be live again: its Media path not refused,
/// and at its path, inside the Media path once symlinks and `..` are resolved, a regular
/// file of the size recorded that no live row of another Title holds. Anything else there
/// is a stranger's, which [`may_place`] refuses.
pub fn still_its_file(
    connection: &Connection,
    guard: &Guard,
    file: &MediaFile,
    title_id: &TitleId,
) -> Result<bool, StoreError> {
    let at = FileAt {
        media_path_id: file.media_path_id.clone(),
        path: file.path.clone(),
    };
    let Ok(Some((_, version))) = found(guard, &at, FileFault::Changed) else {
        return Ok(false);
    };
    if version.bytes != file.bytes {
        return Ok(false);
    }
    let holders = same_file(connection, guard, &at.path, version.identity, &[], &[])?;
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

/// [`files::resolve`], if its Media path is not refused.
fn locate(guard: &Guard, at: &FileAt) -> Result<PathBuf, OperationError> {
    let id = &at.media_path_id;
    for (fault, why) in [
        (FileFault::Overlap, guard.overlaps.get(id)),
        (FileFault::NotLoaded, guard.absent.get(id)),
    ] {
        if let Some(why) = why {
            let why = io::Error::other(why.clone());
            return Err(OperationError::file(fault, &at.path, id, Some(&why)));
        }
    }
    files::resolve(&guard.library, at)
}

/// The regular file at `at`, if anything is there; `other` when it is something else.
fn found(
    guard: &Guard,
    at: &FileAt,
    other: FileFault,
) -> Result<Option<(PathBuf, Version)>, OperationError> {
    let path = locate(guard, at)?;
    let id = &at.media_path_id;
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() => Ok(Some((path, Version::from(&metadata)))),
        Ok(_) => {
            let why = io::Error::other("it is not a plain file");
            Err(OperationError::file(other, &at.path, id, Some(&why)))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => {
            let fault = FileFault::from(&error);
            Err(OperationError::file(fault, &at.path, id, Some(&error)))
        }
    }
}

fn refused(fault: FileFault, at: &FileAt, holder: &Holder) -> OperationError {
    let holder = io::Error::other(format!("it is {holder}"));
    OperationError::file(fault, &at.path, &at.media_path_id, Some(&holder))
}

/// A live row other than `excluded`, of any Media path, whose file is the one at `identity`:
/// by inode, so another spelling on a case-insensitive filesystem, a Media path inside another
/// or a symlinked folder still counts. Only rows with the same file name, ignoring ASCII
/// case, are looked at, and every one of `parts`: which other spellings name one file is the
/// filesystem's to say, as `É` and `é` on a Mac.
fn same_file(
    connection: &Connection,
    guard: &Guard,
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
        let Some(media_path) = guard.library.media_path(&media_path_id) else {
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

#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "tests set up and remove their own files"
)]
mod tests {
    use std::os::unix::fs::symlink;

    use std::sync::Arc;

    use bowerbird_core::MediaPath;
    use bowerbird_core::store::Store;

    use super::*;
    use crate::files::Files;
    use crate::media_file::NewMediaFile;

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

    /// The film Dune with `old.mkv` and `new.mkv` in `films/Dune`, both recorded and live.
    struct Dune {
        dir: tempfile::TempDir,
        store: Store,
        config: LiveLibrary,
        part: PartId,
        rows: [MediaFileId; 2],
    }

    impl Dune {
        async fn new() -> Self {
            let (dir, films, _) = setup();
            fs::create_dir(films.join("Dune")).unwrap();
            for name in ["old.mkv", "new.mkv"] {
                fs::write(films.join("Dune").join(name), name).unwrap();
            }
            let items = BTreeMap::from([(
                bowerbird_core::id::LibraryId::new(Library::ID),
                library(&[("films", films)]),
            )]);
            let (_, receiver) = tokio::sync::watch::channel(Arc::new(items));
            let store = bowerbird_titles::testing::store(&dir);
            let (part, rows) = (store.call(|c| {
                let ids = bowerbird_core::ExternalIds::default();
                let title = want::title_for(c, bowerbird_core::Kind::Film, "Dune", None, &ids)?;
                let part = want::film_part(c, &title.unwrap().0)?;
                let mut rows = Vec::new();
                for name in ["old.mkv", "new.mkv"] {
                    let FileAt {
                        media_path_id,
                        path,
                    } = at(name);
                    let file = NewMediaFile::new(part.clone(), media_path_id, path, 7);
                    rows.push(media_file::record(c, &file)?);
                }
                Ok((part, <[MediaFileId; 2]>::try_from(rows).unwrap()))
            }))
            .await
            .unwrap();
            Self {
                config: LiveLibrary::new(receiver),
                dir,
                store,
                part,
                rows,
            }
        }

        fn folder(&self) -> PathBuf {
            self.dir.path().join("films/Dune")
        }

        /// Clears `old.mkv`, has `change` write the rows, commits with `why` and has `between`
        /// happen to the disk before the delete: the fault, if any. The records' comes first.
        async fn delete(
            &self,
            why: Option<&str>,
            change: impl FnOnce(&Connection, &PartId, &[MediaFileId; 2]) -> Result<(), StoreError>
            + Send
            + 'static,
            between: impl FnOnce(&Path) + Send + 'static,
        ) -> Option<FileFault> {
            let files = Files::of(self.config.clone());
            let why = match why {
                Some(new) => Why::Replaced(vec![files.confirm(&at(new)).await.unwrap()]),
                None => Why::NotWanted,
            };
            self.delete_as(why, change, between).await
        }

        async fn delete_as(
            &self,
            why: Why,
            change: impl FnOnce(&Connection, &PartId, &[MediaFileId; 2]) -> Result<(), StoreError>
            + Send
            + 'static,
            between: impl FnOnce(&Path) + Send + 'static,
        ) -> Option<FileFault> {
            let files = Files::of(self.config.clone());
            let (config, part, rows) = (self.config.clone(), self.part.clone(), self.rows.clone());
            let folder = self.folder();
            let deleted = self.store.call(move |c| {
                let transaction = c.transaction()?;
                let guard = Guard::new(&transaction, config.library().unwrap(), &config)?;
                let Clearance::Delete(cleared) =
                    clear(&transaction, &guard, &row(&transaction, &rows[0]), &[])?
                else {
                    panic!("not cleared");
                };
                change(&transaction, &part, &rows)?;
                let (receipt, ()) = commit(transaction, vec![(cleared, why, ())])?.remove(0);
                between(&folder);
                Ok(files.delete(receipt))
            });
            match deleted.await {
                Ok(deleted) => deleted.err().and_then(|error| error.file_fault),
                Err(StoreError::Conflict(_)) => Some(FileFault::StillNeeded),
                Err(error) => panic!("{error}"),
            }
        }
    }

    fn at(name: &str) -> FileAt {
        FileAt {
            media_path_id: MediaPathId::new("films"),
            path: LibraryPath::new(format!("Dune/{name}")),
        }
    }

    fn row(c: &Connection, id: &MediaFileId) -> MediaFile {
        (media_file::of_ids(c, std::slice::from_ref(id)).unwrap()).remove(0)
    }

    fn mark_gone(c: &Connection, name: &str) -> Result<(), StoreError> {
        let FileAt {
            media_path_id,
            path,
        } = at(name);
        media_file::mark_gone(c, &media_path_id, &[path]).map(drop)
    }

    type Change = fn(&Connection, &PartId, &[MediaFileId; 2]) -> Result<(), StoreError>;

    #[tokio::test]
    async fn a_file_the_records_still_need_gets_no_receipt() {
        let replaced: Change = |c, _, [old, new]| media_file::replace(c, old, new);
        let gone: Change = |c, _, _| mark_gone(c, "old.mkv");
        let all_gone: Change = |c, _, _| {
            mark_gone(c, "old.mkv")?;
            mark_gone(c, "new.mkv")
        };
        let skipped: Change = |c, part, _| {
            mark_gone(c, "old.mkv")?;
            mark_gone(c, "new.mkv")?;
            want::set_part_state(c, part, PartState::Skipped)
        };
        let forgot: Change = |_, _, _| Ok(());
        let (new, other) = (Some("new.mkv"), Some("other.mkv"));
        for (case, why, change, goes) in [
            ("an upgrade", new, replaced, true),
            ("an upgrade that forgot the row", new, forgot, false),
            (
                "an upgrade to a file nobody recorded",
                other,
                replaced,
                false,
            ),
            (
                "an upgrade that says nobody wants it",
                None,
                replaced,
                false,
            ),
            ("a removal beside another file", None, gone, true),
            ("a removal of a skipped film", None, skipped, true),
            ("a removal of a film still wanted", None, all_gone, false),
            ("a removal that forgot the row", None, forgot, false),
        ] {
            let dune = Dune::new().await;
            fs::write(dune.folder().join("other.mkv"), b"other").unwrap();
            let fault = dune.delete(why, change, |_| {}).await;
            assert_eq!(fault, (!goes).then_some(FileFault::StillNeeded), "{case}");
            assert_eq!(dune.folder().join("old.mkv").exists(), !goes, "{case}");
        }
    }

    #[tokio::test]
    async fn a_file_dropped_for_a_kept_one_goes_while_the_records_hold_the_kept_one() {
        let held: Change = |c, _, _| mark_gone(c, "old.mkv");
        let neither: Change = |c, _, _| {
            mark_gone(c, "old.mkv")?;
            mark_gone(c, "new.mkv")
        };
        for (change, goes) in [(held, true), (neither, false)] {
            let dune = Dune::new().await;
            let fault = (dune.delete_as(Why::Kept(at("new.mkv")), change, |_| {})).await;
            assert_eq!(fault, (!goes).then_some(FileFault::StillNeeded));
            assert_eq!(dune.folder().join("old.mkv").exists(), !goes);
        }
    }

    #[tokio::test]
    async fn a_delete_takes_each_folder_it_left_empty_and_never_the_media_path() {
        type Between = fn(&Path);
        let skipped: Change = |c, part, _| {
            mark_gone(c, "old.mkv")?;
            mark_gone(c, "new.mkv")?;
            want::set_part_state(c, part, PartState::Skipped)
        };
        let rows: [(Option<&str>, Between); 3] = [
            (None, |_| {}),
            (Some("notes.txt"), |folder| {
                fs::write(folder.join("notes.txt"), b"a person's").unwrap();
            }),
            (Some("Extras"), |folder| {
                fs::create_dir(folder.join("Extras")).unwrap();
            }),
        ];
        for (beside, between) in rows {
            let dune = Dune::new().await;
            fs::remove_file(dune.folder().join("new.mkv")).unwrap();
            assert_eq!(dune.delete(None, skipped, between).await, None);
            assert!(!dune.folder().join("old.mkv").exists(), "{beside:?}");
            match beside {
                Some(name) => assert!(dune.folder().join(name).exists(), "{name}"),
                None => assert!(!dune.folder().exists()),
            }
            assert!(dune.dir.path().join("films").is_dir(), "{beside:?}");
        }
    }

    #[tokio::test]
    async fn a_file_the_disk_changed_since_its_receipt_stays() {
        fn write(name: &str) -> impl Fn(&Path) + Copy + '_ {
            move |folder| fs::write(folder.join(name), b"rewritten").unwrap()
        }
        type Between = fn(&Path);
        let new = Some("new.mkv");
        let rows: [(&str, Option<&str>, Between, Option<FileFault>); 5] = [
            ("nothing", new, |_| {}, None),
            (
                "old rewritten",
                new,
                |f| write("old.mkv")(f),
                Some(FileFault::Changed),
            ),
            (
                "old rewritten",
                None,
                |f| write("old.mkv")(f),
                Some(FileFault::Changed),
            ),
            (
                "old gone",
                None,
                |f| fs::remove_file(f.join("old.mkv")).unwrap(),
                None,
            ),
            (
                "folder gone",
                None,
                |f| fs::rename(f, f.with_file_name("away")).unwrap(),
                None,
            ),
        ];
        for (case, why, between, expected) in rows {
            let dune = Dune::new().await;
            let change: Change = match why {
                Some(_) => |c, _, [old, new]| media_file::replace(c, old, new),
                None => |c, _, _| mark_gone(c, "old.mkv"),
            };
            let fault = dune.delete(why, change, between).await;
            assert_eq!(fault, expected, "{case}, {why:?}");
            let old = dune.folder().join("old.mkv");
            assert_eq!(old.exists(), expected.is_some(), "{case}, {why:?}");
        }
    }

    #[tokio::test]
    async fn a_file_is_never_deleted_for_itself() {
        let dune = Dune::new().await;
        let replaced: Change = |c, _, [old, new]| media_file::replace(c, old, new);
        let onto = |folder: &Path| {
            fs::remove_file(folder.join("old.mkv")).unwrap();
            fs::hard_link(folder.join("new.mkv"), folder.join("old.mkv")).unwrap();
        };
        let fault = dune.delete(Some("new.mkv"), replaced, onto).await;
        assert!(fault.is_some());
        assert!(dune.folder().join("old.mkv").exists());
    }

    #[tokio::test]
    async fn without_a_row_a_file_goes_only_for_another() {
        for (replaced, goes) in [(true, true), (false, false)] {
            let dune = Dune::new().await;
            fs::write(dune.folder().join("beside.mkv"), b"beside").unwrap();
            let files = Files::of(dune.config.clone());
            let new = files.confirm(&at("new.mkv")).await.unwrap();
            let config = dune.config.clone();
            let deleted = dune.store.call(move |c| {
                let transaction = c.transaction()?;
                let guard = Guard::new(&transaction, config.library().unwrap(), &config)?;
                let held = clear_unheld(&transaction, &guard, &at("old.mkv"), None)?;
                assert!(matches!(held, Clearance::Refused(_)), "a row holds it");
                let Clearance::Delete(cleared) =
                    clear_unheld(&transaction, &guard, &at("beside.mkv"), None)?
                else {
                    panic!("not cleared");
                };
                let why = match replaced {
                    true => Why::Replaced(vec![new]),
                    false => Why::NotWanted,
                };
                let (receipt, ()) = commit(transaction, vec![(cleared, why, ())])?.remove(0);
                Ok(files.delete(receipt).is_ok())
            });
            assert_eq!(deleted.await.unwrap_or_default(), goes);
            assert_eq!(dune.folder().join("beside.mkv").exists(), !goes);
        }
    }

    /// The first delete takes the file the last look found.
    #[tokio::test]
    async fn two_files_of_one_removal_both_go() {
        let dune = Dune::new().await;
        let (config, part, rows) = (dune.config.clone(), dune.part.clone(), dune.rows.clone());
        let files = Files::of(dune.config.clone());
        let went = dune.store.call(move |c| {
            let transaction = c.transaction()?;
            let guard = Guard::new(&transaction, config.library().unwrap(), &config)?;
            let mut going = Vec::new();
            for id in &rows {
                match clear(&transaction, &guard, &row(&transaction, id), &rows)? {
                    Clearance::Delete(cleared) => going.push((cleared, Why::NotWanted, ())),
                    other => panic!("{other:?}"),
                }
            }
            mark_gone(&transaction, "old.mkv")?;
            mark_gone(&transaction, "new.mkv")?;
            want::set_part_state(&transaction, &part, PartState::Skipped)?;
            let receipts = commit(transaction, going)?.into_iter();
            Ok(receipts
                .map(|(receipt, ())| files.delete(receipt).is_ok())
                .collect::<Vec<_>>())
        });
        assert_eq!(went.await.unwrap(), [true, true]);
        assert!(!dune.folder().exists());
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

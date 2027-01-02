//! [`Files`]: every change to a media file. It touches only the disk and knows no database; the
//! [`guard`](crate::guard) answers from the records. docs/architecture/file-safety.md.
#![allow(
    clippy::disallowed_methods,
    reason = "the one place that changes a media file"
)]

use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Weak};

use bowerbird_core::id::{JobId, MediaPathId};
use bowerbird_core::plugin::{DestinationPath, Placed, PlacementMethod, Placer, SourcePath};
use bowerbird_core::{
    ErrorKind, FileFault, Library, LibraryPath, MediaPath, OperationError, blocking, confined, disk,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::guard::{Cleared, Receipt};
use crate::live_library::LiveLibrary;
use crate::placer::PlacementError;

/// A media file, or a video beside one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FileAt {
    pub media_path_id: MediaPathId,
    pub path: LibraryPath,
}

/// A file's or folder's device and inode. A move records it of each file it copies and of the
/// folder it renames, so a later step, after a restart too, acts on that one and nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    dev: u64,
    ino: u64,
}

impl Identity {
    /// Of what is at `path` itself: a symlink is not followed.
    pub fn of(path: &Path) -> io::Result<Self> {
        fs::symlink_metadata(path).map(|metadata| Self::from(&metadata))
    }

    /// The same inode on the disk of `other`: a restart can give a disk another device number.
    pub fn on_disk_of(self, other: &Self) -> Self {
        Self {
            dev: other.dev,
            ..self
        }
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
    /// In nanoseconds since the Unix epoch.
    pub modified: i64,
}

impl Version {
    /// Whether the file is still as this look found it.
    pub fn matches(&self, now: &Self) -> bool {
        self.identity == now.identity && self.bytes == now.bytes && self.modified == now.modified
    }
}

impl From<&Metadata> for Version {
    fn from(metadata: &Metadata) -> Self {
        let seconds = metadata.mtime().saturating_mul(1_000_000_000);
        Self {
            identity: Identity::from(metadata),
            bytes: metadata.len(),
            modified: seconds.saturating_add(metadata.mtime_nsec()),
        }
    }
}

/// A new file the disk has confirmed. Only [`Files::confirm`] makes one.
#[derive(Debug, Clone)]
pub struct Confirmed {
    at: FileAt,
}

impl Confirmed {
    pub fn at(&self) -> &FileAt {
        &self.at
    }
}

/// Why a file is no longer needed.
#[derive(Debug)]
pub enum Why {
    /// These files stand in its place.
    Replaced(Vec<Confirmed>),
    /// A person keeps this file, in the Library already, instead.
    Kept(FileAt),
    /// Nobody wants it. Only the records can know this.
    NotWanted,
}

/// A file to place.
pub enum Source {
    /// Bowerbird unpacked it into this folder: it can be moved.
    Made(SourcePath),
    /// A Download's. It stays.
    Download(SourcePath),
    /// A media file whose old name is deleted after: copied, never linked.
    Moved(SourcePath),
}

impl Source {
    pub fn path(&self) -> &Path {
        match self {
            Self::Made(path) | Self::Download(path) | Self::Moved(path) => path.as_path(),
        }
    }
}

/// Where a file may be placed, as [`may_place`](crate::guard::may_place) answers.
#[derive(Debug)]
pub enum To {
    /// Nothing is there.
    New(FileAt),
    /// Over this old file: the Parts' own under the same name, or one the Job placed in a run cut
    /// short.
    Over(Cleared),
}

impl To {
    pub fn at(&self) -> &FileAt {
        match self {
            Self::New(at) => at,
            Self::Over(old) => old.at(),
        }
    }
}

/// Every change to a media file. Each call checks on the disk, right before it acts, that the
/// files are still those its caller means. Cheap to clone.
#[derive(Clone)]
pub struct Files {
    library: LiveLibrary,
    placer: Arc<dyn Placer>,
}

impl Files {
    pub fn new(library: LiveLibrary, placer: Arc<dyn Placer>) -> Self {
        Self { library, placer }
    }

    /// Where [`Self::place`] writes `to` first. None without a file name.
    pub fn placing_path(&self, job: &JobId, to: &FileAt) -> Option<PathBuf> {
        DestinationPath::new(self.named(to)?).placing_path(job)
    }

    /// Where `at` is, as configured.
    fn named(&self, at: &FileAt) -> Option<PathBuf> {
        let library = self.library.library()?;
        let media_path = library.media_path(&at.media_path_id)?;
        Some(media_path.path.join(at.path.as_str()))
    }

    /// Puts `source` at `to`: written beside it by the first method that works, then renamed in
    /// one step, over the old file when there is one and over nothing else. An old file that is
    /// gone is no fault. A failure leaves `to` as it was, and removes the folders down to it that
    /// are empty; a call that is dropped renames nothing.
    pub async fn place(
        &self,
        job: &JobId,
        source: Source,
        to: To,
    ) -> Result<Placed, OperationError> {
        let (from, methods): (_, &[PlacementMethod]) = match source {
            Source::Made(from) => (from, &PlacementMethod::MADE),
            Source::Download(from) => (from, &PlacementMethod::ORDER),
            Source::Moved(from) => (from, &PlacementMethod::APART),
        };
        let at = to.at().clone();
        let (files, ready_at) = (self.clone(), at.clone());
        let named = blocking(move || files.ready_to_place(&ready_at)).await??;
        let over = match to {
            To::New(_) => None,
            To::Over(old) => Some(old),
        };
        let destination = DestinationPath::new(named.clone());
        let placed = self.write_and_name(job, from, destination, methods, over);
        let error = match placed.await {
            Ok(placed) => return Ok(placed),
            Err(error) => error,
        };
        let files = self.clone();
        blocking(move || {
            files.remove_empty_folders(&at);
            let first = io::Error::other(error.message.clone());
            let told = |fault, first| Err(stays(fault, &at, first));
            match error.file_fault {
                _ if files.loaded(&at.media_path_id) == Some(false) => {
                    told(FileFault::NotLoaded, Some(&first))
                }
                Some(FileFault::Taken) => told(FileFault::Taken, None),
                _ => Err(error),
            }
        })
        .await?
    }

    /// Hard links `source` at `to`, a free name in a cross-seed's own folder.
    pub async fn link(
        &self,
        job: &JobId,
        source: SourcePath,
        to: &Path,
    ) -> Result<Placed, OperationError> {
        let to = DestinationPath::new(to);
        self.write_and_name(job, source, to, &[PlacementMethod::Hardlink], None)
            .await
    }

    /// Writes `source` beside `to`, then gives it the name. In a task of its own, so that a call
    /// that is dropped still removes what was written for it.
    async fn write_and_name(
        &self,
        job: &JobId,
        source: SourcePath,
        to: DestinationPath,
        methods: &'static [PlacementMethod],
        over: Option<Cleared>,
    ) -> Result<Placed, OperationError> {
        let calling = Arc::new(());
        let called = Arc::downgrade(&calling);
        let (placer, job) = (Arc::clone(&self.placer), job.clone());
        let writing = tokio::spawn(async move {
            let written = placer.write_placing(source, to.clone(), &job, methods);
            let placed = written.await?;
            blocking(move || give_name(&to, &job, over.as_ref(), &called)).await??;
            Ok(placed)
        });
        let placed = writing.await;
        drop(calling);
        placed.unwrap_or_else(|_| Err(PlacementError::Panicked.into()))
    }

    /// Gives the file `from`, still `was`, the name `to`, when that is free. A fault, `other_disk`
    /// too, renames nothing, and removes the folders down to `to` that are empty. Blocks shortly:
    /// called in the store call that records it, so no scan comes between the two.
    pub fn rename_to(
        &self,
        from: &FileAt,
        was: &Version,
        to: &FileAt,
    ) -> Result<(), OperationError> {
        self.rename_by(from, was, to, |from, to| {
            rename_free(from, to, rename_noreplace)
        })
    }

    /// Waits until the disk has confirmed the file and the name of every folder down to it.
    /// Until then a power cut can undo the rename that put it there, and its old file may not go.
    /// Waits for as long as the disk writes: call it outside the store.
    pub async fn confirm(&self, file: &FileAt) -> Result<Confirmed, OperationError> {
        let (library, file) = (library_of(&self.library)?, file.clone());
        blocking(move || confirm(&library, file)).await?
    }

    /// Deletes the file, and the folders it was in that are empty: false when it was gone already.
    /// An error names it, and it stays. Blocks shortly: called in the store call that lets it go, so
    /// no scan comes between the two.
    pub fn delete(&self, receipt: Receipt) -> Result<bool, OperationError> {
        let file = receipt.file();
        let (path, at) = (file.path(), file.at());
        let stays = |fault, error: Option<&io::Error>| Err(stays(fault, at, error));
        let removed = match still_there(path, file.version()) {
            Ok(Still::There) => fs::remove_file(path),
            Ok(Still::Gone) => return Ok(false),
            Ok(Still::Changed) => return stays(FileFault::Changed, None),
            Err(error) => Err(error),
        };
        if let Err(error) = removed {
            return stays(FileFault::from(&error), Some(&error));
        }
        self.library.looks().deleted(&at.media_path_id);
        self.remove_empty_folders(at);
        Ok(true)
    }

    /// The configured path of `to`, with the folders down to it made.
    fn ready_to_place(&self, to: &FileAt) -> Result<PathBuf, OperationError> {
        let path = self.writable(to)?;
        let named = (self.named(to)).unwrap_or_else(|| path.clone());
        let parent = path.parent().unwrap_or(&path);
        if let Err(error) = fs::create_dir_all(parent) {
            self.remove_empty_folders(to);
            return Err(stays(FileFault::from(&error), to, Some(&error)));
        }
        Ok(named)
    }

    /// Removes the folders `at` is in, up to its Media path, which stays: each while nothing is in
    /// it.
    pub fn remove_empty_folders(&self, at: &FileAt) {
        let library = self.library.library();
        let media_path = (library.iter()).find_map(|library| library.media_path(&at.media_path_id));
        if let Some(MediaPath { path: root, .. }) = media_path
            && let Some(folder) = root.join(at.path.as_str()).parent()
        {
            confined::remove_empty_dirs(root, folder);
        }
    }

    fn rename_by(
        &self,
        from: &FileAt,
        was: &Version,
        to: &FileAt,
        rename: impl Fn(&Path, &Path) -> io::Result<()>,
    ) -> Result<(), OperationError> {
        let new = self.writable(to)?;
        let library = library_of(&self.library)?;
        let old = resolve(&library, from)?;
        let stays = |fault, refuses: &FileAt, error: Option<&io::Error>| {
            OperationError::file(fault, &from.path, &refuses.media_path_id, error)
        };
        match still_there(&old, was) {
            Ok(Still::There) => {}
            Ok(Still::Gone | Still::Changed) => return Err(stays(FileFault::Changed, to, None)),
            Err(error) => return Err(stays(FileFault::from(&error), from, Some(&error))),
        }
        let parent = new.parent().unwrap_or(&new);
        let renamed = fs::create_dir_all(parent).and_then(|()| rename(&old, &new));
        if let Err(error) = renamed {
            // A rename is refused the same way for either folder.
            let to_writable = rustix::fs::access(parent, rustix::fs::Access::WRITE_OK).is_ok();
            self.remove_empty_folders(to);
            let fault = match error.kind() {
                io::ErrorKind::CrossesDevices => FileFault::OtherDisk,
                io::ErrorKind::AlreadyExists => FileFault::Taken,
                _ if self.loaded(&to.media_path_id) == Some(false) => FileFault::NotLoaded,
                _ => FileFault::from(&error),
            };
            let refuses = if fault == FileFault::NoPermission && to_writable {
                from
            } else {
                to
            };
            return Err(stays(fault, refuses, Some(&error)));
        }
        self.library.looks().deleted(&from.media_path_id);
        Ok(())
    }

    /// Where `at` is on disk, when its Media path is loaded and the path stays inside it.
    fn writable(&self, at: &FileAt) -> Result<PathBuf, OperationError> {
        let library = library_of(&self.library)?;
        if self.loaded(&at.media_path_id) != Some(true) {
            return Err(stays(FileFault::NotLoaded, at, None));
        }
        resolve(&library, at)
    }

    /// Whether the file the last look found is there now. None without a look: the caller makes a
    /// [`Guard`](crate::guard::Guard) right before, and its look can be gone by the end of a copy.
    fn loaded(&self, id: &MediaPathId) -> Option<bool> {
        let library = self.library.library()?;
        self.library.looks().still_loaded(library.media_path(id)?)
    }
}

fn library_of(config: &LiveLibrary) -> Result<Library, OperationError> {
    (config.library())
        .ok_or_else(|| OperationError::new(ErrorKind::NotFound, "no library in config"))
}

fn stays(fault: FileFault, at: &FileAt, error: Option<&io::Error>) -> OperationError {
    OperationError::file(fault, &at.path, &at.media_path_id, error)
}

/// Of a failed sync. A mount can say only then that its disk is full.
fn unconfirmed(error: &io::Error) -> FileFault {
    match FileFault::from(error) {
        FileFault::Full => FileFault::Full,
        _ => FileFault::NotConfirmed,
    }
}

/// Gives the file `job` wrote beside `to` that name: over `over` while that file is there, else
/// only when the name is free. A failure removes what was written.
fn give_name(
    to: &DestinationPath,
    job: &JobId,
    over: Option<&Cleared>,
    called: &Weak<()>,
) -> Result<(), OperationError> {
    let path = to.as_path();
    let (Some(placing), Some(folder)) = (to.placing_path(job), path.parent()) else {
        return Err(PlacementError::NoFileName(path.to_owned()).into());
    };
    let named = || {
        // A copy can take longer than the caller waits.
        if called.upgrade().is_none() {
            return Err(OperationError::new(ErrorKind::Conflict, "given up on"));
        }
        if let Some(old) = over
            && rename_over(&placing, old)?
        {
            return Ok(());
        }
        publish(&placing, path, rename_noreplace, |from, to| {
            fs::hard_link(from, to)
        })
        .map_err(|error| unnamed(path, error))
    };
    let named = named();
    // Gone after a rename; after a hard link, or the same file already there, the placing name is
    // left.
    let _ = confined::remove_file(folder, &placing);
    named?;
    // Makes the new name durable. The file is in place, so a failure here is not worth failing
    // over. Before an old file goes for it, the engine asks the disk again ([`Files::confirm`]).
    let _ = File::open(folder).and_then(|folder| disk::sync(&folder));
    Ok(())
}

fn unnamed(path: &Path, error: io::Error) -> OperationError {
    if error.kind() != io::ErrorKind::AlreadyExists {
        let path = path.to_owned();
        return PlacementError::Io {
            path,
            source: error,
        }
        .into();
    }
    let at = path.display();
    let why = format!("{at} is taken: a file came there after it was checked, and was kept");
    OperationError {
        file_fault: Some(FileFault::Taken),
        ..OperationError::new(ErrorKind::Conflict, why)
    }
}

/// Fails rather than replace a file at `to`.
pub(crate) fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
}

/// Gives `temp` the name `destination`: by a rename that refuses to replace, else a hard link,
/// else a plain rename. Each of the first two says when the name is taken, and the next is tried
/// after any other answer. NFS asks the server about a name only for the link: a file another
/// machine put there during a long copy is refused by nothing else. `AlreadyExists` when the name
/// is taken, unless by `temp`'s own file.
fn publish(
    temp: &Path,
    destination: &Path,
    rename: impl Fn(&Path, &Path) -> io::Result<()>,
    link: impl Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    use io::ErrorKind::AlreadyExists;
    let linked = rename(temp, destination).or_else(|error| match error.kind() {
        AlreadyExists => Err(error),
        _ => link(temp, destination),
    });
    match linked {
        Err(error) if error.kind() == AlreadyExists => own_file(temp, destination, error),
        Err(_) => fs::rename(temp, destination),
        Ok(()) => Ok(()),
    }
}

/// What is at the taken `destination` is placed when it is `temp`'s own file, as a hard link placed
/// twice is; anything else is `taken`.
fn own_file(temp: &Path, destination: &Path, taken: io::Error) -> io::Result<()> {
    match (Identity::of(temp), Identity::of(destination)) {
        (Ok(ours), Ok(there)) if ours == there => Ok(()),
        _ => Err(taken),
    }
}

/// Gives `from` the name `to`. Not every filesystem has a rename that refuses to replace, but each
/// says by it when the name is taken: after any other answer the plain rename is tried.
fn rename_free(
    from: &Path,
    to: &Path,
    refusing: impl Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    match refusing(from, to) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => fs::rename(from, to),
        answer => answer,
    }
}

/// Renames `placing` over `old`, once the disk has confirmed it: false when the old file is gone.
fn rename_over(placing: &Path, old: &Cleared) -> Result<bool, OperationError> {
    let stays = |fault, error: Option<&io::Error>| stays(fault, old.at(), error);
    let system = |error: io::Error| stays(FileFault::from(&error), Some(&error));
    // A hard link of a download may not be written yet, and a power cut would then leave
    // neither file.
    sync(placing).map_err(|error| stays(unconfirmed(&error), Some(&error)))?;
    match still_there(old.path(), old.version()).map_err(system)? {
        Still::There => fs::rename(placing, old.path()).map_err(system)?,
        Still::Gone => return Ok(false),
        Still::Changed => return Err(stays(FileFault::Changed, None)),
    }
    Ok(true)
}

fn sync(at: &Path) -> io::Result<()> {
    disk::sync(&open(at)?)
}

const UNPACK_MARK: &str = ".bowerbird-unpack-";

/// The folder in a Media path a Job unpacks into. Hidden, so a scan never adopts what is in it;
/// the Job id says whose it is.
pub fn unpack_folder_name(job: &JobId) -> String {
    format!("{UNPACK_MARK}{job}")
}

pub fn is_unpack_folder_name(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .and_then(|name| name.strip_prefix(UNPACK_MARK))
        .is_some_and(|job| job.parse::<JobId>().is_ok())
}

fn confirm(library: &Library, at: FileAt) -> Result<Confirmed, OperationError> {
    let (root, path) = resolve_from(library, &at)?;
    let mut synced = (path.ancestors()).take_while(|one| one.starts_with(&root));
    match synced.try_for_each(sync) {
        Ok(()) => Ok(Confirmed { at }),
        Err(error) => Err(stays(FileFault::NotConfirmed, &at, Some(&error))),
    }
}

/// Never follows a link at `path`.
fn open(path: &Path) -> io::Result<File> {
    let flags = i32::try_from(rustix::fs::OFlags::NOFOLLOW.bits()).map_err(io::Error::other)?;
    OpenOptions::new().read(true).custom_flags(flags).open(path)
}

/// The file at `path` as it is now; none when something else is there. Opened, as NFS then asks
/// the server and gives no old size and time. One Bowerbird may not open is read by its name.
fn look(path: &Path) -> io::Result<Option<Version>> {
    let named = fs::symlink_metadata(path)?;
    if !named.is_file() {
        return Ok(None);
    }
    let found = match open(path) {
        Ok(file) => file.metadata()?,
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => named,
        Err(error) => return Err(error),
    };
    Ok(found.is_file().then(|| Version::from(&found)))
}

enum Still {
    There,
    Gone,
    Changed,
}

/// Whether the file at `path` is still `was`. Another file there is `Changed`.
fn still_there(path: &Path, was: &Version) -> io::Result<Still> {
    match look(path) {
        Ok(Some(now)) if was.matches(&now) => Ok(Still::There),
        Ok(_) => Ok(Still::Changed),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Still::Gone),
        Err(error) => Err(error),
    }
}

/// Where `at` is on disk, its folders resolved, if it stays inside its Media path. Folders that do
/// not exist yet are fine: they cannot be symlinks.
pub(crate) fn resolve(library: &Library, at: &FileAt) -> Result<PathBuf, OperationError> {
    resolve_from(library, at).map(|(_, path)| path)
}

/// [`resolve`], behind the Media path's own folder, resolved.
fn resolve_from(library: &Library, at: &FileAt) -> Result<(PathBuf, PathBuf), OperationError> {
    let (media_path_id, path) = (&at.media_path_id, &at.path);
    let refused = |reason: String| OperationError::new(ErrorKind::Conflict, reason);
    let Some(media_path) = library.media_path(media_path_id) else {
        let why = format!("{path}: its media path {media_path_id} is not in config");
        return Err(refused(why));
    };
    let relative = Path::new(path.as_str());
    let normal = (relative.components()).all(|one| matches!(one, Component::Normal(_)));
    if path.as_str().is_empty() || !normal {
        let why = format!("{path} is not a plain path inside a media path");
        return Err(refused(why));
    }
    let root = fs::canonicalize(&media_path.path).map_err(|error| {
        let path = media_path.path.display();
        refused(format!("Media path {media_path_id} at {path}: {error}"))
    })?;
    let joined = media_path.path.join(relative);
    // The file itself may be a link, so only its folders are resolved.
    for folder in joined.ancestors().skip(1) {
        let resolved = match fs::canonicalize(folder) {
            Ok(resolved) => resolved,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(refused(format!("{path}: {error}"))),
        };
        if !resolved.starts_with(&root) {
            return Err(refused(format!(
                "{path} leads out of media path {media_path_id} to {}",
                resolved.display()
            )));
        }
        let rest = joined.strip_prefix(folder).unwrap_or(relative);
        let path = resolved.join(rest);
        return Ok((root, path));
    }
    Err(refused(format!("{path}: its media path is gone")))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::future::ready;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::pin::Pin;
    use std::sync::Mutex;

    use bowerbird_core::MediaPath;
    use bowerbird_core::id::LibraryId;
    use bowerbird_core::plugin::{PlacedAs, StorageProbe};

    use super::*;
    use crate::placer::FilePlacer;

    type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
    type Between = Box<dyn FnOnce() + Send>;

    /// Copies, then has the test change the disk.
    #[derive(Default)]
    struct Copying(Mutex<Option<Between>>);

    impl Placer for Copying {
        fn write_placing(
            &self,
            source: SourcePath,
            destination: DestinationPath,
            job: &JobId,
            _: &[PlacementMethod],
        ) -> BoxFuture<'_, Result<Placed, OperationError>> {
            let placing = destination.placing_path(job).unwrap();
            let bytes = fs::copy(source.as_path(), &placing).unwrap();
            if let Some(between) = lock(&self.0).take() {
                between();
            }
            Box::pin(ready(Ok(Placed {
                method: PlacementMethod::Copy,
                placed_as: PlacedAs::Copy,
                bytes,
                fell_back: Vec::new(),
            })))
        }

        fn probe(&self, _: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
            unreachable!("places only")
        }
    }

    impl Files {
        pub(crate) fn of(library: LiveLibrary) -> Self {
            Self::new(library, Arc::new(Copying::default()))
        }
    }

    fn lock<T>(slot: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        slot.lock().unwrap()
    }

    fn films(root: &Path) -> MediaPath {
        MediaPath {
            id: MediaPathId::new("films"),
            path: root.to_owned(),
            download_folder: None,
            films: true,
            shows: false,
            tags: Vec::new(),
        }
    }

    /// Over the Media path `films` at `root`.
    fn files(root: &Path) -> Files {
        let films = films(root);
        let library = Library {
            media_paths: vec![films],
        };
        let items = BTreeMap::from([(LibraryId::new(Library::ID), library)]);
        let (_, receiver) = tokio::sync::watch::channel(Arc::new(items));
        Files::of(LiveLibrary::new(receiver))
    }

    fn at(path: &str) -> FileAt {
        FileAt {
            media_path_id: MediaPathId::new("films"),
            path: LibraryPath::new(path),
        }
    }

    fn downloaded(file: &Path) -> Source {
        Source::Download(SourcePath::in_folder(file.parent().unwrap(), file))
    }

    /// A folder that cannot be opened stands in for one the disk does not confirm.
    #[tokio::test]
    async fn a_file_is_confirmed_with_every_folder_down_to_it() {
        let dir = tempfile::tempdir().unwrap();
        let films = dir.path().join("films");
        let season = films.join("Dune/Season 1");
        fs::create_dir_all(&season).unwrap();
        let files = files(&films);
        let at_dune = at("Dune/Season 1/dune.mkv");
        assert!(files.confirm(&at_dune).await.is_err(), "no file there");
        let file = season.join("dune.mkv");
        fs::write(&file, b"film").unwrap();
        files.confirm(&at_dune).await.unwrap();
        for folder in [&file, &season, &films.join("Dune"), &films] {
            let before = fs::metadata(folder).unwrap().permissions();
            fs::set_permissions(folder, fs::Permissions::from_mode(0o300)).unwrap();
            let confirmed = files.confirm(&at_dune).await;
            fs::set_permissions(folder, before).unwrap();
            let fault = confirmed.unwrap_err().file_fault;
            assert_eq!(fault, Some(FileFault::NotConfirmed), "{}", folder.display());
        }
    }

    #[tokio::test]
    async fn a_file_outside_its_media_path_is_not_confirmed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("films");
        fs::create_dir(&root).unwrap();
        fs::create_dir(dir.path().join("elsewhere")).unwrap();
        fs::write(dir.path().join("elsewhere/dune.mkv"), b"film").unwrap();
        symlink(dir.path().join("elsewhere"), root.join("Dune")).unwrap();
        let confirmed = files(&root).confirm(&at("Dune/dune.mkv")).await;
        assert!(confirmed.is_err(), "{confirmed:?}");
    }

    #[test]
    fn a_look_reads_a_file_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let [file, link] = ["file", "link"].map(|name| dir.path().join(name));
        fs::write(&file, b"film").unwrap();
        symlink(&file, &link).unwrap();
        assert_eq!(look(&file).unwrap().unwrap().bytes, 4);
        assert!(look(&link).unwrap().is_none());
        fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
        assert_eq!(look(&file).unwrap().unwrap().bytes, 4, "read by its name");
    }

    /// Every file and folder under `root`, with each file's text.
    fn tree(root: &Path) -> Vec<(String, String)> {
        let mut found = Vec::new();
        let mut folders = vec![root.to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let name = path.strip_prefix(root).unwrap().display().to_string();
                let text = fs::read_to_string(&path).unwrap_or_else(|_| "folder".to_owned());
                if path.is_dir() {
                    folders.push(path);
                }
                found.push((name, text));
            }
        }
        found.sort();
        found
    }

    /// Each row: the name placed at, whether it replaces the file there, what happens while the
    /// file is written, and the fault. After a fault the Media path is as it was, but for that.
    #[tokio::test]
    async fn a_file_is_placed_only_over_the_file_it_was_cleared_for() {
        type Case = (&'static str, bool, fn(&Path), Option<FileFault>);
        const OLD: &str = "films/Dune/old.mkv";
        const NEW: &str = "films/Arrival/Extras/new.mkv";
        let (old, new) = ("Dune/old.mkv", "Arrival/Extras/new.mkv");
        let cases: [Case; 8] = [
            (new, false, |_| {}, None),
            (old, true, |_| {}, None),
            (old, true, |d| fs::remove_file(d.join(OLD)).unwrap(), None),
            (
                old,
                true,
                |d| fs::write(d.join(OLD), b"rewritten").unwrap(),
                Some(FileFault::Changed),
            ),
            (
                old,
                true,
                |d| {
                    let entries = fs::read_dir(d.join("films/Dune")).unwrap();
                    let mut paths = entries.map(|entry| entry.unwrap().path());
                    let placing = paths.find(|path| !path.ends_with("old.mkv")).unwrap();
                    fs::set_permissions(placing, fs::Permissions::from_mode(0o000)).unwrap();
                },
                Some(FileFault::NotConfirmed),
            ),
            (old, false, |_| {}, Some(FileFault::Taken)),
            (
                new,
                false,
                |d| fs::rename(d.join("films/seen.mkv"), d.join("seen.mkv")).unwrap(),
                None,
            ),
            (
                new,
                false,
                |d| fs::write(d.join(NEW), b"a stranger").unwrap(),
                Some(FileFault::Taken),
            ),
        ];
        for (case, (to, over, change, fault)) in cases.into_iter().enumerate() {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("films");
            fs::create_dir_all(root.join("Dune")).unwrap();
            fs::write(root.join("seen.mkv"), b"seen").unwrap();
            fs::write(dir.path().join(OLD), b"old").unwrap();
            fs::write(dir.path().join("film.mkv"), b"new").unwrap();
            let before = Arc::new(Mutex::new(Vec::new()));
            let (at_change, folder) = (Arc::clone(&before), dir.path().to_owned());
            let between: Between = Box::new(move || {
                change(&folder);
                *lock(&at_change) = tree(&folder.join("films"));
            });
            let files = Files {
                placer: Arc::new(Copying(Mutex::new(Some(between)))),
                ..files(&root)
            };
            let seen = vec![LibraryPath::new("seen.mkv")];
            files.library.looks().look(&films(&root), seen);
            let source = downloaded(&dir.path().join("film.mkv"));
            let to_place = match over {
                true => {
                    let version = look(&root.join(old)).unwrap().unwrap();
                    To::Over(Cleared::of(
                        at(old),
                        fs::canonicalize(root.join(old)).unwrap(),
                        version,
                    ))
                }
                false => To::New(at(to)),
            };
            let placed = files.place(&JobId::generate(), source, to_place).await;
            let found = placed.as_ref().err().and_then(|error| error.file_fault);
            assert_eq!(found, fault, "{case}: {placed:?}");
            let after = tree(&root);
            if fault.is_none() {
                assert!(
                    after.contains(&(to.into(), "new".into())),
                    "{case}: {after:?}"
                );
                assert!(!after.iter().any(|(name, _)| name.contains("bowerbird")));
                continue;
            }
            let stranger = lock(&before).iter().any(|(_, text)| text == "a stranger");
            let expected: Vec<_> = (lock(&before).iter())
                .filter(|(name, _)| !name.contains("bowerbird"))
                .filter(|(name, _)| stranger || !name.starts_with("Arrival"))
                .cloned()
                .collect();
            assert_eq!(after, expected, "{case}");
        }
    }

    /// Bowerbird deletes the file the last look found while another is written: nothing says that
    /// the disk is away.
    #[tokio::test]
    async fn without_a_look_a_failure_keeps_its_own_reason() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("films");
        fs::create_dir_all(root.join("Dune")).unwrap();
        fs::write(root.join("seen.mkv"), b"seen").unwrap();
        fs::write(dir.path().join("film.mkv"), b"new").unwrap();
        let mut files = files(&root);
        let (looks, films) = (files.library.looks().clone(), films(&root));
        looks.look(&films, vec![LibraryPath::new("seen.mkv")]);
        let between: Between = Box::new(move || {
            fs::remove_file(films.path.join("seen.mkv")).unwrap();
            looks.deleted(&films.id);
            fs::write(films.path.join("Dune/dune.mkv"), b"a stranger").unwrap();
        });
        files.placer = Arc::new(Copying(Mutex::new(Some(between))));
        let source = downloaded(&dir.path().join("film.mkv"));
        let to = To::New(at("Dune/dune.mkv"));
        let placed = files.place(&JobId::generate(), source, to).await;
        assert_eq!(placed.unwrap_err().file_fault, Some(FileFault::Taken));
    }

    #[tokio::test]
    async fn a_call_its_caller_gave_up_on_renames_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("films");
        fs::create_dir(&root).unwrap();
        let film = dir.path().join("film.mkv");
        fs::write(&film, b"film").unwrap();
        let slow = Arc::new(Slow::default());
        let files = Files {
            placer: slow.clone(),
            ..files(&root)
        };
        files.library.looks().look(&films(&root), Vec::new());
        let source = Source::Moved(SourcePath::in_folder(dir.path(), &film));
        let job = JobId::generate();
        tokio::select! {
            placed = files.place(&job, source, To::New(at("film.mkv"))) => panic!("{placed:?}"),
            () = slow.written.notified() => {}
        }
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1, "the placing file");
        slow.goes_on.notify_one();
        while Arc::strong_count(&slow) > 2 {
            tokio::task::yield_now().await;
        }
        assert_eq!(tree(&root), []);
    }

    /// [`Copying`], ending only once it is told.
    #[derive(Default)]
    struct Slow {
        written: tokio::sync::Notify,
        goes_on: tokio::sync::Notify,
    }

    impl Placer for Slow {
        fn write_placing(
            &self,
            source: SourcePath,
            destination: DestinationPath,
            job: &JobId,
            methods: &[PlacementMethod],
        ) -> BoxFuture<'_, Result<Placed, OperationError>> {
            let job = job.clone();
            let methods = methods.to_vec();
            Box::pin(async move {
                let copying = Copying::default();
                let written = copying
                    .write_placing(source, destination, &job, &methods)
                    .await;
                self.written.notify_one();
                self.goes_on.notified().await;
                written
            })
        }

        fn probe(&self, _: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
            unreachable!("places only")
        }
    }

    /// `films/` and `shows/` over one folder, with `film.mkv` in films, and looks that found it.
    fn two_media_paths(dir: &Path) -> Files {
        for name in ["films", "shows"] {
            fs::create_dir(dir.join(name)).unwrap();
        }
        fs::write(dir.join("films/film.mkv"), b"film").unwrap();
        let shows = MediaPath {
            id: MediaPathId::new("shows"),
            ..films(&dir.join("shows"))
        };
        let media_paths = vec![films(&dir.join("films")), shows.clone()];
        let items = BTreeMap::from([(LibraryId::new(Library::ID), Library { media_paths })]);
        let (_, receiver) = tokio::sync::watch::channel(Arc::new(items));
        let files = Files::of(LiveLibrary::new(receiver));
        let looks = files.library.looks();
        looks.look(
            &films(&dir.join("films")),
            vec![LibraryPath::new("film.mkv")],
        );
        looks.look(&shows, Vec::new());
        files
    }

    fn in_shows(path: &str) -> FileAt {
        FileAt {
            media_path_id: MediaPathId::new("shows"),
            path: LibraryPath::new(path),
        }
    }

    /// With a rename that refuses to replace; with a hard link alone, as NFS; and with neither, as
    /// exFAT on macOS, where a free name is refused and a taken one is said.
    #[test]
    fn a_new_file_gets_only_a_free_name_whatever_the_disk_can_do() {
        type Call = fn(&Path, &Path) -> io::Result<()>;
        let link: Call = |from, to| fs::hard_link(from, to);
        let refused: Call = |_, to| match to.exists() {
            true => Err(io::ErrorKind::AlreadyExists.into()),
            false => Err(io::ErrorKind::Unsupported.into()),
        };
        let absent: Call = |_, _| Err(io::ErrorKind::Unsupported.into());
        for (case, rename, link) in [
            ("a refusing rename", rename_noreplace as Call, refused),
            ("a hard link", absent, link),
            ("neither", refused, refused),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let [placing, film] = ["placing", "film"].map(|name| dir.path().join(name));
            fs::write(&placing, b"new").unwrap();
            publish(&placing, &film, rename, link).unwrap();
            assert_eq!(fs::read(&film).unwrap(), b"new", "{case}");

            let _ = fs::remove_file(&placing);
            fs::write(&placing, b"newer").unwrap();
            let taken = publish(&placing, &film, rename, link).unwrap_err();
            assert_eq!(taken.kind(), io::ErrorKind::AlreadyExists, "{case}");
            assert_eq!(fs::read(&film).unwrap(), b"new", "{case}");
        }
    }

    /// The same file already there is linked; another keeps the name, and nothing is left.
    #[tokio::test]
    async fn a_link_takes_a_free_name_or_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("seeds");
        fs::create_dir(&folder).unwrap();
        let film = dir.path().join("film.mkv");
        fs::write(&film, b"film").unwrap();
        let files = Files {
            placer: Arc::new(FilePlacer),
            ..files(dir.path())
        };
        let to = folder.join("seed.mkv");
        let link = async || {
            let source = SourcePath::in_folder(dir.path(), &film);
            files.link(&JobId::generate(), source, &to).await
        };
        for _ in 0..2 {
            link().await.unwrap();
            assert_eq!(Identity::of(&to).unwrap(), Identity::of(&film).unwrap());
            assert_eq!(tree(&folder), [("seed.mkv".into(), "film".into())]);
        }
        fs::remove_file(&to).unwrap();
        fs::write(&to, b"a stranger").unwrap();
        let taken = link().await.unwrap_err();
        assert_eq!(
            (taken.kind, taken.file_fault),
            (ErrorKind::Conflict, Some(FileFault::Taken))
        );
        assert_eq!(tree(&folder), [("seed.mkv".into(), "a stranger".into())]);
    }

    /// As NFS and exFAT on macOS answer: a taken name is said, a free one is refused.
    #[test]
    fn without_the_refusing_rename_a_file_gets_only_a_free_name() {
        use rustix::io::Errno;
        let dir = tempfile::tempdir().unwrap();
        let [from, to] = ["from", "to"].map(|name| dir.path().join(name));
        for errno in [Errno::NOTSUP, Errno::INVAL, Errno::NOSYS] {
            let refusing = |_: &Path, to: &Path| match to.exists() {
                true => Err(Errno::EXIST.into()),
                false => Err(errno.into()),
            };
            fs::write(&from, b"film").unwrap();
            rename_free(&from, &to, refusing).unwrap();
            assert_eq!(fs::read(&to).unwrap(), b"film", "{errno}");
            fs::write(&from, b"another").unwrap();
            let taken = rename_free(&from, &to, refusing).unwrap_err();
            assert_eq!(taken.kind(), io::ErrorKind::AlreadyExists, "{errno}");
            assert_eq!(fs::read(&to).unwrap(), b"film", "{errno}");
            fs::remove_file(&to).unwrap();
        }
    }

    #[test]
    fn a_rename_that_fails_moves_nothing_and_says_why() {
        use rustix::io::Errno;
        let dir = tempfile::tempdir().unwrap();
        let files = two_media_paths(dir.path());
        let (film, there) = (dir.path().join("films/film.mkv"), in_shows("Dune/dune.mkv"));
        let was = look(&film).unwrap().unwrap();
        for (errno, fault) in [
            (Errno::XDEV, FileFault::OtherDisk),
            (Errno::EXIST, FileFault::Taken),
            (Errno::IO, FileFault::Other),
        ] {
            let renamed = files.rename_by(&at("film.mkv"), &was, &there, |_, _| Err(errno.into()));
            assert_eq!(renamed.unwrap_err().file_fault, Some(fault), "{errno}");
            assert_eq!(fs::read(&film).unwrap(), b"film", "{errno}");
            assert!(!dir.path().join("shows/Dune").exists(), "{errno}");
        }
        // The new folder takes files, so it is the old one that refuses.
        let denied = files.rename_by(&at("film.mkv"), &was, &there, |_, _| {
            Err(Errno::ACCESS.into())
        });
        let said = FileFault::NoPermission.line(&at("film.mkv").media_path_id);
        assert!(denied.unwrap_err().message.contains(&said));
        fs::write(&film, b"rewritten").unwrap();
        let fault = files.rename_to(&at("film.mkv"), &was, &there).unwrap_err();
        assert_eq!(fault.file_fault, Some(FileFault::Changed));
        let was = look(&film).unwrap().unwrap();
        files.rename_to(&at("film.mkv"), &was, &there).unwrap();
        let moved = dir.path().join("shows/Dune/dune.mkv");
        assert_eq!(fs::read(moved).unwrap(), b"rewritten");
    }

    #[test]
    fn a_failed_move_removes_the_empty_folders_down_to_its_new_place() {
        let (show, season) = ("Dune", "Dune/Season 1");
        for (case, before, arrives, left) in [
            ("none was there", &[][..], false, &[][..]),
            ("both were there, empty", &[show, season], false, &[]),
            ("a file is there", &[show, season], true, &[show, season]),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let files = two_media_paths(dir.path());
            let shows = dir.path().join("shows");
            for folder in before {
                fs::create_dir(shows.join(folder)).unwrap();
            }
            let film = dir.path().join("films/film.mkv");
            let was = look(&film).unwrap().unwrap();
            let to = in_shows("Dune/Season 1/dune.mkv");
            files
                .rename_by(&at("film.mkv"), &was, &to, |_, to| {
                    assert!(to.parent().unwrap().is_dir(), "{case}");
                    if arrives {
                        fs::write(to.with_file_name("other.mkv"), b"other")?;
                    }
                    Err(rustix::io::Errno::NOTSUP.into())
                })
                .unwrap_err();
            for folder in [show, season] {
                let there = shows.join(folder).exists();
                assert_eq!(there, left.contains(&folder), "{case}: {folder}");
            }
            let other = shows.join(season).join("other.mkv");
            assert_eq!(other.exists(), arrives, "{case}");
            assert_eq!(fs::read(&film).unwrap(), b"film", "{case}");
        }
    }
}

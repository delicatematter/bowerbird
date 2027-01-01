//! [`Files`]: every change to a media file. It touches only the disk and knows no database; the
//! [`guard`](crate::guard) answers from the records. docs/architecture/file-safety.md.
#![allow(
    clippy::disallowed_methods,
    reason = "the one place that changes a media file"
)]

use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::id::{JobId, MediaPathId};
use bowerbird_core::plugin::{
    DestinationPath, Placed, PlacementMethod, Placer, Retire, SourcePath,
};
use bowerbird_core::{
    ErrorKind, FileFault, Library, LibraryPath, OperationError, blocking, disk, no_safe_rename,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::guard::{Cleared, Receipt};
use crate::library_config::LibraryConfig;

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

    /// For a Download's file: its name alone says which file it is, and some mounts give one a
    /// new inode at each look.
    fn same_bytes(&self, now: &Self) -> bool {
        self.bytes == now.bytes && self.modified == now.modified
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
    /// Every symlink resolved.
    path: PathBuf,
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
    /// A media file whose old name is deleted after: copied, and both read through.
    Moved(SourcePath),
}

impl Source {
    pub fn path(&self) -> &Path {
        match self {
            Self::Made(path) | Self::Download(path) | Self::Moved(path) => path.as_path(),
        }
    }
}

/// Where a file is placed.
#[derive(Debug)]
pub enum To {
    /// Nothing is there.
    New(FileAt),
    /// Over this old file.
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
    library: LibraryConfig,
    placer: Arc<dyn Placer>,
}

impl Files {
    pub fn new(library: LibraryConfig, placer: Arc<dyn Placer>) -> Self {
        Self { library, placer }
    }

    /// The name [`Self::place`] writes `to` under first. The caller records it before the call, so
    /// a restart can remove what a crash left. None without a file name.
    pub fn placing_name(job: &JobId, to: &FileAt) -> Option<FileAt> {
        let name = DestinationPath::new(to.path.as_str()).placing_path(job)?;
        Some(FileAt {
            media_path_id: to.media_path_id.clone(),
            path: LibraryPath::new(name.to_str()?),
        })
    }

    /// Where `at` is, as configured.
    pub fn named(&self, at: &FileAt) -> Option<PathBuf> {
        let library = self.library.library()?;
        let media_path = library.media_path(&at.media_path_id)?;
        Some(media_path.path.join(at.path.as_str()))
    }

    /// Puts `source` at `to`: written beside it by the first method that works, then renamed in
    /// one step, over the old file when there is one and over nothing else. An old file that is
    /// gone is no fault. A source that changes before the rename is `changed`: the copy may hold
    /// some of both. A failure leaves `to` as it was, and removes the folders this call made; a
    /// call that is dropped renames nothing.
    pub async fn place(
        &self,
        job: &JobId,
        source: Source,
        to: To,
    ) -> Result<Placed, OperationError> {
        let (from, methods, moved): (_, &[PlacementMethod], _) = match source {
            Source::Made(from) => (from, &PlacementMethod::MADE, false),
            Source::Download(from) => (from, &PlacementMethod::ORDER, false),
            Source::Moved(from) => (from, &PlacementMethod::APART, true),
        };
        let at = to.at().clone();
        let (files, source, ready_at) = (self.clone(), from.clone(), at.clone());
        let ready = blocking(move || files.ready_to_place(&source, &ready_at)).await??;
        let calling = Arc::new(());
        let called = Arc::downgrade(&calling);
        let (source, was, old_at) = (from.as_path().to_owned(), ready.source, at.clone());
        let retire: Retire = Box::new(move |placing: &Path| {
            if let (Some(was), Ok(Some(now))) = (was, look_source(&source))
                && !was.same_bytes(&now)
            {
                return Err(stays(FileFault::Changed, &source, &old_at, None));
            }
            if moved
                && !same_bytes(&source, placing).map_err(|error| {
                    stays(FileFault::from(&error), &source, &old_at, Some(&error))
                })?
            {
                let why = format!("the copy of {} differs from it", source.display());
                return Err(OperationError::new(ErrorKind::Internal, why));
            }
            // Asked last: reading both files through can take longer than the caller waits.
            if called.upgrade().is_none() {
                return Err(OperationError::new(ErrorKind::Conflict, "given up on"));
            }
            match to {
                To::New(_) => Ok(false),
                To::Over(old) => rename_over(placing, &old),
            }
        });
        let destination = DestinationPath::new(ready.named.clone());
        let placed = (self.placer)
            .place_file(from, destination, job, methods, Some(retire))
            .await;
        drop(calling);
        let error = match placed {
            Ok(placed) => return Ok(placed),
            Err(error) => error,
        };
        let files = self.clone();
        blocking(move || {
            remove_made(&ready.made);
            let first = io::Error::other(error.message.clone());
            let told = |fault, first| Err(stays(fault, &ready.named, &at, first));
            match error.file_fault {
                _ if !files.loaded(&at.media_path_id) => told(FileFault::NotLoaded, Some(&first)),
                Some(FileFault::Taken) => told(FileFault::Taken, None),
                _ => Err(error),
            }
        })
        .await?
    }

    /// Gives the file `from`, still `was`, the name `to`, in one rename that never replaces
    /// anything there. `other_disk` and `no_safe_move` rename nothing, as does every fault, and
    /// the folders this call made for `to` are removed. Blocks shortly: called in the store call
    /// that records it, so no scan comes between the two.
    pub fn rename_to(
        &self,
        from: &FileAt,
        was: &Version,
        to: &FileAt,
    ) -> Result<(), OperationError> {
        self.rename_by(from, was, to, |from, to| {
            use rustix::fs::{CWD, RenameFlags, renameat_with};
            Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
        })
    }

    /// Waits until the disk has confirmed the file and the name of every folder down to it.
    /// Until then a power cut can undo the rename that put it there, and its old file may not go.
    /// Waits for as long as the disk writes: call it outside the
    /// store.
    pub async fn confirm(&self, file: &FileAt) -> Result<Confirmed, OperationError> {
        let (library, file) = (self.library.library(), file.clone());
        blocking(move || confirm(library.as_ref(), file)).await?
    }

    /// Deletes the file: false when it was gone already. An error names it, and it stays. Blocks
    /// shortly: called in the store call that lets it go, so no scan comes between the two.
    pub fn delete(&self, receipt: Receipt) -> Result<bool, OperationError> {
        let (file, why) = receipt.parts();
        let (path, id) = (file.path(), &file.at().media_path_id);
        let stays =
            |fault, error: Option<&io::Error>| Err(OperationError::file(fault, path, id, error));
        let instead: Vec<Option<PathBuf>> = match why {
            Why::Replaced(by) => by.iter().map(|new| Some(new.path.clone())).collect(),
            Why::Kept(kept) => vec![self.named(kept)],
            Why::NotWanted => Vec::new(),
        };
        for new in instead {
            // Without it, or as another name of it, this is the last copy.
            let there = new.and_then(|new| look_source(&new).ok()?);
            if there.is_none_or(|now| now.identity == file.version().identity) {
                return stays(FileFault::StillNeeded, None);
            }
        }
        let removed = match still_there(path, file.version()) {
            Ok(Still::There) => fs::remove_file(path),
            Ok(Still::Gone) => return Ok(false),
            Ok(Still::Changed) => return stays(FileFault::Changed, None),
            Err(error) => Err(error),
        };
        if let Err(error) = removed {
            return stays(FileFault::from(&error), Some(&error));
        }
        self.library.looks().deleted(id);
        Ok(true)
    }

    /// What is there before anything is written, and the folders made for it.
    fn ready_to_place(&self, source: &SourcePath, to: &FileAt) -> Result<Ready, OperationError> {
        let path = self.writable(to)?;
        // One that leads outside is not looked at; the placer refuses it.
        let now = (!source.leads_outside()).then(|| look_source(source.as_path()));
        let named = (self.named(to)).unwrap_or_else(|| path.clone());
        let mut made = Vec::new();
        let parent = path.parent().unwrap_or(&path);
        if let Err(error) = make_folders(parent, &mut made) {
            remove_made(&made);
            return Err(stays(FileFault::from(&error), parent, to, Some(&error)));
        }
        Ok(Ready {
            named,
            source: now.and_then(|now| now.ok()?),
            made,
        })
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
        let stays = |fault, error: Option<&io::Error>| stays(fault, &old, to, error);
        match still_there(&old, was) {
            Ok(Still::There) => {}
            Ok(Still::Gone | Still::Changed) => return Err(stays(FileFault::Changed, None)),
            Err(error) => {
                return Err(self::stays(
                    FileFault::from(&error),
                    &old,
                    from,
                    Some(&error),
                ));
            }
        }
        let mut made = Vec::new();
        let parent = new.parent().unwrap_or(&new);
        let renamed = make_folders(parent, &mut made).and_then(|()| rename(&old, &new));
        if let Err(error) = renamed {
            // A rename is refused the same way for either folder.
            let to_writable = rustix::fs::access(parent, rustix::fs::Access::WRITE_OK).is_ok();
            remove_made(&made);
            let fault = match error.kind() {
                io::ErrorKind::CrossesDevices => FileFault::OtherDisk,
                io::ErrorKind::AlreadyExists => FileFault::Taken,
                _ if no_safe_rename(&error) => FileFault::NoSafeMove,
                _ if !self.loaded(&to.media_path_id) => FileFault::NotLoaded,
                _ => FileFault::from(&error),
            };
            let refuses = if fault == FileFault::NoPermission && to_writable {
                from
            } else {
                to
            };
            return Err(self::stays(fault, &old, refuses, Some(&error)));
        }
        self.library.looks().deleted(&from.media_path_id);
        Ok(())
    }

    /// Where `at` is on disk, when its Media path is loaded and the path stays inside it.
    fn writable(&self, at: &FileAt) -> Result<PathBuf, OperationError> {
        let library = library_of(&self.library)?;
        if !self.loaded(&at.media_path_id) {
            let path = Path::new(at.path.as_str());
            return Err(stays(FileFault::NotLoaded, path, at, None));
        }
        resolve(&library, at)
    }

    /// Whether the file the last look found is there now. No look yet is a no: the caller makes a
    /// [`Guard`](crate::guard::Guard) first.
    fn loaded(&self, id: &MediaPathId) -> bool {
        (self.library.library().as_ref())
            .and_then(|library| library.media_path(id))
            .is_some_and(|media_path| self.library.looks().still_loaded(media_path))
    }
}

/// What [`Files::place`] found before it writes.
struct Ready {
    /// As configured, as the table `placing` has it.
    named: PathBuf,
    /// The file to place; none when it cannot be read, which the placer says.
    source: Option<Version>,
    /// The folders this call made, topmost first.
    made: Vec<PathBuf>,
}

fn library_of(config: &LibraryConfig) -> Result<Library, OperationError> {
    (config.library())
        .ok_or_else(|| OperationError::new(ErrorKind::NotFound, "no library in config"))
}

fn stays(fault: FileFault, path: &Path, at: &FileAt, error: Option<&io::Error>) -> OperationError {
    OperationError::file(fault, path, &at.media_path_id, error)
}

/// Of a failed sync. A mount can say only then that its disk is full.
fn unconfirmed(error: &io::Error) -> FileFault {
    match FileFault::from(error) {
        FileFault::Full => FileFault::Full,
        _ => FileFault::NotConfirmed,
    }
}

/// Renames `placing` over `old`, once the disk has confirmed it: false when the old file is gone.
fn rename_over(placing: &Path, old: &Cleared) -> Result<bool, OperationError> {
    let stays = |fault, error: Option<&io::Error>| stays(fault, old.path(), old.at(), error);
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

/// Removes the folders [`make_folders`] made, while they are empty.
fn remove_made(made: &[PathBuf]) {
    for folder in made.iter().rev() {
        // `remove_dir` fails while anything is in it, and then its parents stay too.
        if fs::remove_dir(folder).is_err() {
            break;
        }
    }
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

fn confirm(library: Option<&Library>, at: FileAt) -> Result<Confirmed, OperationError> {
    let Some(media_path) = library.and_then(|library| library.media_path(&at.media_path_id)) else {
        let message = format!("{}: its media path is not in config", at.path);
        return Err(OperationError::new(ErrorKind::NotFound, message));
    };
    let named = media_path.path.join(at.path.as_str());
    let synced = || -> io::Result<PathBuf> {
        // A link is followed: the file it names is what stays.
        let root = fs::canonicalize(&media_path.path)?;
        let path = fs::canonicalize(&named)?;
        for at in path.ancestors().take_while(|at| at.starts_with(&root)) {
            sync(at)?;
        }
        Ok(path)
    };
    match synced() {
        Ok(path) => Ok(Confirmed { at, path }),
        Err(error) => Err(stays(FileFault::NotConfirmed, &named, &at, Some(&error))),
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

/// [`look`] at a file to place: a link in a Download is followed.
fn look_source(path: &Path) -> io::Result<Option<Version>> {
    look(&fs::canonicalize(path)?)
}

enum Still {
    There,
    Gone,
    Changed,
}

/// Whether the file at `path`, its folders resolved, is still `was`.
/// Another file there, or its folder resolving elsewhere, is `Changed`.
fn still_there(path: &Path, was: &Version) -> io::Result<Still> {
    let Some(parent) = path.parent() else {
        return Ok(Still::Changed);
    };
    let gone = |error: io::Error| match error.kind() {
        io::ErrorKind::NotFound => Ok(Still::Gone),
        _ => Err(error),
    };
    match fs::canonicalize(parent) {
        Ok(now) if now == parent => {}
        Ok(_) => return Ok(Still::Changed),
        Err(error) => return gone(error),
    }
    match look(path) {
        Ok(Some(now)) if was.matches(&now) => Ok(Still::There),
        Ok(_) => Ok(Still::Changed),
        Err(error) => gone(error),
    }
}

/// Where `at` is on disk, its folders resolved, if it stays inside its Media path. Folders that do
/// not exist yet are fine: they cannot be symlinks.
pub(crate) fn resolve(library: &Library, at: &FileAt) -> Result<PathBuf, OperationError> {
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
        return Ok(resolved.join(rest));
    }
    Err(refused(format!("{path}: its media path is gone")))
}

/// Whether the two files hold the same bytes, read through.
fn same_bytes(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut left, mut right) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    loop {
        let read = read_full(&mut a, &mut left)?;
        if read != read_full(&mut b, &mut right)? || left[..read] != right[..read] {
            return Ok(false);
        }
        if read == 0 {
            return Ok(true);
        }
    }
}

fn read_full(file: &mut File, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match file.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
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

    type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
    type Between = Box<dyn FnOnce() + Send>;

    /// Copies, has the test change the disk, then does what a Placer must.
    #[derive(Default)]
    struct Copying(Mutex<Option<Between>>);

    impl Placer for Copying {
        fn place_file(
            &self,
            source: SourcePath,
            destination: DestinationPath,
            job: &JobId,
            _: &[PlacementMethod],
            retire: Option<Retire>,
        ) -> BoxFuture<'_, Result<Placed, OperationError>> {
            let (to, placing) = (
                destination.as_path(),
                destination.placing_path(job).unwrap(),
            );
            let bytes = fs::copy(source.as_path(), &placing).unwrap();
            if let Some(between) = lock(&self.0).take() {
                between();
            }
            let retired = retire.unwrap()(&placing);
            let placed = match retired {
                Ok(true) => Ok(bytes),
                Ok(false) => fs::hard_link(&placing, to).map(|()| bytes),
                Err(error) => {
                    fs::remove_file(&placing).unwrap();
                    return Box::pin(ready(Err(error)));
                }
            };
            let _ = fs::remove_file(&placing);
            let placed = placed.map(|bytes| Placed {
                method: PlacementMethod::Copy,
                placed_as: PlacedAs::Copy,
                bytes,
                fell_back: Vec::new(),
            });
            let placed = placed.map_err(|error| OperationError {
                file_fault: Some(match error.kind() {
                    io::ErrorKind::AlreadyExists => FileFault::Taken,
                    _ => FileFault::from(&error),
                }),
                ..OperationError::new(ErrorKind::Internal, error.to_string())
            });
            Box::pin(ready(placed))
        }

        fn probe(&self, _: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
            unreachable!("places only")
        }
    }

    impl Files {
        pub(crate) fn of(library: LibraryConfig) -> Self {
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
        Files::of(LibraryConfig::new(receiver))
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
        let cases: [Case; 9] = [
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
                |d| fs::write(d.join("film.mkv"), b"more of it").unwrap(),
                Some(FileFault::Changed),
            ),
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

    /// A move's copy is compared with its source before the rename. A call its caller gave up on
    /// renames nothing.
    #[tokio::test]
    async fn a_moved_file_is_copied_whole_or_not_at_all() {
        for (case, damaged, given_up) in [
            ("whole", false, false),
            ("damaged", true, false),
            ("given up", false, true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("films");
            fs::create_dir(&root).unwrap();
            let film = dir.path().join("film.mkv");
            fs::write(&film, b"film").unwrap();
            let (folder, calling) = (root.clone(), Arc::new(Mutex::new(None)));
            let held: Arc<Mutex<Option<Retire>>> = Arc::clone(&calling);
            let files = Files {
                placer: if given_up {
                    Arc::new(Never(held))
                } else {
                    Arc::new(Copying(Mutex::new(Some(Box::new(move || {
                        let copy = fs::read_dir(&folder).unwrap().next().unwrap().unwrap();
                        if damaged {
                            fs::write(copy.path(), b"fxlm").unwrap();
                        }
                    })))))
                },
                ..files(&root)
            };
            files.library.looks().look(&films(&root), Vec::new());
            let source = Source::Moved(SourcePath::in_folder(dir.path(), &film));
            let job = JobId::generate();
            let placing = files.place(&job, source, To::New(at("film.mkv")));
            let wait = std::time::Duration::from_millis(100);
            let placed = tokio::time::timeout(wait, placing).await;
            if given_up {
                assert!(placed.is_err(), "{case}");
                let retire = lock(&calling).take().unwrap();
                assert!(retire(&film).is_err(), "{case}");
            } else {
                assert_eq!(placed.unwrap().is_ok(), !damaged, "{case}");
            }
            let there = root.join("film.mkv").exists();
            assert_eq!(there, case == "whole", "{case}");
        }
    }

    /// Keeps its last step and never ends.
    struct Never(Arc<Mutex<Option<Retire>>>);

    impl Placer for Never {
        fn place_file(
            &self,
            _: SourcePath,
            _: DestinationPath,
            _: &JobId,
            _: &[PlacementMethod],
            retire: Option<Retire>,
        ) -> BoxFuture<'_, Result<Placed, OperationError>> {
            *lock(&self.0) = retire;
            Box::pin(std::future::pending())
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
        let files = Files::of(LibraryConfig::new(receiver));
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

    /// As exFAT on macOS: no fallback, so the file stays where it was, whole.
    #[test]
    fn a_rename_that_fails_moves_nothing_and_says_why() {
        use rustix::io::Errno;
        let dir = tempfile::tempdir().unwrap();
        let files = two_media_paths(dir.path());
        let (film, there) = (dir.path().join("films/film.mkv"), in_shows("Dune/dune.mkv"));
        let was = look(&film).unwrap().unwrap();
        for (errno, fault) in [
            (Errno::NOTSUP, FileFault::NoSafeMove),
            (Errno::INVAL, FileFault::NoSafeMove),
            (Errno::NOSYS, FileFault::NoSafeMove),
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
    fn a_failed_move_removes_only_the_folders_it_made() {
        let (show, season) = ("Dune", "Dune/Season 1");
        for (case, before, arrives, left) in [
            ("both made", &[][..], false, &[][..]),
            ("an empty show folder was there", &[show], false, &[show]),
            ("both were there", &[show, season], false, &[show, season]),
            ("a file arrived meanwhile", &[], true, &[show, season]),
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

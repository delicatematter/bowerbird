use std::collections::VecDeque;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bowerbird_core::id::JobId;
use bowerbird_core::plugin::{
    DestinationPath, Fallback, Placed, PlacedAs, PlacementMethod, Placer, Retire, SourcePath,
    StorageProbe, is_placing_name,
};
use bowerbird_core::{
    DiskFault, ErrorKind, NO_SAFE_MOVE, OperationError, confined, disk, no_safe_rename,
};
use futures::FutureExt as _;
use futures::future::BoxFuture;

use super::filesystem;

/// The Placer: each file by the first of the given methods that works.
#[derive(Debug, Clone, Copy, Default)]
pub struct FilePlacer;

impl Placer for FilePlacer {
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let placement = Placement {
            source,
            destination,
            job: job.clone(),
            methods: methods.to_vec(),
        };
        async move { Ok(placement.place_retiring(retire).await?) }.boxed()
    }

    fn renames_between(&self, a: &Path, b: &Path) -> io::Result<bool> {
        filesystem::renames_between(a, b)
    }

    fn settle(&self, dir: &Path) {
        filesystem::settle(dir);
    }

    fn free_bytes(&self, dir: &Path) -> Option<u64> {
        let stat = rustix::fs::statvfs(dir).ok()?;
        free_of(stat.f_blocks, stat.f_bavail, stat.f_frsize)
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        async move {
            let probed = tokio::task::spawn_blocking(move || probe(&dir))
                .await
                .map_err(|_| OperationError::new(ErrorKind::Internal, "the probe panicked"))?;
            probed.map_err(|error| {
                OperationError::new(ErrorKind::Unavailable, format!("probing: {error}"))
                    .with_hint("check the media path exists and the process may write to it")
            })
        }
        .boxed()
    }

    fn check_copy(
        &self,
        from: PathBuf,
        into: PathBuf,
    ) -> BoxFuture<'_, Result<PlacedAs, OperationError>> {
        async move {
            let checked =
                tokio::task::spawn_blocking(move || super::copy_check::check(&from, &into));
            Ok(checked.await.map_err(|_| PlacementError::Panicked)??)
        }
        .boxed()
    }
}

/// A filesystem of no size does not say what is free on it.
fn free_of(blocks: u64, available: u64, block_bytes: u64) -> Option<u64> {
    (blocks > 0).then(|| available.saturating_mul(block_bytes))
}

/// Places a small file once by each method inside `dir`, removing what it wrote, and lists
/// those that worked, sharing first: `block_share` only on ZFS, since `copy_file_range`
/// succeeds everywhere and on ext4 is a plain copy in the kernel; `reflink` wherever
/// `FICLONE` worked, because it shares or fails.
/// A Media path that is mounted read-only, or that this process may not write, is found by the
/// first write, which fails: it is `read_only`, not an error. Files a crashed probe left are
/// removed first: only names [`is_probe_file`] gives.
pub fn probe(dir: &Path) -> io::Result<StorageProbe> {
    probe_with(dir, rename_noreplace)
}

fn probe_with(
    dir: &Path,
    rename: impl Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<StorageProbe> {
    let filesystem = crate::placer::filesystem::filesystem(dir);
    remove_leftovers(dir)?;
    // A few blocks, so a filesystem that clones only whole blocks has some.
    let source = match trial_file(dir, &[0x42; 64 * 1024]) {
        Ok(source) => source,
        Err(error) => return unwritten(dir, filesystem, error),
    };
    let mut worked = Vec::new();
    let mut fell_back = Vec::new();
    for method in [
        PlacementMethod::BlockShare,
        PlacementMethod::Reflink,
        PlacementMethod::Hardlink,
        PlacementMethod::Copy,
    ] {
        let temp = probe_path(dir);
        match write_temp(method, &source, &temp) {
            Ok(()) => worked.push(method),
            Err(error) => fell_back.push(Fallback {
                method,
                error: error.to_string(),
            }),
        }
        let _ = confined::remove_file(dir, &temp);
    }
    let renamed = probe_path(dir);
    let cannot_move = rename(&source, &renamed)
        .is_err_and(|error| no_safe_rename(&error))
        .then(|| NO_SAFE_MOVE.to_owned());
    let _ = confined::remove_file(dir, &renamed);
    let _ = confined::remove_file(dir, &source);
    let zfs = filesystem == "zfs";
    if !zfs
        && let Some(at) = worked
            .iter()
            .position(|m| *m == PlacementMethod::BlockShare)
    {
        worked.remove(at);
        fell_back.push(Fallback {
            method: PlacementMethod::BlockShare,
            error: format!("copy_file_range shares blocks only on ZFS here, not {filesystem}"),
        });
    }
    // BlockShare before Reflink: FICLONE fails between ZFS datasets.
    Ok(StorageProbe {
        filesystem,
        methods: worked,
        fell_back,
        read_only: false,
        denied: None,
        cannot_move,
    })
}

/// What `error`, the answer to the probe's first write, says of `dir`. Not writable by this
/// process is read-only to Bowerbird, mounted so or not.
fn unwritten(dir: &Path, filesystem: String, error: io::Error) -> io::Result<StorageProbe> {
    let denied = match error.kind() {
        io::ErrorKind::ReadOnlyFilesystem => None,
        io::ErrorKind::PermissionDenied => Some(crate::owner::denied(dir)),
        _ => return Err(error),
    };
    Ok(StorageProbe {
        filesystem,
        methods: Vec::new(),
        fell_back: Vec::new(),
        read_only: true,
        denied,
        cannot_move: None,
    })
}

const PROBE_PREFIX: &str = ".bowerbird-probe-";

/// When this process first asked, in nanoseconds: a container's process id is the same after
/// each restart, so it would not tell a crash's file from one in use.
static STARTED: LazyLock<u128> = LazyLock::new(|| {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |since| since.as_nanos())
});

/// Hidden, unique per process and call, and shaped so the next probe knows its own
/// leftovers from anything a person keeps there.
pub(super) fn probe_path(dir: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    dir.join(format!(
        "{PROBE_PREFIX}{}-{}",
        *STARTED,
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Writes a small file of Bowerbird's own in `dir`; one it cannot fill is removed.
pub(super) fn trial_file(dir: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let path = probe_path(dir);
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .and_then(|mut file| file.write_all(bytes));
    if let Err(error) = written {
        let _ = confined::remove_file(dir, &path);
        return Err(error);
    }
    Ok(path)
}

/// Removes what a crashed probe or check left in `dir`, never one this process has in use.
pub(super) fn remove_leftovers(dir: &Path) -> io::Result<()> {
    let ours = format!("{PROBE_PREFIX}{}-", *STARTED);
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let trial = trial_name(&name);
        let left = is_probe_file(trial) && !trial.to_string_lossy().starts_with(&ours);
        if left && entry.file_type()?.is_file() {
            let _ = confined::remove_file(dir, &entry.path());
        }
    }
    Ok(())
}

/// The trial file a copy check was placing under this name; else the name itself.
fn trial_name(name: &OsStr) -> &OsStr {
    let placing = name.to_str().and_then(|name| {
        let (_, job) = name.rsplit_once(".bowerbird-")?;
        is_placing_name(OsStr::new(name), &job.parse().ok()?)
            .then(|| &name[1..name.len() - ".bowerbird-".len() - job.len()])
    });
    placing.map_or(name, OsStr::new)
}

fn is_probe_file(name: &OsStr) -> bool {
    let Some(rest) = name.to_str().and_then(|n| n.strip_prefix(PROBE_PREFIX)) else {
        return false;
    };
    let mut numbers = rest.split('-');
    let digits = |part: Option<&str>| {
        part.is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    };
    digits(numbers.next()) && digits(numbers.next()) && numbers.next().is_none()
}

/// Whether the next method is tried after `error`: each filesystem refuses one in its own way,
/// and what no method can do, the copy says. A full disk stops at once: no other method needs
/// less.
fn falls_back(method: PlacementMethod, error: &io::Error) -> bool {
    use io::ErrorKind::{QuotaExceeded, StorageFull};
    method != PlacementMethod::Copy && !matches!(error.kind(), StorageFull | QuotaExceeded)
}

/// One file to put at a destination, by the first of `methods` that works, replacing only a
/// file a `retire` names: readers see the old file or the whole new one.
#[derive(Debug, Clone)]
pub struct Placement {
    pub source: SourcePath,
    pub destination: DestinationPath,
    /// Names the placing file: [`DestinationPath::placing_path`].
    pub job: JobId,
    pub methods: Vec<PlacementMethod>,
}

#[derive(Debug, thiserror::Error)]
pub enum PlacementError {
    #[error("no placement method given")]
    NoMethods,
    #[error("{} is not a regular file", .0.display())]
    NotAFile(PathBuf),
    #[error("{} leads outside the folder it was found under", .0.display())]
    LeadsOutside(PathBuf),
    #[error("destination {} has no file name", .0.display())]
    NoFileName(PathBuf),
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("{method}: {source}")]
    Method {
        method: PlacementMethod,
        source: io::Error,
    },
    #[error("no method works here: {}", describe(.0))]
    Unsupported(Vec<Fallback>),
    #[error("{} is taken: a file came there after it was checked, and was kept", .0.display())]
    Taken(PathBuf),
    #[error("retiring the file at {}: {source}", path.display())]
    Retire { path: PathBuf, source: io::Error },
    #[error("placement task panicked")]
    Panicked,
}

impl From<PlacementError> for OperationError {
    fn from(error: PlacementError) -> Self {
        let kind = match &error {
            PlacementError::NoMethods
            | PlacementError::NotAFile(_)
            | PlacementError::LeadsOutside(_)
            | PlacementError::NoFileName(_) => ErrorKind::InvalidInput,
            PlacementError::Io { source, .. } if source.kind() == io::ErrorKind::NotFound => {
                ErrorKind::NotFound
            }
            PlacementError::Unsupported(_) => ErrorKind::Unavailable,
            PlacementError::Taken(_) => ErrorKind::Conflict,
            PlacementError::Retire { source, .. }
                if source.kind() == io::ErrorKind::AlreadyExists =>
            {
                ErrorKind::Conflict
            }
            PlacementError::Io { .. }
            | PlacementError::Method { .. }
            | PlacementError::Retire { .. }
            | PlacementError::Panicked => ErrorKind::Internal,
        };
        let disk_fault = match &error {
            PlacementError::Io { source, .. }
            | PlacementError::Method { source, .. }
            | PlacementError::Retire { source, .. }
                if kind != ErrorKind::Conflict =>
            {
                Some(DiskFault::from(source))
            }
            PlacementError::Unsupported(_) => Some(DiskFault::Other),
            _ => None,
        };
        OperationError {
            disk_fault,
            ..OperationError::new(kind, error.to_string())
        }
    }
}

/// Only within one ZFS pool does `copy_file_range` share blocks. Elsewhere a filesystem that can
/// share did so at the clone.
fn placed_as(method: PlacementMethod, one_pool: impl Fn() -> bool) -> PlacedAs {
    match method {
        PlacementMethod::Hardlink => PlacedAs::HardLink,
        PlacementMethod::Reflink => PlacedAs::Shared,
        PlacementMethod::BlockShare if one_pool() => PlacedAs::Shared,
        PlacementMethod::BlockShare | PlacementMethod::Copy => PlacedAs::Copy,
        PlacementMethod::Move => PlacedAs::Move,
    }
}

fn describe(fell_back: &[Fallback]) -> String {
    let parts: Vec<String> = fell_back
        .iter()
        .map(|f| format!("{} ({})", f.method, f.error))
        .collect();
    parts.join(", ")
}

impl Placement {
    /// Runs on the blocking pool: a copy can take minutes.
    pub async fn place(self) -> Result<Placed, PlacementError> {
        self.place_retiring(None).await
    }

    /// [`Self::place`], with `retire` naming the placing file once it is written.
    pub async fn place_retiring(self, retire: Option<Retire>) -> Result<Placed, PlacementError> {
        tokio::task::spawn_blocking(move || self.place_with(write_temp, rename_noreplace, retire))
            .await
            .map_err(|_| PlacementError::Panicked)?
    }

    /// `attempt` writes the source to a fresh temporary path by one method; `rename`
    /// names it without replacing, or says the filesystem cannot.
    pub(super) fn place_with(
        &self,
        attempt: impl Fn(PlacementMethod, &Path, &Path) -> io::Result<()>,
        rename: impl Fn(&Path, &Path) -> io::Result<()>,
        retire: Option<Retire>,
    ) -> Result<Placed, PlacementError> {
        self.place_on(
            crate::placer::filesystem::zfs_pool_of,
            attempt,
            rename,
            retire,
        )
    }

    pub(super) fn place_on(
        &self,
        zfs_pool: impl Fn(&Path) -> Option<String>,
        attempt: impl Fn(PlacementMethod, &Path, &Path) -> io::Result<()>,
        rename: impl Fn(&Path, &Path) -> io::Result<()>,
        mut retire: Option<Retire>,
    ) -> Result<Placed, PlacementError> {
        if self.methods.is_empty() {
            return Err(PlacementError::NoMethods);
        }
        let io_error = |path: &Path| {
            let path = path.to_path_buf();
            move |source| PlacementError::Io { path, source }
        };
        let destination = self.destination.as_path();
        // Resolved so a hardlink links the file, not a symlink whose relative target
        // breaks in the Library.
        let source =
            fs::canonicalize(self.source.as_path()).map_err(io_error(self.source.as_path()))?;
        let metadata = fs::metadata(&source).map_err(io_error(&source))?;
        if !metadata.is_file() {
            return Err(PlacementError::NotAFile(source));
        }
        // Beside the destination: rename is only atomic within one filesystem.
        let Some(temp) = self.destination.placing_path(&self.job) else {
            return Err(PlacementError::NoFileName(destination.to_path_buf()));
        };
        let directory = match destination.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        fs::create_dir_all(directory).map_err(io_error(directory))?;

        let mut fell_back = Vec::new();
        let mut methods: VecDeque<PlacementMethod> = self.methods.iter().copied().collect();
        let mut clone_tries = 0;
        while let Some(method) = methods.pop_front() {
            if method == PlacementMethod::BlockShare
                && let Some(error) = across_pools(&zfs_pool, &source, directory)
            {
                fell_back.push(Fallback { method, error });
                continue;
            }
            // A crash's leftover, or the method before's: this Job's own, and it is the
            // one placing now.
            confined::remove_file(directory, &temp).map_err(io_error(&temp))?;
            // Asked at each attempt: the Download was listed long before, and a copy that
            // failed took its time.
            let given = self.source.as_path();
            if self.source.leads_outside()
                || fs::canonicalize(given).map_err(io_error(given))? != source
            {
                return Err(PlacementError::LeadsOutside(given.to_path_buf()));
            }
            match attempt(method, &source, &temp) {
                Ok(()) => {
                    let replaced = match retire.take().map(|retire| retire(&temp)) {
                        Some(Ok(replaced)) => replaced,
                        None => false,
                        Some(Err(source)) => {
                            let _ = confined::remove_file(directory, &temp);
                            let path = destination.to_path_buf();
                            return Err(PlacementError::Retire { path, source });
                        }
                    };
                    let published = if replaced {
                        Ok(())
                    } else {
                        publish(&temp, destination, &rename, link)
                    };
                    // Gone after a rename; after a hard link, or the same file already
                    // there, the placing name is left.
                    let _ = confined::remove_file(directory, &temp);
                    match published {
                        Ok(()) => {}
                        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                            return Err(PlacementError::Taken(destination.to_path_buf()));
                        }
                        Err(error) => return Err(io_error(destination)(error)),
                    }
                    // Makes the new name durable. The file is already in place, so a
                    // failure here is not worth failing the placement over. Before an old file
                    // goes for it, the engine asks the disk again (`guard::confirm`).
                    let _ = File::open(directory).and_then(|d| disk::sync(&d));
                    return Ok(Placed {
                        method,
                        placed_as: placed_as(method, || one_pool(&zfs_pool, &source, directory)),
                        bytes: metadata.len(),
                        fell_back,
                    });
                }
                Err(error) => {
                    let _ = confined::remove_file(directory, &temp);
                    if method == PlacementMethod::Reflink
                        && error.kind() == io::ErrorKind::WouldBlock
                    {
                        clone_tries += 1;
                        if clone_tries < CLONE_TRIES {
                            std::thread::sleep(CLONE_WAIT);
                            methods.push_front(method);
                            continue;
                        }
                    }
                    if !falls_back(method, &error) {
                        return Err(PlacementError::Method {
                            method,
                            source: error,
                        });
                    }
                    fell_back.push(Fallback {
                        method,
                        error: error.to_string(),
                    });
                }
            }
        }
        Err(PlacementError::Unsupported(fell_back))
    }
}

/// Why `block_share` cannot share from `source` into `directory`: they are on two ZFS pools.
/// ZFS clones only within a pool; across two, `copy_file_range` still succeeds, as a slow
/// copy in the kernel.
fn across_pools(
    zfs_pool: impl Fn(&Path) -> Option<String>,
    source: &Path,
    directory: &Path,
) -> Option<String> {
    let from = zfs_pool(source)?;
    let to = zfs_pool(directory)?;
    (from != to).then(|| format!("source pool {from}, destination pool {to}"))
}

/// Whether both are known to be on the same ZFS pool.
fn one_pool(zfs_pool: impl Fn(&Path) -> Option<String>, source: &Path, directory: &Path) -> bool {
    let from = zfs_pool(source);
    from.is_some() && from == zfs_pool(directory)
}

/// Gives `temp` the name `destination`, never replacing a file there: a rename that refuses
/// to replace, else a hard link, which never replaces either, else [`claim`]: macOS has
/// neither of the first two on exFAT. The next is tried whatever the error, as each filesystem
/// refuses in its own way. `AlreadyExists` when the name is taken, unless by `temp`'s own file.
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
        Err(error) if error.kind() == AlreadyExists => already_there(temp, destination, error),
        Err(_) => {
            claim(destination)?;
            take_claimed(temp, destination)
        }
        Ok(()) => Ok(()),
    }
}

/// Makes an empty file at `destination`; `AlreadyExists` when anything is there.
fn claim(destination: &Path) -> io::Result<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .map(drop)
}

/// Renames `temp` over the empty file [`claim`] made. One written to since is a person's, and
/// is kept. Its inode is not compared: exFAT gives an empty file none that lasts.
#[allow(
    clippy::disallowed_methods,
    reason = "replaces only an empty file, the one claim made"
)]
fn take_claimed(temp: &Path, destination: &Path) -> io::Result<()> {
    let claimed = fs::symlink_metadata(destination)?;
    if !claimed.is_file() || claimed.len() != 0 {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(temp, destination).inspect_err(|_| {
        if let Some(directory) = destination.parent() {
            let _ = confined::remove_file(directory, destination);
        }
    })
}

/// A destination that is already `temp`'s own file, as a hard link placed twice is, is
/// placed; anything else there is `error`.
fn already_there(temp: &Path, destination: &Path, error: io::Error) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    if error.kind() != io::ErrorKind::AlreadyExists {
        return Err(error);
    }
    let identity = |path| fs::symlink_metadata(path).map(|m| (m.dev(), m.ino()));
    match (identity(temp), identity(destination)) {
        (Ok(ours), Ok(there)) if ours == there => Ok(()),
        _ => Err(error),
    }
}

#[allow(
    clippy::disallowed_methods,
    reason = "a rename that fails rather than replace a file at to"
)]
pub(super) fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
}

#[allow(
    clippy::disallowed_methods,
    reason = "a new name only; fails if `to` exists"
)]
fn link(from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to)
}

/// What only some mounts refuse, so that a test can.
trait Mount {
    fn seek(&self, file: &File, to: rustix::fs::SeekFrom) -> rustix::io::Result<u64> {
        rustix::fs::seek(file, to)
    }

    fn set_mode(&self, file: &File, mode: fs::Permissions) -> io::Result<()> {
        file.set_permissions(mode)
    }

    fn sync(&self, file: &File) -> io::Result<()> {
        disk::sync(file)
    }
}

struct Mounted;

impl Mount for Mounted {}

pub(super) fn write_temp(method: PlacementMethod, source: &Path, temp: &Path) -> io::Result<()> {
    write_temp_on(&Mounted, method, source, temp)
}

#[allow(
    clippy::disallowed_methods,
    reason = "hard_link makes a new name only; it fails if the temporary name exists. A move \
              renames a file Bowerbird made onto the placing name, which was just removed"
)]
fn write_temp_on(
    mount: &impl Mount,
    method: PlacementMethod,
    source: &Path,
    temp: &Path,
) -> io::Result<()> {
    let fill: &dyn Fn(&File, &File, u64) -> io::Result<()> = match method {
        PlacementMethod::Hardlink => return fs::hard_link(source, temp),
        PlacementMethod::Move => return fs::rename(source, temp),
        PlacementMethod::BlockShare => &block_share,
        PlacementMethod::Reflink => &reflink,
        PlacementMethod::Copy => &|input, output, len| plain_copy(mount, input, output, len),
    };
    let input = File::open(source)?;
    let metadata = input.metadata()?;
    let output = OpenOptions::new().write(true).create_new(true).open(temp)?;
    fill(&input, &output, metadata.len())?;
    // The file is whole without it. An SMB, exFAT or FAT mount can refuse a mode, each in its
    // own way, and then the one it gives stands.
    if let Err(error) = mount.set_mode(&output, metadata.permissions()) {
        tracing::debug!(path = %temp.display(), %error, "setting a placed file's mode");
    }
    // Data on disk before the rename publishes the name; otherwise a crash can leave the
    // destination name pointing at a hole. An NFS mount says only here that its disk is full.
    mount.sync(&output)
}

/// ZFS answers `FICLONE` with `EAGAIN` for a file whose data is not on disk yet, which takes it
/// a few seconds. Then the next method places it.
const CLONE_TRIES: u32 = 3;
/// Slept on the blocking pool.
const CLONE_WAIT: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 2 });

/// A multiple of every ZFS record size, so each round starts on a record boundary.
#[cfg(target_os = "linux")]
const ROUND: u64 = 1 << 30;

#[cfg(target_os = "linux")]
fn block_share(input: &File, output: &File, len: u64) -> io::Result<()> {
    let mut offset_in = 0;
    let mut offset_out = 0;
    while offset_in < len {
        let round = usize::try_from((len - offset_in).min(ROUND))
            .map_err(|_| io::Error::other("round exceeds usize"))?;
        let copied = rustix::fs::copy_file_range(
            input,
            Some(&mut offset_in),
            output,
            Some(&mut offset_out),
            round,
        )?;
        if copied == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "source shrank during the copy",
            ));
        }
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn block_share(_: &File, _: &File, _: u64) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "copy_file_range is Linux-only",
    ))
}

#[cfg(target_os = "linux")]
fn reflink(input: &File, output: &File, _: u64) -> io::Result<()> {
    Ok(rustix::fs::ioctl_ficlone(output, input)?)
}

#[cfg(not(target_os = "linux"))]
fn reflink(_: &File, _: &File, _: u64) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "FICLONE is Linux-only",
    ))
}

/// Holes stay holes; a filesystem that cannot say where they are gets every byte.
fn plain_copy(mount: &impl Mount, input: &File, output: &File, len: u64) -> io::Result<()> {
    use rustix::fs::SeekFrom;
    use rustix::io::Errno;
    let mut buffer = vec![0; 1 << 20];
    let mut at = 0;
    while at < len {
        let data = match mount.seek(input, SeekFrom::Data(at)) {
            Ok(data) => data,
            // ENXIO: no data from `at` on, the rest is a hole.
            Err(Errno::NXIO) => break,
            // A file that cannot be read fails in the copy.
            Err(_) => {
                copy_range(input, output, &mut buffer, at, len)?;
                break;
            }
        };
        let hole = mount
            .seek(input, SeekFrom::Hole(data))
            .map_or(len, |hole| hole.min(len));
        copy_range(input, output, &mut buffer, data, hole)?;
        at = hole;
    }
    output.set_len(len)
}

fn copy_range(
    input: &File,
    output: &File,
    buffer: &mut [u8],
    mut at: u64,
    end: u64,
) -> io::Result<()> {
    use std::os::unix::fs::FileExt;
    while at < end {
        let want = usize::try_from(end - at)
            .unwrap_or(usize::MAX)
            .min(buffer.len());
        let read = match input.read_at(&mut buffer[..want], at) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "source shrank during the copy",
                ));
            }
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        output.write_all_at(&buffer[..read], at)?;
        at += read as u64;
    }
    Ok(())
}

#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "tests stand in for placement methods"
)]
mod tests {
    use std::os::unix::fs::MetadataExt;

    use bowerbird_core::plugin::is_placing_name;

    use crate::placer::filesystem::{Device, tests::MOUNTINFO, zfs_pool};

    use super::*;

    struct Dir {
        dir: tempfile::TempDir,
    }

    impl Dir {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            fs::write(dir.path().join("source"), b"film").unwrap();
            Self { dir }
        }

        fn path(&self, name: &str) -> PathBuf {
            self.dir.path().join(name)
        }

        fn placement(&self, methods: &[PlacementMethod]) -> Placement {
            Placement {
                source: SourcePath::in_download(self.dir.path(), self.path("source")),
                destination: DestinationPath::new(self.path("library/film.mkv")),
                job: JobId::generate(),
                methods: methods.to_vec(),
            }
        }

        /// Everything in the destination directory, to catch leftover placing files.
        fn library(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(self.path("library"))
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    impl Placement {
        fn place_by(
            &self,
            attempt: impl Fn(PlacementMethod, &Path, &Path) -> io::Result<()>,
        ) -> Result<Placed, PlacementError> {
            self.place_with(attempt, rename_noreplace, None)
        }
    }

    fn os_error(kind: io::ErrorKind) -> io::Error {
        io::Error::from(kind)
    }

    #[test]
    fn each_method_is_tried_in_order_and_the_first_that_works_places() {
        use PlacementMethod::{BlockShare, Copy, Hardlink, Reflink};
        for works in 0..PlacementMethod::ORDER.len() {
            let dir = Dir::new();
            let (refused, expected) = PlacementMethod::ORDER.split_at(works);
            let placed = dir
                .placement(&PlacementMethod::ORDER)
                .place_by(|method, source, temp| match method {
                    _ if !refused.contains(&method) => fs::copy(source, temp).map(drop),
                    Hardlink => Err(os_error(io::ErrorKind::PermissionDenied)),
                    _ => Err(os_error(io::ErrorKind::CrossesDevices)),
                })
                .unwrap();
            assert_eq!(placed.method, expected[0]);
            let skipped: Vec<_> = placed.fell_back.iter().map(|f| f.method).collect();
            assert_eq!(skipped, refused);
            assert_eq!(fs::read(dir.path("library/film.mkv")).unwrap(), b"film");
            assert_eq!(dir.library(), ["film.mkv"], "no placing file left");
        }
        assert_eq!(
            PlacementMethod::ORDER,
            [Hardlink, Reflink, BlockShare, Copy]
        );
    }

    /// Each method tried, in order, while `FICLONE` answers `EAGAIN` the first `busy` times.
    fn place_while_not_on_disk(busy: usize) -> (Placed, Vec<PlacementMethod>) {
        let dir = Dir::new();
        let tried = std::cell::RefCell::new(Vec::new());
        let placed = dir
            .placement(&PlacementMethod::ORDER)
            .place_by(|method, source, temp| {
                let mut tried = tried.borrow_mut();
                tried.push(method);
                let clones = tried.iter().filter(|m| **m == PlacementMethod::Reflink);
                match method {
                    PlacementMethod::Hardlink => Err(os_error(io::ErrorKind::CrossesDevices)),
                    PlacementMethod::Reflink if clones.count() <= busy => {
                        Err(rustix::io::Errno::AGAIN.into())
                    }
                    _ => fs::copy(source, temp).map(drop),
                }
            })
            .unwrap();
        assert_eq!(dir.library(), ["film.mkv"], "no placing file left");
        (placed, tried.into_inner())
    }

    /// 5.56: a filesystem that gives no size is not a full one.
    #[test]
    fn a_filesystem_of_no_size_does_not_read_as_full() {
        assert_eq!(free_of(0, 0, 4096), None);
        assert_eq!(free_of(10, 0, 4096), Some(0));
        assert_eq!(free_of(10, 2, 4096), Some(8192));
    }

    #[test]
    fn a_clone_of_a_file_not_on_disk_yet_is_tried_again() {
        use PlacementMethod::{Hardlink, Reflink};
        let (placed, tried) = place_while_not_on_disk(2);
        assert_eq!(placed.method, Reflink);
        assert_eq!(tried, [Hardlink, Reflink, Reflink, Reflink]);
        assert_eq!(placed.fell_back.len(), 1, "{:?}", placed.fell_back);
    }

    #[test]
    fn a_clone_never_ready_goes_on_to_copy_file_range() {
        use PlacementMethod::{BlockShare, Hardlink, Reflink};
        let (placed, tried) = place_while_not_on_disk(usize::MAX);
        assert_eq!(placed.method, BlockShare);
        assert_eq!(tried, [Hardlink, Reflink, Reflink, Reflink, BlockShare]);
        let skipped: Vec<_> = placed.fell_back.iter().map(|f| f.method).collect();
        assert_eq!(skipped, [Hardlink, Reflink]);
    }

    /// Places with the source on device `source` and the Library on `library`. As between two
    /// real datasets, `copy_file_range` succeeds, and a hard link and `FICLONE` cross devices.
    fn place_across(source: Device, library: Device) -> Placed {
        let dir = Dir::new();
        let pool_of = |path: &Path| {
            let device = if path.ends_with("library") {
                library
            } else {
                source
            };
            zfs_pool(MOUNTINFO, device).map(str::to_owned)
        };
        dir.placement(&PlacementMethod::ORDER)
            .place_on(
                pool_of,
                |method, source, temp| match method {
                    PlacementMethod::Hardlink | PlacementMethod::Reflink => {
                        Err(os_error(io::ErrorKind::CrossesDevices))
                    }
                    _ => fs::copy(source, temp).map(drop),
                },
                rename_noreplace,
                None,
            )
            .unwrap()
    }

    #[test]
    fn between_two_zfs_pools_it_is_a_copy() {
        // pool/downloads into vault/media/films.
        let placed = place_across((0, 50), (0, 51));
        assert_eq!(placed.placed_as, PlacedAs::Copy);
        assert_eq!(placed.method, PlacementMethod::Copy);
        let shared = placed.fell_back.last().unwrap();
        assert_eq!(shared.method, PlacementMethod::BlockShare);
        assert!(
            shared.error.contains("pool") && shared.error.contains("vault"),
            "{shared:?}"
        );
    }

    #[test]
    fn between_datasets_of_one_pool_copy_file_range_places_it() {
        // vault/media/films and vault, the pool's root dataset.
        let placed = place_across((0, 52), (0, 51));
        assert_eq!(placed.method, PlacementMethod::BlockShare);
        assert_eq!(placed.placed_as, PlacedAs::Shared);
    }

    #[test]
    fn a_pool_it_cannot_name_is_tried() {
        // ext4 into ZFS: copy_file_range decides.
        let placed = place_across((0, 21), (0, 51));
        assert_eq!(placed.method, PlacementMethod::BlockShare);
        assert_eq!(placed.placed_as, PlacedAs::Copy);
    }

    #[test]
    fn a_move_is_a_rename_onto_the_destination() {
        let dir = Dir::new();
        let inode = fs::metadata(dir.path("source")).unwrap().ino();
        let placed = dir
            .placement(&[PlacementMethod::Move, PlacementMethod::Copy])
            .place_by(write_temp)
            .unwrap();
        assert_eq!(placed.method, PlacementMethod::Move);
        let there = fs::metadata(dir.path("library/film.mkv")).unwrap();
        assert_eq!((there.ino(), there.len()), (inode, 4));
        assert!(!dir.path("source").exists());
        assert_eq!(dir.library(), ["film.mkv"], "no placing file left");
    }

    /// The source stays for the copy; the engine removes it with the Unpack folder.
    #[test]
    fn a_move_across_filesystems_falls_back_to_a_copy() {
        let dir = Dir::new();
        let placed = dir
            .placement(&[PlacementMethod::Move, PlacementMethod::Copy])
            .place_by(|method, source, temp| match method {
                PlacementMethod::Move => Err(os_error(io::ErrorKind::CrossesDevices)),
                _ => write_temp(method, source, temp),
            })
            .unwrap();
        assert_eq!(placed.method, PlacementMethod::Copy);
        assert_eq!(placed.fell_back[0].method, PlacementMethod::Move);
        assert_eq!(fs::read(dir.path("source")).unwrap(), b"film");
    }

    #[test]
    fn real_failure_stops_and_cleans_up() {
        let dir = Dir::new();
        let result = dir
            .placement(&PlacementMethod::APART)
            .place_by(|_, _, temp| {
                fs::write(temp, b"partial")?;
                Err(os_error(io::ErrorKind::StorageFull))
            });
        assert!(
            matches!(
                result,
                Err(PlacementError::Method {
                    method: PlacementMethod::Reflink,
                    ..
                })
            ),
            "{result:?}"
        );
        assert!(dir.library().is_empty(), "{:?}", dir.library());
    }

    /// No list of errors a filesystem may refuse with: a file a plain copy can place is placed.
    #[test]
    fn whatever_a_method_is_refused_with_the_next_is_tried() {
        use rustix::io::Errno;
        for errno in [
            Errno::IO,
            Errno::INVAL,
            Errno::ACCESS,
            Errno::NOSYS,
            Errno::OPNOTSUPP,
            Errno::BUSY,
        ] {
            let dir = Dir::new();
            let methods = [&[PlacementMethod::Move][..], &PlacementMethod::ORDER].concat();
            let placed = dir.placement(&methods).place_with(
                |method, source, temp| match method {
                    PlacementMethod::Copy => write_temp(method, source, temp),
                    _ => Err(errno.into()),
                },
                |_, _| Err(errno.into()),
                None,
            );
            assert_eq!(placed.unwrap().method, PlacementMethod::Copy, "{errno}");
            assert_eq!(fs::read(dir.path("library/film.mkv")).unwrap(), b"film");
            assert_eq!(dir.library(), ["film.mkv"], "{errno}: no placing file left");
        }
    }

    /// The disk's own answer, not that no method works.
    #[test]
    fn a_failed_copy_says_what_the_disk_said() {
        let dir = Dir::new();
        let result = dir
            .placement(&PlacementMethod::ORDER)
            .place_by(|_, _, _| Err(os_error(io::ErrorKind::ReadOnlyFilesystem)));
        let error = OperationError::from(result.unwrap_err());
        assert_eq!(error.disk_fault, Some(DiskFault::ReadOnly), "{error}");
        // A mount read-only by its flag refuses before any method: at the folder it would make,
        // or at a leftover it would remove.
        let before = PlacementError::Io {
            path: dir.path("library"),
            source: os_error(io::ErrorKind::ReadOnlyFilesystem),
        };
        let error = OperationError::from(before);
        assert_eq!(error.disk_fault, Some(DiskFault::ReadOnly), "{error}");
    }

    /// A mount that answers these calls with an error, and does the rest.
    #[derive(Default)]
    struct Refuses {
        map: Option<rustix::io::Errno>,
        mode: Option<rustix::io::Errno>,
        sync: Option<rustix::io::Errno>,
    }

    impl Mount for Refuses {
        fn seek(&self, file: &File, to: rustix::fs::SeekFrom) -> rustix::io::Result<u64> {
            self.map.map_or_else(|| Mounted.seek(file, to), Err)
        }

        fn set_mode(&self, file: &File, mode: fs::Permissions) -> io::Result<()> {
            (self.mode).map_or_else(|| Mounted.set_mode(file, mode), |errno| Err(errno.into()))
        }

        fn sync(&self, file: &File) -> io::Result<()> {
            (self.sync).map_or_else(|| Mounted.sync(file), |errno| Err(errno.into()))
        }
    }

    #[test]
    fn a_mount_without_modes_or_a_map_of_holes_gets_the_whole_file() {
        use rustix::io::Errno;
        for errno in [Errno::PERM, Errno::NOTSUP, Errno::INVAL, Errno::IO] {
            let dir = Dir::new();
            let film = [&b"start"[..], &[0; 3 << 20], b"end"].concat();
            fs::write(dir.path("source"), &film).unwrap();
            let mount = Refuses {
                map: Some(errno),
                mode: Some(errno),
                sync: None,
            };
            dir.placement(&[PlacementMethod::Copy])
                .place_by(|method, source, temp| write_temp_on(&mount, method, source, temp))
                .unwrap();
            let placed = fs::read(dir.path("library/film.mkv")).unwrap();
            assert!(placed == film, "{errno}: {} bytes", placed.len());
            assert_eq!(dir.library(), ["film.mkv"], "{errno}");
        }
    }

    /// Every write went well, as on NFS: the file is not in the library, and no other method is
    /// tried.
    #[test]
    fn a_disk_full_only_at_the_sync_places_nothing_and_says_so() {
        use rustix::io::Errno;
        for errno in [Errno::NOSPC, Errno::DQUOT] {
            let dir = Dir::new();
            let mount = Refuses {
                sync: Some(errno),
                ..Refuses::default()
            };
            let result = dir
                .placement(&[PlacementMethod::Copy])
                .place_by(|method, source, temp| write_temp_on(&mount, method, source, temp));
            let error = OperationError::from(result.unwrap_err());
            assert_eq!(error.disk_fault, Some(DiskFault::Full), "{error}");
            assert!(dir.library().is_empty(), "{errno}: {:?}", dir.library());
            assert_eq!(fs::read(dir.path("source")).unwrap(), b"film");
        }
    }

    #[test]
    fn all_unsupported_reports_each() {
        let dir = Dir::new();
        let result = dir
            .placement(&[PlacementMethod::BlockShare, PlacementMethod::Hardlink])
            .place_by(|_, _, _| Err(os_error(io::ErrorKind::CrossesDevices)));
        let Err(PlacementError::Unsupported(fell_back)) = result else {
            panic!("{result:?}");
        };
        assert_eq!(fell_back.len(), 2, "{fell_back:?}");
    }

    #[test]
    fn rejects_bad_input() {
        let dir = Dir::new();
        assert!(matches!(
            dir.placement(&[])
                .place_with(write_temp, rename_noreplace, None),
            Err(PlacementError::NoMethods)
        ));
        let directory = Placement {
            source: SourcePath::in_folder(dir.dir.path(), dir.dir.path()),
            destination: DestinationPath::new(dir.path("x")),
            job: JobId::generate(),
            methods: vec![PlacementMethod::Copy],
        };
        assert!(matches!(
            directory.place_with(write_temp, rename_noreplace, None),
            Err(PlacementError::NotAFile(_))
        ));
    }

    /// A link put in place of the source, before the placement or while an earlier method was
    /// tried, is refused by every method, and nothing is left at the destination.
    #[test]
    fn a_source_swapped_for_a_link_out_of_its_root_is_refused() {
        let swap = |dir: &Dir| {
            fs::write(dir.path("elsewhere"), b"private").unwrap();
            fs::remove_file(dir.path("source")).unwrap();
            std::os::unix::fs::symlink(dir.path("elsewhere"), dir.path("source")).unwrap();
        };
        for method in [
            PlacementMethod::Hardlink,
            PlacementMethod::Copy,
            PlacementMethod::Move,
        ] {
            let dir = Dir::new();
            swap(&dir);
            let placed = dir
                .placement(&[method])
                .place_with(write_temp, rename_noreplace, None);
            assert!(
                matches!(placed, Err(PlacementError::LeadsOutside(_))),
                "{method}: {placed:?}"
            );
            assert_eq!(dir.library(), Vec::<String>::new(), "{method}");
            assert_eq!(fs::read(dir.path("elsewhere")).unwrap(), b"private");

            let dir = Dir::new();
            let first_fails = |tried, source: &Path, temp: &Path| {
                if tried == PlacementMethod::Reflink {
                    swap(&dir);
                    return Err(io::ErrorKind::Unsupported.into());
                }
                write_temp(tried, source, temp)
            };
            let placed = dir
                .placement(&[PlacementMethod::Reflink, method])
                .place_with(first_fails, rename_noreplace, None);
            assert!(
                matches!(placed, Err(PlacementError::LeadsOutside(_))),
                "{method}, swapped midway: {placed:?}"
            );
            assert_eq!(dir.library(), Vec::<String>::new(), "{method}");
        }
    }

    #[test]
    fn hardlink_shares_the_inode_and_placing_it_again_is_done() {
        let dir = Dir::new();
        let placed = dir
            .placement(&[PlacementMethod::Hardlink])
            .place_with(write_temp, rename_noreplace, None)
            .unwrap();
        assert_eq!(placed.method, PlacementMethod::Hardlink);
        let inode = |name| fs::metadata(dir.path(name)).unwrap().ino();
        assert_eq!(inode("source"), inode("library/film.mkv"));
        // The same inode already there is placed, and the placing link is not stranded.
        dir.placement(&[PlacementMethod::Hardlink])
            .place_with(write_temp, rename_noreplace, None)
            .unwrap();
        assert_eq!(dir.library(), ["film.mkv"]);
    }

    /// A file put at the destination after the Guard checked it, by any method: kept, and
    /// the placement fails with nothing of its own left.
    #[test]
    fn a_file_already_at_the_destination_is_never_replaced() {
        for method in [PlacementMethod::Hardlink, PlacementMethod::Copy] {
            let dir = Dir::new();
            fs::create_dir(dir.path("library")).unwrap();
            fs::write(dir.path("library/film.mkv"), b"a person's").unwrap();
            let result = dir
                .placement(&[method])
                .place_with(write_temp, rename_noreplace, None);
            assert!(
                matches!(result, Err(PlacementError::Taken(_))),
                "{result:?}"
            );
            assert_eq!(
                fs::read(dir.path("library/film.mkv")).unwrap(),
                b"a person's"
            );
            assert_eq!(dir.library(), ["film.mkv"]);
        }
    }

    /// A filesystem without a rename that refuses to replace: a hard link and an unlink,
    /// which never replaces either.
    #[test]
    fn without_a_noreplace_rename_it_links_and_still_never_replaces() {
        let unsupported = |_: &Path, _: &Path| Err(io::Error::from(io::ErrorKind::Unsupported));
        let dir = Dir::new();
        let placement = dir.placement(&[PlacementMethod::Copy]);
        let placed = placement.place_with(write_temp, unsupported, None).unwrap();
        assert_eq!(placed.method, PlacementMethod::Copy);
        assert_eq!(fs::read(dir.path("library/film.mkv")).unwrap(), b"film");
        assert_eq!(dir.library(), ["film.mkv"], "no placing file left");

        fs::write(dir.path("library/film.mkv"), b"a person's").unwrap();
        let result = placement.place_with(write_temp, unsupported, None);
        assert!(
            matches!(result, Err(PlacementError::Taken(_))),
            "{result:?}"
        );
        assert_eq!(
            fs::read(dir.path("library/film.mkv")).unwrap(),
            b"a person's"
        );
        assert_eq!(dir.library(), ["film.mkv"]);
    }

    /// Neither a noreplace rename nor a hard link, as exFAT on macOS: placed all the same,
    /// and a file there, before or since the name was claimed, is kept.
    #[test]
    fn with_neither_it_is_placed_and_still_never_replaces() {
        let dir = Dir::new();
        fs::create_dir(dir.path("library")).unwrap();
        let (temp, film) = (
            dir.path("library/.film.mkv.x"),
            dir.path("library/film.mkv"),
        );
        for refusal in [
            io::ErrorKind::Unsupported.into(),
            io::ErrorKind::PermissionDenied.into(),
            io::Error::from(rustix::io::Errno::NOTSUP),
            io::Error::from(rustix::io::Errno::IO),
        ] {
            let code = refusal.raw_os_error();
            let refused = |_: &Path, _: &Path| {
                Err(code.map_or_else(|| refusal.kind().into(), io::Error::from_raw_os_error))
            };
            fs::write(&temp, b"new").unwrap();
            publish(&temp, &film, refused, refused).unwrap();
            assert_eq!(fs::read(&film).unwrap(), b"new", "{refusal}");
            assert_eq!(dir.library(), ["film.mkv"], "{refusal}");

            fs::write(&temp, b"new").unwrap();
            fs::write(&film, b"a person's").unwrap();
            for result in [
                publish(&temp, &film, refused, refused),
                take_claimed(&temp, &film),
            ] {
                assert_eq!(result.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
                assert_eq!(fs::read(&film).unwrap(), b"a person's", "{refusal}");
            }
            fs::remove_file(&film).unwrap();
        }
        // The claim goes when the rename fails, so the next try finds the name free.
        claim(&film).unwrap();
        fs::remove_file(&temp).unwrap();
        take_claimed(&temp, &film).unwrap_err();
        assert!(dir.library().is_empty());
    }

    /// A held file at the destination, for an upgrade under the same name.
    fn holding(dir: &Dir) -> PathBuf {
        fs::create_dir(dir.path("library")).unwrap();
        fs::write(dir.path("library/film.mkv"), b"old").unwrap();
        dir.path("library/film.mkv")
    }

    /// A failed copy or a failed rename over the held file keeps the held file as
    /// it was and leaves no placing file.
    #[test]
    fn a_failed_upgrade_under_the_same_name_keeps_the_held_file() {
        let retire_fails = || -> Retire {
            Box::new(|temp: &Path| {
                assert_eq!(fs::read(temp).unwrap(), b"film", "whole first");
                Err(io::Error::other("rename: input/output error"))
            })
        };

        let dir = Dir::new();
        let held = holding(&dir);
        let copy_fails = |_: PlacementMethod, _: &Path, temp: &Path| {
            fs::write(temp, b"fi")?;
            Err(io::Error::from(io::ErrorKind::StorageFull))
        };
        let result = dir.placement(&[PlacementMethod::Copy]).place_with(
            copy_fails,
            rename_noreplace,
            Some(retire_fails()),
        );
        assert!(
            matches!(result, Err(PlacementError::Method { .. })),
            "{result:?}"
        );
        assert_eq!(fs::read(&held).unwrap(), b"old");
        assert_eq!(dir.library(), ["film.mkv"]);

        let dir = Dir::new();
        let held = holding(&dir);
        let result = dir.placement(&[PlacementMethod::Copy]).place_with(
            write_temp,
            rename_noreplace,
            Some(retire_fails()),
        );
        assert!(
            matches!(result, Err(PlacementError::Retire { .. })),
            "{result:?}"
        );
        assert_eq!(fs::read(&held).unwrap(), b"old");
        assert_eq!(dir.library(), ["film.mkv"]);
    }

    /// The new file takes the held file's name only once it is whole, by `retire`'s rename.
    #[test]
    fn an_upgrade_under_the_same_name_replaces_the_held_file() {
        let dir = Dir::new();
        let held = holding(&dir);
        let placement = dir.placement(&[PlacementMethod::Copy]);
        let at = held.clone();
        let retire: Retire = Box::new(move |temp: &Path| {
            assert_eq!(fs::read(temp).unwrap(), b"film", "whole first");
            assert_eq!(fs::read(&at).unwrap(), b"old", "held until then");
            fs::rename(temp, &at).map(|()| true)
        });
        placement
            .place_with(write_temp, rename_noreplace, Some(retire))
            .unwrap();
        assert_eq!(fs::read(&held).unwrap(), b"film");
        assert_eq!(dir.library(), ["film.mkv"]);
    }

    /// A held file gone before the rename: placed as any new file. Another file there
    /// now: kept, and a conflict.
    #[test]
    fn a_held_file_gone_or_changed_before_the_rename() {
        let dir = Dir::new();
        let placement = dir.placement(&[PlacementMethod::Copy]);
        let gone: Retire = Box::new(|_: &Path| Ok(false));
        placement
            .place_with(write_temp, rename_noreplace, Some(gone))
            .unwrap();
        assert_eq!(fs::read(dir.path("library/film.mkv")).unwrap(), b"film");

        let dir = Dir::new();
        let held = holding(&dir);
        let changed: Retire =
            Box::new(|_: &Path| Err(io::Error::from(io::ErrorKind::AlreadyExists)));
        let error = dir
            .placement(&[PlacementMethod::Copy])
            .place_with(write_temp, rename_noreplace, Some(changed))
            .unwrap_err();
        assert_eq!(OperationError::from(error).kind, ErrorKind::Conflict);
        assert_eq!(fs::read(&held).unwrap(), b"old");
        assert_eq!(dir.library(), ["film.mkv"]);
    }

    #[test]
    fn copy_is_independent() {
        let dir = Dir::new();
        let placed = dir
            .placement(&[PlacementMethod::Copy])
            .place_with(write_temp, rename_noreplace, None)
            .unwrap();
        assert_eq!((placed.method, placed.bytes), (PlacementMethod::Copy, 4));
        fs::write(dir.path("library/film.mkv"), b"edited").unwrap();
        assert_eq!(fs::read(dir.path("source")).unwrap(), b"film");
    }

    /// A copy keeps the source's holes, and its data where it was.
    #[test]
    fn copy_keeps_holes() {
        use std::os::unix::fs::FileExt;
        const LEN: u64 = 64 << 20;
        let dir = Dir::new();
        let source = File::create(dir.path("source")).unwrap();
        source.set_len(LEN).unwrap();
        source.write_all_at(b"middle", LEN / 2).unwrap();
        source.write_all_at(b"end", LEN - 3).unwrap();
        disk::sync(&source).unwrap();
        let on_disk = |path: &Path| fs::metadata(path).unwrap().blocks() * 512;

        let placed = dir
            .placement(&[PlacementMethod::Copy])
            .place_with(write_temp, rename_noreplace, None)
            .unwrap();
        assert_eq!((placed.method, placed.bytes), (PlacementMethod::Copy, LEN));
        let film = dir.path("library/film.mkv");
        assert!(on_disk(&film) < 1 << 20, "{} bytes on disk", on_disk(&film));
        let copied = File::open(&film).unwrap();
        let read = |at: u64, len: usize| {
            let mut buffer = vec![0xff; len];
            copied.read_exact_at(&mut buffer, at).unwrap();
            buffer
        };
        assert_eq!(read(0, 4096), vec![0; 4096]);
        assert_eq!(read(LEN / 2, 6), b"middle");
        assert_eq!(read(LEN - 3, 3), b"end");
    }

    /// A crash mid-copy leaves the Job's placing file; placing again replaces it, and
    /// leaves every look-alike that is not that Job's.
    #[test]
    fn placing_again_replaces_only_its_own_leftover() {
        let dir = Dir::new();
        let placement = dir.placement(&PlacementMethod::ORDER);
        let other = JobId::generate();
        let ours = format!(".film.mkv.bowerbird-{}", placement.job);
        let theirs = [
            format!(".film.mkv.bowerbird-{other}"),
            format!(".other.mkv.bowerbird-{other}"),
            format!("film.mkv.bowerbird-{}", placement.job),
            format!(".film.mkv.bowerbird-{}x", placement.job),
            ".film.mkv.bowerbird-41-0-123".to_owned(),
        ];
        fs::create_dir(dir.path("library")).unwrap();
        fs::write(dir.path(&format!("library/{ours}")), b"fi").unwrap();
        for name in &theirs {
            fs::write(dir.path(&format!("library/{name}")), name).unwrap();
        }
        placement
            .place_with(write_temp, rename_noreplace, None)
            .unwrap();
        assert_eq!(fs::read(dir.path("library/film.mkv")).unwrap(), b"film");
        let mut kept: Vec<String> = theirs.to_vec();
        kept.push("film.mkv".to_owned());
        kept.sort();
        assert_eq!(dir.library(), kept);
        for name in &theirs {
            assert_eq!(
                fs::read(dir.path(&format!("library/{name}"))).unwrap(),
                name.as_bytes()
            );
            assert!(!is_placing_name(name.as_ref(), &placement.job), "{name}");
        }
        assert!(is_placing_name(ours.as_ref(), &placement.job));
    }

    #[test]
    fn a_probe_leaves_nothing_and_always_copies() {
        let dir = tempfile::tempdir().unwrap();
        let probe = probe(dir.path()).unwrap();
        assert_eq!(
            probe.methods.last(),
            Some(&PlacementMethod::Copy),
            "{probe:?}"
        );
        assert!(
            probe.methods.contains(&PlacementMethod::Hardlink),
            "{probe:?}"
        );
        let left: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
        assert!(left.is_empty(), "{left:?}");
        assert!(super::probe(&dir.path().join("absent")).is_err());
    }

    /// Only a disk without the rename is said to have none, and nothing is left there.
    #[test]
    fn a_probe_says_a_disk_cannot_move_files_only_without_a_noreplace_rename() {
        use rustix::io::Errno;
        for (errno, says) in [
            (Errno::NOTSUP, true),
            (Errno::INVAL, true),
            (Errno::NOSYS, true),
            (Errno::IO, false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let probe = probe_with(dir.path(), |_, _| Err(errno.into())).unwrap();
            assert_eq!(probe.cannot_move.is_some(), says, "{errno}");
            assert!(!probe.read_only, "{errno}");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0, "{errno}");
        }
        // The temp folder's filesystem has it.
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(probe(dir.path()).unwrap().cannot_move, None);
    }

    #[test]
    fn a_media_path_it_may_not_write_is_read_only_and_untouched() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
        // Media path writes anyway, so there is nothing to show.
        if fs::write(dir.path().join("x"), b"x").is_ok() {
            return;
        }
        let probe = probe(dir.path()).unwrap();
        assert!(probe.read_only && probe.methods.is_empty(), "{probe:?}");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Root is never refused by a mode, and a test has no read-only mount: the answer is given.
    #[test]
    fn what_the_first_write_is_refused_with_tells_read_only_from_a_fault() {
        let dir = tempfile::tempdir().unwrap();
        let said = |kind| unwritten(dir.path(), "ext4".to_owned(), os_error(kind));
        let mounted = said(io::ErrorKind::ReadOnlyFilesystem).unwrap();
        assert!(mounted.read_only && mounted.denied.is_none(), "{mounted:?}");
        let owner = said(io::ErrorKind::PermissionDenied).unwrap();
        assert!(owner.read_only && owner.denied.is_some(), "{owner:?}");
        assert!(said(io::ErrorKind::StorageFull).is_err());
    }

    /// A crashed probe's files go at the next one; a person's never do, however alike.
    #[test]
    fn a_probe_removes_only_its_own_leftovers() {
        let dir = tempfile::tempdir().unwrap();
        let mine = [".bowerbird-probe-41-0", ".bowerbird-probe-41-3"];
        let theirs = [
            ".bowerbird-probe-notes",
            ".bowerbird-probe-1-2-3",
            ".bowerbird-probe-",
            "bowerbird-probe-1-2",
            ".probe.bowerbird-1-2-3",
        ];
        for name in mine.iter().chain(&theirs) {
            fs::write(dir.path().join(name), name).unwrap();
        }
        fs::create_dir(dir.path().join(".bowerbird-probe-7-7")).unwrap();
        let in_use = trial_file(dir.path(), b"x").unwrap();
        probe(dir.path()).unwrap();
        let mut left: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        let mut kept: Vec<&str> = theirs.to_vec();
        kept.push(".bowerbird-probe-7-7");
        kept.push(in_use.file_name().unwrap().to_str().unwrap());
        kept.sort();
        assert_eq!(left, kept);
    }

    #[tokio::test]
    async fn a_real_placement_takes_the_hard_link() {
        let dir = Dir::new();
        let placed = dir
            .placement(&PlacementMethod::ORDER)
            .place()
            .await
            .unwrap();
        assert_eq!(fs::read(dir.path("library/film.mkv")).unwrap(), b"film");
        // On Linux the result depends on the filesystem under the temp dir.
        if !cfg!(target_os = "linux") {
            assert_eq!(placed.method, PlacementMethod::Hardlink);
        }
    }
}

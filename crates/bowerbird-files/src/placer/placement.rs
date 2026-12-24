use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use bowerbird_core::id::JobId;
use bowerbird_core::plugin::{
    DestinationPath, Fallback, LinkRefusal, LinkTried, Placed, PlacementMethod, Placer, Retire,
    SourcePath, StorageProbe,
};
use bowerbird_core::{DiskFault, ErrorKind, OperationError, confined};
use futures::FutureExt as _;
use futures::future::BoxFuture;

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

    fn filesystem_name(&self, dir: &Path) -> String {
        crate::placer::filesystem::filesystem(dir)
    }

    fn shares_room(&self, a: &Path, b: &Path) -> bool {
        use crate::placer::filesystem::zfs_pool_of;
        self.same_filesystem(a, b).unwrap_or(false)
            || zfs_pool_of(a).is_some_and(|pool| zfs_pool_of(b) == Some(pool))
    }

    fn try_hardlink(
        &self,
        from: &Path,
        dir: &Path,
        methods: &[PlacementMethod],
    ) -> io::Result<LinkTried> {
        try_hardlink(from, dir, methods, trial_file, write_temp)
    }

    fn free_bytes(&self, dir: &Path) -> Option<u64> {
        let stat = rustix::fs::statvfs(dir).ok()?;
        Some(stat.f_bavail.saturating_mul(stat.f_frsize))
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        async move {
            let probed = tokio::task::spawn_blocking(move || probe(&dir))
                .await
                .map_err(|_| OperationError::new(ErrorKind::Internal, "the probe panicked"))?;
            probed.map_err(|error| {
                OperationError::new(ErrorKind::Unavailable, format!("probing: {error}"))
                    .with_hint("check the Media path exists and the process may write to it")
            })
        }
        .boxed()
    }
}

/// Places a small file once by each method inside `dir`, removing what it wrote. Sharing
/// comes first, as in the presets: `block_share` only on ZFS, since `copy_file_range`
/// succeeds everywhere and on ext4 is a plain copy in the kernel; `reflink` wherever
/// `FICLONE` worked, because it shares or fails.
/// A Media path mounted read-only is found without writing where `statvfs` says so, else by
/// the one write that fails, as is one this process may not write; either way it is
/// `read_only`, not an error. Files a crashed
/// probe left are removed first: only names [`is_probe_file`] gives.
pub fn probe(dir: &Path) -> io::Result<StorageProbe> {
    let filesystem = crate::placer::filesystem::filesystem(dir);
    let read_only = || StorageProbe {
        filesystem: filesystem.clone(),
        methods: Vec::new(),
        fell_back: Vec::new(),
        read_only: true,
        denied: None,
    };
    let flags = rustix::fs::statvfs(dir).map_err(io::Error::from)?.f_flag;
    if flags.contains(rustix::fs::StatVfsMountFlags::RDONLY) {
        return Ok(read_only());
    }
    remove_leftovers(dir)?;
    let source = match trial_file(dir) {
        Ok(source) => source,
        // Not writable by this process is read-only to Bowerbird, mounted so or not.
        Err(error) if error.kind() == io::ErrorKind::ReadOnlyFilesystem => {
            return Ok(read_only());
        }
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            return Ok(StorageProbe {
                denied: Some(crate::owner::denied(dir)),
                ..read_only()
            });
        }
        Err(error) => return Err(error),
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
    })
}

/// Writes a trial file in `dir`, then puts `from` there: a file, or for a folder a trial file
/// written in it. Every name is a probe's, so the next check removes one a crash left.
fn try_hardlink(
    from: &Path,
    dir: &Path,
    methods: &[PlacementMethod],
    trial: impl Fn(&Path) -> io::Result<PathBuf>,
    attempt: impl Fn(PlacementMethod, &Path, &Path) -> io::Result<()>,
) -> io::Result<LinkTried> {
    // A folder that cannot be listed may still take a file: the trial says.
    let _ = remove_leftovers(dir);
    match trial(dir) {
        Ok(own) => confined::remove_file(dir, &own)?,
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
            ) =>
        {
            return Ok(LinkTried::Refused(LinkRefusal::Write));
        }
        Err(error) => return Err(error),
    }
    // The file, not a symlink to it, as a placement resolves it.
    let from = fs::canonicalize(from)?;
    if !from.is_dir() {
        return link_file(&from, dir, methods, attempt);
    }
    let _ = remove_leftovers(&from);
    let own = trial(&from)?;
    let tried = link_file(&own, dir, methods, attempt);
    confined::remove_file(&from, &own)?;
    tried
}

/// Puts `file` into `dir` by the first of `methods` that takes no second copy, and removes it
/// there. Removing a link leaves the file and its other names.
fn link_file(
    file: &Path,
    dir: &Path,
    methods: &[PlacementMethod],
    attempt: impl Fn(PlacementMethod, &Path, &Path) -> io::Result<()>,
) -> io::Result<LinkTried> {
    use crate::placer::filesystem::zfs_pool_of;
    if !file.is_file() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "not a file"));
    }
    let name = probe_path(dir);
    for &method in methods {
        let works = match method {
            // Never tried: where it does not share it copies the whole file, and says nothing.
            PlacementMethod::BlockShare => {
                if zfs_pool_of(file).is_some_and(|pool| zfs_pool_of(dir) == Some(pool)) {
                    return Ok(LinkTried::Shares);
                }
                continue;
            }
            PlacementMethod::Reflink => LinkTried::Shares,
            PlacementMethod::Hardlink => LinkTried::Works,
            PlacementMethod::Copy | PlacementMethod::Move => continue,
        };
        let tried = attempt(method, file, &name);
        if tried.is_ok() || method == PlacementMethod::Reflink {
            confined::remove_file(dir, &name)?;
        }
        match tried {
            Ok(()) => return Ok(works),
            Err(error) if !falls_back(method, &error) => return Err(error),
            Err(error) if method == PlacementMethod::Hardlink => {
                let link = |from: &Path, to: &Path| attempt(method, from, to);
                return match link_refusal(&error, dir, link) {
                    Some(refusal) => Ok(LinkTried::Refused(refusal)),
                    None => Err(error),
                };
            }
            Err(_) => {}
        }
    }
    Err(io::ErrorKind::Unsupported.into())
}

/// Why a hard link into `dir` failed with `error`; `None` for a file with too many links. The
/// kernel gives one `EPERM` for a file it guards and for a filesystem without hard links, so a
/// file of our own is tried too.
fn link_refusal(
    error: &io::Error,
    dir: &Path,
    link: impl Fn(&Path, &Path) -> io::Result<()>,
) -> Option<LinkRefusal> {
    match error.kind() {
        io::ErrorKind::CrossesDevices => return Some(LinkRefusal::Mount),
        io::ErrorKind::TooManyLinks => return None,
        io::ErrorKind::PermissionDenied => {}
        _ => return Some(LinkRefusal::Filesystem),
    }
    let (own, name) = (probe_path(dir), probe_path(dir));
    let made = OpenOptions::new().write(true).create_new(true).open(&own);
    let linked = made.and_then(|_| link(&own, &name)).is_ok();
    let _ = confined::remove_file(dir, &name);
    let _ = confined::remove_file(dir, &own);
    Some(match linked {
        true => LinkRefusal::Owner,
        false => LinkRefusal::Filesystem,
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
fn probe_path(dir: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    dir.join(format!(
        "{PROBE_PREFIX}{}-{}",
        *STARTED,
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Writes a small file of Bowerbird's own in `dir`; one it cannot fill is removed.
fn trial_file(dir: &Path) -> io::Result<PathBuf> {
    let path = probe_path(dir);
    // A few blocks, so a filesystem that clones only whole blocks has some.
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .and_then(|mut file| file.write_all(&[0x42; 64 * 1024]));
    if let Err(error) = written {
        let _ = confined::remove_file(dir, &path);
        return Err(error);
    }
    Ok(path)
}

/// Removes what a crashed probe or check left in `dir`, never one this process has in use.
fn remove_leftovers(dir: &Path) -> io::Result<()> {
    let ours = format!("{PROBE_PREFIX}{}-", *STARTED);
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let left = is_probe_file(&name) && !name.to_string_lossy().starts_with(&ours);
        if left && entry.file_type()?.is_file() {
            let _ = confined::remove_file(dir, &entry.path());
        }
    }
    Ok(())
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

/// Whether `error` means "not possible here, try the next method" rather than a real
/// failure the next method would hit too.
fn falls_back(method: PlacementMethod, error: &io::Error) -> bool {
    use io::ErrorKind as K;
    let unsupported = error.kind() == K::Unsupported || is_unsupported_errno(error);
    match method {
        // EINVAL: a filesystem without copy_file_range support on older kernels, or one
        // that cannot clone these blocks.
        PlacementMethod::BlockShare | PlacementMethod::Reflink => {
            unsupported || matches!(error.kind(), K::CrossesDevices | K::InvalidInput)
        }
        // EPERM: no hardlinks on this filesystem, or fs.protected_hardlinks. std maps
        // EACCES to PermissionDenied too; copy then hits it again and stops.
        PlacementMethod::Hardlink => {
            unsupported
                || matches!(
                    error.kind(),
                    K::CrossesDevices | K::PermissionDenied | K::TooManyLinks
                )
        }
        // EXDEV: the Unpack folder and the destination are on two filesystems.
        PlacementMethod::Move => error.kind() == K::CrossesDevices,
        PlacementMethod::Copy => false,
    }
}

// std maps ENOSYS to `Unsupported` but leaves EOPNOTSUPP uncategorized, and ENOTTY, which
// FICLONE returns on a filesystem without the ioctl.
#[cfg(target_os = "linux")]
fn is_unsupported_errno(error: &io::Error) -> bool {
    use rustix::io::Errno;
    matches!(
        Errno::from_io_error(error),
        Some(Errno::OPNOTSUPP | Errno::NOTTY)
    )
}

#[cfg(not(target_os = "linux"))]
fn is_unsupported_errno(_: &io::Error) -> bool {
    false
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
    fn place_with(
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

    fn place_on(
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
        let mut refusal = None;
        for &method in &self.methods {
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
                    // failure here is not worth failing the placement over.
                    let _ = File::open(directory).and_then(|d| d.sync_all());
                    return Ok(Placed {
                        method,
                        bytes: metadata.len(),
                        fell_back,
                        copied_because: refusal.filter(|_| method == PlacementMethod::Copy),
                    });
                }
                Err(error) => {
                    let _ = confined::remove_file(directory, &temp);
                    if !falls_back(method, &error) {
                        return Err(PlacementError::Method {
                            method,
                            source: error,
                        });
                    }
                    if method == PlacementMethod::Hardlink {
                        let link = |from: &Path, to: &Path| attempt(method, from, to);
                        refusal = link_refusal(&error, directory, link);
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

/// Gives `temp` the name `destination`, never replacing a file there: a rename that refuses
/// to replace, else, where the filesystem has none, a hard link, which never replaces
/// either. `AlreadyExists` when the name is taken, unless by `temp`'s own file.
fn publish(
    temp: &Path,
    destination: &Path,
    rename: impl Fn(&Path, &Path) -> io::Result<()>,
    link: impl Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    let refused = match rename(temp, destination) {
        Ok(()) => return Ok(()),
        Err(error) if rename_unsupported(&error) => error,
        Err(error) => return already_there(temp, destination, error),
    };
    match link(temp, destination) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            already_there(temp, destination, error)
        }
        Err(error) => Err(io::Error::new(
            error.kind(),
            format!(
                "this filesystem can neither rename without replacing ({refused}) nor hard \
                 link ({error}); nothing is placed rather than risk replacing a file"
            ),
        )),
    }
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
fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
}

/// The filesystem, or kernel, has no rename that refuses to replace: EINVAL on Linux for a
/// filesystem without `RENAME_NOREPLACE`, ENOSYS before 3.15, ENOTSUP on macOS.
fn rename_unsupported(error: &io::Error) -> bool {
    use rustix::io::Errno;
    matches!(
        error.kind(),
        io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput
    ) || matches!(
        Errno::from_io_error(error),
        Some(Errno::OPNOTSUPP | Errno::NOSYS)
    ) || is_notsup(error)
}

#[cfg(target_vendor = "apple")]
fn is_notsup(error: &io::Error) -> bool {
    rustix::io::Errno::from_io_error(error) == Some(rustix::io::Errno::NOTSUP)
}

#[cfg(not(target_vendor = "apple"))]
fn is_notsup(_: &io::Error) -> bool {
    false
}

#[allow(
    clippy::disallowed_methods,
    reason = "a new name only; fails if `to` exists"
)]
fn link(from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to)
}

#[allow(
    clippy::disallowed_methods,
    reason = "hard_link makes a new name only; it fails if the temporary name exists. A move \
              renames a file Bowerbird made onto the placing name, which was just removed"
)]
fn write_temp(method: PlacementMethod, source: &Path, temp: &Path) -> io::Result<()> {
    let fill = match method {
        PlacementMethod::Hardlink => return fs::hard_link(source, temp),
        PlacementMethod::Move => return fs::rename(source, temp),
        PlacementMethod::BlockShare => block_share,
        PlacementMethod::Reflink => reflink,
        PlacementMethod::Copy => plain_copy,
    };
    let input = File::open(source)?;
    let metadata = input.metadata()?;
    let output = OpenOptions::new().write(true).create_new(true).open(temp)?;
    fill(&input, &output, metadata.len())?;
    output.set_permissions(metadata.permissions())?;
    // Data on disk before the rename publishes the name; otherwise a crash can leave the
    // destination name pointing at a hole.
    output.sync_all()
}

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
fn plain_copy(input: &File, output: &File, len: u64) -> io::Result<()> {
    use rustix::fs::{SeekFrom, seek};
    use rustix::io::Errno;
    let mut buffer = vec![0; 1 << 20];
    let mut at = 0;
    while at < len {
        let data = match seek(input, SeekFrom::Data(at)) {
            Ok(data) => data,
            // ENXIO: no data from `at` on, the rest is a hole.
            Err(Errno::NXIO) => break,
            Err(Errno::INVAL | Errno::NOTSUP) => {
                copy_range(input, output, &mut buffer, at, len)?;
                break;
            }
            Err(error) => return Err(error.into()),
        };
        let hole = seek(input, SeekFrom::Hole(data))?.min(len);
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

    use bowerbird_core::FilesystemPreset;
    use bowerbird_core::plugin::is_placing_name;

    use crate::placer::filesystem::Device;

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
    fn falls_back_past_unsupported_methods() {
        let dir = Dir::new();
        let placed = dir
            .placement(FilesystemPreset::Zfs.methods())
            .place_by(|method, source, temp| match method {
                PlacementMethod::BlockShare | PlacementMethod::Reflink => {
                    Err(os_error(io::ErrorKind::CrossesDevices))
                }
                PlacementMethod::Hardlink => Err(os_error(io::ErrorKind::PermissionDenied)),
                PlacementMethod::Copy | PlacementMethod::Move => fs::copy(source, temp).map(drop),
            })
            .unwrap();
        assert_eq!(placed.method, PlacementMethod::Copy);
        let skipped: Vec<PlacementMethod> = placed.fell_back.iter().map(|f| f.method).collect();
        assert_eq!(
            skipped,
            [PlacementMethod::BlockShare, PlacementMethod::Hardlink]
        );
        assert_eq!(fs::read(dir.path("library/film.mkv")).unwrap(), b"film");
        assert_eq!(dir.library(), ["film.mkv"], "no placing file left");
    }

    /// Places with the ZFS preset, the source on device `source` and the Library on
    /// `library`. As between two real pools, `copy_file_range` succeeds and a hard link
    /// crosses devices.
    fn place_across(source: Device, library: Device) -> Placed {
        let dir = Dir::new();
        let zfs_pool = |path: &Path| {
            let device = if path.ends_with("library") {
                library
            } else {
                source
            };
            crate::placer::filesystem::zfs_pool(crate::placer::filesystem::tests::MOUNTINFO, device)
                .map(str::to_owned)
        };
        dir.placement(FilesystemPreset::Zfs.methods())
            .place_on(
                zfs_pool,
                |method, source, temp| match method {
                    PlacementMethod::Hardlink => Err(os_error(io::ErrorKind::CrossesDevices)),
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
        assert_eq!(placed.method, PlacementMethod::Copy);
        let skipped: Vec<PlacementMethod> = placed.fell_back.iter().map(|f| f.method).collect();
        assert_eq!(
            skipped,
            [PlacementMethod::BlockShare, PlacementMethod::Hardlink]
        );
        assert!(
            placed.fell_back[0].error.contains("pool")
                && placed.fell_back[0].error.contains("vault"),
            "{:?}",
            placed.fell_back[0]
        );
    }

    #[test]
    fn between_datasets_of_one_pool_it_shares() {
        // vault/media/films and vault, the pool's root dataset.
        let placed = place_across((0, 52), (0, 51));
        assert_eq!(placed.method, PlacementMethod::BlockShare);
        assert!(placed.fell_back.is_empty());
    }

    #[test]
    fn a_pool_it_cannot_name_is_tried() {
        // ext4 into ZFS: copy_file_range decides.
        let placed = place_across((0, 21), (0, 51));
        assert_eq!(placed.method, PlacementMethod::BlockShare);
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
    fn a_copy_says_why_it_is_no_hardlink() {
        let across = |method, source: &Path, temp: &Path| match method {
            PlacementMethod::Copy => write_temp(method, source, temp),
            _ => Err(os_error(io::ErrorKind::CrossesDevices)),
        };
        for (methods, because) in [
            (FilesystemPreset::Plain.methods(), Some(LinkRefusal::Mount)),
            (FilesystemPreset::Btrfs.methods(), Some(LinkRefusal::Mount)),
            (&[PlacementMethod::Move, PlacementMethod::Copy][..], None),
        ] {
            let placed = Dir::new().placement(methods).place_by(across).unwrap();
            assert_eq!(placed.copied_because, because, "{methods:?}");
        }
    }

    #[test]
    fn reflink_across_devices_falls_back_to_hardlink() {
        let dir = Dir::new();
        let placed = dir
            .placement(FilesystemPreset::Btrfs.methods())
            .place_by(|method, source, temp| match method {
                PlacementMethod::Reflink => Err(os_error(io::ErrorKind::CrossesDevices)),
                _ => fs::hard_link(source, temp),
            })
            .unwrap();
        assert_eq!(placed.method, PlacementMethod::Hardlink);
        assert_eq!(placed.fell_back[0].method, PlacementMethod::Reflink);
    }

    #[test]
    fn real_failure_stops_and_cleans_up() {
        let dir = Dir::new();
        let result = dir
            .placement(FilesystemPreset::Zfs.methods())
            .place_by(|_, _, temp| {
                fs::write(temp, b"partial")?;
                Err(os_error(io::ErrorKind::StorageFull))
            });
        assert!(
            matches!(
                result,
                Err(PlacementError::Method {
                    method: PlacementMethod::BlockShare,
                    ..
                })
            ),
            "{result:?}"
        );
        assert!(dir.library().is_empty(), "{:?}", dir.library());
    }

    #[test]
    fn copy_failure_never_falls_back() {
        let unsupported = os_error(io::ErrorKind::Unsupported);
        assert!(
            falls_back(PlacementMethod::BlockShare, &unsupported),
            "share"
        );
        assert!(!falls_back(PlacementMethod::Copy, &unsupported), "copy");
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

    /// Neither a noreplace rename nor a hard link: fails with both reasons, and never falls
    /// back to a rename that replaces.
    #[test]
    fn with_neither_nothing_is_placed() {
        let dir = Dir::new();
        fs::create_dir(dir.path("library")).unwrap();
        fs::write(dir.path("library/.film.mkv.x"), b"new").unwrap();
        let unsupported = |_: &Path, _: &Path| Err(io::Error::from(io::ErrorKind::Unsupported));
        let no_links = |_: &Path, _: &Path| Err(io::Error::from(io::ErrorKind::PermissionDenied));
        let error = publish(
            &dir.path("library/.film.mkv.x"),
            &dir.path("library/film.mkv"),
            unsupported,
            no_links,
        )
        .unwrap_err();
        assert!(error.to_string().contains("neither"), "{error}");
        assert_eq!(dir.library(), [".film.mkv.x"]);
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
        source.sync_all().unwrap();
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
        let placement = dir.placement(FilesystemPreset::Zfs.methods());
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

    /// The refusal is given: only a second user's file is really refused.
    #[test]
    fn a_tried_hardlink_leaves_nothing_and_tells_each_cause_apart() {
        use std::os::unix::fs::MetadataExt as _;
        let dir = Dir::new();
        let (file, library) = (dir.path("film.mkv"), dir.path("library"));
        fs::write(&file, b"film").unwrap();
        fs::create_dir(&library).unwrap();
        let downloads = dir.path("downloads");
        fs::create_dir(&downloads).unwrap();
        for folder in [&library, &downloads] {
            fs::write(folder.join(".bowerbird-probe-41-0"), b"a crash").unwrap();
        }
        let denied = || os_error(io::ErrorKind::PermissionDenied);
        let resolved = fs::canonicalize(&file).unwrap();
        let theirs = |from: &Path, to: &Path| {
            if from == resolved {
                return Err(denied());
            }
            link(from, to)
        };
        let hardlink = [PlacementMethod::Hardlink, PlacementMethod::Copy];
        let by_link = |link: &dyn Fn(&Path, &Path) -> io::Result<()>| {
            let link = |_, from: &Path, to: &Path| link(from, to);
            try_hardlink(&file, &library, &hardlink, trial_file, link)
        };
        let from_folder = |refused: &Path| {
            let trial = |at: &Path| match at == refused {
                true => Err(denied()),
                false => trial_file(at),
            };
            try_hardlink(&downloads, &library, &hardlink, trial, write_temp)
        };
        let apart = |_: &Path, _: &Path| Err(os_error(io::ErrorKind::CrossesDevices));
        let reflink = [PlacementMethod::Reflink, PlacementMethod::Hardlink];
        let tried = [
            ("ours", by_link(&link), LinkTried::Works),
            (
                "theirs",
                by_link(&theirs),
                LinkTried::Refused(LinkRefusal::Owner),
            ),
            (
                "a filesystem without links",
                by_link(&|_, _| Err(denied())),
                LinkTried::Refused(LinkRefusal::Filesystem),
            ),
            (
                "another mount",
                by_link(&apart),
                LinkTried::Refused(LinkRefusal::Mount),
            ),
            (
                "shared blocks",
                try_hardlink(&file, &library, &reflink, trial_file, |_, from, to| {
                    fs::copy(from, to).map(|_| ())
                }),
                LinkTried::Shares,
            ),
            (
                "blocks not shared across filesystems",
                try_hardlink(&file, &library, &reflink, trial_file, |_, from, to| {
                    apart(from, to)
                }),
                LinkTried::Refused(LinkRefusal::Mount),
            ),
            (
                "a trial file of our own",
                from_folder(Path::new("")),
                LinkTried::Works,
            ),
            (
                "a Media path that takes no file",
                from_folder(&library),
                LinkTried::Refused(LinkRefusal::Write),
            ),
        ];
        for (case, tried, expected) in tried {
            assert_eq!(tried.unwrap(), expected, "{case}");
        }
        let gone = dir.path("gone.mkv");
        assert!(try_hardlink(&gone, &library, &hardlink, trial_file, write_temp).is_err());
        assert!(from_folder(&fs::canonicalize(&downloads).unwrap()).is_err());
        assert_eq!(dir.library(), Vec::<String>::new());
        assert_eq!(fs::read_dir(&downloads).unwrap().count(), 0);
        assert_eq!(fs::read(&file).unwrap(), b"film");
        assert_eq!(fs::metadata(&file).unwrap().nlink(), 1);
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
        let in_use = trial_file(dir.path()).unwrap();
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
    async fn default_methods_place_the_file() {
        let dir = Dir::new();
        let placed = dir
            .placement(FilesystemPreset::default().methods())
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

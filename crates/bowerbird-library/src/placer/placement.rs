use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use bowerbird_core::id::JobId;
use bowerbird_core::plugin::{
    DestinationPath, Fallback, Placed, PlacedAs, PlacementMethod, Placer, SourcePath, StorageProbe,
    TRIAL_MARK,
};
use bowerbird_core::{ErrorKind, FileFault, OperationError, confined, disk};
use futures::FutureExt as _;
use futures::future::BoxFuture;

use super::filesystem::{self, zfs_pool_of};

/// The Placer: each file by the first of the given methods that works.
#[derive(Debug, Clone, Copy, Default)]
pub struct FilePlacer;

impl Placer for FilePlacer {
    fn write_placing(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let placement = Placement {
            source,
            destination,
            job: job.clone(),
            methods: methods.to_vec(),
        };
        async move { Ok(placement.write().await?) }.boxed()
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

/// Writes a small file in `dir` and removes it. A Media path that is mounted
/// read-only, or that this process may not write, is found by the write, which fails: it is
/// `read_only`, not an error.
pub fn probe(dir: &Path) -> io::Result<StorageProbe> {
    let source = match trial_file(dir, &[0x42]) {
        Ok(source) => source,
        Err(error) => return unwritten(dir, error),
    };
    let _ = confined::remove_file(dir, &source);
    Ok(StorageProbe {
        read_only: false,
        denied: None,
    })
}

/// What `error`, the answer to the probe's first write, says of `dir`. Not writable by this
/// process is read-only to Bowerbird, mounted so or not.
fn unwritten(dir: &Path, error: io::Error) -> io::Result<StorageProbe> {
    let denied = match error.kind() {
        io::ErrorKind::ReadOnlyFilesystem => None,
        io::ErrorKind::PermissionDenied => Some(crate::owner::denied(dir)),
        _ => return Err(error),
    };
    Ok(StorageProbe {
        read_only: true,
        denied,
    })
}

/// Hidden, and unique for each call. The start removes what a crash left ([`is_trial_name`]).
///
/// [`is_trial_name`]: bowerbird_core::plugin::is_trial_name
pub(super) fn probe_path(dir: &Path) -> PathBuf {
    dir.join(format!(".{TRIAL_MARK}{}", JobId::generate()))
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

/// Whether the next method is tried after `error`: each filesystem refuses one in its own way,
/// and what no method can do, the copy says. A full disk stops at once: no other method needs
/// less.
fn falls_back(method: PlacementMethod, error: &io::Error) -> bool {
    use io::ErrorKind::{QuotaExceeded, StorageFull};
    method != PlacementMethod::Copy && !matches!(error.kind(), StorageFull | QuotaExceeded)
}

/// One file to write beside its destination, by the first of `methods` that works.
#[derive(Debug, Clone)]
pub(super) struct Placement {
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
    /// The file to place, not the disk it goes to.
    #[error("{}: {source}", path.display())]
    Unreadable { path: PathBuf, source: io::Error },
    #[error("{method}: {source}")]
    Method {
        method: PlacementMethod,
        source: io::Error,
    },
    #[error("no method works here: {}", describe(.0))]
    Unsupported(Vec<Fallback>),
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
            PlacementError::Io { source, .. } | PlacementError::Unreadable { source, .. }
                if source.kind() == io::ErrorKind::NotFound =>
            {
                ErrorKind::NotFound
            }
            PlacementError::Unsupported(_) => ErrorKind::Unavailable,
            PlacementError::Io { .. }
            | PlacementError::Unreadable { .. }
            | PlacementError::Method { .. }
            | PlacementError::Panicked => ErrorKind::Internal,
        };
        let file_fault = match &error {
            PlacementError::Io { source, .. } | PlacementError::Method { source, .. } => {
                Some(FileFault::from(source))
            }
            PlacementError::Unreadable { .. }
            | PlacementError::NotAFile(_)
            | PlacementError::LeadsOutside(_) => Some(FileFault::SourceUnreadable),
            PlacementError::Unsupported(_) => Some(FileFault::Other),
            _ => None,
        };
        OperationError {
            file_fault,
            ..OperationError::new(kind, error.to_string())
        }
    }
}

/// Why `source` cannot be read on from where `copied` of it ends. The error of a failed copy does
/// not say which of the two disks gave it.
fn unread_past(source: &Path, copied: &Path) -> Option<io::Error> {
    let end = fs::metadata(copied).ok()?.len();
    let read_on = || {
        let mut source = File::open(source)?;
        source.seek(SeekFrom::Start(end))?;
        io::copy(&mut source.take(1 << 20), &mut io::sink())
    };
    read_on().err()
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
    async fn write(self) -> Result<Placed, PlacementError> {
        tokio::task::spawn_blocking(move || self.write_by(zfs_pool_of, write_temp))
            .await
            .map_err(|_| PlacementError::Panicked)?
    }

    /// `attempt` writes the source to a fresh placing path by one method. A failure leaves none.
    pub(super) fn write_by(
        &self,
        zfs_pool: impl Fn(&Path) -> Option<String>,
        attempt: impl Fn(PlacementMethod, &Path, &Path) -> io::Result<()>,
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
        let given = self.source.as_path();
        let unreadable = |source| PlacementError::Unreadable {
            path: given.to_path_buf(),
            source,
        };
        let source = fs::canonicalize(given).map_err(unreadable)?;
        // The Download was listed long before.
        if self.source.leads_outside() {
            return Err(PlacementError::LeadsOutside(given.to_path_buf()));
        }
        let metadata = fs::metadata(&source).map_err(unreadable)?;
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

        let mut fell_back = Vec::new();
        let mut methods: VecDeque<PlacementMethod> = self.methods.iter().copied().collect();
        let mut clone_tries = 0;
        while let Some(method) = methods.pop_front() {
            // A crash's leftover, or the method before's: this Job's own, and it is the
            // one placing now.
            confined::remove_file(directory, &temp).map_err(io_error(&temp))?;
            // A link or a rename reads nothing. What fails once it opens is the destination's.
            if !matches!(method, PlacementMethod::Hardlink | PlacementMethod::Move) {
                File::open(&source).map_err(unreadable)?;
            }
            match attempt(method, &source, &temp) {
                Ok(()) => {
                    return Ok(Placed {
                        method,
                        placed_as: placed_as(method, || one_pool(&zfs_pool, &source, directory)),
                        bytes: metadata.len(),
                        fell_back,
                    });
                }
                Err(error) => {
                    // Asked while the placing file says how far the copy came.
                    let cut_short = unread_past(&source, &temp);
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
                        if let Some(error) = cut_short {
                            return Err(unreadable(error));
                        }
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

/// Whether both are known to be on the same ZFS pool.
fn one_pool(zfs_pool: impl Fn(&Path) -> Option<String>, source: &Path, directory: &Path) -> bool {
    let from = zfs_pool(source);
    from.is_some() && from == zfs_pool(directory)
}

/// What only some mounts refuse, so that a test can.
trait Mount {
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
        PlacementMethod::Copy => &plain_copy,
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

fn plain_copy(mut input: &File, mut output: &File, len: u64) -> io::Result<()> {
    if io::copy(&mut input, &mut output)? < len {
        let error = "source shrank during the copy";
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, error));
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

    use crate::placer::filesystem::{Device, tests::MOUNTINFO, zfs_pool};

    use super::*;

    struct Dir {
        dir: tempfile::TempDir,
        job: JobId,
    }

    impl Dir {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            fs::write(dir.path().join("source"), b"film").unwrap();
            fs::create_dir(dir.path().join("library")).unwrap();
            let job = JobId::generate();
            Self { dir, job }
        }

        fn path(&self, name: &str) -> PathBuf {
            self.dir.path().join(name)
        }

        fn placement(&self, methods: &[PlacementMethod]) -> Placement {
            Placement {
                source: SourcePath::in_download(self.dir.path(), self.path("source")),
                destination: DestinationPath::new(self.path("library/film.mkv")),
                job: self.job.clone(),
                methods: methods.to_vec(),
            }
        }

        /// The placing file, which is all there is in the library.
        fn written(&self) -> PathBuf {
            let name = format!(".film.mkv.bowerbird-{}", self.job);
            assert_eq!(self.library(), std::slice::from_ref(&name));
            self.path("library").join(name)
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
            self.write_by(|_| None, attempt)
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
            assert_eq!(fs::read(dir.written()).unwrap(), b"film");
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
        assert_eq!(fs::read(dir.written()).unwrap(), b"film");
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
            .write_by(pool_of, |method, source, temp| match method {
                PlacementMethod::Hardlink | PlacementMethod::Reflink => {
                    Err(os_error(io::ErrorKind::CrossesDevices))
                }
                _ => fs::copy(source, temp).map(drop),
            })
            .unwrap()
    }

    #[test]
    fn between_datasets_of_one_pool_copy_file_range_places_it() {
        // vault/media/films and vault, the pool's root dataset.
        let placed = place_across((0, 52), (0, 51));
        assert_eq!(placed.method, PlacementMethod::BlockShare);
        assert_eq!(placed.placed_as, PlacedAs::Shared);
    }

    #[test]
    fn outside_one_pool_it_is_a_copy() {
        // ext4 into ZFS, and pool/downloads into vault/media/films.
        for source in [(0, 21), (0, 50)] {
            let placed = place_across(source, (0, 51));
            assert_eq!(placed.method, PlacementMethod::BlockShare);
            assert_eq!(placed.placed_as, PlacedAs::Copy);
        }
    }

    #[test]
    fn a_move_is_a_rename() {
        let dir = Dir::new();
        let inode = fs::metadata(dir.path("source")).unwrap().ino();
        let placed = dir
            .placement(&[PlacementMethod::Move, PlacementMethod::Copy])
            .place_by(write_temp)
            .unwrap();
        assert_eq!(placed.method, PlacementMethod::Move);
        let there = fs::metadata(dir.written()).unwrap();
        assert_eq!((there.ino(), there.len()), (inode, 4));
        assert!(!dir.path("source").exists());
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
            let placed = dir
                .placement(&methods)
                .place_by(|method, source, temp| match method {
                    PlacementMethod::Copy => write_temp(method, source, temp),
                    _ => Err(errno.into()),
                });
            assert_eq!(placed.unwrap().method, PlacementMethod::Copy, "{errno}");
            assert_eq!(fs::read(dir.written()).unwrap(), b"film", "{errno}");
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
        assert_eq!(error.file_fault, Some(FileFault::ReadOnly), "{error}");
        // A mount read-only by its flag refuses before any method: at the folder it would make,
        // or at a leftover it would remove.
        let before = PlacementError::Io {
            path: dir.path("library"),
            source: os_error(io::ErrorKind::ReadOnlyFilesystem),
        };
        let error = OperationError::from(before);
        assert_eq!(error.file_fault, Some(FileFault::ReadOnly), "{error}");
    }

    /// Either disk can fail half way, and the copy's own error reads the same.
    #[test]
    fn a_copy_cut_short_says_whether_the_file_or_the_destination_failed() {
        for (source_goes, fault) in [
            (true, FileFault::SourceUnreadable),
            (false, FileFault::Other),
        ] {
            let dir = Dir::new();
            let result = dir
                .placement(&[PlacementMethod::Copy])
                .place_by(|_, source, temp| {
                    fs::write(temp, b"fi").unwrap();
                    if source_goes {
                        fs::remove_file(source).unwrap();
                    }
                    Err(os_error(io::ErrorKind::Other))
                });
            let error = OperationError::from(result.unwrap_err());
            assert_eq!(error.file_fault, Some(fault), "{error}");
            assert!(dir.library().is_empty(), "{:?}", dir.library());
        }
    }

    /// A mount that answers these calls with an error, and does the rest.
    #[derive(Default)]
    struct Refuses {
        mode: Option<rustix::io::Errno>,
        sync: Option<rustix::io::Errno>,
    }

    impl Mount for Refuses {
        fn set_mode(&self, file: &File, mode: fs::Permissions) -> io::Result<()> {
            (self.mode).map_or_else(|| Mounted.set_mode(file, mode), |errno| Err(errno.into()))
        }

        fn sync(&self, file: &File) -> io::Result<()> {
            (self.sync).map_or_else(|| Mounted.sync(file), |errno| Err(errno.into()))
        }
    }

    #[test]
    fn a_mount_without_modes_gets_the_whole_file() {
        use rustix::io::Errno;
        for errno in [Errno::PERM, Errno::NOTSUP, Errno::INVAL, Errno::IO] {
            let dir = Dir::new();
            let film = [&b"start"[..], &[0; 3 << 20], b"end"].concat();
            fs::write(dir.path("source"), &film).unwrap();
            let mount = Refuses {
                mode: Some(errno),
                sync: None,
            };
            dir.placement(&[PlacementMethod::Copy])
                .place_by(|method, source, temp| write_temp_on(&mount, method, source, temp))
                .unwrap();
            let placed = fs::read(dir.written()).unwrap();
            assert!(placed == film, "{errno}: {} bytes", placed.len());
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
            assert_eq!(error.file_fault, Some(FileFault::Full), "{error}");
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
            dir.placement(&[]).place_by(write_temp),
            Err(PlacementError::NoMethods)
        ));
        let directory = Placement {
            source: SourcePath::in_folder(dir.dir.path(), dir.dir.path()),
            destination: DestinationPath::new(dir.path("x")),
            job: JobId::generate(),
            methods: vec![PlacementMethod::Copy],
        };
        assert!(matches!(
            directory.place_by(write_temp),
            Err(PlacementError::NotAFile(_))
        ));
    }

    /// A link put in place of the source before the placement is refused by every method, and
    /// nothing is left at the destination.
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
            let placed = dir.placement(&[method]).place_by(write_temp);
            assert!(
                matches!(placed, Err(PlacementError::LeadsOutside(_))),
                "{method}: {placed:?}"
            );
            assert_eq!(dir.library(), Vec::<String>::new(), "{method}");
            assert_eq!(fs::read(dir.path("elsewhere")).unwrap(), b"private");
        }
    }

    #[test]
    fn a_hard_link_shares_the_inode_and_a_copy_does_not() {
        for (method, shared) in [
            (PlacementMethod::Hardlink, true),
            (PlacementMethod::Copy, false),
        ] {
            let dir = Dir::new();
            let placed = dir.placement(&[method]).place_by(write_temp).unwrap();
            assert_eq!((placed.method, placed.bytes), (method, 4));
            let inode = |path| fs::metadata(path).unwrap().ino();
            let same = inode(dir.path("source")) == inode(dir.written());
            assert_eq!(same, shared, "{method}");
        }
    }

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
        fs::write(dir.path(&format!("library/{ours}")), b"fi").unwrap();
        for name in &theirs {
            fs::write(dir.path(&format!("library/{name}")), name).unwrap();
        }
        placement.place_by(write_temp).unwrap();
        assert_eq!(
            fs::read(dir.path(&format!("library/{ours}"))).unwrap(),
            b"film"
        );
        let mut kept: Vec<String> = theirs.to_vec();
        kept.push(ours);
        kept.sort();
        assert_eq!(dir.library(), kept);
        for name in &theirs {
            assert_eq!(
                fs::read(dir.path(&format!("library/{name}"))).unwrap(),
                name.as_bytes()
            );
        }
    }

    #[test]
    fn a_probe_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!probe(dir.path()).unwrap().read_only);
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
        assert!(probe.read_only, "{probe:?}");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Root is never refused by a mode, and a test has no read-only mount: the answer is given.
    #[test]
    fn what_the_first_write_is_refused_with_tells_read_only_from_a_fault() {
        let dir = tempfile::tempdir().unwrap();
        let said = |kind| unwritten(dir.path(), os_error(kind));
        let mounted = said(io::ErrorKind::ReadOnlyFilesystem).unwrap();
        assert!(mounted.read_only && mounted.denied.is_none(), "{mounted:?}");
        let owner = said(io::ErrorKind::PermissionDenied).unwrap();
        assert!(owner.read_only && owner.denied.is_some(), "{owner:?}");
        assert!(said(io::ErrorKind::StorageFull).is_err());
    }

    #[tokio::test]
    async fn a_real_placement_takes_the_hard_link() {
        let dir = Dir::new();
        let placed = dir
            .placement(&PlacementMethod::ORDER)
            .write()
            .await
            .unwrap();
        assert_eq!(fs::read(dir.written()).unwrap(), b"film");
        // On Linux the result depends on the filesystem under the temp dir.
        if !cfg!(target_os = "linux") {
            assert_eq!(placed.method, PlacementMethod::Hardlink);
        }
    }
}

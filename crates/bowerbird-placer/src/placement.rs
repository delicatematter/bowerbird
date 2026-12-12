use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use bowerbird_core::id::JobId;
use bowerbird_core::plugin::{
    DestinationPath, Fallback, Placed, PlacementMethod, Placer, SourcePath, StorageProbe,
};
use bowerbird_core::{ErrorKind, OperationError, confined};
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
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let placement = Placement {
            source,
            destination,
            job: job.clone(),
            methods: methods.to_vec(),
        };
        async move { Ok(placement.place().await?) }.boxed()
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        async move {
            let probed = tokio::task::spawn_blocking(move || probe(&dir))
                .await
                .map_err(|_| OperationError::new(ErrorKind::Internal, "the probe panicked"))?;
            probed.map_err(|error| {
                OperationError::new(ErrorKind::Unavailable, format!("probing: {error}"))
                    .with_hint("check the Root exists and the process may write to it")
            })
        }
        .boxed()
    }
}

/// Places a small file once by each method inside `dir`, removing what it wrote. Sharing
/// comes first, as in the presets: `block_share` only on ZFS, since `copy_file_range`
/// succeeds everywhere and on ext4 is a plain copy in the kernel; `reflink` wherever
/// `FICLONE` worked, because it shares or fails.
/// A Root mounted read-only is found without writing where `statvfs` says so, else by
/// the one write that fails, as is one this process may not write; either way it is
/// `read_only`, not an error. Files a crashed
/// probe left are removed first: only names [`is_probe_file`] gives.
pub fn probe(dir: &Path) -> io::Result<StorageProbe> {
    let filesystem = crate::filesystem::filesystem(dir);
    let read_only = || StorageProbe {
        filesystem: filesystem.clone(),
        methods: Vec::new(),
        fell_back: Vec::new(),
        read_only: true,
    };
    let flags = rustix::fs::statvfs(dir).map_err(io::Error::from)?.f_flag;
    if flags.contains(rustix::fs::StatVfsMountFlags::RDONLY) {
        return Ok(read_only());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file() && is_probe_file(&entry.file_name()) {
            let _ = confined::remove_file(dir, &entry.path());
        }
    }
    let source = probe_path(dir);
    // A few blocks, so a filesystem that clones only whole blocks has some.
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&source)
        .and_then(|mut file| file.write_all(&[0x42; 64 * 1024]));
    match written {
        Ok(()) => {}
        // Not writable by this process is read-only to Bowerbird, mounted so or not.
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::ReadOnlyFilesystem | io::ErrorKind::PermissionDenied
            ) =>
        {
            return Ok(read_only());
        }
        Err(error) => {
            let _ = confined::remove_file(dir, &source);
            return Err(error);
        }
    }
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
    })
}

const PROBE_PREFIX: &str = ".bowerbird-probe-";

/// Hidden, unique per process and call, and shaped so the next probe knows its own
/// leftovers from anything a person keeps in the Root.
fn probe_path(dir: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    dir.join(format!(
        "{PROBE_PREFIX}{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ))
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

/// One file to put at a destination, by the first of `methods` that works. An existing
/// destination is replaced atomically: readers see the old file or the whole new one.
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
    #[error("placement task panicked")]
    Panicked,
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
        tokio::task::spawn_blocking(move || self.place_blocking())
            .await
            .map_err(|_| PlacementError::Panicked)?
    }

    pub fn place_blocking(&self) -> Result<Placed, PlacementError> {
        self.place_with(write_temp)
    }

    /// `attempt` writes the source to a fresh temporary path by one method.
    #[allow(
        clippy::disallowed_methods,
        reason = "the rename into the Library; the engine asks the Guard before it places"
    )]
    fn place_with(
        &self,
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
        for &method in &self.methods {
            // A crash's leftover, or the method before's: this Job's own, and it is the
            // one placing now.
            confined::remove_file(directory, &temp).map_err(io_error(&temp))?;
            match attempt(method, &source, &temp) {
                Ok(()) => {
                    if let Err(error) = fs::rename(&temp, destination) {
                        let _ = confined::remove_file(directory, &temp);
                        return Err(io_error(destination)(error));
                    }
                    // Renaming onto a hardlink of the same inode is a no-op that leaves
                    // the temporary name behind.
                    let _ = confined::remove_file(directory, &temp);
                    // Makes the new name durable. The file is already in place, so a
                    // failure here is not worth failing the placement over.
                    let _ = File::open(directory).and_then(|d| d.sync_all());
                    return Ok(Placed {
                        method,
                        bytes: metadata.len(),
                        fell_back,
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

#[allow(
    clippy::disallowed_methods,
    reason = "hard_link makes a new name only; it fails if the temporary name exists"
)]
fn write_temp(method: PlacementMethod, source: &Path, temp: &Path) -> io::Result<()> {
    let fill = match method {
        PlacementMethod::Hardlink => return fs::hard_link(source, temp),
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

fn plain_copy(mut input: &File, mut output: &File, _: u64) -> io::Result<()> {
    let mut buffer = vec![0; 1 << 20];
    loop {
        let read = match input.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        output.write_all(&buffer[..read])?;
    }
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
                source: SourcePath::new(self.path("source")),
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

    fn os_error(kind: io::ErrorKind) -> io::Error {
        io::Error::from(kind)
    }

    #[test]
    fn falls_back_past_unsupported_methods() {
        let dir = Dir::new();
        let placed = dir
            .placement(FilesystemPreset::Zfs.methods())
            .place_with(|method, source, temp| match method {
                PlacementMethod::BlockShare | PlacementMethod::Reflink => {
                    Err(os_error(io::ErrorKind::CrossesDevices))
                }
                PlacementMethod::Hardlink => Err(os_error(io::ErrorKind::PermissionDenied)),
                PlacementMethod::Copy => fs::copy(source, temp).map(drop),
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

    #[test]
    fn reflink_across_devices_falls_back_to_hardlink() {
        let dir = Dir::new();
        let placed = dir
            .placement(FilesystemPreset::Btrfs.methods())
            .place_with(|method, source, temp| match method {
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
            .place_with(|_, _, temp| {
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
            .place_with(|_, _, _| Err(os_error(io::ErrorKind::CrossesDevices)));
        let Err(PlacementError::Unsupported(fell_back)) = result else {
            panic!("{result:?}");
        };
        assert_eq!(fell_back.len(), 2, "{fell_back:?}");
    }

    #[test]
    fn rejects_bad_input() {
        let dir = Dir::new();
        assert!(matches!(
            dir.placement(&[]).place_blocking(),
            Err(PlacementError::NoMethods)
        ));
        let directory = Placement {
            source: SourcePath::new(dir.dir.path()),
            destination: DestinationPath::new(dir.path("x")),
            job: JobId::generate(),
            methods: vec![PlacementMethod::Copy],
        };
        assert!(matches!(
            directory.place_blocking(),
            Err(PlacementError::NotAFile(_))
        ));
    }

    #[test]
    fn hardlink_shares_the_inode_and_replaces() {
        let dir = Dir::new();
        fs::create_dir(dir.path("library")).unwrap();
        fs::write(dir.path("library/film.mkv"), b"old").unwrap();
        let placed = dir
            .placement(&[PlacementMethod::Hardlink])
            .place_blocking()
            .unwrap();
        assert_eq!(placed.method, PlacementMethod::Hardlink);
        let inode = |name| fs::metadata(dir.path(name)).unwrap().ino();
        assert_eq!(inode("source"), inode("library/film.mkv"));
        // Placing again onto the same inode must not strand the temporary link.
        dir.placement(&[PlacementMethod::Hardlink])
            .place_blocking()
            .unwrap();
        assert_eq!(dir.library(), ["film.mkv"]);
    }

    #[test]
    fn copy_is_independent() {
        let dir = Dir::new();
        let placed = dir
            .placement(&[PlacementMethod::Copy])
            .place_blocking()
            .unwrap();
        assert_eq!((placed.method, placed.bytes), (PlacementMethod::Copy, 4));
        fs::write(dir.path("library/film.mkv"), b"edited").unwrap();
        assert_eq!(fs::read(dir.path("source")).unwrap(), b"film");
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
        placement.place_blocking().unwrap();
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

    #[test]
    fn a_root_it_may_not_write_is_read_only_and_untouched() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
        // Root writes anyway, so there is nothing to show.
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
        probe(dir.path()).unwrap();
        let mut left: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        let mut kept: Vec<&str> = theirs.to_vec();
        kept.push(".bowerbird-probe-7-7");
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

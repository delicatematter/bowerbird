use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How a file reaches its destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlacementMethod {
    /// `copy_file_range` in record-aligned rounds. Whether blocks were actually shared is
    /// the filesystem's call: ext4 copies in the kernel, ZFS shares only with block
    /// cloning enabled. Only the pool's clone counters or the elapsed time tell.
    BlockShare,
    Hardlink,
    /// A read/write loop, never `copy_file_range`, so it is a real copy to compare with.
    Copy,
}

impl PlacementMethod {
    /// Independent files first: a hardlinked Library file is the seeding file.
    pub const PREFERRED: [Self; 3] = [Self::BlockShare, Self::Hardlink, Self::Copy];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::BlockShare => "block_share",
            Self::Hardlink => "hardlink",
            Self::Copy => "copy",
        }
    }

    /// Whether `error` means "not possible here, try the next method" rather than a real
    /// failure the next method would hit too.
    fn falls_back(self, error: &io::Error) -> bool {
        use io::ErrorKind as K;
        let unsupported = error.kind() == K::Unsupported || is_opnotsupp(error);
        match self {
            // EINVAL: a filesystem without copy_file_range support on older kernels.
            Self::BlockShare => {
                unsupported || matches!(error.kind(), K::CrossesDevices | K::InvalidInput)
            }
            // EPERM: no hardlinks on this filesystem, or fs.protected_hardlinks. std maps
            // EACCES to PermissionDenied too; copy then hits it again and stops.
            Self::Hardlink => {
                unsupported
                    || matches!(
                        error.kind(),
                        K::CrossesDevices | K::PermissionDenied | K::TooManyLinks
                    )
            }
            Self::Copy => false,
        }
    }
}

impl fmt::Display for PlacementMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

// std maps ENOSYS to `Unsupported` but leaves EOPNOTSUPP uncategorized.
#[cfg(target_os = "linux")]
fn is_opnotsupp(error: &io::Error) -> bool {
    rustix::io::Errno::from_io_error(error) == Some(rustix::io::Errno::OPNOTSUPP)
}

#[cfg(not(target_os = "linux"))]
fn is_opnotsupp(_: &io::Error) -> bool {
    false
}

/// The file a Placement reads. Never written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct SourcePath(PathBuf);

impl SourcePath {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

/// Where a Placement puts the file, replacing what is there.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct DestinationPath(PathBuf);

impl DestinationPath {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

/// One file to put at a destination, by the first of `methods` that works. An existing
/// destination is replaced atomically: readers see the old file or the whole new one.
#[derive(Debug, Clone)]
pub struct Placement {
    pub source: SourcePath,
    pub destination: DestinationPath,
    pub methods: Vec<PlacementMethod>,
}

/// A method skipped because the filesystem could not do it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Fallback {
    pub method: PlacementMethod,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Placed {
    pub method: PlacementMethod,
    pub bytes: u64,
    pub fell_back: Vec<Fallback>,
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
    pub fn new(source: SourcePath, destination: DestinationPath) -> Self {
        Self {
            source,
            destination,
            methods: PlacementMethod::PREFERRED.to_vec(),
        }
    }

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
        let Some(name) = destination.file_name() else {
            return Err(PlacementError::NoFileName(destination.to_path_buf()));
        };
        // The temporary file must sit in the destination's directory: rename is only
        // atomic within one filesystem.
        let directory = match destination.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        fs::create_dir_all(directory).map_err(io_error(directory))?;

        let mut fell_back = Vec::new();
        for &method in &self.methods {
            let temp = temp_path(directory, name);
            match attempt(method, &source, &temp) {
                Ok(()) => {
                    if let Err(error) = fs::rename(&temp, destination) {
                        let _ = fs::remove_file(&temp);
                        return Err(io_error(destination)(error));
                    }
                    // Renaming onto a hardlink of the same inode is a no-op that leaves
                    // the temporary name behind.
                    let _ = fs::remove_file(&temp);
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
                    let _ = fs::remove_file(&temp);
                    if !method.falls_back(&error) {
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

// Hidden, and unique per process and call, so a crashed run's leftover never collides.
fn temp_path(directory: &Path, name: &OsStr) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or_default();
    let mut temp = OsString::from(".");
    temp.push(name);
    temp.push(format!(
        ".bowerbird-{}-{}-{nanos}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    directory.join(temp)
}

fn write_temp(method: PlacementMethod, source: &Path, temp: &Path) -> io::Result<()> {
    let fill = match method {
        PlacementMethod::Hardlink => return fs::hard_link(source, temp),
        PlacementMethod::BlockShare => block_share,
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
mod tests {
    use std::os::unix::fs::MetadataExt;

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
                methods: methods.to_vec(),
                ..Placement::new(
                    SourcePath::new(self.path("source")),
                    DestinationPath::new(self.path("library/film.mkv")),
                )
            }
        }

        /// Everything in the destination directory, to catch leftover temporary files.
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
            .placement(&PlacementMethod::PREFERRED)
            .place_with(|method, source, temp| match method {
                PlacementMethod::BlockShare => Err(os_error(io::ErrorKind::CrossesDevices)),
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
        assert_eq!(dir.library(), ["film.mkv"], "no temporary file left");
    }

    #[test]
    fn real_failure_stops_and_cleans_up() {
        let dir = Dir::new();
        let result = dir
            .placement(&PlacementMethod::PREFERRED)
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
            PlacementMethod::BlockShare.falls_back(&unsupported),
            "share"
        );
        assert!(!PlacementMethod::Copy.falls_back(&unsupported), "copy");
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
        let directory = Placement::new(
            SourcePath::new(dir.dir.path()),
            DestinationPath::new(dir.path("x")),
        );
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

    #[tokio::test]
    async fn preferred_methods_place_the_file() {
        let dir = Dir::new();
        let placed = dir
            .placement(&PlacementMethod::PREFERRED)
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

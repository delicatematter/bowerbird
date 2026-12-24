use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::confined;
use crate::id::JobId;
use crate::operation::OperationError;
use crate::text_enum;

/// Puts files in the Library. The destination is chosen before: naming belongs to the
/// Library, not the Placer.
pub trait Placer: Send + Sync {
    /// Tries `methods` in order, from the `Storage` of the path written, into `job`'s
    /// [`DestinationPath::placing_path`] (a file `job` left there is replaced first), then
    /// gives it the destination's name without ever replacing a file there, except through
    /// `retire`, given the placing file once it is written. A file at the destination
    /// fails it with `Conflict`.
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>>;

    /// Tries each method once with a small file it writes and removes inside `dir`: what
    /// placing a file there can do. An error when `dir` cannot be written at all.
    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>>;

    /// The filesystem under `dir`, as `statfs` names it (`zfs`, `ext4`), writing nothing;
    /// `unknown` where it cannot tell. Blocks: call it off the runtime.
    fn filesystem_name(&self, _dir: &Path) -> String {
        "unknown".to_owned()
    }

    /// Whether `a` and `b` are on one filesystem, so a rename moves a folder between them:
    /// the same device. Two ZFS datasets of one pool are two. Blocks: call it off the runtime.
    fn same_filesystem(&self, a: &Path, b: &Path) -> std::io::Result<bool> {
        use std::os::unix::fs::MetadataExt;
        Ok(std::fs::metadata(a)?.dev() == std::fs::metadata(b)?.dev())
    }

    /// Whether `a` and `b` draw on the same free space: one filesystem, or two datasets of one
    /// ZFS pool. Blocks: call it off the runtime.
    fn shares_room(&self, a: &Path, b: &Path) -> bool {
        self.same_filesystem(a, b).unwrap_or(false)
    }

    /// Whether `dir` takes a file, and placing `from` there by `methods` takes no second copy,
    /// tried for real under throwaway names that are removed again. `from` is a file, which is
    /// only read, or a folder, where a small trial file is written. An error when the try says
    /// nothing, as with no such file. Blocks: call it off the runtime.
    fn try_hardlink(
        &self,
        _from: &Path,
        _dir: &Path,
        _methods: &[PlacementMethod],
    ) -> std::io::Result<LinkTried> {
        Err(std::io::ErrorKind::Unsupported.into())
    }

    /// The bytes free under `dir` to an unprivileged writer, as `statvfs` gives them; `None`
    /// where it cannot tell. Blocks: call it off the runtime.
    fn free_bytes(&self, _dir: &Path) -> Option<u64> {
        None
    }
}

/// Renames the given placing file over the file the Guard cleared at the destination, in
/// one rename: a failure keeps the old file. `Ok(false)` when that file is already gone and
/// nothing was renamed. An `AlreadyExists` error: another file is there now, and kept.
pub type Retire = Box<dyn FnOnce(&std::path::Path) -> std::io::Result<bool> + Send>;

/// What came of trying one hard link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkTried {
    Works,
    /// A method before the hard link shares the file's blocks, so none is needed.
    Shares,
    Refused(LinkRefusal),
}

/// Why a hard link was refused, each with its own fix: [`LinkRefusal::fix`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LinkRefusal {
    /// This file alone: `fs.protected_hardlinks` lets a process link only a file it owns, or
    /// may both read and write.
    Owner,
    /// The two are on separate mounts, of one filesystem or of two.
    Mount,
    /// The filesystem has no hard links.
    Filesystem,
    /// The Media path takes no file at all. Only setup's check finds it: a placement that
    /// copied wrote there.
    Write,
}

/// What a probe of a directory found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StorageProbe {
    /// e.g. `zfs` or `ext4`, from `statfs`; `unknown` off Linux.
    pub filesystem: String,
    /// What worked, in the order a placement tries them.
    pub methods: Vec<PlacementMethod>,
    /// What did not, and why.
    pub fell_back: Vec<Fallback>,
    /// Mounted read-only, or not writable by this process: nothing can be placed here.
    #[serde(default)]
    pub read_only: bool,
    /// Who owns it and whom Bowerbird runs as, when that is why it is `read_only`: not a
    /// read-only mount.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub denied: Option<String>,
}

text_enum! {
    /// How a file reaches its destination.
    pub enum PlacementMethod ("placement method") {
        /// `copy_file_range` in record-aligned rounds. Whether blocks were actually shared is
        /// the filesystem's call: ext4 copies in the kernel, ZFS shares only with block
        /// cloning enabled. Only the pool's clone counters or the elapsed time tell.
        BlockShare = "block_share",
        /// `FICLONE`: shares every block or fails. How btrfs and XFS share; fails between
        /// ZFS datasets with `EXDEV`.
        Reflink = "reflink",
        Hardlink = "hardlink",
        /// A read/write loop, never `copy_file_range`, so it is a real copy to compare with.
        Copy = "copy",
        /// Renames the source: for a file Bowerbird made in the Unpack folder, never a
        /// Download's, so no preset or probe has it. Fails across filesystems.
        Move = "move",
    }
}

/// The file a Placement reads, with the folder no symlink may lead it out of. Never written;
/// only `move` takes it away.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcePath {
    path: PathBuf,
    root: PathBuf,
    /// A Download's own top folder or file, which nobody set up as a link.
    root_is_no_link: bool,
}

impl SourcePath {
    /// A file under `folder`, which may itself be a symlink a person set up.
    pub fn in_folder(folder: impl Into<PathBuf>, path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            root: folder.into(),
            root_is_no_link: false,
        }
    }

    /// A Download's file. Its root is the first folder or file under `save_path`, which other
    /// Downloads share.
    pub fn in_download(save_path: &Path, path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let top = (path.strip_prefix(save_path).ok()).and_then(|name| name.components().next());
        Self {
            root: top.map_or_else(|| save_path.to_owned(), |top| save_path.join(top)),
            root_is_no_link: true,
            path,
        }
    }

    pub fn as_path(&self) -> &Path {
        &self.path
    }

    /// Whether the file, as the disk is now, lies outside its root.
    pub fn leads_outside(&self) -> bool {
        (self.root_is_no_link && self.root.is_symlink())
            || confined::leads_outside(&self.root, &self.path)
    }
}

/// Where a Placement puts the file. Never replaced: a file there makes the Placement fail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct DestinationPath(PathBuf);

impl DestinationPath {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    pub fn as_path(&self) -> &Path {
        &self.0
    }

    /// The placing file `job` writes beside the destination and renames onto it:
    /// `.<name>.bowerbird-<job id>`. Hidden, so a scan never sees it; a job id is unique to
    /// this installation's database, so a leftover is provably its own, and whose. `None`
    /// without a file name.
    pub fn placing_path(&self, job: &JobId) -> Option<PathBuf> {
        let name = self.0.file_name()?;
        let mut temp = OsString::from(".");
        temp.push(name);
        temp.push(format!("{PLACING_MARK}{job}"));
        Some(self.0.with_file_name(temp))
    }
}

const PLACING_MARK: &str = ".bowerbird-";

/// Whether `name` has the shape [`DestinationPath::placing_path`] gives `job`.
pub fn is_placing_name(name: &OsStr, job: &JobId) -> bool {
    name.to_str()
        .and_then(|name| name.strip_prefix('.'))
        .and_then(|rest| rest.strip_suffix(job.as_str()))
        .and_then(|rest| rest.strip_suffix(PLACING_MARK))
        .is_some_and(|destination| !destination.is_empty())
}

/// A method skipped because the filesystem could not do it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Fallback {
    pub method: PlacementMethod,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Placed {
    pub method: PlacementMethod,
    pub bytes: u64,
    pub fell_back: Vec<Fallback>,
    /// Why it is a second copy, when a hard link was tried before.
    #[serde(default)]
    pub copied_because: Option<LinkRefusal>,
}

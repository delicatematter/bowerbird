use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::confined;
use crate::id::JobId;
use crate::operation::{ErrorKind, OperationError};
use crate::text_enum;

/// Puts files in the Library. The destination is chosen before: naming belongs to the
/// Library, not the Placer.
pub trait Placer: Send + Sync {
    /// Tries `methods` in order, from the `Storage` of the path written, into `job`'s
    /// [`DestinationPath::placing_path`] (a file `job` left there is replaced first), then
    /// gives it the destination's name without ever replacing a file there, except through
    /// `retire`, given the placing file once it is written. A file at the destination
    /// fails it with `Conflict`.
    fn place_file(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>>;

    /// Writes, renames and removes a small file inside `dir`: whether Bowerbird can place files
    /// there and move them.
    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>>;

    /// Places a file it writes in `from` into `into`, both there already, as a Download's is
    /// placed, and removes both: what that one was placed as.
    fn check_copy(
        &self,
        _from: PathBuf,
        _into: PathBuf,
    ) -> BoxFuture<'_, Result<PlacedAs, OperationError>> {
        let error = OperationError::new(ErrorKind::Unavailable, "no copy check");
        Box::pin(std::future::ready(Err(error)))
    }

    /// Whether a rename can go from `a` to `b`, both there, for a plan to show. The move finds
    /// out, and copies what the disk refuses to rename. Blocks: call it off the runtime.
    fn renames_between(&self, _a: &Path, _b: &Path) -> std::io::Result<bool> {
        Ok(true)
    }

    /// Finishes the deletes made so far on the disk under `dir`, so [`Self::free_bytes`] counts
    /// them. Blocks: call it off the runtime.
    fn settle(&self, _dir: &Path) {}

    /// The bytes free under `dir` to an unprivileged writer, as `statvfs` gives them; `None`
    /// where it cannot tell. Blocks: call it off the runtime.
    fn free_bytes(&self, _dir: &Path) -> Option<u64> {
        None
    }
}

/// Given the placing file, whole: renames it over the file it replaces, in one rename, or
/// answers `Ok(false)` when there is none and nothing was renamed. An error stops the placement,
/// and the old file stays.
pub type Retire = Box<dyn FnOnce(&Path) -> Result<bool, OperationError> + Send>;

/// What a probe of a directory found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StorageProbe {
    /// Mounted read-only, or not writable by this process: nothing can be placed here.
    pub read_only: bool,
    /// Who owns it and whom Bowerbird runs as, when that is why it is `read_only`: not a
    /// read-only mount.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub denied: Option<String>,
}

text_enum! {
    /// What a placed file is on disk beside the Download's.
    pub enum PlacedAs ("placed as") {
        /// One file under two names.
        HardLink = "hard link",
        /// Two files over the same blocks.
        Shared = "shared",
        /// Its space is taken twice.
        Copy = "copy",
        /// The one file, renamed out of the Unpack folder.
        Move = "move",
    }
}

text_enum! {
    /// How a file reaches its destination.
    pub enum PlacementMethod ("placement method") {
        /// `copy_file_range` in record-aligned rounds. Whether blocks were actually shared is
        /// the filesystem's call, which `PlacedAs` says: ext4 copies in the kernel, ZFS shares
        /// only with block cloning enabled.
        BlockShare = "block_share",
        /// `FICLONE`: shares every block or fails. How btrfs and XFS share; fails between
        /// ZFS datasets with `EXDEV`.
        Reflink = "reflink",
        Hardlink = "hardlink",
        /// The system's own copy, for a filesystem and a system without the others.
        Copy = "copy",
        /// Renames the source: for a file Bowerbird made in the Unpack folder, never a
        /// Download's, so no probe has it. Fails across filesystems.
        Move = "move",
    }
}

impl PlacementMethod {
    /// What a Download's file is placed by: each is tried, and the first that works is used.
    pub const ORDER: [Self; 4] = [Self::Hardlink, Self::Reflink, Self::BlockShare, Self::Copy];
    /// [`Self::ORDER`] for a file Bowerbird made in the Unpack folder.
    pub const MADE: [Self; 5] = [
        Self::Move,
        Self::Hardlink,
        Self::Reflink,
        Self::BlockShare,
        Self::Copy,
    ];
    /// [`Self::ORDER`] for a file whose old name is deleted after: never a link to it.
    pub const APART: [Self; 3] = [Self::Reflink, Self::BlockShare, Self::Copy];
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

/// Where a placement puts the file. Never replaced: a file there makes the placement fail.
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
    /// `.<name>.bowerbird-<job id>`. Hidden, so a scan never takes it in. `None` without a file
    /// name.
    pub fn placing_path(&self, job: &JobId) -> Option<PathBuf> {
        let name = self.0.file_name()?;
        let mut temp = OsString::from(".");
        temp.push(name);
        temp.push(format!("{PLACING_MARK}{job}"));
        Some(self.0.with_file_name(temp))
    }
}

const PLACING_MARK: &str = ".bowerbird-";

/// The name of the destination whose placing file is called `name`, as
/// [`DestinationPath::placing_path`] makes it for any Job. None for a trial's.
pub fn placing_for(name: &OsStr) -> Option<&str> {
    let (destination, job) = (name.to_str()?.strip_prefix('.')?).rsplit_once(PLACING_MARK)?;
    let placing = !destination.is_empty() && job.parse::<JobId>().is_ok() && !is_trial_name(name);
    placing.then_some(destination)
}

/// In the name of every small file a probe or a copy check writes.
pub const TRIAL_MARK: &str = "bowerbird-probe-";

/// Whether `name` is a trial file's, or its placing file's.
pub fn is_trial_name(name: &OsStr) -> bool {
    (name.to_str()).is_some_and(|name| {
        name.starts_with('.') && name.trim_start_matches('.').starts_with(TRIAL_MARK)
    })
}

/// A method skipped because the filesystem could not do it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Fallback {
    pub method: PlacementMethod,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Placed {
    /// What the placer called; `placed_as` says what came of it.
    pub method: PlacementMethod,
    pub placed_as: PlacedAs,
    pub bytes: u64,
    pub fell_back: Vec<Fallback>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_placing_file_names_a_destination() {
        let job = JobId::generate();
        let film = DestinationPath::new("films/Dune.bowerbird-1.mkv");
        let placing = film.placing_path(&job).unwrap();
        let name = placing.file_name().unwrap();
        assert_eq!(placing_for(name), Some("Dune.bowerbird-1.mkv"));
        for name in [
            "Dune.mkv".to_owned(),
            format!("Dune.mkv{PLACING_MARK}{job}"),
            format!("{PLACING_MARK}{job}"),
            format!(".Dune.mkv{PLACING_MARK}{job}.part"),
            format!(".Dune.mkv{PLACING_MARK}41-0-123"),
            format!(".{TRIAL_MARK}{job}"),
            format!("..{TRIAL_MARK}{job}{PLACING_MARK}{job}"),
        ] {
            assert_eq!(placing_for(name.as_ref()), None, "{name}");
        }
    }
}

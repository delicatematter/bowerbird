use std::path::{Path, PathBuf};

use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::operation::OperationError;
use crate::text_enum;

/// Puts files in the Library. The destination is chosen before: naming belongs to the
/// Library, not the Placer.
pub trait Placer: Send + Sync {
    /// An existing destination is replaced atomically.
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
    ) -> BoxFuture<'_, Result<Placed, OperationError>>;
}

text_enum! {
    /// How a file reaches its destination.
    pub enum PlacementMethod ("placement method") {
        /// `copy_file_range` in record-aligned rounds. Whether blocks were actually shared is
        /// the filesystem's call: ext4 copies in the kernel, ZFS shares only with block
        /// cloning enabled. Only the pool's clone counters or the elapsed time tell.
        BlockShare = "block_share",
        Hardlink = "hardlink",
        /// A read/write loop, never `copy_file_range`, so it is a real copy to compare with.
        Copy = "copy",
    }
}

impl PlacementMethod {
    /// Independent files first: a hardlinked Library file is the seeding file.
    pub const PREFERRED: [Self; 3] = [Self::BlockShare, Self::Hardlink, Self::Copy];
}

/// The file a Placement reads. Never written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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
}

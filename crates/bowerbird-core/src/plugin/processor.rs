use std::path::PathBuf;

use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::operation::OperationError;
use crate::plugin::download_client::DownloadFile;

/// Changes files inside the Workspace, never the Download itself. An error sends the Part
/// to `needs_help`; `Processed::Refused` gives up on the Release instead.
pub trait Processor: Send + Sync {
    /// Whether it has work in this Download. The engine makes a Workspace only when one
    /// does, so a Download nobody processes is placed straight from where it seeds.
    fn applies(&self, _files: &[DownloadFile]) -> bool {
        true
    }

    /// A Download file it reads where it lies, so the Workspace need not copy it; it is
    /// in `Workspace::download` instead.
    fn reads_in_place(&self, _file: &DownloadFile) -> bool {
        false
    }

    fn process<'a>(
        &'a self,
        workspace: &'a mut Workspace,
    ) -> BoxFuture<'a, Result<Processed, OperationError>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Processed {
    Done,
    /// The Release cannot give the Parts what it claimed, e.g. an encrypted archive. The
    /// reason is for a person.
    Refused {
        reason: String,
    },
}

/// A block-shared copy of a Download that Processors change, so the original keeps
/// seeding. A Processor that adds or removes files updates `files`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Workspace {
    pub dir: PathBuf,
    pub files: Vec<DownloadFile>,
    /// The Download's files a Processor reads in place, left out of `files`. Read only:
    /// they are seeding.
    pub download: Vec<DownloadFile>,
}

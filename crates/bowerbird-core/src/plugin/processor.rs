use std::path::PathBuf;

use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::operation::OperationError;
use crate::plugin::download_client::DownloadFile;

/// Changes files inside the Workspace, never the Download itself. An error sends the Part
/// to `needs_help`.
pub trait Processor: Send + Sync {
    fn process<'a>(
        &'a self,
        workspace: &'a mut Workspace,
    ) -> BoxFuture<'a, Result<(), OperationError>>;
}

/// A block-shared copy of a Download that Processors change, so the original keeps
/// seeding. A Processor that adds or removes files updates `files`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Workspace {
    pub dir: PathBuf,
    pub files: Vec<DownloadFile>,
}

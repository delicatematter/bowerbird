use std::path::Path;

use futures::future::BoxFuture;

use crate::operation::OperationError;
use crate::plugin::download_client::DownloadFile;

/// Makes new files from a Download's, reading them where they seed and never writing,
/// moving or removing one. An error sends the Part to `needs_help`; `Processed::Refused`
/// refuses the Release instead.
pub trait Processor: Send + Sync {
    /// A Download file it makes others from, so Place sees what it made instead. A
    /// Download with none is placed straight from where it seeds.
    fn takes(&self, file: &DownloadFile) -> bool;

    /// Reads `taken` and writes what it makes below `into`, the Job's Unpack folder,
    /// which it creates.
    fn process<'a>(
        &'a self,
        taken: &'a [DownloadFile],
        into: &'a Path,
    ) -> BoxFuture<'a, Result<Processed, OperationError>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Processed {
    /// The files it made, below the Unpack folder.
    Done(Vec<DownloadFile>),
    /// The Release cannot give the Parts what it claimed, e.g. an encrypted archive. The
    /// reason is for a person.
    Refused { reason: String },
}

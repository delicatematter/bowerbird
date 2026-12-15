use std::path::Path;

use futures::future::BoxFuture;

use crate::operation::OperationError;
use crate::plugin::download_client::DownloadFile;

/// Makes new files from a Download's, reading them where they seed and never writing,
/// moving or removing one. An error sends the Part to `needs_help`; `Processed::Refused`
/// refuses the Release instead. A read error is sorted between the two by
/// [`Blame`](crate::plugin::Blame).
pub trait Processor: Send + Sync {
    /// A Download file it makes others from, so Place sees what it made instead. A
    /// Download with none is placed straight from where it seeds.
    fn takes(&self, file: &DownloadFile) -> bool;

    /// Reads `taken` and writes what it makes below `into`, the Job's Unpack folder,
    /// which it creates when it writes there.
    fn process<'a>(
        &'a self,
        taken: &'a [DownloadFile],
        into: &'a Path,
    ) -> BoxFuture<'a, Result<Processed, OperationError>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Processed {
    Done {
        /// The files it made, below the Unpack folder.
        made: Vec<DownloadFile>,
        /// Archives it could not read, for a reason that is the Release's. The engine
        /// refuses the Release for one only when it may hold a wanted video.
        unread: Vec<Unread>,
    },
    /// The Release cannot give the Parts what it claimed. The reason is for a person.
    Refused { reason: String },
}

/// An archive a Processor could not read: damaged, encrypted, or in a form it does not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unread {
    /// The whole archive's, every volume of a set.
    pub bytes: u64,
    /// Names the archive, for a person; the Release's refusal reason when it is needed.
    pub reason: String,
}

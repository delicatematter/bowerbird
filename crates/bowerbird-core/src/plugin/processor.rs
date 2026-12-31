use std::path::Path;

use futures::future::BoxFuture;

use crate::Percent;
use crate::operation::OperationError;
use crate::plugin::download_client::DownloadFile;

/// Makes new files from a Download's, reading them where they seed and never writing,
/// moving or removing one. An error ends the Job; `Processed::Refused` refuses the
/// Release too. A read error is sorted between the two by
/// [`Blame`](crate::plugin::Blame).
pub trait Processor: Send + Sync {
    /// A Download file it makes others from, so Place sees what it made instead. A
    /// Download with none is placed straight from where it seeds.
    fn takes(&self, file: &DownloadFile) -> bool;

    /// Reads `taken` and writes what it makes below `into`, the Job's Unpack folder,
    /// which it creates when it writes there. What is past `limits` is left unread.
    fn process<'a>(
        &'a self,
        taken: &'a [DownloadFile],
        into: &'a Path,
        limits: UnpackLimits,
    ) -> BoxFuture<'a, Result<Processed, OperationError>>;
}

/// What the archives of one Download may hold, by the `security` settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnpackLimits {
    /// The most files and folders they list together.
    pub entries: u64,
    /// The most they unpack to, as a share of their own size.
    pub unpacked: Percent,
    /// Whether a program in one refuses the Release.
    pub refuse_programs: bool,
    /// Whether a disc image in one does.
    pub refuse_disc_images: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Processed {
    /// The Media path's disk was full before all `needs` bytes were written. Nobody's fault,
    /// so the Download is kept and tried again once they are free.
    NoRoom { needs: u64 },
    Done {
        /// The files it made, below the Unpack folder.
        made: Vec<DownloadFile>,
        /// Archives it could not read, for a reason that is the Release's. The engine
        /// refuses the Release for one only when it may hold a wanted video.
        unread: Vec<Unread>,
    },
    /// An archive lists a program, and `UnpackLimits::refuse_programs` is on. The program is not
    /// written.
    HoldsProgram { archive: String, program: String },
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

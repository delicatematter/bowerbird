//! The Library: the Matcher, the naming scheme for placed files, media files, the
//! Media path choice, `library_scan`, which adopts what is already in the Media paths, and the
//! Title and Tag operations.

mod episode_matcher;
mod film_matcher;
pub mod gauges;
pub mod guard;
mod library_scan;
pub mod media_file;
pub mod media_path_choice;
pub mod media_path_storage;
pub mod naming;
mod operations;
mod own_folders;
mod recognise;
mod scan_refusal;
mod unmatched;

pub use bowerbird_store::want::TitleSummary;
pub use film_matcher::{Unmatchable, is_main_video, is_sample};
pub use library_scan::{
    FEATURE_LENGTH, LibraryScan, LibraryScanInput, LibraryScanOutput, LibraryUnmatched,
    LibraryUnmatchedInput, LibraryUnmatchedOutput, MediaPathScan, MediaPathUnmatched, Unmatched,
};
pub use media_file::{Adopted, LibraryPath, MediaFile, NewMediaFile, TABLES};
pub use media_path_choice::{
    MediaPathChoice, MediaPathChooser, MediaPathReason, TitleMediaPaths, validate_library,
};
pub use operations::{
    PlacementExplainInput, PlacementExplainOutput, TagInput, TagListInput, TagListOutput,
    TitleListInput, TitleListOutput, register,
};
pub use own_folders::OwnFolders;
pub use scan_refusal::{ScanRefusal, ScanRefusalCause};
pub use unmatched::{
    LibraryAdoptInput, LibraryAdoptOutput, LibraryIgnoreInput, LibraryIgnoreOutput, adopt_known,
};

use bowerbird_core::plugin::{DownloadFile, FileMatch, Matcher};
use bowerbird_core::{Kind, Part, Title};

/// The Matcher: a film's files by `film_matcher`, every show Kind's by `episode_matcher`.
#[derive(Debug, Clone, Copy, Default)]
pub struct KindMatcher;

impl Matcher for KindMatcher {
    fn match_files(&self, title: &Title, parts: &[Part], files: &[DownloadFile]) -> Vec<FileMatch> {
        match title.kind {
            Kind::Film => film_matcher::match_files(parts, files),
            Kind::Show | Kind::DailyShow | Kind::Anime => {
                episode_matcher::match_files(parts, files)
            }
        }
    }
}

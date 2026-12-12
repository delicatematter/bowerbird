//! The Library: the Matcher, the naming scheme for placed files, media files, the
//! Root choice, `library_scan`, which adopts what is already in the Roots, and the
//! Title and Tag operations.

mod episode_matcher;
mod film_matcher;
pub mod gauges;
pub mod guard;
mod library_scan;
pub mod media_file;
pub mod naming;
mod operations;
mod own_folders;
mod recognise;
pub mod root_choice;
pub mod root_storage;
mod scan_refusal;
mod unmatched;

pub use bowerbird_store::want::TitleSummary;
pub use episode_matcher::{EpisodeMatcher, KindMatcher};
pub use film_matcher::{Clues, FilmMatcher, Identified, Unmatchable, is_sample, is_video};
pub use library_scan::{
    FEATURE_LENGTH, LibraryScan, LibraryScanInput, LibraryScanOutput, LibraryUnmatched,
    LibraryUnmatchedInput, LibraryUnmatchedOutput, RootScan, RootUnmatched, Unmatched,
};
pub use media_file::{Adopted, LibraryPath, MIGRATIONS, MediaFile, NewMediaFile};
pub use operations::{
    PlacementExplainInput, PlacementExplainOutput, TagInput, TagListInput, TagListOutput,
    TitleGetInput, TitleGetOutput, TitleListInput, TitleListOutput, register,
};
pub use own_folders::OwnFolders;
pub use root_choice::{RootChoice, RootChooser, RootReason, TitleRoots, validate_library};
pub use scan_refusal::{ScanRefusal, ScanRefusalCause};
pub use unmatched::{
    LibraryAdoptInput, LibraryAdoptOutput, LibraryIgnoreInput, LibraryIgnoreOutput, adopt_known,
};

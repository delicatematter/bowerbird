//! Libraries: the Matcher, the naming scheme for placed files, media files, and
//! `library_scan`, which adopts what is already on disk, and `title_list`/`title_get`.

mod episode_matcher;
mod film_matcher;
mod library_scan;
pub mod media_file;
pub mod naming;
mod operations;

pub use bowerbird_store::want::TitleSummary;
pub use episode_matcher::{EpisodeMatcher, KindMatcher};
pub use film_matcher::{FilmMatcher, Identified, Unmatchable, is_sample, is_video};
pub use library_scan::{
    LibraryScan, LibraryScanInput, LibraryScanOutput, LibraryUnmatched, LibraryUnmatchedOutput,
    Unmatched,
};
pub use media_file::{Adopted, LibraryPath, MIGRATIONS, MediaFile, NewMediaFile};
pub use operations::{TitleGetInput, TitleGetOutput, TitleListInput, TitleListOutput, register};

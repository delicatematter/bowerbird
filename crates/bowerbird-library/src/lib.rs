//! Libraries: the Matcher, the naming scheme for placed files, media files, and
//! `library_scan`, which adopts what is already on disk.

mod film_matcher;
mod library_scan;
pub mod media_file;
pub mod naming;

pub use film_matcher::{FilmMatcher, Identified, Unmatchable};
pub use library_scan::{LibraryScan, LibraryScanInput, LibraryScanOutput, Unmatched, register};
pub use media_file::{Adopted, LibraryPath, MIGRATIONS, MediaFile, NewMediaFile};

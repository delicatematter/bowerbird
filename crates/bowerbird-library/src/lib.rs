//! The Library: the Matcher, where placed files go (`naming`), media files, the
//! Media path choice, `library_scan`, which adopts what is already in the Media paths, and the
//! Title and Tag operations.

mod absent;
mod archive;
pub mod copy_checks;
pub mod doctor;
mod episode_matcher;
pub mod file_warnings;
mod files;
mod files_name;
mod film_matcher;
pub mod folder_id;
mod folder_list;
mod found;
pub mod gauges;
pub mod guard;
pub mod in_flight;
mod library_scan;
mod live_library;
pub mod media_file;
pub mod media_path_choice;
pub mod media_path_storage;
mod moved;
pub mod name_format;
pub mod naming;
mod naming_settings;
pub mod onboarding;
mod operations;
mod own_folders;
pub mod owner;
pub mod placer;
mod re_added;
mod recognize;
mod same_file;
mod scan_refusal;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod torrent_contents;
mod unmatched;
mod unpack;

pub use absent::{Absent, Looks, STANDS, STANDS_TO_START, absent};
pub use archive::{Archive, archive};
pub use bowerbird_titles::want::TitleSummary;
pub use episode_matcher::{
    file_numbers, named_by_folder, names_no_episode, names_no_episode_at_all,
};
pub use files::{
    Confirmed, FileAt, Files, Identity, Source, To, Version, Why, is_unpack_folder_name,
    unpack_folder_name,
};
pub use files_name::{FilesName, files_name};
pub use film_matcher::{Identified, Unmatchable, is_main_video, is_sample};
pub use found::{FoundOnDisk, StoredFound};
pub use library_scan::{
    FEATURE_LENGTH, Joined, LibraryScan, LibraryScanInput, LibraryScanOutput, LibraryScanStarted,
    LibraryUnmatched, LibraryUnmatchedInput, LibraryUnmatchedOutput, MediaPathScan,
    MediaPathUnmatched, ReadCount, ScanProgress, Unmatched, certain, folders_in, missing_from_disk,
    numbered_set,
};
pub use live_library::LiveLibrary;
pub use media_file::{Adopted, MediaFile, NewMediaFile, TABLES};
pub use media_path_choice::{
    MediaPathChoice, MediaPathReason, TitleMediaPaths, library_on_save, unreadable,
    validate_library,
};
pub use naming_settings::NamingSettings;
pub use operations::{
    TitleExplainPlacementInput, TitleExplainPlacementOutput, TitleListTagsInput,
    TitleListTagsOutput, register,
};
pub use own_folders::{
    Overlap, OwnFolders, download_folder_of, media_path_in_the_way, save_path_in_the_way,
    save_path_overlaps, save_path_refusal, save_path_warning,
};
pub use recognize::FileRead;
pub use scan_refusal::{
    CHECK_MOUNTED, ScanRefusal, ScanRefusalCause, absent_by_refusal, refuse_absent,
};
pub use torrent_contents::{is_disc_image, is_program, may_hold_media};
pub use unmatched::{
    LibraryAdoptInput, LibraryAdoptOutput, LibraryIgnoreInput, LibraryIgnoreOutput, adopt_known,
    judge_again, warn_not_imported,
};
pub use unpack::Unpack;

use std::path::{Path, PathBuf};
use std::time::Duration;

use bowerbird_core::id::PartId;
use bowerbird_core::plugin::DownloadFile;
use bowerbird_core::{AbsoluteNumbers, Kind, Numbering, Part, PartNumber, Title};

/// A file the Matcher assigned to a Part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMatch {
    pub path: PathBuf,
    pub part_id: PartId,
    /// A numbered piece, 1 to n, and what would make a film's set one film: [`certain`]
    /// decides once the pieces' lengths are read. Place refuses an episode's pieces.
    pub piece: Option<(Joined, u32)>,
}

/// What a person's pick overruled in its Release's name (BEHAVIORS.md 4.8): its videos' names
/// are then not refused for the same.
#[derive(Debug, Clone, Copy, Default)]
pub struct Overruled {
    /// It reads as another film's or show's.
    pub other_title: bool,
    /// It reads as extras.
    pub extras: bool,
}

/// The Matcher: a Download's files to the Title's Parts, a film's by `film_matcher`, every
/// show Kind's by `episode_matcher`. Files no Part claims (samples, extras, NFOs) are left
/// out; a Part with no file is one the Download did not deliver. `all_parts` is all the
/// Title's Parts: a show tagged `anime` counts its Absolute numbers across them. `read_as`
/// gives a Part its Release named by another Episode order's numbers, which its file
/// carries in place of the Part's own.
pub fn match_files(
    title: &Title,
    parts: &[Part],
    all_parts: &[Part],
    files: &[DownloadFile],
    read_as: &[(PartId, PartNumber)],
    overruled: Overruled,
) -> Vec<FileMatch> {
    let videos = film_matcher::videos(files, overruled);
    match title.kind {
        Kind::Film => film_matcher::match_files(parts, videos),
        Kind::Show => {
            let absolutes = (title.numbering() == Numbering::Absolute)
                .then(|| AbsoluteNumbers::from_parts(all_parts));
            episode_matcher::match_files(absolutes.as_ref(), parts, &videos, read_as)
        }
    }
}

/// Why the video at `path`, matched alone, may be one disc and not the whole Part:
/// a disc mark in its name or, for a film, its folder's. A show's folders number a box's
/// discs, each holding whole episodes. A video that [`runs_whole`] is the whole Part.
pub fn lone_piece(kind: Kind, path: &Path) -> Option<&'static str> {
    let named = |path: Option<&Path>| {
        path.and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .is_some_and(library_scan::disc_mark)
    };
    match kind {
        Kind::Film if named(Some(path)) || named(path.parent()) => {
            Some("one disc, not the whole film")
        }
        Kind::Show if named(Some(path)) => Some("one disc, not the whole episode"),
        Kind::Film | Kind::Show => None,
    }
}

/// Whether a video running `runs` is the whole of what is listed to run `listed`, not one
/// disc of it. One disc of two runs about half. A shorter cut than the one listed still
/// runs most of it. `runs` comes from the file, so it saturates rather than overflows.
pub fn runs_whole(runs: Duration, listed: Duration) -> bool {
    runs.saturating_mul(4) >= listed.saturating_mul(3)
}

/// Why the video at `file_name`, matched to `parts`, is another episode or show by its
/// name. A film's video is not judged by its name. `read_as` as for [`match_files`].
pub fn names_another(
    title: &Title,
    parts: &[&Part],
    release: &str,
    file_name: &str,
    read_as: &[(PartId, PartNumber)],
    overruled: Overruled,
) -> Option<String> {
    match title.kind {
        Kind::Film => None,
        Kind::Show => {
            episode_matcher::names_another(title, parts, release, file_name, read_as, overruled)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_whole_by_three_quarters() {
        let listed = Duration::from_secs(120 * 60);
        for (runs, whole) in [
            (Duration::from_secs(60 * 60), false),
            (Duration::from_secs(90 * 60), true),
            (Duration::from_secs(118 * 60), true),
            (Duration::MAX, true),
        ] {
            assert_eq!(runs_whole(runs, listed), whole, "{runs:?}");
        }
    }
}

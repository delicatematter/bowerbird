//! Films: one Part, one video file.

use std::path::Path;
use std::sync::LazyLock;

use bowerbird_core::plugin::{DownloadFile, Parser};
use bowerbird_core::{ExternalIds, ParsedRelease, Part, text_enum};
use bowerbird_profiles::parser::{FilmParser, ShowParser};
use regex::Regex;

use crate::library_scan::numbered_set;
use crate::{FileMatch, Overruled};

/// Disc images and legacy containers are in, so a Library built by another program adopts
/// in full.
const VIDEO_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "m4v", "avi", "mov", "wmv", "mpg", "mpeg", "ts", "m2ts", "webm", "iso", "img",
    "vob", "divx", "xvid", "flv", "f4v", "3gp", "3g2", "ogm", "ogv", "asf", "rm", "rmvb", "mk3d",
    "m2v", "wtv", "dvr-ms",
];

/// A Blu-ray or DVD copied file by file: the film is many files, not one.
const DISC_FOLDERS: &[&str] = &["BDMV", "VIDEO_TS"];

/// A DVD's files copied without their `VIDEO_TS` folder.
static DISC_FILE: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)^(?:VTS_\d+_\d+|VIDEO_TS)\.VOB$"));

/// What the name of an extra beside a film ends in; `-sample` also covers release samples.
const EXTRA_SUFFIXES: &[&str] = &[
    "-sample",
    "-trailer",
    "-featurette",
    "-behindthescenes",
    "-deleted",
    "-deletedscene",
    "-interview",
    "-scene",
    "-short",
    "-other",
];

/// `Title (Year)` exactly: read as written, so `Mr. Smith` keeps
/// its dot, which the Parser would take for a separator.
static RADARR_FOLDER: LazyLock<Regex> =
    LazyLock::new(|| regex(r"^(?P<name>.+?) \((?P<year>(?:18|19|20)\d\d)\)$"));

static SAMPLE_WORD: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)(?:^|[ ._\-\[(])sample(?:[ ._\-\])]|$)"));

/// Only the whole name, for a word a show may be called: `Extras`, `Bonus Family`.
static EXTRAS_FOLDER: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?ix)^(?:
            (?:samples?|trailers?|extras?|bonus|featurettes?|interviews?|scenes?|shorts?|clips?
                |others?|backdrops|theme[\ ._-]*music)
            |(?:(?:special|bonus)[\ ._-]*(?:features?|dis[ck]s?|materials?)
                |behind[\ ._-]*the[\ ._-]*scenes|deleted[\ ._-]*scenes?|making[\ ._-]*of)
                (?:[\ ._-].*)?
        )$",
    )
});

pub(crate) fn regex(pattern: &str) -> Regex {
    #[allow(
        clippy::expect_used,
        reason = "every pattern is a literal, and the tests run each one"
    )]
    Regex::new(pattern).expect("literal pattern compiles")
}

text_enum! {
    #[derive(PartialOrd, Ord)]
    pub enum Unmatchable ("unmatchable reason") {
        /// Neither the folder nor the file name gives a title.
        NoTitle = "no_title",
        /// A film without a year.
        NoYear = "no_year",
        /// A film or show folder with no video file in it.
        NoVideo = "no_video",
        /// A folder with no video of its own whose folders hold some, or another show's folder in a
        /// show's.
        TitlesBelow = "titles_below",
        /// A Blu-ray or DVD folder.
        DiscFolder = "disc_folder",
        /// A film or episode that already has a file, or matched a larger one.
        ExtraVideo = "extra_video",
        /// A show's video whose name gives no episode, air date or, for anime,
        /// absolute number.
        NoEpisode = "no_episode",
        /// A video outside any show folder, or a film in a Media path that takes
        /// only shows.
        NoShowFolder = "no_show_folder",
        /// The path is not UTF-8.
        NotUtf8 = "not_utf8",
        /// A folder the process may not read.
        Unreadable = "unreadable",
        /// A symlink out of the Media path: never followed.
        LeadsOutside = "leads_outside",
        /// A film or show no Title has: `library_adopt` imports it.
        NotImported = "not_imported",
        /// Ignored at the last scan, not since: the next scan takes it in or lists
        /// it.
        Unscanned = "unscanned",
        /// A file of a Title taken out of the Library: a scan never takes it in.
        Removed = "removed",
    }
}

impl Unmatchable {
    /// Whether a file left alone for this reason waits on a person: a removed Title's file
    /// was kept on purpose.
    pub fn waits(self) -> bool {
        self != Self::Removed
    }
}

/// What a file says about itself beyond its name: the title, year and ids written into
/// its container, or into an `.nfo` beside it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Clues {
    pub title: Option<String>,
    pub year: Option<u16>,
    pub ids: ExternalIds,
}

/// What a name on disk says about the film in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identified {
    pub name: String,
    pub year: u16,
    /// The file's name, parsed: quality, edition and the rest.
    pub parsed: ParsedRelease,
}

/// Names the film in `file`, which sits in `folder` unless it is loose in its
/// Media path. The folder decides the title and year; the file only when
/// the folder does not say.
///
/// Clues read from the file (`Clues::default()` before any are): a written title and year
/// win, since they come as a pair; what is missing comes from the names. A written year
/// alone places nothing: a phone stamps one on every home video.
pub fn identify(
    folder: Option<&str>,
    file: &str,
    clues: &Clues,
) -> Result<Identified, Unmatchable> {
    let written = clues.title.as_deref().map(written_title);
    let has_name = written.as_ref().is_some_and(|(name, _)| !name.is_empty());
    let clues = &Clues {
        title: written.as_ref().map(|(name, _)| name.clone()),
        year: clues
            .year
            .or(written.and_then(|(_, year)| year))
            .filter(|_| has_name || !clues.ids.is_empty()),
        ids: clues.ids.clone(),
    };
    let parsed = FilmParser.parse_file(file);
    let named = folder.and_then(named_folder);
    let folder_parsed = folder.map(|folder| FilmParser.parse(folder));
    let name_title = named
        .as_ref()
        .map(|(name, _)| name.clone())
        .or_else(|| folder_parsed.as_ref()?.title().map(str::to_owned))
        .or_else(|| parsed.title().map(str::to_owned));
    let name_year = named
        .as_ref()
        .map(|(_, year)| *year)
        .or(folder_parsed.as_ref().and_then(|p| p.year))
        .or(parsed.year);
    let (name, year) = match (&clues.title, name_title) {
        (Some(title), _) => (title.clone(), clues.year.or(name_year)),
        (None, Some(name)) => (name, name_year.or(clues.year)),
        (None, None) => return Err(Unmatchable::NoTitle),
    };
    if name.trim().is_empty() {
        return Err(Unmatchable::NoTitle);
    }
    let year = year.ok_or(Unmatchable::NoYear)?;
    Ok(Identified { name, year, parsed })
}

/// A container title is often the release name (`Die.Hard.1988.1080p.BluRay-GRP`). Only a
/// title with no space goes through the Parser: with spaces it is read as written, so
/// `Mr. Smith Goes to Washington` keeps its dot and `Death Race 2000` its number.
fn written_title(title: &str) -> (String, Option<u16>) {
    let title = title.trim();
    if let Some((name, year)) = named_folder(title) {
        return (name, Some(year));
    }
    if title.contains(char::is_whitespace) {
        return (title.to_owned(), None);
    }
    let parsed = FilmParser.parse(title);
    match parsed.title() {
        Some(name) if !name.trim().is_empty() => (name.to_owned(), parsed.year),
        _ => (title.to_owned(), None),
    }
}

/// A video that is not a sample or another extra (`-trailer`, `-featurette`, …).
pub fn is_main_video(path: &Path) -> bool {
    is_video(path) && !is_extra(path)
}

pub(crate) fn is_video(path: &Path) -> bool {
    let extension = path.extension().and_then(|e| e.to_str());
    extension.is_some_and(|e| VIDEO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Title and year of a folder named `Title (Year)`.
pub(crate) fn named_folder(folder: &str) -> Option<(String, u16)> {
    let found = RADARR_FOLDER.captures(folder)?;
    let year = found["year"].parse().ok()?;
    Some((found["name"].trim().to_owned(), year))
}

pub fn is_disc_file(name: &str) -> bool {
    DISC_FILE.is_match(name)
}

pub fn is_disc_folder(name: &str) -> bool {
    DISC_FOLDERS
        .iter()
        .any(|folder| name.eq_ignore_ascii_case(folder))
}

/// A folder of what comes with a film or show, by the names media servers and Trackers give it.
pub(crate) fn is_extras_folder(name: &str) -> bool {
    EXTRAS_FOLDER.is_match(name) || ShowParser.parse(name).extras
}

/// A sample clip: `sample` as a word in the file's stem, so `Samples of Life` is not one.
pub fn is_sample(path: &Path) -> bool {
    path.file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|stem| SAMPLE_WORD.is_match(stem))
}

fn is_extra(path: &Path) -> bool {
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = stem.to_ascii_lowercase();
    EXTRA_SUFFIXES.iter().any(|suffix| lower.ends_with(suffix)) || is_sample(path)
}

fn file_name(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
}

/// The videos of a Download that are not samples or extras. Those named as extras count when
/// it has no other and a person's pick says it holds none.
pub(crate) fn videos(files: &[DownloadFile], overruled: Overruled) -> Vec<&DownloadFile> {
    let main: Vec<&DownloadFile> = (files.iter())
        .filter(|file| is_main_video(&file.path))
        .collect();
    if !main.is_empty() || !overruled.extras {
        return main;
    }
    (files.iter())
        .filter(|file| is_video(&file.path) && !is_sample(&file.path))
        .collect()
}

/// A film's one Part gets the [`largest_or_pieces`] of `videos`.
pub(crate) fn match_files(parts: &[Part], videos: Vec<&DownloadFile>) -> Vec<FileMatch> {
    let Some(part) = parts.iter().find(|part| part.season.is_none()) else {
        return Vec::new();
    };
    largest_or_pieces(part, videos)
}

/// The largest of `videos` for `part`, or every piece of the numbered set it is one of,
/// by the scan's rule on file names, or on folder and file name together. Films and
/// episodes share it.
pub(crate) fn largest_or_pieces(part: &Part, mut videos: Vec<&DownloadFile>) -> Vec<FileMatch> {
    videos.sort_by_key(|file| std::cmp::Reverse(file.bytes));
    let names: Vec<&str> = videos.iter().map(|file| file_name(&file.path)).collect();
    // `CD1/film.avi` and `CD2/film.avi` carry the number in the folder only.
    // A matching key, so a space: the engine's `folder/name` is display text.
    let in_folders: Vec<String> = videos
        .iter()
        .map(|file| {
            let folder = file.path.parent().map(file_name).unwrap_or("");
            format!("{folder} {}", file_name(&file.path))
        })
        .collect();
    let in_folders: Vec<&str> = in_folders.iter().map(String::as_str).collect();
    let (joined, set) = match numbered_set(&names).or_else(|| numbered_set(&in_folders)) {
        Some((joined, set)) => (Some(joined), set),
        None if videos.is_empty() => return Vec::new(),
        None => (None, vec![0]),
    };
    // `numbered_set` gives the pieces in order, 1 to n with none missing.
    set.into_iter()
        .zip(1..)
        .map(|(index, number)| FileMatch {
            path: videos[index].path.clone(),
            part_id: part.id.clone(),
            piece: joined.map(|joined| (joined, number)),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use bowerbird_core::id::{PartId, TitleId};
    use bowerbird_core::plugin::ReleaseDates;
    use bowerbird_core::{ExternalIds, PartState, Resolution, Source};

    use super::*;

    /// Folder and file names as found in a Radarr-managed Library, with the usual
    /// variations: scene-named files, no folder year, loose files, odd punctuation.
    type Case<'a> = (
        Option<&'a str>,
        &'a str,
        &'a str,
        u16,
        Option<Source>,
        Option<Resolution>,
    );

    #[test]
    fn identifies_films_on_disk() {
        let cases: &[Case<'_>] = &[
            (
                Some("Dune (2021)"),
                "Dune (2021) [Bluray-1080p].mkv",
                "Dune",
                2021,
                Some(Source::BluRay),
                Some(Resolution::P1080),
            ),
            (
                Some("Death Race 2000 (1975)"),
                "Death Race 2000 (1975) [Remux-2160p].mkv",
                "Death Race 2000",
                1975,
                Some(Source::BluRay),
                Some(Resolution::P2160),
            ),
            (
                Some("Mr. Smith Goes to Washington (1939)"),
                "Mr. Smith Goes to Washington (1939) [Bluray-720p].mkv",
                "Mr. Smith Goes to Washington",
                1939,
                Some(Source::BluRay),
                Some(Resolution::P720),
            ),
            (
                Some("Mission - Impossible (1996)"),
                "Mission - Impossible (1996) [WEBDL-1080p].mkv",
                "Mission - Impossible",
                1996,
                Some(Source::WebDl),
                Some(Resolution::P1080),
            ),
            (
                Some("1917 (2019)"),
                "1917 (2019) [WEBRip-2160p].mp4",
                "1917",
                2019,
                Some(Source::WebRip),
                Some(Resolution::P2160),
            ),
            (
                Some("(Untitled) (2009)"),
                "(Untitled) (2009) [Bluray-1080p].mkv",
                "(Untitled)",
                2009,
                Some(Source::BluRay),
                Some(Resolution::P1080),
            ),
            (
                Some("Amélie (2001)"),
                "Amélie (2001) [DVD].avi",
                "Amélie",
                2001,
                Some(Source::Dvd),
                Some(Resolution::P480),
            ),
            // The scene name Radarr kept when renaming was off.
            (
                Some("Arrival (2016)"),
                "Arrival.2016.1080p.BluRay.x264-SPARKS.mkv",
                "Arrival",
                2016,
                Some(Source::BluRay),
                Some(Resolution::P1080),
            ),
            // A folder without a year takes it from the file.
            (
                Some("Heat"),
                "Heat.1995.Directors.Cut.2160p.UHD.BluRay.x265-GROUP.mkv",
                "Heat",
                1995,
                Some(Source::BluRay),
                Some(Resolution::P2160),
            ),
            // A scene-named folder.
            (
                Some("The.Matrix.1999.1080p.BluRay.x264-GROUP"),
                "the.matrix.1999.1080p.bluray.x264-group.mkv",
                "The Matrix",
                1999,
                Some(Source::BluRay),
                Some(Resolution::P1080),
            ),
            // Loose in its Media path.
            (
                None,
                "Alien (1979) [Bluray-1080p].mkv",
                "Alien",
                1979,
                Some(Source::BluRay),
                Some(Resolution::P1080),
            ),
            // Radarr's default file name, without brackets.
            (
                Some("Parasite (2019)"),
                "Parasite (2019) Bluray-2160p.mkv",
                "Parasite",
                2019,
                Some(Source::BluRay),
                Some(Resolution::P2160),
            ),
        ];
        for &(folder, file, name, year, source, resolution) in cases {
            let identified = identify(folder, file, &Clues::default()).unwrap();
            assert_eq!(identified.name, name, "{file}");
            assert_eq!(identified.year, year, "{file}");
            assert_eq!(identified.parsed.quality.source, source, "{file}");
            assert_eq!(identified.parsed.quality.resolution, resolution, "{file}");
        }
    }

    #[test]
    fn reports_what_it_cannot_identify() {
        assert_eq!(
            identify(Some("Heat"), "Heat.mkv", &Clues::default()),
            Err(Unmatchable::NoYear)
        );
        assert_eq!(
            identify(None, "movie.mkv", &Clues::default()),
            Err(Unmatchable::NoYear)
        );
    }

    #[test]
    fn extras_and_videos() {
        for extra in [
            "Dune (2021)-trailer.mkv",
            "sample.mkv",
            "dune.2021.1080p-sample.mkv",
            "Sample/dune-sample.mkv",
            "Dune (2021) [sample].mkv",
        ] {
            assert!(is_extra(Path::new(extra)), "{extra}");
        }
        for film in [
            "Dune (2021) [Bluray-1080p].mkv",
            "Samples of Life (2003).mkv",
        ] {
            assert!(!is_extra(Path::new(film)), "{film}");
        }
        assert!(is_main_video(Path::new("a.MKV")), "case");
        assert!(!is_main_video(Path::new("a.nfo")), "nfo");
        assert!(!is_main_video(Path::new("a.srt")), "srt");
    }

    #[test]
    fn the_largest_film_file_is_the_part() {
        let part = Part {
            id: PartId::generate(),
            title_id: TitleId::generate(),
            state: PartState::Downloading,
            season: None,
            number: None,
            name: None,
            release_dates: ReleaseDates::default(),
            absolute: None,
            tvdb_id: None,
        };
        let file = |path: &str, bytes: u64| DownloadFile {
            path: PathBuf::from(path),
            bytes,
        };
        let files = [
            file("/dl/Dune/dune-sample.mkv", 900_000_000_000),
            file("/dl/Dune/Dune.2021.1080p.mkv", 8_000_000_000),
            file("/dl/Dune/Dune.2021.nfo", 9_000_000_000_000),
            file("/dl/Dune/extra.mkv", 1_000_000),
        ];
        let matches = match_files(
            std::slice::from_ref(&part),
            videos(&files, Overruled::default()),
        );
        assert_eq!(
            matches,
            vec![FileMatch {
                path: PathBuf::from("/dl/Dune/Dune.2021.1080p.mkv"),
                part_id: part.id.clone(),
                piece: None,
            }]
        );

        // A disc image is the film.
        let iso = [file("/dl/Dune/Dune.2021.iso", 40_000_000_000)];
        let matches = match_files(
            std::slice::from_ref(&part),
            videos(&iso, Overruled::default()),
        );
        assert_eq!(matches[0].path, PathBuf::from("/dl/Dune/Dune.2021.iso"));

        // Numbered by folder only: every piece, in folder order.
        let in_folders = [
            file("/dl/Heat/CD2/heat.avi", 700_000_000),
            file("/dl/Heat/CD1/heat.avi", 600_000_000),
        ];
        let matches = match_files(
            std::slice::from_ref(&part),
            videos(&in_folders, Overruled::default()),
        );
        let pieces: Vec<_> = matches
            .iter()
            .map(|m| (m.path.clone(), m.piece.map(|(_, n)| n)))
            .collect();
        assert_eq!(
            pieces,
            vec![
                (PathBuf::from("/dl/Heat/CD1/heat.avi"), Some(1)),
                (PathBuf::from("/dl/Heat/CD2/heat.avi"), Some(2)),
            ]
        );

        // A file with no folder is no set: the largest is the film.
        let loose = [file("heat.avi", 700_000_000), file("cd1.avi", 1)];
        let matches = match_files(&[part], videos(&loose, Overruled::default()));
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].path, PathBuf::from("heat.avi"));
        assert_eq!(matches[0].piece, None);
    }

    /// Folder, file, written title, written year, has ids; then the name and year, or why
    /// not.
    type ClueCase<'a> = (
        Option<&'a str>,
        &'a str,
        Option<&'a str>,
        Option<u16>,
        bool,
        Result<(&'a str, u16), Unmatchable>,
    );

    #[test]
    fn identifies_films_by_what_they_carry() {
        let cases: &[ClueCase<'_>] = &[
            (
                Some("Filme"),
                "stirb.langsam.mkv",
                Some("Die Hard"),
                Some(1988),
                false,
                Ok(("Die Hard", 1988)),
            ),
            // A release name as the container title.
            (
                None,
                "film.mkv",
                Some("Die.Hard.1988.1080p.BluRay.x264-GRP"),
                None,
                false,
                Ok(("Die Hard", 1988)),
            ),
            (
                None,
                "film.mkv",
                Some("Die.Hard.1080p.BluRay-GRP"),
                Some(1988),
                false,
                Ok(("Die Hard", 1988)),
            ),
            (
                None,
                "film.mkv",
                Some("Die Hard (1988)"),
                None,
                false,
                Ok(("Die Hard", 1988)),
            ),
            // The written year wins over the one in a written release name.
            (
                None,
                "film.mkv",
                Some("Heat.1995.Remastered.2160p-GRP"),
                Some(1995),
                false,
                Ok(("Heat", 1995)),
            ),
            // Read as written: the dot is the title's, not a separator.
            (
                None,
                "film.mkv",
                Some("Mr. Smith Goes to Washington"),
                Some(1939),
                false,
                Ok(("Mr. Smith Goes to Washington", 1939)),
            ),
            (
                None,
                "film.mkv",
                Some("Death Race 2000"),
                Some(1975),
                false,
                Ok(("Death Race 2000", 1975)),
            ),
            // A home video: only the year a phone stamps.
            (
                Some("Heimvideos"),
                "geburtstag.mp4",
                None,
                Some(2019),
                false,
                Err(Unmatchable::NoYear),
            ),
            (
                None,
                "IMG_0042.mov",
                None,
                Some(2019),
                false,
                Err(Unmatchable::NoYear),
            ),
            // With an id the year joins a Title; the name gives the title.
            (
                Some("Dune"),
                "dune.mkv",
                None,
                Some(2021),
                true,
                Ok(("Dune", 2021)),
            ),
            (
                None,
                "film.mkv",
                Some("Die Hard"),
                None,
                false,
                Err(Unmatchable::NoYear),
            ),
        ];
        for &(folder, file, title, year, has_ids, expected) in cases {
            let clues = Clues {
                title: title.map(str::to_owned),
                year,
                ids: ExternalIds {
                    imdb_id: has_ids.then(|| "tt1160419".to_owned()),
                    ..Default::default()
                },
            };
            let identified = identify(folder, file, &clues).map(|film| (film.name, film.year));
            let expected = expected.map(|(name, year)| (name.to_owned(), year));
            assert_eq!(identified, expected, "{folder:?} {file} {clues:?}");
        }
    }
}

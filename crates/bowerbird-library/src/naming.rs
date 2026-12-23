//! Where a placed file goes inside its Library: what Jellyfin, Plex and Radarr's films on
//! disk expect.

use bowerbird_core::{
    Hdr, LibraryPath, Modifier, ParsedRelease, Part, Quality, Resolution, Source, Title,
};

use bowerbird_core::title::without_year;
use sha2::{Digest as _, Sha256};

use crate::folder_id;
use crate::library_scan::Joined;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct NamingError(String);

/// A folder in the Media path that already holds the Title's files. What exists is never
/// renamed or moved (BEHAVIORS.md 8.11), so a new file joins it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExistingFolder {
    /// Holds the Part's file, or another episode of its season: the new file goes in it.
    /// Empty for a file loose in the Media path.
    Folder(LibraryPath),
    /// The show's folder, with no file of this season yet: the season folder is ours.
    Show(LibraryPath),
}

/// `Title (Year)/Title (Year) [Quality][HDR].<extension>`, or for a Part with a season
/// `Title (Year)/Season 01/Title - S01E05 [Quality][HDR].<extension>`; relative to its Media
/// path. `parts` are the Parts the file holds, the first giving its season: two episodes
/// are `S01E05-E06`. `parsed` is the placed file's Release, for its quality. Inside
/// `existing` when the Title has a folder already; a folder made anew needs the Title's
/// year. A missing value drops its brackets. A name too long is cut in its title and its episode
/// list only, and ends in [`cut_mark`].
pub fn placed_path(
    title: &Title,
    parts: &[&Part],
    parsed: &ParsedRelease,
    extension: &str,
    existing: Option<&ExistingFolder>,
) -> Result<LibraryPath, NamingError> {
    let Some(part) = parts.first() else {
        return Err(NamingError(format!("no Part of {} to name", title.name)));
    };
    // An episode file carries no year, so it keeps the name whole.
    let full = match part.season {
        Some(_) => safe(&title.name),
        None => safe(without_year(&title.name, title.year)),
    };
    let year = title.year.map(|year| year.to_string()).unwrap_or_default();
    // Only stated HDR: a disc image's source reading comes back from this name when parsed.
    let quality = parsed.quality.as_file(None);
    let hdr = quality.hdr.map(hdr_name).unwrap_or_default();
    let quality = quality_name(quality).unwrap_or_default();
    let padded = |n: Option<u32>| n.map(|n| format!("{n:02}")).unwrap_or_default();
    let tidy = |text: &str| {
        tidy(text).ok_or_else(|| NamingError(format!("{} gives an empty name", title.name)))
    };
    let named = |name: &str, episodes: &str| match part.season {
        Some(_) => {
            let season = padded(part.season);
            format!("{name} - S{season}E{episodes} [{quality}][{hdr}]")
        }
        None => format!("{name} ({year}) [{quality}][{hdr}]"),
    };
    let numbers = episode_numbers(parts);
    let whole = named(&full, &all_numbers(&numbers));
    let stem = if full.len() <= TITLE_BYTES && whole.len() <= STEM_BYTES {
        tidy(&whole)?
    } else {
        let mark = cut_mark(&whole);
        let room = STEM_BYTES.saturating_sub(mark.len());
        let around = named("", &first_numbers(&numbers, 0)).len();
        let name = clip(&full, room.saturating_sub(around).min(TITLE_BYTES));
        let left = room.saturating_sub(named(name, "").len());
        format!(
            "{}{mark}",
            tidy(&named(name, &first_numbers(&numbers, left)))?
        )
    };
    let file = format!("{stem}.{extension}");
    let folder = match existing {
        Some(ExistingFolder::Folder(folder)) if folder.as_str().is_empty() => {
            return Ok(LibraryPath::new(file));
        }
        Some(ExistingFolder::Folder(folder)) => {
            return Ok(LibraryPath::new(format!("{folder}/{file}")));
        }
        Some(ExistingFolder::Show(folder)) => folder.to_string(),
        None => new_folder(title)?,
    };
    if let Some(season) = part.season {
        return Ok(LibraryPath::new(format!(
            "{folder}/Season {season:02}/{file}"
        )));
    }
    Ok(LibraryPath::new(format!("{folder}/{file}")))
}

/// The folder Bowerbird makes for a Title with none in the Media path: `Title (Year)`, then the
/// folder id when it is not the first of that name and year.
pub fn new_folder(title: &Title) -> Result<String, NamingError> {
    let Some(year) = title.year else {
        return Err(NamingError(format!(
            "{} has no year yet, and a folder Bowerbird makes always has one",
            title.name
        )));
    };
    let bare = clip(&safe(without_year(&title.name, title.year)), TITLE_BYTES).to_owned();
    let id = folder_id::suffix(title).unwrap_or_default();
    let folder = tidy(&format!("{bare} ({year})"))
        .ok_or_else(|| NamingError(format!("{} gives an empty name", title.name)))?;
    Ok(format!("{folder}{id}"))
}

/// A film's numbered piece: ` - cd2` or ` - part2` before the extension, as Jellyfin stacks
/// them. The word keeps what joined the set, so a scan joins the placed pieces again.
pub fn piece_path(placed: &LibraryPath, joined: Joined, number: u32) -> LibraryPath {
    let word = match joined {
        Joined::Disc => "cd",
        Joined::Length => "part",
    };
    let path = placed.as_str();
    let stem_end = path
        .rfind('.')
        .filter(|&dot| !path[dot..].contains('/'))
        .unwrap_or(path.len());
    LibraryPath::new(format!(
        "{} - {word}{number}{}",
        &path[..stem_end],
        &path[stem_end..]
    ))
}

/// The numbers of the Parts in the first one's season, whose folder the file sits in.
fn episode_numbers(parts: &[&Part]) -> Vec<u32> {
    let season = parts.first().and_then(|part| part.season);
    let mut numbers: Vec<u32> = parts
        .iter()
        .filter(|part| part.season == season)
        .filter_map(|part| part.number)
        .collect();
    numbers.sort_unstable();
    numbers.dedup();
    numbers
}

/// `05`, or `05-E06` for a multi-episode file: the run form Jellyfin and Plex read. A longer
/// run is first to last (`05-E08`); numbers with a gap are each written (`01-E03-E05`).
fn all_numbers(numbers: &[u32]) -> String {
    let run = numbers.windows(2).all(|pair| pair[1] == pair[0] + 1);
    let written: Vec<String> = match numbers {
        [first, .., last] if run => vec![format!("{first:02}"), format!("{last:02}")],
        _ => numbers.iter().map(|n| format!("{n:02}")).collect(),
    };
    written.join("-E")
}

/// [`all_numbers`] when it fits `room` bytes, else as many first numbers as do and a count:
/// `01-E03-E05 +97 more`. A first-to-last range would claim episodes the file lacks. The first
/// number stays whatever `room` is.
fn first_numbers(numbers: &[u32], room: usize) -> String {
    let all = all_numbers(numbers);
    if numbers.len() < 2 || all.len() <= room {
        return all;
    }
    let mut kept = String::new();
    for count in 1..numbers.len() {
        let written: Vec<String> = (numbers[..count].iter())
            .map(|n| format!("{n:02}"))
            .collect();
        let cut = format!("{} +{} more", written.join("-E"), numbers.len() - count);
        if count > 1 && cut.len() > room {
            break;
        }
        kept = cut;
    }
    kept
}

/// ` [` 12 letters `]` from the name before it was cut, so two names alike up to the cut stay
/// apart. Letters only: the Parser reads digits as numbers.
fn cut_mark(whole: &str) -> String {
    let digest = Sha256::digest(whole);
    let letters: String = (digest.iter().take(12))
        .map(|byte| char::from(b'a' + byte % 26))
        .collect();
    format!(" [{letters}]")
}

/// Radarr's quality names: what the films on disk carry and what the Parser reads back.
pub fn quality_name(quality: Quality) -> Option<String> {
    let with_resolution = |prefix: &str| match quality.resolution {
        Some(resolution) => format!("{prefix}-{resolution}"),
        None => prefix.to_owned(),
    };
    let name = match (quality.source, quality.modifier) {
        (Some(Source::Dvd), Some(Modifier::Disc)) => "DVD-R".to_owned(),
        (_, Some(Modifier::Disc)) => "BR-DISK".to_owned(),
        (_, Some(Modifier::Remux)) => with_resolution("Remux"),
        (Some(Source::BluRay), _) => with_resolution("Bluray"),
        (Some(Source::WebDl), _) => with_resolution("WEBDL"),
        (Some(Source::WebRip), _) => with_resolution("WEBRip"),
        (Some(Source::Tv), _) => match quality.resolution {
            None | Some(Resolution::P480 | Resolution::P576) => "SDTV".to_owned(),
            Some(_) => with_resolution("HDTV"),
        },
        (Some(Source::Dvd), _) => "DVD".to_owned(),
        (Some(Source::Cam), _) => "CAM".to_owned(),
        (Some(Source::Telesync), _) => "TELESYNC".to_owned(),
        (Some(Source::Telecine), _) => "TELECINE".to_owned(),
        (Some(Source::Workprint), _) => "WORKPRINT".to_owned(),
        (None, _) => quality.resolution?.to_string(),
    };
    Some(name)
}

/// Sonarr's and Radarr's dynamic range words, which the Parser reads back: a scan that
/// finds no HDR in the headers takes it from the name.
fn hdr_name(hdr: Hdr) -> &'static str {
    match hdr {
        Hdr::DolbyVision => "DV",
        Hdr::Hdr10 => "HDR10",
        Hdr::Hdr10Plus => "HDR10Plus",
        Hdr::Hlg => "HLG",
        Hdr::DolbyVisionHdr10 => "DV HDR10",
        Hdr::DolbyVisionHdr10Plus => "DV HDR10Plus",
        Hdr::DolbyVisionHlg => "DV HLG",
    }
}

/// Names come from outside; a `/` would add a directory, and the rest break SMB shares.
fn safe(name: &str) -> String {
    let name = name.replace(": ", " - ");
    let mapped = name.chars().filter_map(|c| match c {
        '/' | '\\' | ':' => Some('-'),
        '?' | '*' | '"' | '<' | '>' | '|' => None,
        c if c.is_control() => None,
        c => Some(c),
    });
    mapped.collect()
}

/// A file name holds 255 bytes, and the placing name adds about 33 to the placed one
/// (`DestinationPath::placing_path`). Capping the title leaves room for the year, quality,
/// episode and extension.
const TITLE_BYTES: usize = 140;

/// The most a placed file's name holds before its extension: 255 bytes less the placing name's
/// 33, a piece's ` - part99` and the extension.
const STEM_BYTES: usize = 200;

/// `text` cut to at most `max` bytes, on a character boundary.
fn clip(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Drops brackets a missing value left empty, then doubled spaces and edge spaces and
/// dots: `Film () []` becomes `Film`. An empty name would make the path absolute, outside
/// the Library.
fn tidy(text: &str) -> Option<String> {
    let mut text = text.to_owned();
    for empty in ["()", "[]", "( )", "[ ]"] {
        text = text.replace(empty, "");
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let text = words.join(" ").trim_matches(['.', ' ']).to_owned();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::{PartId, TitleId};
    use bowerbird_core::plugin::{DestinationPath, Parser, ReleaseDates};
    use bowerbird_core::{ExternalIds, Kind, Namesakes, PartState};
    use bowerbird_profiles::parser::{FilmParser, ShowParser};

    use super::*;

    fn title(name: &str, year: Option<u16>) -> Title {
        Title {
            id: TitleId::generate(),
            ..Title::new(Kind::Film, name, year)
        }
    }

    fn part(season: Option<u32>, number: Option<u32>) -> Part {
        Part {
            id: PartId::generate(),
            title_id: TitleId::generate(),
            state: PartState::Missing,
            season,
            number,
            name: None,
            release_dates: ReleaseDates::default(),
            absolute: None,
            tvdb_id: None,
        }
    }

    #[test]
    fn an_episode_goes_in_its_season_folder() {
        let parsed = ShowParser.parse("Severance.S02E05.1080p.WEB-DL.DDP5.1.H.264-GROUP");
        let severance = Title {
            kind: Kind::Show,
            ..title("Severance", Some(2022))
        };
        let path = placed_path(&severance, &[&part(Some(2), Some(5))], &parsed, "mkv", None);
        assert_eq!(
            path.unwrap().as_str(),
            "Severance (2022)/Season 02/Severance - S02E05 [WEBDL-1080p].mkv"
        );
        let special = placed_path(&severance, &[&part(Some(0), Some(3))], &parsed, "mkv", None);
        assert_eq!(
            special.unwrap().as_str(),
            "Severance (2022)/Season 00/Severance - S00E03 [WEBDL-1080p].mkv"
        );
    }

    /// #2250: a 4K streaming episode in Dolby Vision keeps the word in its placed name, so a
    /// scan reading the name finds the HDR its Release had; so does every other HDR.
    #[test]
    fn a_placed_hdr_file_keeps_its_hdr_word_and_reads_back() {
        let show = Title {
            kind: Kind::Show,
            ..title("Quiet Harbor", Some(2018))
        };
        let cases = [
            ("DV", "[WEBDL-2160p][DV]", Some(Hdr::DolbyVision)),
            ("HDR10", "[WEBDL-2160p][HDR10]", Some(Hdr::Hdr10)),
            ("HDR10+", "[WEBDL-2160p][HDR10Plus]", Some(Hdr::Hdr10Plus)),
            ("HLG", "[WEBDL-2160p][HLG]", Some(Hdr::Hlg)),
            (
                "DV.HDR10",
                "[WEBDL-2160p][DV HDR10]",
                Some(Hdr::DolbyVisionHdr10),
            ),
            (
                "DV.HDR10+",
                "[WEBDL-2160p][DV HDR10Plus]",
                Some(Hdr::DolbyVisionHdr10Plus),
            ),
            ("DV.HLG", "[WEBDL-2160p][DV HLG]", Some(Hdr::DolbyVisionHlg)),
            ("", "[WEBDL-2160p]", None),
        ];
        for (word, written, hdr) in cases {
            let release = format!("Quiet.Harbor.S01E05.2160p.WEB-DL.{word}.H.265-GROUP");
            let parsed = ShowParser.parse(&release);
            assert_eq!(parsed.quality.hdr, hdr, "{release}");
            let path = placed_path(&show, &[&part(Some(1), Some(5))], &parsed, "mkv", None);
            let path = path.unwrap();
            assert_eq!(
                path.as_str(),
                format!("Quiet Harbor (2018)/Season 01/Quiet Harbor - S01E05 {written}.mkv"),
            );
            let file = path.as_str().rsplit('/').next().unwrap();
            let read = ShowParser.parse_file(file).quality;
            assert_eq!(
                (read.hdr, read.resolution, read.source),
                (hdr, Some(Resolution::P2160), Some(Source::WebDl)),
                "{file}"
            );
        }
        let film = title("Quiet Harbor", Some(2018));
        let parsed = FilmParser.parse("Quiet.Harbor.2018.2160p.UHD.BluRay.REMUX.DV.HEVC-GROUP");
        let path = placed_path(&film, &[&part(None, None)], &parsed, "mkv", None).unwrap();
        assert_eq!(
            path.as_str(),
            "Quiet Harbor (2018)/Quiet Harbor (2018) [Remux-2160p][DV].mkv"
        );
        let file = path.as_str().rsplit('/').next().unwrap();
        assert_eq!(FilmParser.parse(file).quality.hdr, Some(Hdr::DolbyVision));
    }

    /// A source may put the year in the name to tell namesakes apart (#572).
    #[test]
    fn a_name_that_carries_its_year_gets_it_once() {
        let parsed = ShowParser.parse("Quiet.Harbor.2018.S01E02.1080p.WEB-DL.DDP5.1.H.264-GROUP");
        let show = Title {
            kind: Kind::Show,
            ..title("Quiet Harbor (2018)", Some(2018))
        };
        let path = placed_path(&show, &[&part(Some(1), Some(2))], &parsed, "mkv", None);
        assert_eq!(
            path.unwrap().as_str(),
            "Quiet Harbor (2018)/Season 01/Quiet Harbor (2018) - S01E02 [WEBDL-1080p].mkv"
        );
        let parsed = FilmParser.parse("Quiet.Harbor.2018.1080p.BluRay.x264-GROUP");
        let film = title("Quiet Harbor (2018)", Some(2018));
        let path = placed_path(&film, &[&part(None, None)], &parsed, "mkv", None);
        assert_eq!(
            path.unwrap().as_str(),
            "Quiet Harbor (2018)/Quiet Harbor (2018) [Bluray-1080p].mkv"
        );
    }

    /// A multi-episode file carries every one, and the name reads back to the same
    /// episodes (#1013).
    #[test]
    fn a_multi_episode_file_names_them_all_and_reads_back() {
        let moss_lane = Title {
            kind: Kind::Show,
            ..title("Moss Lane", Some(2021))
        };
        let cases: [(&str, &[u32], &str); 4] = [
            ("Moss.Lane.S02E05.1080p.WEB-DL-GROUP", &[5], "S02E05"),
            (
                "Moss.Lane.S02E05E06.1080p.WEB-DL-GROUP",
                &[5, 6],
                "S02E05-E06",
            ),
            (
                "Moss.Lane.S02E05-E08.1080p.WEB-DL-GROUP",
                &[5, 6, 7, 8],
                "S02E05-E08",
            ),
            (
                "Moss.Lane.S02E01E03E05.1080p.WEB-DL-GROUP",
                &[1, 3, 5],
                "S02E01-E03-E05",
            ),
        ];
        for (release, numbers, code) in cases {
            let parsed = ShowParser.parse(release);
            assert_eq!(parsed.numbers, numbers, "{release}");
            let parts: Vec<Part> = numbers.iter().map(|&n| part(Some(2), Some(n))).collect();
            let parts: Vec<&Part> = parts.iter().collect();
            let path = placed_path(&moss_lane, &parts, &parsed, "mkv", None).unwrap();
            let file = format!("Moss Lane - {code} [WEBDL-1080p].mkv");
            assert_eq!(
                path.as_str(),
                format!("Moss Lane (2021)/Season 02/{file}"),
                "{release}"
            );
            let back = ShowParser.parse(&file);
            assert_eq!(
                (back.seasons, back.numbers),
                (vec![2], numbers.to_vec()),
                "{file}"
            );
        }
    }

    #[test]
    fn films_are_named_as_radarr_names_them() {
        let cases = [
            (
                "Dune",
                Some(2021),
                "Dune.2021.1080p.BluRay.x264-GROUP",
                "mkv",
                "Dune (2021)/Dune (2021) [Bluray-1080p].mkv",
            ),
            (
                "Mission: Impossible",
                Some(1996),
                "Mission.Impossible.1996.2160p.UHD.BluRay.REMUX.HDR.HEVC-GROUP",
                "mkv",
                "Mission - Impossible (1996)/Mission - Impossible (1996) [Remux-2160p][HDR10].mkv",
            ),
            (
                "AC/DC: Let There Be Rock",
                Some(1980),
                "ACDC.Let.There.Be.Rock.1980.720p.WEB-DL.DD5.1.H.264",
                "mp4",
                "AC-DC - Let There Be Rock (1980)/AC-DC - Let There Be Rock (1980) [WEBDL-720p].mp4",
            ),
            (
                "Some Film",
                Some(2001),
                "Some.Film.mkv",
                "mkv",
                "Some Film (2001)/Some Film (2001).mkv",
            ),
        ];
        for (name, year, release, extension, expected) in cases {
            let parsed = FilmParser.parse(release);
            let path = placed_path(
                &title(name, year),
                &[&part(None, None)],
                &parsed,
                extension,
                None,
            )
            .unwrap();
            assert_eq!(path.as_str(), expected, "{release}");
        }
    }

    /// The placing name is the longest the placer writes; past 255 bytes Place fails.
    #[test]
    fn a_long_title_is_cut_keeping_quality_and_extension() {
        let parsed = FilmParser.parse("Long.2021.1080p.BluRay.x264-GROUP");
        let job = bowerbird_core::id::JobId::generate();
        for name in ["N".repeat(300), "Ü".repeat(150), "日本".repeat(60)] {
            let path = placed_path(
                &title(&name, Some(2021)),
                &[&part(None, None)],
                &parsed,
                "mkv",
                None,
            )
            .unwrap();
            assert!(path.as_str().contains(" (2021) [Bluray-1080p] ["), "{path}");
            let placing = DestinationPath::new(path.as_str())
                .placing_path(&job)
                .unwrap();
            for component in placing.components() {
                assert!(component.as_os_str().len() <= 255, "{placing:?}");
            }
        }
    }

    /// The placing name of piece 99 of `path`, the longest its file is ever called.
    fn longest(path: &LibraryPath) -> usize {
        let piece = piece_path(path, Joined::Length, 99);
        let job = bowerbird_core::id::JobId::generate();
        let placing = DestinationPath::new(piece.as_str()).placing_path(&job);
        placing.unwrap().file_name().unwrap().len()
    }

    fn episodes(name: &str, numbers: &[u32], release: &str) -> LibraryPath {
        let title = Title {
            kind: Kind::Show,
            ..title(name, Some(2021))
        };
        let parts: Vec<Part> = numbers.iter().map(|&n| part(Some(2), Some(n))).collect();
        let parts: Vec<&Part> = parts.iter().collect();
        placed_path(&title, &parts, &ShowParser.parse(release), "mkv", None).unwrap()
    }

    #[test]
    fn a_long_episode_list_names_the_first_ones_and_counts_the_rest() {
        let numbers: Vec<u32> = (0..100).map(|n| n * 2 + 1).collect();
        let release = "Moss.Lane.S02E01.2160p.UHD.BluRay.REMUX.DV.HDR10Plus.HEVC-GROUP";
        for name in ["Moss Lane".to_owned(), "日本".repeat(60), "Ü".repeat(150)] {
            let path = episodes(&name, &numbers, release);
            assert!(longest(&path) <= 255, "{path}");
            let file = path.as_str().rsplit('/').next().unwrap();
            let (_, rest) = file.split_once(" - S02E").unwrap();
            let (list, rest) = rest.split_once(" +").unwrap();
            let (more, rest) = rest.split_once(" more [").unwrap();
            assert!(rest.starts_with("Remux-2160p]"), "{file}");
            let named: Vec<u32> = list.split("-E").map(|n| n.parse().unwrap()).collect();
            assert_eq!(named, numbers[..named.len()], "{file}");
            assert_eq!(more.parse::<usize>().unwrap(), 100 - named.len(), "{file}");
            let back = ShowParser.parse_file(file);
            assert_eq!((back.seasons, back.numbers), (vec![2], named), "{file}");
            assert_eq!(back.quality.resolution, Some(Resolution::P2160), "{file}");
        }
    }

    /// Alike to where they are cut, and different past it.
    #[test]
    fn two_names_cut_alike_stay_apart_and_one_is_named_the_same_twice() {
        let release = "Moss.Lane.S02E01.1080p.WEB-DL-GROUP";
        let mut numbers: Vec<u32> = (0..100).map(|n| n * 2 + 1).collect();
        let first = episodes("Moss Lane", &numbers, release);
        assert_eq!(first, episodes("Moss Lane", &numbers, release));
        numbers[99] += 1;
        assert_ne!(first, episodes("Moss Lane", &numbers, release));

        let film = |ending: &str| {
            let title = title(&format!("{}{ending}", "N".repeat(200)), Some(2021));
            let parsed = FilmParser.parse("Long.2021.1080p.BluRay.x264-GROUP");
            let loose = ExistingFolder::Folder(LibraryPath::new(""));
            placed_path(&title, &[&part(None, None)], &parsed, "mkv", Some(&loose)).unwrap()
        };
        assert_ne!(film("One"), film("Two"));
        assert_eq!(film("One"), film("One"));
    }

    #[test]
    fn a_name_that_renders_empty_is_refused() {
        let parsed = FilmParser.parse("x.mkv");
        let path = placed_path(
            &title("..", None),
            &[&part(None, None)],
            &parsed,
            "mkv",
            Some(&ExistingFolder::Folder(LibraryPath::new("x"))),
        );
        assert!(path.is_err(), "{path:?}");
    }

    /// What it checks, the Title, Part and Release, the folder there is, the path or an error.
    type Case<'a> = (
        &'a str,
        &'a Title,
        Part,
        &'a ParsedRelease,
        Option<ExistingFolder>,
        Result<&'a str, ()>,
    );

    /// What exists keeps its folder; what Bowerbird makes is `Title (Year)`, with the year.
    #[test]
    fn existing_folders_are_kept_and_new_ones_have_the_year() {
        let film = FilmParser.parse("Die.Hard.1988.2160p.UHD.BluRay.REMUX-GROUP");
        let episode = ShowParser.parse("Severance.S02E05.1080p.WEB-DL-GROUP");
        let folder = |path: &str| Some(ExistingFolder::Folder(LibraryPath::new(path)));
        let show = |path: &str| Some(ExistingFolder::Show(LibraryPath::new(path)));
        let severance = Title {
            kind: Kind::Show,
            ..title("Severance", Some(2022))
        };
        let undated = Title {
            kind: Kind::Show,
            ..title("Severance", None)
        };
        let placed = |place, kind, ids| Title {
            kind,
            ids,
            namesakes: Some(Namesakes { place, of: 2 }),
            ..title("Die Hard", Some(1988))
        };
        let ids = ExternalIds {
            tmdb_id: Some(562),
            imdb_id: Some("tt0095016".into()),
            tvdb_id: Some(81_189),
        };
        let second = placed(2, Kind::Film, ids.clone());
        let second_show = placed(2, Kind::Show, ids.clone());
        let cases: [Case; 13] = [
            (
                "an upgrade joins the person's folder, named by our pattern",
                &title("Die Hard", Some(1988)),
                part(None, None),
                &film,
                folder("Stirb langsam [1988]"),
                Ok("Stirb langsam [1988]/Die Hard (1988) [Remux-2160p].mkv"),
            ),
            (
                "a film with no year joins its folder, its name without one",
                &title("Die Hard", None),
                part(None, None),
                &film,
                folder("Die Hard"),
                Ok("Die Hard/Die Hard [Remux-2160p].mkv"),
            ),
            (
                "a film loose in the Media path stays loose",
                &title("Die Hard", Some(1988)),
                part(None, None),
                &film,
                folder(""),
                Ok("Die Hard (1988) [Remux-2160p].mkv"),
            ),
            (
                "a new film gets Title (Year)",
                &title("Die Hard", Some(1988)),
                part(None, None),
                &film,
                None,
                Ok("Die Hard (1988)/Die Hard (1988) [Remux-2160p].mkv"),
            ),
            (
                "a new film without a year gets no folder",
                &title("Die Hard", None),
                part(None, None),
                &film,
                None,
                Err(()),
            ),
            (
                "an episode joins its season's folder",
                &severance,
                part(Some(2), Some(5)),
                &episode,
                folder("severance/S2"),
                Ok("severance/S2/Severance - S02E05 [WEBDL-1080p].mkv"),
            ),
            (
                "a new season goes in the show's folder",
                &severance,
                part(Some(2), Some(5)),
                &episode,
                show("severance"),
                Ok("severance/Season 02/Severance - S02E05 [WEBDL-1080p].mkv"),
            ),
            (
                "a show's folder kept needs no year",
                &undated,
                part(Some(2), Some(5)),
                &episode,
                show("Severance"),
                Ok("Severance/Season 02/Severance - S02E05 [WEBDL-1080p].mkv"),
            ),
            (
                "a new show folder needs one",
                &undated,
                part(Some(2), Some(5)),
                &episode,
                None,
                Err(()),
            ),
            (
                "the source's first of two with this name and year gets the plain folder",
                &placed(1, Kind::Film, ids.clone()),
                part(None, None),
                &film,
                None,
                Ok("Die Hard (1988)/Die Hard (1988) [Remux-2160p].mkv"),
            ),
            (
                "any other gets its id in the folder",
                &second,
                part(None, None),
                &film,
                None,
                Ok("Die Hard (1988) [tmdbid-562]/Die Hard (1988) [Remux-2160p].mkv"),
            ),
            (
                "a show's id is its TVDB id",
                &second_show,
                part(Some(2), Some(5)),
                &episode,
                None,
                Ok("Die Hard (1988) [tvdbid-81189]/Season 02/Die Hard - S02E05 [WEBDL-1080p].mkv"),
            ),
            (
                "a folder that exists is not renamed",
                &second,
                part(None, None),
                &film,
                folder("Die Hard (1988)"),
                Ok("Die Hard (1988)/Die Hard (1988) [Remux-2160p].mkv"),
            ),
        ];
        for (case, title, part, parsed, existing, expected) in cases {
            let path = placed_path(title, &[&part], parsed, "mkv", existing.as_ref());
            let path = path.as_ref().map(LibraryPath::as_str).map_err(|_| ());
            assert_eq!(path, expected, "{case}");
        }
    }

    /// The name we write must parse back to the same quality, or a rescan would forget it.
    #[test]
    fn quality_names_parse_back() {
        let qualities = [
            (Some(Source::BluRay), Some(Resolution::P1080), None),
            (Some(Source::BluRay), Some(Resolution::P2160), None),
            (
                Some(Source::BluRay),
                Some(Resolution::P2160),
                Some(Modifier::Remux),
            ),
            (
                Some(Source::BluRay),
                Some(Resolution::P1080),
                Some(Modifier::Remux),
            ),
            (Some(Source::WebDl), Some(Resolution::P1080), None),
            (Some(Source::WebDl), Some(Resolution::P2160), None),
            (Some(Source::WebRip), Some(Resolution::P720), None),
            (Some(Source::Tv), Some(Resolution::P720), None),
            (Some(Source::Dvd), Some(Resolution::P480), None),
            (Some(Source::Tv), Some(Resolution::P480), None),
            (
                Some(Source::Dvd),
                Some(Resolution::P480),
                Some(Modifier::Disc),
            ),
            (Some(Source::BluRay), None, Some(Modifier::Disc)),
            (Some(Source::Cam), None, None),
        ];
        for (source, resolution, modifier) in qualities {
            let quality = Quality {
                source,
                resolution,
                modifier,
                ..Quality::default()
            };
            let name = quality_name(quality).unwrap();
            let parsed = FilmParser.parse_file(&format!("Film (2020) [{name}].mkv"));
            assert_eq!(parsed.quality, quality, "{name}");
        }
    }

    /// A scan reads placed pieces back as the set they were placed as.
    #[test]
    fn placed_pieces_join_again_as_they_were_joined() {
        let placed = LibraryPath::new("Dust Sea (2021)/Dust Sea (2021) [Bluray-1080p].avi");
        for joined in [Joined::Disc, Joined::Length] {
            let pieces: Vec<LibraryPath> = (1..=2)
                .map(|number| piece_path(&placed, joined, number))
                .collect();
            let names: Vec<&str> = pieces
                .iter()
                .rev()
                .map(|path| path.as_str().rsplit('/').next().unwrap())
                .collect();
            assert_eq!(
                crate::numbered_set(&names),
                Some((joined, vec![1, 0])),
                "{pieces:?}"
            );
        }
        assert_eq!(
            piece_path(&placed, Joined::Disc, 1).as_str(),
            "Dust Sea (2021)/Dust Sea (2021) [Bluray-1080p] - cd1.avi"
        );
    }
}

//! Where a placed file goes inside its Library, by the formats of `naming`.

use std::collections::BTreeMap;

use bowerbird_core::id::PartId;
use bowerbird_core::{
    FileNumbering, Hdr, Kind, LibraryPath, Modifier, Numbering, ParsedRelease, Part, PartState,
    Quality, Resolution, Source, Tag, Title, words,
};

use bowerbird_core::plugin::{Parser as _, ReleaseDates};
use bowerbird_core::title::without_year;
use bowerbird_profiles::parser::ShowParser;
use sha2::{Digest as _, Sha256};

use crate::episode_matcher;
use crate::folder_id;
use crate::library_scan::Joined;
use crate::name_format::{self, NameKind, NameValue, Part as Written, Piece, season_text};
use crate::naming_settings::NamingSettings;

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

/// Where a file goes below its Media path, by the formats of `naming`: a film's folder and file,
/// or an episode's show, season and file. `parts` are the Parts the file holds, the first giving
/// its season: two episodes are `S01E05-E06`. `parsed` is the placed file's Release, for its
/// quality. Inside `existing` when the Title has a folder already; a folder made anew needs the
/// Title's year. A name too long is cut in its episode names, its title and its episode list
/// only, and ends in [`cut_mark`].
pub fn placed_path(
    naming: &NamingSettings,
    title: &Title,
    parts: &[&Part],
    parsed: &ParsedRelease,
    extension: &str,
    existing: Option<&ExistingFolder>,
) -> Result<LibraryPath, NamingError> {
    let Some(part) = parts.first() else {
        return Err(NamingError(format!("no Part of {} to name", title.name)));
    };
    let format = naming.file_format(title, parts, |format| {
        file_stem(format, title, parts, parsed)
            .is_ok_and(|stem| reads_absolutes(&stem, title, parts))
    });
    let stem = file_stem(format, title, parts, parsed)?;
    let file = format!("{stem}.{extension}");
    let folder = match existing {
        Some(ExistingFolder::Folder(folder)) if folder.as_str().is_empty() => {
            return Ok(LibraryPath::new(file));
        }
        Some(ExistingFolder::Folder(folder)) => {
            return Ok(LibraryPath::new(format!("{folder}/{file}")));
        }
        Some(ExistingFolder::Show(folder)) => folder.to_string(),
        None => new_folder(naming, title)?,
    };
    if let Some(season) = part.season {
        let season = season_name(naming, season)?;
        return Ok(LibraryPath::new(format!("{folder}/{season}/{file}")));
    }
    Ok(LibraryPath::new(format!("{folder}/{file}")))
}

/// Whether a scan finds `parts` by their absolute numbers in a file named `stem`: only of a show
/// tagged `anime`, never a special, and never where a number in the title or an episode's name is
/// read in their place.
fn reads_absolutes(stem: &str, title: &Title, parts: &[&Part]) -> bool {
    let season = parts.first().and_then(|part| part.season);
    let read = episode_matcher::identify(
        title.numbering(),
        season,
        &ShowParser.parse_file(&format!("{stem}.mkv")),
    );
    let own: Option<Vec<_>> = (parts.iter())
        .map(|part| part.absolute.map(FileNumbering::Absolute))
        .collect();
    own.is_some_and(|own| read.is_ok_and(|read| read == own))
}

/// Whether a scan finds the same show and episodes by the absolute numbers in names of `format`:
/// tried on a few, by the Parser. True of a format that does not count on them.
pub fn absolute_reads_back(format: &str) -> bool {
    if !name_format::parts(format).is_some_and(|parts| name_format::by_absolute(&parts)) {
        return true;
    }
    let release = ShowParser.parse("[Group] Frieren - 05 [1080p][WEB-DL]");
    let samples: [(&str, u32, &[u32]); 6] = [
        ("Frieren - Beyond Journey's End", 1, &[5]),
        ("Frieren - Beyond Journey's End", 1, &[5, 6]),
        ("Frieren", 2, &[29]),
        ("Bleach", 5, &[105]),
        ("Bleach", 5, &[105, 106]),
        ("One Piece", 21, &[1105]),
    ];
    samples.into_iter().all(|(show, season, numbers)| {
        let title = Title {
            tags: Tag::new("anime").into_iter().collect(),
            ..Title::new(Kind::Show, show, Some(2023))
        };
        let parts: Vec<Part> = (numbers.iter())
            .map(|&number| Part {
                id: PartId::generate(),
                title_id: title.id.clone(),
                state: PartState::Missing,
                season: Some(season),
                number: Some(number),
                name: Some("Phantoms of the Dead".to_owned()),
                release_dates: ReleaseDates::default(),
                absolute: Some(number),
                tvdb_id: None,
            })
            .collect();
        let parts: Vec<&Part> = parts.iter().collect();
        file_stem(format, &title, &parts, &release).is_ok_and(|stem| {
            let read = ShowParser.parse_file(&format!("{stem}.mkv"));
            read.titles.contains(&title.name) && reads_absolutes(&stem, &title, &parts)
        })
    })
}

/// The name of a file by `format`, without its extension.
fn file_stem(
    format: &str,
    title: &Title,
    parts: &[&Part],
    parsed: &ParsedRelease,
) -> Result<String, NamingError> {
    let format = read_format("a file's name", format)?;
    let full = title_text(title, &format);
    let numbers = episode_numbers(parts);
    let crossed = format
        .windows(2)
        .any(|pair| pair == [Written::Text("x"), Written::Value(NameValue::Episode)]);
    let joint = if crossed { "-x" } else { "-E" };
    let episode_names = episode_names(parts);
    let mut texts = file_texts(title, parts, parsed);
    texts.insert(NameValue::Title, full.clone());
    texts.insert(NameValue::Episode, all_numbers(&numbers, joint));
    texts.insert(NameValue::EpisodeName, episode_names.clone());
    let whole = filled(&format, &texts);
    let empty = || NamingError(format!("{} gives an empty name", title.name));
    if full.len() <= TITLE_BYTES && whole.len() <= STEM_BYTES {
        tidy(&name(&format, &texts)).ok_or_else(empty)
    } else {
        let mark = cut_mark(&whole);
        let room = STEM_BYTES.saturating_sub(mark.len());
        let left = |texts: &Texts| room.saturating_sub(filled(&format, texts).len());
        texts.insert(NameValue::Title, String::new());
        texts.insert(NameValue::Episode, first_numbers(&numbers, 0, joint));
        texts.insert(NameValue::EpisodeName, String::new());
        let title = clip(&full, left(&texts).min(TITLE_BYTES)).to_owned();
        texts.insert(NameValue::Title, title);
        texts.insert(NameValue::Episode, String::new());
        let list = first_numbers(&numbers, left(&texts), joint);
        texts.insert(NameValue::Episode, list);
        let names = clip(&episode_names, left(&texts)).to_owned();
        texts.insert(NameValue::EpisodeName, names);
        let stem = tidy(clip(&name(&format, &texts), room)).ok_or_else(empty)?;
        Ok(format!("{stem}{mark}"))
    }
}

/// The folder Bowerbird makes for a Title with none in the Media path, by its format, then the
/// folder id when it is not the first of that name and year and the format holds none.
pub fn new_folder(naming: &NamingSettings, title: &Title) -> Result<String, NamingError> {
    if title.year.is_none() {
        return Err(NamingError(format!(
            "{} has no year yet, and a folder Bowerbird makes always has one",
            title.name
        )));
    }
    let kind = if title.kind.is_show() {
        NameKind::ShowFolder
    } else {
        NameKind::FilmFolder
    };
    let format = format_parts(naming, kind)?;
    let mut texts = title_texts(title);
    let bare = clip(&title_text(title, &format), TITLE_BYTES).to_owned();
    texts.insert(NameValue::Title, bare);
    let folder = tidy(&name(&format, &texts))
        .ok_or_else(|| NamingError(format!("{} gives an empty name", title.name)))?;
    let has_id = holds(&format, NameValue::Id) || holds(&format, NameValue::PlexId);
    let id = (folder_id::suffix(title).filter(|_| !has_id)).unwrap_or_default();
    Ok(format!("{folder}{id}"))
}

fn season_name(naming: &NamingSettings, season: u32) -> Result<String, NamingError> {
    let kind = if season == 0 {
        NameKind::SpecialsFolder
    } else {
        NameKind::SeasonFolder
    };
    let format = format_parts(naming, kind)?;
    let texts = [NameValue::Season, NameValue::SeasonShort]
        .map(|value| (value, season_text(value, season)));
    tidy(&name(&format, &texts.into()))
        .ok_or_else(|| NamingError(format!("season {season} gives an empty name")))
}

/// What each value of a format holds; one left out or empty is missing.
type Texts = BTreeMap<NameValue, String>;

fn format_parts(naming: &NamingSettings, kind: NameKind) -> Result<Vec<Written<'_>>, NamingError> {
    read_format(kind.as_str(), naming.format(kind))
}

fn read_format<'a>(of: &str, format: &'a str) -> Result<Vec<Written<'a>>, NamingError> {
    name_format::parts(format).ok_or_else(|| NamingError(format!("naming: {of} does not read")))
}

fn holds(format: &[Written<'_>], value: NameValue) -> bool {
    format.contains(&Written::Value(value))
}

/// The Title's name, without the year a source puts in it where the format has one.
fn title_text(title: &Title, format: &[Written<'_>]) -> String {
    if holds(format, NameValue::Year) {
        safe(without_year(&title.name, title.year))
    } else {
        safe(&title.name)
    }
}

/// The name `texts` give, a missing value gone with what stood around it.
fn name(format: &[Written<'_>], texts: &Texts) -> String {
    name_format::written(format.iter().map(|part| match part {
        Written::Text(text) => Piece::Text(text),
        Written::Value(value) => {
            (texts.get(value)).map_or(Piece::Missing, |text| Piece::Held(text.clone()))
        }
    }))
}

/// Every part as it stands, what a missing value would take along included: the longest the name
/// can be.
fn filled(format: &[Written<'_>], texts: &Texts) -> String {
    let each = format.iter().map(|part| match part {
        Written::Text(text) => text,
        Written::Value(value) => texts.get(value).map_or("", String::as_str),
    });
    each.collect()
}

/// What a Title gives a folder and a file alike.
fn title_texts(title: &Title) -> Texts {
    let year = title.year.map(|year| year.to_string());
    let values = [
        (NameValue::Year, year),
        (NameValue::Id, folder_id::tag(title)),
        (NameValue::PlexId, folder_id::plex_tag(title)),
    ];
    held(values)
}

fn held<const N: usize>(values: [(NameValue, Option<String>); N]) -> Texts {
    (values.into_iter())
        .filter_map(|(value, text)| Some((value, text?)))
        .collect()
}

fn file_texts(title: &Title, parts: &[&Part], parsed: &ParsedRelease) -> Texts {
    let part = parts.first();
    // Only stated HDR: a disc image's source reading comes back from this name when parsed.
    let quality = parsed.quality.as_file(None);
    let version = parsed.revision.version;
    let revision = (version > 1).then(|| match Numbering::of(title.kind, &title.tags) {
        Numbering::Absolute => format!("v{version}"),
        _ => "Proper".to_owned(),
    });
    // Outside text, so held to a length: the title's cut leaves room for it.
    let outside = |text: &str| clip(&safe(text), OUTSIDE_BYTES).to_owned();
    let edition = parsed.edition.as_deref().map(outside);
    let season = part.and_then(|part| part.season);
    let absolute: Vec<String> = (parts.iter())
        .filter_map(|part| part.absolute)
        .map(|number| format!("{number:03}"))
        .collect();
    let absolute = match absolute.as_slice() {
        [first, .., last] => Some(format!("{first}-{last}")),
        [one] => Some(one.clone()),
        [] => None,
    };
    let mut texts = title_texts(title);
    texts.extend(held([
        (NameValue::Quality, quality_name(quality)),
        (NameValue::Revision, revision),
        (
            NameValue::Hdr,
            quality.hdr.map(|hdr| hdr_name(hdr).to_owned()),
        ),
        (
            NameValue::Codec,
            quality.codec.map(|codec| safe(words::codec(codec))),
        ),
        (
            NameValue::Audio,
            quality.audio.map(|audio| safe(words::audio(audio))),
        ),
        (
            NameValue::PlexEdition,
            edition
                .as_ref()
                .map(|edition| format!("{{edition-{edition}}}")),
        ),
        (NameValue::Edition, edition),
        (NameValue::Group, parsed.group.as_deref().map(outside)),
        (
            NameValue::Season,
            season.map(|season| season_text(NameValue::Season, season)),
        ),
        (
            NameValue::SeasonShort,
            season.map(|season| season_text(NameValue::SeasonShort, season)),
        ),
        (
            NameValue::AirDate,
            part.and_then(|part| part.release_dates.air.as_deref().map(safe)),
        ),
        (NameValue::Absolute, absolute),
    ]));
    texts
}

/// The names of the episodes in a file, each once.
fn episode_names(parts: &[&Part]) -> String {
    let mut names: Vec<String> = Vec::new();
    for name in parts.iter().filter_map(|part| part.name.as_deref()) {
        let name = safe(name);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.join(" + ")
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
/// run is first to last (`05-E08`); numbers with a gap are each written (`01-E03-E05`). `joint` is
/// what stands between: `-E`, or `-x` after `2x05`.
fn all_numbers(numbers: &[u32], joint: &str) -> String {
    let run = numbers.windows(2).all(|pair| pair[1] == pair[0] + 1);
    let written: Vec<String> = match numbers {
        [first, .., last] if run => vec![format!("{first:02}"), format!("{last:02}")],
        _ => numbers.iter().map(|n| format!("{n:02}")).collect(),
    };
    written.join(joint)
}

/// [`all_numbers`] when it fits `room` bytes, else as many first numbers as do and a count:
/// `01-E03-E05 +97 more`. A first-to-last range would claim episodes the file lacks. The first
/// number stays whatever `room` is.
fn first_numbers(numbers: &[u32], room: usize, joint: &str) -> String {
    let all = all_numbers(numbers, joint);
    if numbers.len() < 2 || all.len() <= room {
        return all;
    }
    let mut kept = String::new();
    for count in 1..numbers.len() {
        let written: Vec<String> = (numbers[..count].iter())
            .map(|n| format!("{n:02}"))
            .collect();
        let cut = format!("{} +{} more", written.join(joint), numbers.len() - count);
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

/// `name` as a file or folder can hold it. Names come from outside; a `/` would add a directory, and the rest break SMB shares.
pub fn safe(name: &str) -> String {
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

/// The most an edition and a Release group each take.
const OUTSIDE_BYTES: usize = 40;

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

/// Drops doubled spaces, and edge spaces and dots. An empty name would make the path absolute,
/// outside the Library.
fn tidy(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let text = words.join(" ").trim_matches(['.', ' ']).to_owned();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::{PartId, TitleId};
    use bowerbird_core::plugin::{DestinationPath, Parser, ReleaseDates};
    use bowerbird_core::{ExternalIds, Kind, Namesakes, PartState, Tag};
    use bowerbird_profiles::parser::FilmParser;

    use super::*;

    /// By the names a new install has.
    fn placed_path(
        title: &Title,
        parts: &[&Part],
        parsed: &ParsedRelease,
        extension: &str,
        existing: Option<&ExistingFolder>,
    ) -> Result<LibraryPath, NamingError> {
        super::placed_path(
            &NamingSettings::default(),
            title,
            parts,
            parsed,
            extension,
            existing,
        )
    }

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

    /// A 4K streaming episode in Dolby Vision keeps the word in its placed name, so a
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

    /// A source may put the year in the name to tell namesakes apart.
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
    /// episodes.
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
    fn a_film_is_named_by_its_title_year_quality_and_hdr() {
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

    fn formats(changed: &[(NameKind, &str)]) -> NamingSettings {
        let mut naming = NamingSettings::default();
        for (kind, format) in changed {
            assert_eq!(kind.check(format), Ok(()), "{format}");
            let slot = match kind {
                NameKind::FilmFolder => &mut naming.film_folder,
                NameKind::FilmFile => &mut naming.film_file,
                NameKind::ShowFolder => &mut naming.show_folder,
                NameKind::SeasonFolder => &mut naming.season_folder,
                NameKind::SpecialsFolder => &mut naming.specials_folder,
                NameKind::EpisodeFile => &mut naming.episode_file,
            };
            *slot = (*format).to_owned();
        }
        naming
    }

    /// The film and the episodes `ui/src/naming.ts` shows: any show's, a `daily` one's and an
    /// `anime` one's.
    fn samples() -> [(Title, Part, ParsedRelease); 4] {
        let dune = Title {
            ids: ExternalIds {
                tmdb_id: Some(693_134),
                ..ExternalIds::default()
            },
            ..title("Dune: Part Two", Some(2024))
        };
        let severance = Title {
            kind: Kind::Show,
            ids: ExternalIds {
                tvdb_id: Some(371_980),
                ..ExternalIds::default()
            },
            ..title("Severance", Some(2022))
        };
        let horse = Part {
            name: Some("Trojan's Horse".to_owned()),
            absolute: Some(14),
            release_dates: ReleaseDates {
                air: Some("2025-02-14".to_owned()),
                ..ReleaseDates::default()
            },
            ..part(Some(2), Some(5))
        };
        [
            (
                dune,
                part(None, None),
                FilmParser.parse(
                    "Dune.Part.Two.2024.IMAX.REPACK.2160p.BluRay.REMUX.DV.HDR10.HEVC.TrueHD.7.1-GROUP",
                ),
            ),
            (
                severance,
                horse,
                ShowParser.parse(
                    "Severance.S02E05.PROPER.2160p.WEB-DL.DDP5.1.HDR10.H.265-GROUP",
                ),
            ),
            (
                Title {
                    kind: Kind::Show,
                    tags: vec![Tag::new("daily").unwrap()],
                    ids: ExternalIds {
                        tvdb_id: Some(278_518),
                        ..ExternalIds::default()
                    },
                    ..title("Last Week Tonight with John Oliver", Some(2014))
                },
                Part {
                    name: Some("Supreme Court".to_owned()),
                    release_dates: ReleaseDates {
                        air: Some("2024-02-18".to_owned()),
                        ..ReleaseDates::default()
                    },
                    ..part(Some(11), Some(1))
                },
                ShowParser.parse(
                    "Last.Week.Tonight.with.John.Oliver.S11E01.PROPER.1080p.WEB-DL.DDP5.1.H.264-GROUP",
                ),
            ),
            (
                Title {
                    kind: Kind::Show,
                    tags: vec![Tag::new("anime").unwrap()],
                    ids: ExternalIds {
                        tvdb_id: Some(424_536),
                        ..ExternalIds::default()
                    },
                    ..title("Frieren: Beyond Journey's End", Some(2023))
                },
                Part {
                    name: Some("Phantoms of the Dead".to_owned()),
                    absolute: Some(5),
                    release_dates: ReleaseDates {
                        air: Some("2023-10-06".to_owned()),
                        ..ReleaseDates::default()
                    },
                    ..part(Some(1), Some(5))
                },
                ShowParser.parse(
                    "Frieren.Beyond.Journeys.End.S01E05.PROPER.1080p.WEB-DL.AAC2.0.H.264-GROUP",
                ),
            ),
        ]
    }

    /// The example a person sees is what a file gets.
    #[test]
    fn an_example_is_what_a_file_gets() {
        let cases: Vec<BTreeMap<String, String>> =
            serde_json::from_str(include_str!("naming-example.cases.json")).unwrap();
        for case in cases {
            let kind: NameKind = case["name"].parse().unwrap();
            let mut naming = formats(&[]);
            let film = matches!(kind, NameKind::FilmFolder | NameKind::FilmFile);
            let sample = match case.get("tag").map(String::as_str) {
                None => {
                    naming = formats(&[(kind, &case["format"])]);
                    usize::from(!film)
                }
                Some(tag) => {
                    let rule = usize::from(tag == "anime");
                    naming.rules[rule].format.clone_from(&case["format"]);
                    2 + rule
                }
            };
            let (title, part, parsed) = &samples()[sample];
            let path = super::placed_path(&naming, title, &[part], parsed, "mkv", None).unwrap();
            let names: Vec<_> = path.as_str().split('/').collect();
            let given = match kind {
                NameKind::FilmFolder | NameKind::ShowFolder => names[0],
                NameKind::SeasonFolder => names[1],
                _ => names[names.len() - 1],
            };
            assert_eq!(given, case["gives"], "{}", case["format"]);
        }
    }

    #[test]
    fn a_name_follows_its_format() {
        let film = title("Heat", Some(1995));
        let bare = FilmParser.parse("Heat.1995.1080p.BluRay.x264");
        let none = FilmParser.parse("Heat 1995");
        for (format, parsed, expected) in [
            (
                "{title} ({year}) [{edition}] {quality}",
                &bare,
                "Heat (1995) Bluray-1080p",
            ),
            (
                "{title} ({year}) - {edition} - {quality}",
                &bare,
                "Heat (1995) - Bluray-1080p",
            ),
            (
                "{title} ({year}) {plex_edition}[{quality}]",
                &bare,
                "Heat (1995) [Bluray-1080p]",
            ),
            (
                "{title} ({year}) [{edition}]{hdr}{quality}",
                &bare,
                "Heat (1995) Bluray-1080p",
            ),
            (
                "{title} ({year}) [{quality} {revision}]",
                &bare,
                "Heat (1995) [Bluray-1080p]",
            ),
            (
                "{title} ({year}) [{revision} {quality}]",
                &bare,
                "Heat (1995) [Bluray-1080p]",
            ),
            (
                "{title} ({year}) [{quality}][{hdr}]-{group}",
                &bare,
                "Heat (1995) [Bluray-1080p]",
            ),
            (
                "{title} ({year}) [{quality} - {hdr}] cut",
                &none,
                "Heat (1995) cut",
            ),
            (
                "{title}.{year}.{hdr}.{quality}",
                &bare,
                "Heat.1995.Bluray-1080p",
            ),
        ] {
            let naming = formats(&[(NameKind::FilmFile, format)]);
            let part = part(None, None);
            let path = super::placed_path(&naming, &film, &[&part], parsed, "mkv", None).unwrap();
            assert_eq!(
                path.as_str(),
                format!("Heat (1995)/{expected}.mkv"),
                "{format}"
            );
        }

        let naming = formats(&[(NameKind::SpecialsFolder, "Specials")]);
        let [_, (show, _, parsed), ..] = &samples();
        for (season, folder) in [(0, "Specials"), (1, "Season 01")] {
            let part = part(Some(season), Some(1));
            let path = super::placed_path(&naming, show, &[&part], parsed, "mkv", None).unwrap();
            assert_eq!(path.as_str().split('/').nth(1), Some(folder));
        }

        // The format's id is the folder's one, for a later namesake too.
        let naming = formats(&[(NameKind::FilmFolder, "{title} ({year}) {plex_id}")]);
        let second = Title {
            namesakes: Some(Namesakes { place: 2, of: 2 }),
            ids: samples()[0].0.ids.clone(),
            ..film
        };
        assert_eq!(
            new_folder(&naming, &second).unwrap(),
            "Heat (1995) {tmdb-693134}"
        );
    }

    /// The shapes `NameKind::check` lets through, held to what a scan makes of them.
    #[test]
    fn names_read_back_whatever_the_format() {
        let [
            (film, whole, film_release),
            (show, horse, episode_release),
            ..,
        ] = &samples();
        for format in [
            "{title} ({year}) {id} [{quality}][{hdr}][{audio}][{codec}]",
            "{title} ({year}) {plex_id} {plex_edition} [{quality} {revision}] {codec}",
            "{title}.{year}.{edition}.{quality}.{hdr}.{audio}.{codec}-{group}",
            "{title} [{year}] {quality}",
            "{title} - {year} - {quality} - {group}",
        ] {
            let naming = formats(&[(NameKind::FilmFile, format)]);
            let path =
                super::placed_path(&naming, film, &[whole], film_release, "mkv", None).unwrap();
            let read = FilmParser.parse_file(path.as_str());
            assert_eq!(read.year, Some(2024), "{path}");
            assert_eq!(
                read.title()
                    .unwrap_or_default()
                    .replace('-', " ")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
                "Dune Part Two",
                "{path}"
            );
            assert_eq!(read.quality.source, film_release.quality.source, "{path}");
            assert_eq!(
                read.quality.resolution, film_release.quality.resolution,
                "{path}"
            );
        }

        let next = Part {
            absolute: Some(15),
            ..part(Some(2), Some(6))
        };
        for format in [
            "{title} - S{season}E{episode} - {episode_name} [{quality}][{hdr}]",
            "{title} ({year}) - s{season}e{episode} - {absolute} - {episode_name} [{quality} {revision}] {id}",
            "{title} - {season_short}x{episode} - {episode_name} {quality}",
            "{title} {plex_id} - {season}x{episode} [{audio} {codec}]-{group}",
            "S{season}E{episode}",
            "{season_short}x{episode} {episode_name}",
            "{title} - S{season}E{episode} - {air_date} - {episode_name}",
        ] {
            let naming = formats(&[(NameKind::EpisodeFile, format)]);
            for (parts, numbers) in [(vec![horse], vec![5]), (vec![horse, &next], vec![5, 6])] {
                let path = super::placed_path(&naming, show, &parts, episode_release, "mkv", None)
                    .unwrap();
                let read = ShowParser.parse_file(path.as_str());
                assert_eq!(read.seasons, [2], "{path}");
                assert_eq!(read.numbers, numbers, "{path}");
            }
        }
    }

    /// The first rule that holds names the file. A name by air date finds one dated episode, so a
    /// special, a file of two and an episode without a date take the next that fits; each reads back.
    #[test]
    fn a_rule_names_the_files_of_the_shows_its_tags_match() {
        let [
            _,
            _,
            (daily, dated, daily_release),
            (anime, fifth, anime_release),
        ] = &samples();
        let shipped = NamingSettings::default();
        let mut both = shipped.clone();
        both.rules.reverse();
        let of_both = Title {
            tags: vec![Tag::new("daily").unwrap(), Tag::new("anime").unwrap()],
            ..daily.clone()
        };
        let untagged = Title {
            tags: Vec::new(),
            ..daily.clone()
        };
        let special = Part {
            season: Some(0),
            ..dated.clone()
        };
        let undated = Part {
            release_dates: ReleaseDates::default(),
            ..dated.clone()
        };
        let next = Part {
            number: Some(2),
            ..dated.clone()
        };
        let last_week = "Last Week Tonight with John Oliver";
        let by_date = format!("{last_week} - 2024-02-18 - Supreme Court WEBDL-1080p Proper.mkv");
        let numbered = |numbers| format!("{last_week} - {numbers} [WEBDL-1080p].mkv");
        for (case, naming, title, parts, parsed, expected) in [
            (
                "daily",
                &shipped,
                daily,
                vec![dated],
                daily_release,
                by_date.clone(),
            ),
            (
                "anime",
                &shipped,
                anime,
                vec![fifth],
                anime_release,
                "Frieren - Beyond Journey's End - S01E05 - Phantoms of the Dead WEBDL-1080p v2.mkv"
                    .to_owned(),
            ),
            (
                "no Tag",
                &shipped,
                &untagged,
                vec![dated],
                daily_release,
                numbered("S11E01"),
            ),
            (
                "special",
                &shipped,
                daily,
                vec![&special],
                daily_release,
                numbered("S00E01"),
            ),
            (
                "no date",
                &shipped,
                daily,
                vec![&undated],
                daily_release,
                numbered("S11E01"),
            ),
            (
                "two",
                &shipped,
                daily,
                vec![dated, &next],
                daily_release,
                numbered("S11E01-E02"),
            ),
            (
                "first of two rules",
                &shipped,
                &of_both,
                vec![dated],
                daily_release,
                by_date,
            ),
            (
                "first once moved",
                &both,
                &of_both,
                vec![dated],
                daily_release,
                format!("{last_week} - S11E01 - Supreme Court WEBDL-1080p Proper.mkv"),
            ),
        ] {
            let path = super::placed_path(naming, title, &parts, parsed, "mkv", None).unwrap();
            let file = path.as_str().rsplit('/').next().unwrap();
            assert_eq!(file, expected, "{case}");
            let read = crate::episode_matcher::identify(
                Numbering::of(title.kind, &title.tags),
                parts[0].season,
                &ShowParser.parse_file(file),
            )
            .unwrap();
            let first = parts[0];
            assert_eq!(read.len(), parts.len(), "{case}");
            assert!(
                read[0] == FileNumbering::Aired("2024-02-18".to_owned())
                    || matches!(&read[0], FileNumbering::Numbered(at)
                        if (Some(at.season), Some(at.number)) == (first.season, first.number)),
                "{case}: {read:?}"
            );
        }
    }

    /// A name by the absolute number alone names the files a scan finds by it, and no other.
    #[test]
    fn an_absolute_number_alone_names_what_a_scan_finds_by_it() {
        let [.., (anime, fifth, release)] = &samples();
        let mut naming = NamingSettings::default();
        naming.rules[1].format = "{title} - {absolute} - {episode_name} {quality}".to_owned();
        // For any show, so that the show's Tag alone decides.
        let mut any = naming.clone();
        any.rules[1].conditions[0].values = vec!["fantasy".to_owned()];
        let sixth = Part {
            number: Some(6),
            absolute: Some(6),
            name: Some("The Hero of the Village".to_owned()),
            ..fifth.clone()
        };
        let named = |name: &str| Part {
            name: Some(name.to_owned()),
            ..fifth.clone()
        };
        let later = Part {
            season: Some(2),
            number: Some(1),
            absolute: Some(29),
            ..fifth.clone()
        };
        let special = Part {
            season: Some(0),
            ..fifth.clone()
        };
        let uncounted = Part {
            absolute: None,
            ..fifth.clone()
        };
        let eighth = Part {
            number: Some(8),
            absolute: Some(8),
            ..fifth.clone()
        };
        let called = |name: &str| Title {
            name: name.to_owned(),
            ..anime.clone()
        };
        let fantasy = Title {
            tags: vec![Tag::new("fantasy").unwrap()],
            ..anime.clone()
        };
        for (case, naming, title, parts, start) in [
            ("one", &naming, anime, vec![fifth], Some("005")),
            ("another season", &naming, anime, vec![&later], Some("029")),
            (
                "a run",
                &naming,
                anime,
                vec![fifth, &sixth],
                Some("005-006"),
            ),
            ("a gap", &naming, anime, vec![fifth, &eighth], None),
            ("a special", &naming, anime, vec![&special], None),
            ("no absolute number", &naming, anime, vec![&uncounted], None),
            (
                "a number in the title",
                &naming,
                &called("Mob Psycho 100"),
                vec![fifth],
                Some("005"),
            ),
            (
                "a title that runs into it",
                &naming,
                &called("Steins Gate 0"),
                vec![fifth],
                None,
            ),
            (
                "an episode's own number",
                &naming,
                anime,
                vec![&named("Part 2")],
                None,
            ),
            ("no `anime`", &any, &fantasy, vec![fifth], None),
        ] {
            let path = super::placed_path(naming, title, &parts, release, "mkv", None).unwrap();
            let file = path.as_str().rsplit('/').next().unwrap();
            match start {
                Some(number) => {
                    let start = format!("{} - {number} - ", safe(&title.name));
                    assert!(file.starts_with(&start), "{case}: {file}");
                    let read = crate::episode_matcher::identify(
                        title.numbering(),
                        parts[0].season,
                        &ShowParser.parse_file(file),
                    );
                    let own: Vec<_> = (parts.iter().filter_map(|part| part.absolute))
                        .map(FileNumbering::Absolute)
                        .collect();
                    assert_eq!(read, Ok(own), "{case}: {file}");
                }
                None => assert!(file.contains(" - S0"), "{case}: {file}"),
            }
        }
    }

    /// Names of episodes give way first, and nothing a scan reads is lost.
    #[test]
    fn episode_names_are_cut_before_the_title() {
        let naming = formats(&[(
            NameKind::EpisodeFile,
            "{title} - S{season}E{episode} - {episode_name} [{quality}]",
        )]);
        let [_, (show, horse, parsed), ..] = &samples();
        let long = Part {
            name: Some("Ю".repeat(300)),
            ..horse.clone()
        };
        let path = super::placed_path(&naming, show, &[&long], parsed, "mkv", None).unwrap();
        let file = path.as_str().rsplit('/').next().unwrap();
        assert!(file.len() <= STEM_BYTES + ".mkv".len(), "{file}");
        assert!(file.starts_with("Severance - S02E05 - ЮЮ"), "{file}");
        assert!(file.contains(" [WEBDL-2160p]"), "{file}");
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

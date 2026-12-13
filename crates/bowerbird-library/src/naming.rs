//! Where a placed file goes inside its Library, from the Library's naming scheme.

use bowerbird_core::library::Segment;
use bowerbird_core::{
    Modifier, NamingScheme, NamingToken, ParsedRelease, Part, Quality, Resolution, Source, Title,
};

use crate::media_file::LibraryPath;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid naming template: {0}")]
pub struct NamingError(String);

/// A folder in the Media path that already holds the Title's files. What exists is never
/// renamed or moved (#159 8.11), so a new file joins it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExistingFolder {
    /// Holds the Part's file, or another episode of its season: the new file goes in it.
    /// Empty for a file loose in the Media path.
    Folder(LibraryPath),
    /// The show's folder, with no file of this season yet: the season folder is ours.
    Show(LibraryPath),
}

/// `<folder>/<file>.<extension>`, or `<folder>/<season_folder>/<episode_file>.<extension>`
/// for a Part with a season; relative to its Media path. `parsed` is the placed file's
/// Release, for quality and edition. Inside `existing` when the Title has a folder already;
/// a folder made anew needs the Title's year.
pub fn placed_path(
    scheme: &NamingScheme,
    title: &Title,
    part: &Part,
    parsed: &ParsedRelease,
    extension: &str,
    existing: Option<&ExistingFolder>,
) -> Result<LibraryPath, NamingError> {
    let render = |template: &str| render(template, title, part, parsed);
    let file = match part.season {
        Some(_) => render(&scheme.episode_file)?,
        None => render(&scheme.file)?,
    };
    let file = format!("{file}.{extension}");
    let folder = match existing {
        Some(ExistingFolder::Folder(folder)) if folder.as_str().is_empty() => {
            return Ok(LibraryPath::new(file));
        }
        Some(ExistingFolder::Folder(folder)) => {
            return Ok(LibraryPath::new(format!("{folder}/{file}")));
        }
        Some(ExistingFolder::Show(folder)) => folder.to_string(),
        None if title.year.is_none() => {
            return Err(NamingError(format!(
                "{} has no year yet, and a folder Bowerbird makes always has one",
                title.name
            )));
        }
        None => render(&scheme.folder)?,
    };
    if part.season.is_some() {
        let season = render(&scheme.season_folder)?;
        return Ok(LibraryPath::new(format!("{folder}/{season}/{file}")));
    }
    Ok(LibraryPath::new(format!("{folder}/{file}")))
}

fn render(
    template: &str,
    title: &Title,
    part: &Part,
    parsed: &ParsedRelease,
) -> Result<String, NamingError> {
    let segments = NamingScheme::segments(template).map_err(NamingError)?;
    let mut text = String::new();
    for segment in segments {
        match segment {
            Segment::Text(literal) => text.push_str(literal),
            Segment::Token(NamingToken::Title) => {
                text.push_str(clip(&safe(&title.name), TITLE_BYTES));
            }
            Segment::Token(NamingToken::Year) => {
                if let Some(year) = title.year {
                    text.push_str(&year.to_string());
                }
            }
            Segment::Token(NamingToken::Quality) => {
                if let Some(name) = quality_name(parsed.quality) {
                    text.push_str(&name);
                }
            }
            Segment::Token(NamingToken::Edition) => {
                if let Some(edition) = &parsed.edition {
                    text.push_str(clip(&safe(edition), EDITION_BYTES));
                }
            }
            Segment::Token(NamingToken::Season) => {
                if let Some(season) = part.season {
                    text.push_str(&format!("{season:02}"));
                }
            }
            Segment::Token(NamingToken::Number) => {
                if let Some(number) = part.number {
                    text.push_str(&format!("{number:02}"));
                }
            }
        }
    }
    let text = tidy(&text);
    // An empty folder would make the path absolute, outside the Library.
    if text.is_empty() {
        return Err(NamingError(format!("{template} renders empty")));
    }
    Ok(text)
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
/// (`DestinationPath::placing_path`). Capping the free text leaves room for the year,
/// quality, episode and extension of any default-shaped template.
const TITLE_BYTES: usize = 140;
const EDITION_BYTES: usize = 30;

/// `text` cut to at most `max` bytes, on a character boundary.
fn clip(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Drops brackets a missing value left empty, then doubled spaces and edge spaces and
/// dots: `Film () []` becomes `Film`.
fn tidy(text: &str) -> String {
    let mut text = text.to_owned();
    for empty in ["()", "[]", "( )", "[ ]"] {
        text = text.replace(empty, "");
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").trim_matches(['.', ' ']).to_owned()
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::{PartId, TitleId};
    use bowerbird_core::plugin::{DestinationPath, Parser, ReleaseDates};
    use bowerbird_core::{ExternalIds, Kind, PartState};
    use bowerbird_parser::{FilmParser, ShowParser};

    use super::*;

    fn title(name: &str, year: Option<u16>) -> Title {
        Title {
            id: TitleId::generate(),
            kind: Kind::Film,
            name: name.into(),
            year,
            ids: ExternalIds::default(),
            poster: None,
            aliases: Vec::new(),
            profile_id: None,
            never_upgrade: false,
            follow: false,
            removed: false,
            needs_pick: false,
            tags: Vec::new(),
            show_type: None,
            status: None,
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
        }
    }

    #[test]
    fn an_episode_goes_in_its_season_folder() {
        let parsed = ShowParser.parse("Severance.S02E05.1080p.WEB-DL.DDP5.1.H.264-GROUP");
        let severance = Title {
            kind: Kind::Show,
            ..title("Severance", Some(2022))
        };
        let path = placed_path(
            &NamingScheme::default(),
            &severance,
            &part(Some(2), Some(5)),
            &parsed,
            "mkv",
            None,
        );
        assert_eq!(
            path.unwrap().as_str(),
            "Severance (2022)/Season 02/Severance - S02E05 [WEBDL-1080p].mkv"
        );
    }

    #[test]
    fn default_scheme_writes_what_radarr_writes() {
        let scheme = NamingScheme::default();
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
                "Mission - Impossible (1996)/Mission - Impossible (1996) [Remux-2160p].mkv",
            ),
            (
                "AC/DC: Let There Be Rock",
                Some(1980),
                "ACDC.Let.There.Be.Rock.1980.720p.WEB-DL.DD5.1.H.264",
                "mp4",
                "AC-DC - Let There Be Rock (1980)/AC-DC - Let There Be Rock (1980) [WEBDL-720p].mp4",
            ),
        ];
        for (name, year, release, extension, expected) in cases {
            let parsed = FilmParser.parse(release);
            let path = placed_path(
                &scheme,
                &title(name, year),
                &part(None, None),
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
                &NamingScheme::default(),
                &title(&name, Some(2021)),
                &part(None, None),
                &parsed,
                "mkv",
                None,
            )
            .unwrap();
            assert!(
                path.as_str().ends_with(" (2021) [Bluray-1080p].mkv"),
                "{path}"
            );
            let placing = DestinationPath::new(path.as_str())
                .placing_path(&job)
                .unwrap();
            for component in placing.components() {
                assert!(component.as_os_str().len() <= 255, "{placing:?}");
            }
        }
    }

    #[test]
    fn a_name_that_renders_empty_is_refused() {
        let parsed = FilmParser.parse("x.mkv");
        let scheme = NamingScheme {
            file: "{title}".into(),
            ..NamingScheme::default()
        };
        let path = placed_path(
            &scheme,
            &title("..", Some(2000)),
            &part(None, None),
            &parsed,
            "mkv",
            None,
        );
        assert!(path.is_err(), "{path:?}");
    }

    #[test]
    fn edition_token() {
        let scheme = NamingScheme {
            folder: "{title} ({year})".into(),
            file: "{title} ({year}) {edition} [{quality}]".into(),
            ..NamingScheme::default()
        };
        let parsed = FilmParser.parse("Blade.Runner.1982.Final.Cut.1080p.BluRay.x264-GROUP");
        let path = placed_path(
            &scheme,
            &title("Blade Runner", Some(1982)),
            &part(None, None),
            &parsed,
            "mkv",
            None,
        );
        assert_eq!(
            path.unwrap().as_str(),
            "Blade Runner (1982)/Blade Runner (1982) Final Cut [Bluray-1080p].mkv"
        );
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
        let cases: [Case; 8] = [
            (
                "an upgrade joins the person's folder, named by our pattern",
                &title("Die Hard", Some(1988)),
                part(None, None),
                &film,
                folder("Stirb langsam [1988]"),
                Ok("Stirb langsam [1988]/Die Hard (1988) [Remux-2160p].mkv"),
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
        ];
        for (case, title, part, parsed, existing, expected) in cases {
            let path = placed_path(
                &NamingScheme::default(),
                title,
                &part,
                parsed,
                "mkv",
                existing.as_ref(),
            );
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
            let parsed = FilmParser.parse(&format!("Film (2020) [{name}].mkv"));
            assert_eq!(parsed.quality, quality, "{name}");
        }
    }
}

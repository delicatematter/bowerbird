//! Where a placed file goes inside its Library, from the Library's naming scheme.

use bowerbird_core::library::Segment;
use bowerbird_core::{
    Modifier, NamingScheme, NamingToken, ParsedRelease, Quality, Resolution, Source, Title,
};

use crate::media_file::LibraryPath;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid naming template: {0}")]
pub struct NamingError(String);

/// `<folder>/<file>.<extension>`, relative to the Library's root. `parsed` is the placed
/// file's Release, for quality and edition.
pub fn placed_path(
    scheme: &NamingScheme,
    title: &Title,
    parsed: &ParsedRelease,
    extension: &str,
) -> Result<LibraryPath, NamingError> {
    let folder = render(&scheme.folder, title, parsed)?;
    let file = render(&scheme.file, title, parsed)?;
    Ok(LibraryPath::new(format!("{folder}/{file}.{extension}")))
}

fn render(template: &str, title: &Title, parsed: &ParsedRelease) -> Result<String, NamingError> {
    let segments = NamingScheme::segments(template).map_err(NamingError)?;
    let mut text = String::new();
    for segment in segments {
        match segment {
            Segment::Text(literal) => text.push_str(literal),
            Segment::Token(NamingToken::Title) => text.push_str(&safe(&title.name)),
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
                    text.push_str(&safe(edition));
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
    use bowerbird_core::id::TitleId;
    use bowerbird_core::plugin::Parser;
    use bowerbird_core::{ExternalIds, Kind};
    use bowerbird_parser::FilmParser;

    use super::*;

    fn title(name: &str, year: Option<u16>) -> Title {
        Title {
            id: TitleId::new(1),
            kind: Kind::Film,
            name: name.into(),
            year,
            ids: ExternalIds::default(),
        }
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
            ("Nameless", None, "Nameless", "avi", "Nameless/Nameless.avi"),
        ];
        for (name, year, release, extension, expected) in cases {
            let parsed = FilmParser.parse(release);
            let path = placed_path(&scheme, &title(name, year), &parsed, extension).unwrap();
            assert_eq!(path.as_str(), expected, "{release}");
        }
    }

    #[test]
    fn a_name_that_renders_empty_is_refused() {
        let parsed = FilmParser.parse("x.mkv");
        let path = placed_path(&NamingScheme::default(), &title("..", None), &parsed, "mkv");
        assert!(path.is_err(), "{path:?}");
    }

    #[test]
    fn edition_token() {
        let scheme = NamingScheme {
            folder: "{title} ({year})".into(),
            file: "{title} ({year}) {edition} [{quality}]".into(),
        };
        let parsed = FilmParser.parse("Blade.Runner.1982.Final.Cut.1080p.BluRay.x264-GROUP");
        let path = placed_path(&scheme, &title("Blade Runner", Some(1982)), &parsed, "mkv");
        assert_eq!(
            path.unwrap().as_str(),
            "Blade Runner (1982)/Blade Runner (1982) Final Cut [Bluray-1080p].mkv"
        );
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
            };
            let name = quality_name(quality).unwrap();
            let parsed = FilmParser.parse(&format!("Film (2020) [{name}].mkv"));
            assert_eq!(parsed.quality, quality, "{name}");
        }
    }
}

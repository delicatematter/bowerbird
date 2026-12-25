//! The names Radarr and Sonarr give folders and files, as Bowerbird's own formats a person can
//! bring in.

use std::sync::LazyLock;

use bowerbird_core::text_enum;
use bowerbird_library::name_format::{NameFault, NameKind, Piece, written};
use regex::{Captures, Regex};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::import::import_source::ImportSource;

/// `/api/v3/config/naming`, only the fields read. Radarr has the film ones, Sonarr the others.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Naming {
    rename_movies: bool,
    rename_episodes: bool,
    movie_folder_format: Option<String>,
    standard_movie_format: Option<String>,
    series_folder_format: Option<String>,
    season_folder_format: Option<String>,
    specials_folder_format: Option<String>,
    standard_episode_format: Option<String>,
    daily_episode_format: Option<String>,
    anime_episode_format: Option<String>,
    /// Radarr writes a word, Sonarr a number.
    colon_replacement_format: Value,
    multi_episode_style: Option<u64>,
}

text_enum! {
    /// What one of a source's name settings is about.
    #[derive(PartialOrd, Ord)]
    pub enum SourceNameKind ("name of a source") {
        FilmFolder = "film_folder",
        FilmFile = "film_file",
        ShowFolder = "show_folder",
        SeasonFolder = "season_folder",
        SpecialsFolder = "specials_folder",
        EpisodeFile = "episode_file",
        DailyEpisodeFile = "daily_episode_file",
        AnimeEpisodeFile = "anime_episode_file",
        /// What stands in place of a colon, on the name `Dune: Part Two`.
        Colon = "colon",
        /// How a file of several episodes writes their numbers.
        SeveralEpisodes = "several_episodes",
    }
}

text_enum! {
    /// Why one is not brought in.
    pub enum NameLeftOut ("reason a name is left out") {
        /// The source keeps the names files come with.
        RenamingOff = "renaming_off",
        /// Bowerbird has no such setting.
        NoSetting = "no_setting",
        /// Dots, dashes or underscores stand for the spaces in a name.
        Spaces = "spaces",
        NoTitleYear = "no_title_year",
        NoEpisode = "no_episode",
        NoSeason = "no_season",
        /// It holds what Bowerbird cannot write.
        Other = "other",
    }
}

impl From<NameFault> for NameLeftOut {
    fn from(fault: NameFault) -> Self {
        match fault {
            NameFault::NoTitleYear => Self::NoTitleYear,
            NameFault::NoEpisode => Self::NoEpisode,
            NameFault::NoSeason => Self::NoSeason,
            NameFault::Value | NameFault::Character => Self::Other,
        }
    }
}

/// One of a source's name settings, and what becomes of it here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SourceName {
    pub name: SourceNameKind,
    /// As the source has it.
    pub theirs: String,
    /// The value for the setting `naming.<name>`; null while `left_out` is set.
    pub format: Option<String>,
    /// The values in `theirs` that `format` does without, as Bowerbird has no value for them.
    #[serde(default)]
    pub without: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_out: Option<NameLeftOut>,
}

/// Each name setting `source` has.
pub(crate) fn names(source: ImportSource, naming: &Naming) -> Vec<SourceName> {
    use SourceNameKind as Name;
    let format = |name, kind, theirs: &Option<String>, renames: bool| {
        let theirs = theirs.clone().filter(|theirs| !theirs.trim().is_empty())?;
        let read = if renames {
            brought(kind, &theirs)
        } else {
            Err(NameLeftOut::RenamingOff)
        };
        Some(match read {
            Ok((format, without)) => SourceName {
                name,
                theirs,
                format: Some(format),
                without,
                left_out: None,
            },
            Err(why) => left(name, theirs, why),
        })
    };
    let only_theirs = |name, theirs: Option<String>| {
        let theirs = theirs.filter(|theirs| !theirs.trim().is_empty())?;
        Some(left(name, theirs, NameLeftOut::NoSetting))
    };
    let colon = || only_theirs(Name::Colon, colon(&naming.colon_replacement_format));
    let found = match source {
        ImportSource::Radarr => vec![
            format(
                Name::FilmFolder,
                NameKind::FilmFolder,
                &naming.movie_folder_format,
                true,
            ),
            format(
                Name::FilmFile,
                NameKind::FilmFile,
                &naming.standard_movie_format,
                naming.rename_movies,
            ),
            colon().filter(|_| naming.rename_movies),
        ],
        ImportSource::Sonarr => {
            let renames = naming.rename_episodes;
            let mut found = vec![
                format(
                    Name::ShowFolder,
                    NameKind::ShowFolder,
                    &naming.series_folder_format,
                    true,
                ),
                format(
                    Name::SeasonFolder,
                    NameKind::SeasonFolder,
                    &naming.season_folder_format,
                    true,
                ),
                format(
                    Name::SpecialsFolder,
                    NameKind::SpecialsFolder,
                    &naming.specials_folder_format,
                    true,
                ),
                format(
                    Name::EpisodeFile,
                    NameKind::EpisodeFile,
                    &naming.standard_episode_format,
                    renames,
                ),
            ];
            if renames {
                found.extend([
                    only_theirs(Name::DailyEpisodeFile, naming.daily_episode_format.clone()),
                    only_theirs(Name::AnimeEpisodeFile, naming.anime_episode_format.clone()),
                    only_theirs(
                        Name::SeveralEpisodes,
                        naming
                            .multi_episode_style
                            .and_then(several)
                            .map(str::to_owned),
                    ),
                    colon(),
                ]);
            }
            found
        }
    };
    found.into_iter().flatten().collect()
}

fn left(name: SourceNameKind, theirs: String, why: NameLeftOut) -> SourceName {
    SourceName {
        name,
        theirs,
        format: None,
        without: Vec::new(),
        left_out: Some(why),
    }
}

/// What the source writes for `Dune: Part Two`; none where Bowerbird writes the same.
fn colon(format: &Value) -> Option<String> {
    let example = match (format.as_str(), format.as_u64()) {
        (Some("delete"), _) | (_, Some(0)) => "Dune Part Two",
        (Some("dash"), _) | (_, Some(1)) => "Dune- Part Two",
        (Some("spaceDash"), _) | (_, Some(2)) => "Dune - Part Two",
        (Some("spaceDashSpace"), _) | (_, Some(3)) => "Dune -  Part Two",
        (_, Some(5)) => return Some("custom".to_owned()),
        _ => return None,
    };
    (example != "Dune - Part Two").then(|| example.to_owned())
}

/// Episodes 1 to 3 of a season as the source writes them; none where Bowerbird writes the same.
fn several(style: u64) -> Option<&'static str> {
    match style {
        0 => Some("S01E01-02-03"),
        1 => Some("S01E01.S01E02.S01E03"),
        2 => Some("S01E01E02E03"),
        3 => Some("S01E01-E02-E03"),
        4 => Some("S01E01-03"),
        _ => None,
    }
}

/// An id or edition in the form a media server reads.
static SERVER_TAG: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)(?P<plex_id>\{(?:tmdb|imdb|tvdb)-\{(?:tmdb|imdb|tvdb)id\}\})|(?P<id>\[(?:tmdb|imdb|tvdb)(?:id)?-\{(?:tmdb|imdb|tvdb)id\}\])|(?P<plex_edition>\{edition-\{edition[ ._-]?tags\}\})",
    )
});

/// A value in braces, with what the source writes around it only when there is one.
static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"\{(?P<before>[^{}A-Za-z0-9]*)(?P<name>[A-Za-z][A-Za-z0-9]*(?:[ ._-]+[A-Za-z0-9]+)*)(?::(?P<digits>[^{}\[\]()]*))?(?P<after>[^{}A-Za-z0-9]*)\}",
    )
});

#[allow(
    clippy::expect_used,
    reason = "a constant pattern, compiled by this module's tests"
)]
fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a constant pattern")
}

/// `theirs` as a format of `kind`, and the parts it does without.
fn brought(kind: NameKind, theirs: &str) -> Result<(String, Vec<String>), NameLeftOut> {
    let mut pieces = Vec::new();
    let mut left_out = Vec::new();
    let mut from = 0;
    for tag in SERVER_TAG.captures_iter(theirs) {
        let Some(whole) = tag.get(0) else { continue };
        read(&theirs[from..whole.start()], &mut pieces, &mut left_out)?;
        let value = ["id", "plex_id", "plex_edition"]
            .into_iter()
            .find(|name| tag.name(name).is_some());
        pieces.extend(value.map(|value| Piece::Held(format!("{{{value}}}"))));
        from = whole.end();
    }
    read(&theirs[from..], &mut pieces, &mut left_out)?;
    let format = written(pieces).trim().to_owned();
    kind.check(&format)?;
    Ok((format, left_out))
}

fn read<'a>(
    theirs: &'a str,
    pieces: &mut Vec<Piece<'a>>,
    left_out: &mut Vec<String>,
) -> Result<(), NameLeftOut> {
    let text = |found: &Captures<'a>, name| found.name(name).map_or("", |found| found.as_str());
    let mut from = 0;
    for token in TOKEN.captures_iter(theirs) {
        let Some(whole) = token.get(0) else { continue };
        pieces.push(Piece::Text(&theirs[from..whole.start()]));
        from = whole.end();
        let name = text(&token, "name");
        pieces.push(Piece::Text(text(&token, "before")));
        match value(name, text(&token, "digits")) {
            Some(value) => {
                let spaced = ["{title}", "{episode_name}", "{edition}"];
                if name.contains(['.', '_', '-']) && spaced.iter().any(|of| value.contains(of)) {
                    return Err(NameLeftOut::Spaces);
                }
                for (at, one) in value.split(' ').enumerate() {
                    pieces.extend((at > 0).then_some(Piece::Text(" ")));
                    pieces.push(Piece::Held(one.to_owned()));
                }
            }
            None => {
                left_out.push(whole.as_str().to_owned());
                pieces.push(Piece::Missing);
            }
        }
        pieces.push(Piece::Text(text(&token, "after")));
    }
    pieces.push(Piece::Text(&theirs[from..]));
    Ok(())
}

/// Bowerbird's value for one of theirs; none where it has none.
fn value(name: &str, digits: &str) -> Option<&'static str> {
    let name: String = (name.chars())
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    Some(match name.as_str() {
        "movietitle"
        | "moviecleantitle"
        | "movietitlethe"
        | "moviecleantitlethe"
        | "seriestitle"
        | "seriescleantitle"
        | "seriestitlethe"
        | "seriescleantitlethe"
        | "seriestitlewithoutyear"
        | "seriescleantitlewithoutyear"
        | "seriestitlethewithoutyear"
        | "seriescleantitlethewithoutyear" => "{title}",
        "seriestitleyear"
        | "seriescleantitleyear"
        | "seriestitletheyear"
        | "seriescleantitletheyear" => "{title} ({year})",
        "releaseyear" | "seriesyear" => "{year}",
        "season" if matches!(digits, "" | "0") => "{season_short}",
        "season" if digits == "00" => "{season}",
        "episode" => "{episode}",
        "absolute" => "{absolute}",
        "episodetitle" | "episodecleantitle" => "{episode_name}",
        "airdate" => "{air_date}",
        "qualityfull" => "{quality} {revision}",
        "qualitytitle" => "{quality}",
        "qualityproper" => "{revision}",
        "mediainfovideodynamicrange" | "mediainfovideodynamicrangetype" => "{hdr}",
        "mediainfovideocodec" => "{codec}",
        "mediainfoaudiocodec" => "{audio}",
        "mediainfosimple" => "{codec} {audio}",
        "editiontags" => "{edition}",
        "releasegroup" => "{group}",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(source: ImportSource, theirs: Value) -> Vec<SourceName> {
        names(source, &serde_json::from_value(theirs).unwrap())
    }

    #[test]
    fn their_names_become_formats() {
        for (kind, theirs, format, left_out) in [
            (
                NameKind::FilmFile,
                "{Movie CleanTitle} {(Release Year)} {imdb-{ImdbId}} {edition-{Edition Tags}} {[Custom Formats]}{[Quality Full]}{[MediaInfo AudioCodec}{ MediaInfo AudioChannels]}{[MediaInfo VideoCodec]}{-Release Group}",
                "{title} ({year}) {plex_id} {plex_edition} [{quality} {revision}][{audio}][{codec}]-{group}",
                vec!["{[Custom Formats]}", "{ MediaInfo AudioChannels]}"],
            ),
            (
                NameKind::FilmFile,
                "{Movie Title} ({Release Year}) [{Quality Title}][{MediaInfo VideoDynamicRangeType}]",
                "{title} ({year}) [{quality}][{hdr}]",
                vec![],
            ),
            (
                NameKind::ShowFolder,
                "{Series TitleYear} [tvdbid-{TvdbId}]",
                "{title} ({year}) {id}",
                vec![],
            ),
            (
                NameKind::SeasonFolder,
                "Season {season:00}",
                "Season {season}",
                vec![],
            ),
            (
                NameKind::SeasonFolder,
                "Season {season}",
                "Season {season_short}",
                vec![],
            ),
            (NameKind::SpecialsFolder, "Specials", "Specials", vec![]),
            (
                NameKind::EpisodeFile,
                "{Series TitleYear} - S{season:00}E{episode:00} - {Episode CleanTitle:90} {[Quality Full]}",
                "{title} ({year}) - S{season}E{episode} - {episode_name} [{quality} {revision}]",
                vec![],
            ),
        ] {
            assert_eq!(
                brought(kind, theirs),
                Ok((
                    format.to_owned(),
                    left_out.into_iter().map(str::to_owned).collect()
                )),
                "{theirs}"
            );
        }
    }

    #[test]
    fn a_name_that_cannot_be_written_is_left_out_with_its_reason() {
        use NameLeftOut as Why;
        for (kind, theirs, why) in [
            (NameKind::ShowFolder, "{Series Title}", Why::NoTitleYear),
            (
                NameKind::FilmFile,
                "{Movie.Title}.{Release.Year}",
                Why::Spaces,
            ),
            (
                NameKind::EpisodeFile,
                "{Series Title} {Air-Date}",
                Why::NoEpisode,
            ),
            (NameKind::SeasonFolder, "Staffel {season:00}", Why::NoSeason),
            (
                NameKind::FilmFile,
                "{Movie Title} ({Release Year})/{Quality Full}",
                Why::Other,
            ),
        ] {
            assert_eq!(brought(kind, theirs), Err(why), "{theirs}");
        }

        let naming = |renames: bool| {
            json!({
                "renameEpisodes": renames,
                "seriesFolderFormat": "{Series TitleYear}",
                "standardEpisodeFormat": "{Series Title} - S{season:00}E{episode:00}",
                "dailyEpisodeFormat": "{Series Title} - {Air-Date}",
                "colonReplacementFormat": 4,
                "multiEpisodeStyle": 0,
            })
        };
        let said = |renames| -> Vec<_> {
            (read(ImportSource::Sonarr, naming(renames)).iter())
                .map(|one| (one.name.as_str(), one.left_out.map(NameLeftOut::as_str)))
                .collect()
        };
        assert_eq!(
            said(true),
            [
                ("show_folder", None),
                ("episode_file", None),
                ("daily_episode_file", Some("no_setting")),
                ("several_episodes", Some("no_setting")),
            ]
        );
        assert_eq!(
            said(false),
            [
                ("show_folder", None),
                ("episode_file", Some("renaming_off"))
            ]
        );
    }
}

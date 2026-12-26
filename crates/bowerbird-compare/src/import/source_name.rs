//! The names Radarr and Sonarr give folders and files, as Bowerbird's own formats a person can
//! bring in.

use std::sync::LazyLock;

use bowerbird_core::text_enum;
use bowerbird_library::name_format::{NameFault, NameKind, Piece, written};
use bowerbird_library::naming;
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
    custom_colon_replacement_format: Option<String>,
    /// Off, a character a file name cannot hold is dropped, a colon too.
    replace_illegal_characters: Option<bool>,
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
        /// The rule of `naming.rules` for shows tagged `daily`.
        DailyEpisodeFile = "daily_episode_file",
        /// The one for shows tagged `anime`.
        AnimeEpisodeFile = "anime_episode_file",
        /// What stands in place of a colon, on the name `Dune: Part Two`.
        Colon = "colon",
        /// What stands in place of any other character a file name cannot hold, on `Face/Off`.
        ForbiddenCharacter = "forbidden_character",
        /// How a file of several episodes writes their numbers.
        SeveralEpisodes = "several_episodes",
    }
}

text_enum! {
    /// Why one is not brought in.
    pub enum NameLeftOut ("reason a name is left out") {
        /// The source keeps the names files come with.
        RenamingOff = "renaming_off",
        /// Bowerbird always writes it one way, `fixed`.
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
    /// The value for the setting `naming.<name>`, or the `format` of the rule in `naming.rules`
    /// for shows tagged `daily` or `anime`; null while `left_out` is set.
    pub format: Option<String>,
    /// The values in `theirs` that `format` does without, as Bowerbird has no value for them.
    #[serde(default)]
    pub without: Vec<String>,
    /// The ids in `theirs` in whose place `format` writes another service's: TMDB's for a film,
    /// TheTVDB's for a show.
    #[serde(default)]
    pub other_ids: Vec<String>,
    /// What Bowerbird writes, where no setting changes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_out: Option<NameLeftOut>,
}

/// Each name setting `source` has.
pub(crate) fn names(source: ImportSource, naming: &Naming) -> Vec<SourceName> {
    use SourceNameKind as Name;
    let format = |name, theirs: &Option<String>, renames: bool| {
        let theirs = theirs.clone().filter(|theirs| !theirs.trim().is_empty())?;
        let read = if renames {
            brought(name, &theirs)
        } else {
            Err(NameLeftOut::RenamingOff)
        };
        Some(match read {
            Ok(brought) => SourceName { theirs, ..brought },
            Err(why) => SourceName {
                theirs,
                left_out: Some(why),
                ..bare(name)
            },
        })
    };
    let fixed = |name, theirs: Option<String>, ours: String| {
        let theirs = theirs.filter(|theirs| *theirs != ours)?;
        Some(SourceName {
            theirs,
            fixed: Some(ours),
            left_out: Some(NameLeftOut::NoSetting),
            ..bare(name)
        })
    };
    let films = naming.rename_movies;
    let episodes = naming.rename_episodes;
    let mut found = match source {
        ImportSource::Radarr => vec![
            format(Name::FilmFolder, &naming.movie_folder_format, true),
            format(Name::FilmFile, &naming.standard_movie_format, films),
        ],
        ImportSource::Sonarr => {
            let mut found = vec![
                format(Name::ShowFolder, &naming.series_folder_format, true),
                format(Name::SeasonFolder, &naming.season_folder_format, true),
                format(Name::SpecialsFolder, &naming.specials_folder_format, true),
                format(Name::EpisodeFile, &naming.standard_episode_format, episodes),
            ];
            if episodes {
                let several = naming.multi_episode_style.and_then(several);
                found.extend([
                    format(Name::DailyEpisodeFile, &naming.daily_episode_format, true),
                    format(Name::AnimeEpisodeFile, &naming.anime_episode_format, true),
                    fixed(
                        Name::SeveralEpisodes,
                        several.map(str::to_owned),
                        "S01E01-E03".to_owned(),
                    ),
                ]);
            }
            found
        }
    };
    found.extend([
        fixed(Name::Colon, colon(naming), naming::safe(COLON)),
        fixed(
            Name::ForbiddenCharacter,
            (naming.replace_illegal_characters)
                .map(|replaced| FORBIDDEN.replace('/', if replaced { "+" } else { "" })),
            naming::safe(FORBIDDEN),
        ),
    ]);
    found.into_iter().flatten().collect()
}

fn bare(name: SourceNameKind) -> SourceName {
    SourceName {
        name,
        theirs: String::new(),
        format: None,
        without: Vec::new(),
        other_ids: Vec::new(),
        fixed: None,
        left_out: None,
    }
}

const COLON: &str = "Dune: Part Two";
const FORBIDDEN: &str = "Face/Off";

/// What the source writes for [`COLON`]; none where it does not say.
fn colon(naming: &Naming) -> Option<String> {
    let format = &naming.colon_replacement_format;
    let stands = match (format.as_str(), format.as_u64()) {
        (None, None) => return None,
        _ if naming.replace_illegal_characters == Some(false) => "",
        (Some("delete"), _) | (_, Some(0)) => "",
        (Some("dash"), _) | (_, Some(1)) => "-",
        (Some("spaceDashSpace"), _) | (_, Some(3)) => " - ",
        (_, Some(5)) => (naming.custom_colon_replacement_format.as_deref()).unwrap_or_default(),
        _ => " -",
    };
    // The next scan reads two spaces as one.
    let written = COLON.replace(':', stands);
    Some(written.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Episodes 1 to 3 of a season as the source writes them.
fn several(style: u64) -> Option<&'static str> {
    match style {
        0 => Some("S01E01-02-03"),
        1 => Some("S01E01.S01E02.S01E03"),
        2 => Some("S01E01E02E03"),
        3 => Some("S01E01-E02-E03"),
        4 => Some("S01E01-03"),
        5 => Some("S01E01-E03"),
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

/// `theirs` as the format for `name`, and what it does without. Refused where a scan could not
/// read its names back.
fn brought(name: SourceNameKind, theirs: &str) -> Result<SourceName, NameLeftOut> {
    let (kind, brought) = translated(name, theirs)?;
    let format = brought.format.as_deref().unwrap_or_default();
    if matches!(
        name,
        SourceNameKind::DailyEpisodeFile | SourceNameKind::AnimeEpisodeFile
    ) {
        kind.check_rule(format)?;
        if !naming::absolute_reads_back(format) {
            return Err(NameLeftOut::NoEpisode);
        }
    } else {
        kind.check(format)?;
    }
    Ok(brought)
}

fn translated(name: SourceNameKind, theirs: &str) -> Result<(NameKind, SourceName), NameLeftOut> {
    use SourceNameKind as Name;
    let (kind, ours) = match name {
        Name::FilmFolder => (NameKind::FilmFolder, "tmdb"),
        Name::FilmFile => (NameKind::FilmFile, "tmdb"),
        Name::ShowFolder => (NameKind::ShowFolder, "tvdb"),
        Name::SeasonFolder => (NameKind::SeasonFolder, "tvdb"),
        Name::SpecialsFolder => (NameKind::SpecialsFolder, "tvdb"),
        Name::EpisodeFile | Name::DailyEpisodeFile | Name::AnimeEpisodeFile => {
            (NameKind::EpisodeFile, "tvdb")
        }
        Name::Colon | Name::ForbiddenCharacter | Name::SeveralEpisodes => {
            return Err(NameLeftOut::NoSetting);
        }
    };
    let mut pieces = Vec::new();
    let mut without = Vec::new();
    let mut other_ids = Vec::new();
    let mut from = 0;
    for tag in SERVER_TAG.captures_iter(theirs) {
        let Some(whole) = tag.get(0) else { continue };
        read(&theirs[from..whole.start()], &mut pieces, &mut without)?;
        let value = ["id", "plex_id", "plex_edition"]
            .into_iter()
            .find(|name| tag.name(name).is_some());
        if value != Some("plex_edition") && !whole.as_str().to_lowercase().contains(ours) {
            other_ids.push(whole.as_str().to_owned());
        }
        pieces.extend(value.map(|value| Piece::Held(format!("{{{value}}}"))));
        from = whole.end();
    }
    read(&theirs[from..], &mut pieces, &mut without)?;
    let brought = SourceName {
        format: Some(written(pieces).trim().to_owned()),
        without,
        other_ids,
        ..bare(name)
    };
    Ok((kind, brought))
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
    use bowerbird_core::id::PartId;
    use bowerbird_core::plugin::{Parser as _, ReleaseDates};
    use bowerbird_core::{Kind, Part, PartState, Tag, Title};
    use bowerbird_library::NamingSettings;
    use bowerbird_profiles::parser::ShowParser;
    use serde_json::json;

    use super::SourceNameKind as Name;
    use super::*;

    fn read(source: ImportSource, theirs: Value) -> Vec<SourceName> {
        names(source, &serde_json::from_value(theirs).unwrap())
    }

    #[test]
    fn their_names_become_formats() {
        for (kind, theirs, format, left_out) in [
            (
                Name::FilmFile,
                "{Movie CleanTitle} {(Release Year)} {imdb-{ImdbId}} {edition-{Edition Tags}} {[Custom Formats]}{[Quality Full]}{[MediaInfo AudioCodec}{ MediaInfo AudioChannels]}{[MediaInfo VideoCodec]}{-Release Group}",
                "{title} ({year}) {plex_id} {plex_edition} [{quality} {revision}][{audio}][{codec}]-{group}",
                vec!["{[Custom Formats]}", "{ MediaInfo AudioChannels]}"],
            ),
            (
                Name::FilmFile,
                "{Movie Title} ({Release Year}) [{Quality Title}][{MediaInfo VideoDynamicRangeType}]",
                "{title} ({year}) [{quality}][{hdr}]",
                vec![],
            ),
            (
                Name::ShowFolder,
                "{Series TitleYear} [tvdbid-{TvdbId}]",
                "{title} ({year}) {id}",
                vec![],
            ),
            (
                Name::SeasonFolder,
                "Season {season:00}",
                "Season {season}",
                vec![],
            ),
            (
                Name::SeasonFolder,
                "Season {season}",
                "Season {season_short}",
                vec![],
            ),
            (Name::SpecialsFolder, "Specials", "Specials", vec![]),
            (
                Name::EpisodeFile,
                "{Series TitleYear} - S{season:00}E{episode:00} - {Episode CleanTitle:90} {[Quality Full]}",
                "{title} ({year}) - S{season}E{episode} - {episode_name} [{quality} {revision}]",
                vec![],
            ),
            (
                Name::DailyEpisodeFile,
                "{Series Title} - {Air-Date} - {Episode Title} {Quality Full}",
                "{title} - {air_date} - {episode_name} {quality} {revision}",
                vec![],
            ),
            (
                Name::AnimeEpisodeFile,
                "{Series Title} - S{season:00}E{episode:00} - {absolute:000} - {Episode Title}",
                "{title} - S{season}E{episode} - {absolute} - {episode_name}",
                vec![],
            ),
            (
                Name::AnimeEpisodeFile,
                "[{Release Group}] {Series Title} - {absolute:000} - {Episode Title}",
                "[{group}] {title} - {absolute} - {episode_name}",
                vec![],
            ),
        ] {
            let read = brought(kind, theirs).unwrap();
            assert_eq!(read.format.as_deref(), Some(format), "{theirs}");
            assert_eq!(read.without, left_out, "{theirs}");
        }
    }

    #[test]
    fn a_name_that_cannot_be_written_is_left_out_with_its_reason() {
        use NameLeftOut as Why;
        for (kind, theirs, why) in [
            (Name::ShowFolder, "{Series Title}", Why::NoTitleYear),
            (Name::FilmFile, "{Movie.Title}.{Release.Year}", Why::Spaces),
            (
                Name::EpisodeFile,
                "{Series Title} {Air-Date}",
                Why::NoEpisode,
            ),
            (
                Name::AnimeEpisodeFile,
                "{Series Title} {absolute:000}",
                Why::NoEpisode,
            ),
            (Name::SeasonFolder, "Staffel {season:00}", Why::NoSeason),
            (
                Name::FilmFile,
                "{Movie Title} ({Release Year})/{Quality Full}",
                Why::Other,
            ),
        ] {
            assert_eq!(brought(kind, theirs).unwrap_err(), why, "{theirs}");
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
                ("daily_episode_file", None),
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

    #[test]
    fn an_id_of_another_service_is_told_apart() {
        for (name, theirs, other) in [
            (
                Name::FilmFile,
                "{Movie Title} ({Release Year}) {imdb-{ImdbId}}",
                vec!["{imdb-{ImdbId}}"],
            ),
            (
                Name::FilmFile,
                "{Movie Title} ({Release Year}) [tmdbid-{TmdbId}]",
                vec![],
            ),
            (
                Name::ShowFolder,
                "{Series TitleYear} {tmdb-{TmdbId}}",
                vec!["{tmdb-{TmdbId}}"],
            ),
            (
                Name::ShowFolder,
                "{Series TitleYear} {tvdb-{TvdbId}}",
                vec![],
            ),
        ] {
            assert_eq!(brought(name, theirs).unwrap().other_ids, other, "{theirs}");
        }
    }

    #[test]
    fn what_stands_for_a_character_is_told_where_it_differs() {
        for (naming, expected) in [
            (json!({"colonReplacementFormat": "smart"}), vec![]),
            (json!({"colonReplacementFormat": 2}), vec![]),
            (json!({"colonReplacementFormat": 3}), vec![]),
            (
                json!({"colonReplacementFormat": "delete", "replaceIllegalCharacters": true}),
                vec![
                    ("colon", "Dune Part Two"),
                    ("forbidden_character", "Face+Off"),
                ],
            ),
            (
                json!({"colonReplacementFormat": 4, "replaceIllegalCharacters": false}),
                vec![
                    ("colon", "Dune Part Two"),
                    ("forbidden_character", "FaceOff"),
                ],
            ),
            (
                json!({"colonReplacementFormat": 5, "customColonReplacementFormat": " ~"}),
                vec![("colon", "Dune ~ Part Two")],
            ),
        ] {
            let read = read(ImportSource::Radarr, naming.clone());
            let said: Vec<_> = (read.iter())
                .map(|one| (one.name.as_str(), one.theirs.as_str()))
                .collect();
            assert_eq!(said, expected, "{naming}");
            assert!(read.iter().all(|one| one.fixed.is_some()), "{naming}");
        }
    }

    /// The forms of an anime name by its absolute number. One comes over where the names it gives,
    /// parsed again, are of the same show and numbers, and stays out where they are not.
    #[test]
    fn an_anime_name_comes_over_where_a_scan_reads_it_back() {
        let shows = [
            ("Frieren", 2, vec![(1, 29)]),
            ("Bleach", 5, vec![(5, 105)]),
            ("Frieren - Beyond Journey's End", 1, vec![(5, 5), (6, 6)]),
        ]
        .map(|(show, season, episodes)| {
            let title = Title {
                tags: vec![Tag::new("anime").unwrap()],
                ..Title::new(Kind::Show, show, Some(2023))
            };
            let part = |(number, absolute)| Part {
                id: PartId::generate(),
                title_id: title.id.clone(),
                state: PartState::Missing,
                season: Some(season),
                number: Some(number),
                name: Some("Phantoms of the Dead".to_owned()),
                release_dates: ReleaseDates::default(),
                absolute: Some(absolute),
                tvdb_id: None,
            };
            let parts: Vec<Part> = episodes.into_iter().map(part).collect();
            (title, parts)
        });
        let release = ShowParser.parse("[Group] Frieren - 05 [1080p][WEB-DL]");
        let reads_back = |format: String| {
            // No rule, so the name is written whatever a scan makes of it.
            let naming = NamingSettings {
                episode_file: format,
                rules: Vec::new(),
                ..NamingSettings::default()
            };
            shows.iter().all(|(title, parts)| {
                let parts: Vec<&Part> = parts.iter().collect();
                let path = naming::placed_path(&naming, title, &parts, &release, "mkv", None);
                let path = path.unwrap();
                let read = ShowParser.parse_file(path.as_str().rsplit('/').next().unwrap());
                let own: Vec<u32> = parts.iter().filter_map(|part| part.absolute).collect();
                read.titles.contains(&title.name)
                    && read.numbers.is_empty()
                    && read.absolute_numbers == own
            })
        };
        let comes = [
            "{Series Title} - {absolute:000}",
            "{Series TitleYear} - {absolute:000} - {Episode Title} {Quality Full}",
            "{Series Title} - {absolute:00} [{Quality Full}]",
            "{Series Title} - [{absolute:000}] - {Episode Title}",
            "{Series Title} - {absolute:000}-{Release Group}",
            "{Series Title}_-_{absolute:000}",
            "{Series Title} EP{absolute:000}",
            "{Series Title} - Episode {absolute:000} - {Episode Title}",
            "[{Release Group}] {Series Title} - {absolute:000} - {Episode Title}",
            "[{Release Group}] {Series Title} {absolute:000}",
            "[{Release Group}] {Series TitleYear} {absolute:000} - {Episode Title} [{Quality Full}]",
            "{[Release Group]} {Series Title} {absolute:000} {Quality Full}",
            "[{Release Group}] {Series Title} ({absolute:000})",
            "[{Release Group}] {Series Title}_{absolute:000}",
            "[{Release Group}] {Series Title}.{absolute:000}",
            "[{Release Group}]{Series Title}-{absolute:000}",
        ];
        let stays = [
            // Read as a season and an episode.
            "{Series Title} {absolute:000}",
            "{Series Title} {absolute:000} - {Episode Title}",
            "{Series Title} [{absolute:000}]",
            "{Series Title}.{absolute:000}.{Quality Full}",
            "{Series Title}-{absolute:000}",
            "{Series Title} E{absolute:000}",
            "[{Release Group}] {Series Title} E{absolute:000}",
            "{Series Title} - S{season:00} - {absolute:000}",
            "[{Release Group}] {Series Title} - S{season:00} - {absolute:000}",
            "{Series Title} - {season}x{absolute:000}",
            // Read as another show, or as no episode.
            "({Release Group}) {Series Title} - {absolute:000}",
            "{Series Title} Ep {absolute:000}",
            "{Series Title} #{absolute:000}",
            "{Series Title} - {Episode Title} - {absolute:000}",
            "{absolute:000} - {Series Title}",
        ];
        let forms =
            (comes.map(|form| (form, true)).into_iter()).chain(stays.map(|form| (form, false)));
        for (theirs, reads) in forms {
            let (_, ours) = translated(Name::AnimeEpisodeFile, theirs).unwrap();
            assert_eq!(reads_back(ours.format.unwrap()), reads, "{theirs}");
            let brought = brought(Name::AnimeEpisodeFile, theirs).map(|_| ());
            let expected = if reads {
                Ok(())
            } else {
                Err(NameLeftOut::NoEpisode)
            };
            assert_eq!(brought, expected, "{theirs}");
        }
    }
}

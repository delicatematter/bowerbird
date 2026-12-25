//! A name as a person writes it, `{title} ({year})`: text, and values in braces.

use bowerbird_core::text_enum;

text_enum! {
    /// What a name format can hold, written in braces.
    #[derive(PartialOrd, Ord)]
    pub enum NameValue ("name value") {
        Title = "title",
        Year = "year",
        /// `[tmdbid-1]`, the id a scan reads back from a folder.
        Id = "id",
        /// The same id as `{tmdb-1}`.
        PlexId = "plex_id",
        Quality = "quality",
        /// `Proper`; `v2` for a show tagged `anime`.
        Revision = "revision",
        Hdr = "hdr",
        Codec = "codec",
        Audio = "audio",
        Edition = "edition",
        /// `{edition-Director's Cut}`.
        PlexEdition = "plex_edition",
        Group = "group",
        /// Two digits.
        Season = "season",
        /// No zero before it.
        SeasonShort = "season_short",
        /// Two digits; `05-E06` for a file of several, `05-x06` after an `x`.
        Episode = "episode",
        EpisodeName = "episode_name",
        AirDate = "air_date",
        /// Three digits.
        Absolute = "absolute",
    }
}

text_enum! {
    /// Each name a person sets, as its key under `naming`.
    #[derive(PartialOrd, Ord)]
    pub enum NameKind ("name") {
        FilmFolder = "film_folder",
        FilmFile = "film_file",
        ShowFolder = "show_folder",
        SeasonFolder = "season_folder",
        SpecialsFolder = "specials_folder",
        EpisodeFile = "episode_file",
    }
}

text_enum! {
    /// Why a format is refused.
    pub enum NameFault ("name fault") {
        /// A scan finds a film or show by them.
        NoTitleYear = "no_title_year",
        /// A scan finds an episode by its numbers.
        NoEpisode = "no_episode",
        /// A scan does not read the folder as a season's.
        NoSeason = "no_season",
        /// A value this name does not have, or a brace with no pair.
        Value = "value",
        /// A character a folder or file name cannot hold.
        Character = "character",
    }
}

impl NameKind {
    /// The values it can hold.
    pub fn values(self) -> &'static [NameValue] {
        use NameValue as V;
        match self {
            Self::FilmFolder | Self::ShowFolder => &[V::Title, V::Year, V::Id, V::PlexId],
            Self::SeasonFolder => &[V::Season, V::SeasonShort],
            Self::SpecialsFolder => &[],
            Self::FilmFile => &[
                V::Title,
                V::Year,
                V::Id,
                V::PlexId,
                V::Quality,
                V::Revision,
                V::Hdr,
                V::Codec,
                V::Audio,
                V::Edition,
                V::PlexEdition,
                V::Group,
            ],
            Self::EpisodeFile => &[
                V::Title,
                V::Year,
                V::Id,
                V::PlexId,
                V::Quality,
                V::Revision,
                V::Hdr,
                V::Codec,
                V::Audio,
                V::Group,
                V::Season,
                V::SeasonShort,
                V::Episode,
                V::EpisodeName,
                V::AirDate,
                V::Absolute,
            ],
        }
    }

    /// [`Self::check`] for a [`NameRule`](crate::naming_settings::NameRule): an episode's air date
    /// or absolute number can stand for its season and episode, since another format names the
    /// files they do not fit.
    pub fn check_rule(self, format: &str) -> Result<(), NameFault> {
        let stands = || {
            let parts = parts(format).unwrap_or_default();
            by_air_date(&parts) || by_absolute(&parts)
        };
        match self.check(format) {
            Err(NameFault::NoEpisode) if stands() => Ok(()),
            checked => checked,
        }
    }

    /// Whether `format` gives names a scan reads back. By its shape alone: settings are checked
    /// at each start, so a change to the Parser must never refuse a format saved before.
    pub fn check(self, format: &str) -> Result<(), NameFault> {
        let parts = parts(format).ok_or(NameFault::Value)?;
        let allowed = self.values();
        if (parts.iter()).any(|part| matches!(part, Part::Value(value) if !allowed.contains(value)))
        {
            return Err(NameFault::Value);
        }
        let illegal = |c: char| r#"/\:?*"<>|"#.contains(c) || c.is_control();
        if (parts.iter()).any(|part| matches!(part, Part::Text(text) if text.contains(illegal))) {
            return Err(NameFault::Character);
        }
        match self {
            Self::FilmFolder | Self::ShowFolder => match parts.as_slice() {
                [
                    Part::Value(NameValue::Title),
                    Part::Text(" ("),
                    Part::Value(NameValue::Year),
                    Part::Text(close),
                    ids @ ..,
                ] if close.trim_end() == ")"
                    && (ids.iter()).all(|part| match part {
                        Part::Text(text) => text.trim().is_empty(),
                        Part::Value(value) => matches!(value, NameValue::Id | NameValue::PlexId),
                    }) =>
                {
                    Ok(())
                }
                _ => Err(NameFault::NoTitleYear),
            },
            Self::FilmFile => match parts.as_slice() {
                [
                    Part::Value(NameValue::Title),
                    Part::Text(between),
                    Part::Value(NameValue::Year),
                    after @ ..,
                ] if between.chars().all(|c| " .-_([".contains(c)) && apart(after) => Ok(()),
                _ => Err(NameFault::NoTitleYear),
            },
            Self::EpisodeFile => {
                let numbers = |at: usize| {
                    let before = match at.checked_sub(1).map(|before| &parts[before]) {
                        None => Some(""),
                        Some(Part::Text(text)) => Some(*text),
                        Some(Part::Value(_)) => None,
                    };
                    let (
                        [
                            Part::Value(season),
                            Part::Text(mark),
                            Part::Value(episode),
                            after @ ..,
                        ],
                        Some(before),
                    ) = (&parts[at..], before)
                    else {
                        return false;
                    };
                    let before = if mark.eq_ignore_ascii_case("e") {
                        before.strip_suffix(['S', 's'])
                    } else {
                        (*mark == "x").then_some(before)
                    };
                    matches!(season, NameValue::Season | NameValue::SeasonShort)
                        && *episode == NameValue::Episode
                        && before.is_some_and(|before| {
                            // Alone a name of its own, or parted from what stands before it.
                            (before.is_empty() && at <= 1) || before.ends_with(separates)
                        })
                        && apart(after)
                };
                (0..parts.len())
                    .any(numbers)
                    .then_some(())
                    .ok_or(NameFault::NoEpisode)
            }
            Self::SeasonFolder | Self::SpecialsFolder => {
                let reads = |season: u32| {
                    let name = written(parts.iter().map(|part| match part {
                        Part::Text(text) => Piece::Text(text),
                        Part::Value(value) => Piece::Held(season_text(*value, season)),
                    }));
                    crate::library_scan::season_folder(name.trim()) == Some(season)
                };
                let seasons: &[u32] = if self == Self::SeasonFolder {
                    &[1, 12]
                } else {
                    &[0]
                };
                (seasons.iter().all(|season| reads(*season)))
                    .then_some(())
                    .ok_or(NameFault::NoSeason)
            }
        }
    }
}

/// Whether an episode is found by its air date alone in names of this format.
pub(crate) fn by_air_date(format: &[Part<'_>]) -> bool {
    let date = Part::Value(NameValue::AirDate);
    !format.contains(&Part::Value(NameValue::Episode))
        && (0..format.len()).any(|at| {
            let before = at.checked_sub(1).map(|before| format[before]);
            format[at] == date
                && before.is_none_or(
                    |part| matches!(part, Part::Text(text) if text.ends_with(separates)),
                )
                && apart(&format[at + 1..])
        })
}

/// Whether an episode is found by its absolute number alone in names of this format. The Parser
/// reads a number with no ` - ` before it as a season and an episode.
pub(crate) fn by_absolute(format: &[Part<'_>]) -> bool {
    use NameValue as V;
    let others = [V::Season, V::SeasonShort, V::Episode, V::AirDate];
    !others
        .map(Part::Value)
        .iter()
        .any(|other| format.contains(other))
        && format.windows(2).enumerate().any(|(at, pair)| {
            matches!(pair, [Part::Text(before), Part::Value(V::Absolute)]
                if before.trim_end_matches(['(', '[']).ends_with(" - "))
                && apart(&format[at + 2..])
        })
}

/// Whether what follows a number does not run into it.
fn apart(after: &[Part<'_>]) -> bool {
    match after.first() {
        None => true,
        Some(Part::Text(text)) => text.starts_with(separates),
        Some(Part::Value(_)) => false,
    }
}

fn separates(c: char) -> bool {
    " .-_()[]".contains(c)
}

/// A season as `value` writes it.
pub(crate) fn season_text(value: NameValue, season: u32) -> String {
    match value {
        NameValue::SeasonShort => season.to_string(),
        _ => format!("{season:02}"),
    }
}

/// One part of a format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part<'a> {
    Text(&'a str),
    Value(NameValue),
}

/// The parts of `format`; none where a brace has no pair or holds no known value.
pub(crate) fn parts(format: &str) -> Option<Vec<Part<'_>>> {
    let mut parts = Vec::new();
    let mut rest = format;
    while let Some(at) = rest.find(['{', '}']) {
        let (text, from) = rest.split_at(at);
        if !text.is_empty() {
            parts.push(Part::Text(text));
        }
        let (value, after) = from.strip_prefix('{')?.split_once('}')?;
        parts.push(Part::Value(value.parse().ok()?));
        rest = after;
    }
    if !rest.is_empty() {
        parts.push(Part::Text(rest));
    }
    Some(parts)
}

/// One part of a name being written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece<'a> {
    Text(&'a str),
    Held(String),
    /// A value there is none of.
    Missing,
}

/// The name `pieces` give. A missing value takes the brackets around it along, and the separator
/// before it unless what follows brings none.
pub fn written<'a>(pieces: impl IntoIterator<Item = Piece<'a>>) -> String {
    let mut name = String::new();
    // What stands before here was a value: no text of its own to take back.
    let mut value_end = 0;
    // The separator a value just missed took along.
    let mut taken: Option<String> = None;
    for piece in pieces {
        match piece {
            Piece::Held(text) if !text.is_empty() => {
                name.push_str(&taken.take().unwrap_or_default());
                name.push_str(&text);
                value_end = name.len();
            }
            Piece::Held(_) | Piece::Missing => {
                let separator = take_back(&mut name, value_end);
                taken = Some(taken.unwrap_or_default() + &separator);
            }
            Piece::Text(text) => {
                let mut text = text;
                if let Some(separator) = &mut taken {
                    while let Some(after) = bare_close(&name[value_end..], text) {
                        name.pop();
                        *separator = take_back(&mut name, value_end);
                        text = after;
                    }
                    if name.is_empty() || name.ends_with(['(', '[']) {
                        text = text.trim_start_matches(SEPARATORS);
                    }
                }
                if text.is_empty() {
                    continue;
                }
                let separator = taken.take().unwrap_or_default();
                if !text.starts_with(SEPARATORS) && !text.starts_with([')', ']']) {
                    name.push_str(&separator);
                }
                name.push_str(text);
            }
        }
    }
    name
}

const SEPARATORS: [char; 4] = [' ', '-', '_', '.'];

/// The separator `name` ends in after `value_end`, taken off it.
fn take_back(name: &mut String, value_end: usize) -> String {
    let kept = name[value_end..].trim_end_matches(SEPARATORS).len();
    name.split_off(value_end + kept)
}

/// What follows the bracket in `text` that closes the one `before` ends in.
fn bare_close<'a>(before: &str, text: &'a str) -> Option<&'a str> {
    let close = match before.chars().next_back()? {
        '(' => ')',
        '[' => ']',
        _ => return None,
    };
    text.trim_start_matches(SEPARATORS).strip_prefix(close)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name a scan could not find its film, show, season or episode by.
    #[test]
    fn a_format_a_scan_could_not_read_is_refused() {
        use NameFault as F;
        use NameKind as K;
        for (kind, format, expected) in [
            (K::FilmFolder, "{title} ({year}) {id}", Ok(())),
            (K::FilmFolder, "{title}", Err(F::NoTitleYear)),
            (K::FilmFolder, "{title} ({year}) {quality}", Err(F::Value)),
            (K::ShowFolder, "{title} ({year}) HD", Err(F::NoTitleYear)),
            (K::ShowFolder, "", Err(F::NoTitleYear)),
            (K::FilmFile, "{title} ({year})", Ok(())),
            (K::FilmFile, "{title}.{year}.{quality}", Ok(())),
            (
                K::FilmFile,
                "{title} {quality} ({year})",
                Err(F::NoTitleYear),
            ),
            (K::FilmFile, "{title}{year}", Err(F::NoTitleYear)),
            (K::FilmFile, "{title} {year}{quality}", Err(F::NoTitleYear)),
            (K::FilmFile, "{title} ({year}) {episode}", Err(F::Value)),
            (K::FilmFile, "{title} ({year}", Ok(())),
            (K::FilmFile, "{title} ({year}) {quality", Err(F::Value)),
            (K::FilmFile, "{title} ({year}) quality}", Err(F::Value)),
            (K::FilmFile, "{title} ({year})/{quality}", Err(F::Character)),
            (K::EpisodeFile, "{title} - {season_short}x{episode}", Ok(())),
            (K::EpisodeFile, "s{season}e{episode}", Ok(())),
            (K::EpisodeFile, "{title} - {episode}", Err(F::NoEpisode)),
            (
                K::EpisodeFile,
                "{title} {season} {episode}",
                Err(F::NoEpisode),
            ),
            (
                K::EpisodeFile,
                "{title}S{season}E{episode}",
                Err(F::NoEpisode),
            ),
            (
                K::EpisodeFile,
                "{title} S{season}E{episode}{year}",
                Err(F::NoEpisode),
            ),
            (
                K::EpisodeFile,
                "{title} S{season}E{episode}1",
                Err(F::NoEpisode),
            ),
            (K::SeasonFolder, "Series {season_short}", Ok(())),
            (K::SeasonFolder, "Season", Err(F::NoSeason)),
            (K::SeasonFolder, "Season 1{season_short}", Err(F::NoSeason)),
            (K::SpecialsFolder, "Specials", Ok(())),
            (K::SpecialsFolder, "Extras", Err(F::NoSeason)),
        ] {
            assert_eq!(kind.check(format), expected, "{kind}: {format}");
        }
    }
}

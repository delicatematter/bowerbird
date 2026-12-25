//! Which listed episode a file on disk is when its number is not in the show's episode list.
//! A wrong episode is worse than the Warning, so any doubt reads as none.
//! Why: docs/architecture/metadata.md.

use bowerbird_core::plugin::{EpisodeOrderName, Parser, PartMetadata, TitleMetadata};
use bowerbird_core::{PartNumber, date};
use bowerbird_profiles::name_words;
use bowerbird_profiles::parser::ShowParser;

/// How far apart TMDB and TheTVDB may date one special.
const DATES_APART_DAYS: i64 = 30;

/// The episode of `metadata` that every other list with `at` gives that number, when the files
/// at `paths` do not say otherwise. TheTVDB's other orders need each name to say the episode
/// too: a number past the season's end can also be the second half of a split episode.
pub(crate) fn episode_of<'a>(
    metadata: &'a TitleMetadata,
    at: PartNumber,
    paths: &[String],
) -> Option<&'a PartMetadata> {
    let mut read = (metadata.orders.iter())
        // Names write Absolute numbers bare.
        .filter(|order| order.order != EpisodeOrderName::Absolute)
        .flat_map(|order| &order.episodes)
        .filter(|episode| (episode.season, episode.number) == (at.season, at.number))
        .map(|episode| (metadata.parts.iter()).find(|part| part.tvdb_id == Some(episode.tvdb_id)));
    let special = (metadata.tmdb_parts.iter())
        .find(|part| at.season == 0 && (part.season, part.number) == (Some(0), Some(at.number)));
    let by_tmdb = special.map(|special| same_special(metadata, special));
    let episode = match by_tmdb {
        Some(episode) => episode?,
        None => read.next()??,
    };
    if !read.all(|other| other.is_some_and(|other| std::ptr::eq(other, episode))) {
        return None;
    }
    let names: Vec<Vec<String>> = ([Some(episode), special].into_iter().flatten())
        .filter_map(|part| part.name.as_deref())
        .map(name_words)
        .collect();
    let said = paths.iter().map(|path| {
        let file = path.rsplit('/').next().unwrap_or(path);
        ShowParser.parse_file(file).episode_name
    });
    let mut fits = said.map(|said| match said {
        Some(said) => names.contains(&name_words(&said)),
        None => special.is_some(),
    });
    let named = special.is_some() || only_named(&metadata.parts, episode);
    (named && !paths.is_empty() && fits.all(|fits| fits)).then_some(episode)
}

/// TheTVDB's special that TMDB's `special` is: the only one of its name in each list, aired
/// about the same day. TMDB's ids of TheTVDB's episodes are often of ones TheTVDB deleted.
fn same_special<'a>(
    metadata: &'a TitleMetadata,
    special: &PartMetadata,
) -> Option<&'a PartMetadata> {
    let words = name_words(special.name.as_deref()?);
    let listed = (metadata.parts.iter()).find(|part| {
        part.name
            .as_deref()
            .is_some_and(|name| name_words(name) == words)
    })?;
    let day = |part: &PartMetadata| part.release_dates.air.as_deref().and_then(date::days);
    let near = (day(listed)?).abs_diff(day(special)?) <= DATES_APART_DAYS.unsigned_abs();
    (near
        && listed.season == Some(0)
        && only_named(&metadata.parts, listed)
        && only_named(&metadata.tmdb_parts, special))
    .then_some(listed)
}

/// Whether `part`'s name tells it from every other of `parts`. "Episode 4" says only a number.
fn only_named(parts: &[PartMetadata], part: &PartMetadata) -> bool {
    let words = |part: &PartMetadata| part.name.as_deref().map(name_words).unwrap_or_default();
    let own = words(part);
    let tells = own.iter().any(|word| {
        !matches!(word.as_str(), "episode" | "part" | "chapter" | "special")
            && word.chars().any(|c| !c.is_ascii_digit())
    });
    tells && parts.iter().filter(|other| words(other) == own).count() == 1
}

#[cfg(test)]
mod tests {
    use bowerbird_core::Kind;
    use bowerbird_core::plugin::{EpisodeOrder, OrderedEpisode, ReleaseDates};

    use super::*;

    fn part(season: u32, number: u32, id: u64, name: &str, air: &str) -> PartMetadata {
        PartMetadata {
            season: Some(season),
            number: Some(number),
            name: Some(name.into()),
            release_dates: ReleaseDates {
                air: Some(air.into()),
                ..ReleaseDates::default()
            },
            tvdb_id: Some(id),
            ..PartMetadata::default()
        }
    }

    fn order(order: EpisodeOrderName, episodes: &[(u32, u32, u64)]) -> EpisodeOrder {
        let episodes = (episodes.iter())
            .map(|&(season, number, tvdb_id)| OrderedEpisode {
                season,
                number,
                tvdb_id,
            })
            .collect();
        EpisodeOrder { order, episodes }
    }

    /// Season 1 aired as two episodes and season 2 as one; three specials.
    fn show() -> TitleMetadata {
        TitleMetadata {
            parts: vec![
                part(1, 1, 11, "Low Tide", "2019-01-01"),
                part(1, 2, 12, "Episode 2", "2019-01-08"),
                part(2, 1, 21, "Night Ferry", "2020-01-01"),
                part(0, 5, 5, "The Keeper's Notes", "2019-06-01"),
                part(0, 6, 6, "Outtakes", "2019-07-01"),
                part(0, 7, 7, "Outtakes", "2020-07-01"),
                part(0, 8, 8, "Harbor at War", "2019-08-01"),
            ],
            tmdb_parts: vec![
                part(0, 1, 0, "Keepers Notes", "2019-06-09"),
                part(0, 2, 0, "Outtakes", "2019-07-01"),
                part(0, 3, 0, "Harbor at War", "2021-08-01"),
                part(0, 4, 0, "Deleted Scenes", "2019-06-01"),
                part(0, 9, 0, "Low Tide", "2019-01-01"),
            ],
            orders: vec![
                order(EpisodeOrderName::Dvd, &[(1, 3, 21), (1, 4, 12), (1, 5, 11)]),
                order(EpisodeOrderName::Alternate, &[(1, 5, 21), (0, 4, 6)]),
                order(EpisodeOrderName::Absolute, &[(1, 9, 21)]),
            ],
            ..TitleMetadata::new(Kind::Show, "Harbor Lights", Some(2019))
        }
    }

    #[test]
    fn a_file_with_an_unlisted_number_is_the_one_episode_every_other_list_says() {
        let cases = [
            (
                "TMDB's number alone",
                (0, 1),
                "S00E01.1080p.WEB",
                Some((0, 5)),
            ),
            (
                "TMDB's number and name",
                (0, 1),
                "S00E01.The.Keepers.Notes.1080p",
                Some((0, 5)),
            ),
            (
                "the name says another",
                (0, 1),
                "S00E01.Harbor.at.War.1080p",
                None,
            ),
            ("two of that name", (0, 2), "S00E02.Outtakes.1080p", None),
            (
                "aired years apart",
                (0, 3),
                "S00E03.Harbor.at.War.1080p",
                None,
            ),
            (
                "TheTVDB has no such special",
                (0, 4),
                "S00E04.Outtakes.1080p",
                None,
            ),
            (
                "no special at TheTVDB",
                (0, 9),
                "S00E09.Low.Tide.1080p",
                None,
            ),
            (
                "the DVD number and its name",
                (1, 3),
                "S01E03.Night.Ferry.1080p",
                Some((2, 1)),
            ),
            ("the DVD number alone", (1, 3), "S01E03.1080p.WEB", None),
            (
                "a name that only counts",
                (1, 4),
                "S01E04.Episode.2.1080p",
                None,
            ),
            (
                "two orders disagree",
                (1, 5),
                "S01E05.Night.Ferry.1080p",
                None,
            ),
            (
                "an Absolute number",
                (1, 9),
                "S01E09.Night.Ferry.1080p",
                None,
            ),
            ("in no list", (3, 1), "S03E01.Night.Ferry.1080p", None),
        ];
        let show = show();
        for (case, (season, number), name, expected) in cases {
            let paths = [format!("Harbor Lights/Season/Harbor.Lights.{name}.mkv")];
            let read = episode_of(&show, PartNumber { season, number }, &paths);
            let read = read.and_then(|part| part.season.zip(part.number));
            assert_eq!(read, expected, "{case}");
        }
    }

    #[test]
    fn a_special_another_order_numbers_otherwise_is_none() {
        let mut show = show();
        (show.orders).push(order(EpisodeOrderName::Dvd, &[(0, 1, 6)]));
        let at = PartNumber {
            season: 0,
            number: 1,
        };
        let paths = ["Harbor.Lights.S00E01.1080p.mkv".to_owned()];
        assert!(episode_of(&show, at, &paths).is_none());
    }
}

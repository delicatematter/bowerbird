//! Episodes: each Part of a show is one video file.

use bowerbird_core::FileNumbering;
use bowerbird_core::id::PartId;
use bowerbird_core::plugin::{DownloadFile, Parser};
use bowerbird_core::title::comparable;
use bowerbird_core::{AbsoluteNumbers, Numbering, ParsedRelease, Part, PartNumber, Title};
use bowerbird_profiles::parser::ShowParser;

use crate::film_matcher::{Unmatchable, is_main_video, largest_or_pieces};
use crate::{FileMatch, Overruled};

/// The Parts a file in a show's Library folder holds, from its parsed name. `season` is
/// the season folder it sits in; the name's own season wins. Absolute numbers count only
/// for a show tagged `anime`: elsewhere a bare number is too often something else. They
/// never count in season 0, where they number the specials.
pub(crate) fn identify(
    numbering: Numbering,
    season: Option<u32>,
    parsed: &ParsedRelease,
) -> Result<Vec<FileNumbering>, Unmatchable> {
    let season = parsed.seasons.first().copied().or(season);
    if let (Some(season), false) = (season, parsed.numbers.is_empty()) {
        let numbered = |number| FileNumbering::Numbered(PartNumber { season, number });
        return Ok(parsed.numbers.iter().copied().map(numbered).collect());
    }
    if let Some(date) = &parsed.air_date {
        return Ok(vec![FileNumbering::Aired(date.clone())]);
    }
    let absolute = parsed.matchable_absolutes();
    if numbering == Numbering::Absolute && season != Some(0) && !absolute.is_empty() {
        let absolute = absolute.iter().copied();
        return Ok(absolute.map(FileNumbering::Absolute).collect());
    }
    Err(Unmatchable::NoEpisode)
}

/// The season and numbers each video's name gives: what a season pack's file list says it
/// holds. Samples and extras give none.
pub fn file_numbers(files: &[DownloadFile]) -> Vec<PartNumber> {
    (files.iter())
        .filter(|file| is_main_video(&file.path))
        .flat_map(|file| {
            let name = file.path.file_name().unwrap_or_default().to_string_lossy();
            let parsed = ShowParser.parse_file(&name);
            let season = match parsed.seasons.as_slice() {
                [season] => Some(*season),
                _ => None,
            };
            let numbers = season.map(|season| {
                (parsed.numbers.iter()).map(move |&number| PartNumber { season, number })
            });
            numbers.into_iter().flatten().collect::<Vec<_>>()
        })
        .collect()
}

/// The names of the videos of `files` that give no episode.
pub fn names_no_episode(title: &Title, files: &[DownloadFile]) -> Vec<String> {
    (files.iter())
        .filter(|file| is_main_video(&file.path))
        .map(|file| file.path.file_name().unwrap_or_default().to_string_lossy())
        .filter(|name| identify(title.numbering(), None, &ShowParser.parse_file(name)).is_err())
        .map(String::from)
        .collect()
}

/// Why a matched video is not the wanted episode: its name gives a show and an episode,
/// and names another show or none of `parts`, a Part in `read_as` by its numbers there
/// too. A name giving what its Release gave passes,
/// as Decide already took that name for these Parts; so does a show the Title's name or
/// an alias [`abbreviates`], read whole or past a [`group_prefix`]. A name without both a
/// show and an episode is taken, unless it says it is a special or extras and no Part is one.
/// What a person's pick `overruled` in the Release's name is not asked of the video's either.
pub(crate) fn names_another(
    title: &Title,
    parts: &[&Part],
    release: &str,
    file_name: &str,
    read_as: &[(PartId, PartNumber)],
    overruled: Overruled,
) -> Option<String> {
    let parsed = ShowParser.parse_file(file_name);
    let labels = |all: &[FileNumbering]| all.iter().map(label).collect::<Vec<_>>().join(", ");
    let Ok(named) = identify(title.numbering(), None, &parsed) else {
        let special = (parts.iter().filter_map(|part| part.season))
            .chain(read_as.iter().map(|(_, at)| at.season))
            .any(|season| season == 0);
        let own: Vec<FileNumbering> = (parts.iter())
            .filter_map(|part| numberings(part).into_iter().next())
            .collect();
        let outside = parsed.extras || parsed.seasons == [0];
        // A show may be called `Harbor OVA`: then the word says nothing about the video.
        let titled = || ShowParser.parse(&title.name).seasons == [0];
        return (outside && !overruled.extras && !special && !own.is_empty() && !titled())
            .then(|| format!("names a special or extras, not {}", labels(&own)));
    };
    let shown = parsed.title()?;
    let released = ShowParser.parse(release);
    let own = || std::iter::once(&title.name).chain(&title.aliases);
    let names: Vec<String> = own()
        .chain(&released.titles)
        .map(|name| comparable(name))
        .collect();
    let same_show = parsed
        .titles
        .iter()
        .flat_map(|name| std::iter::once(name.as_str()).chain(group_prefix(name)))
        .map(comparable)
        .any(|found| names.contains(&found) || own().any(|name| abbreviates(name, &found)));
    if !same_show && !overruled.other_title {
        return Some(format!("names the show {shown:?}, not {:?}", title.name));
    }
    let released = identify(title.numbering(), None, &released).unwrap_or_default();
    let read: Vec<FileNumbering> = (read_as.iter())
        .filter(|(id, _)| parts.iter().any(|part| part.id == *id))
        .map(|(_, at)| FileNumbering::Numbered(*at))
        .collect();
    let wanted: Vec<FileNumbering> = (parts.iter().flat_map(|part| numberings(part)))
        .chain(read)
        .collect();
    if named
        .iter()
        .any(|n| released.contains(n) || wanted.contains(n))
    {
        return None;
    }
    // A Part known by another kind of number than the name's cannot be told apart.
    let kind = std::mem::discriminant::<FileNumbering>;
    let comparable: Vec<FileNumbering> = wanted
        .into_iter()
        .filter(|w| named.iter().any(|n| kind(w) == kind(n)))
        .collect();
    (!comparable.is_empty())
        .then(|| format!("names {}, not {}", labels(&named), labels(&comparable)))
}

/// The show in a scene video's name past its group: `grp-shw` gives `shw`. Scene rips
/// name the video inside the archive this way, and the group is not always the Release's.
/// Only a single word before the first `-` is a group; `Loud Meadow-X` is not cut.
/// Not in the parser: `grp-shw` is told from a hyphenated show name only against the Title.
fn group_prefix(shown: &str) -> Option<&str> {
    let (group, show) = shown.split_once('-')?;
    let word = !group.is_empty() && group.chars().all(char::is_alphanumeric);
    (word && !show.is_empty()).then_some(show)
}

/// Every way a file's name may give `part`.
pub(crate) fn numberings(part: &Part) -> Vec<FileNumbering> {
    let numbered = (part.season.zip(part.number))
        .map(|(season, number)| FileNumbering::Numbered(PartNumber { season, number }));
    let aired = part.release_dates.air.clone().map(FileNumbering::Aired);
    let absolute = part.absolute.map(FileNumbering::Absolute);
    [numbered, aired, absolute].into_iter().flatten().collect()
}

fn label(numbering: &FileNumbering) -> String {
    match numbering {
        FileNumbering::Numbered(at) => format!("S{:02}E{:02}", at.season, at.number),
        FileNumbering::Aired(date) => date.clone(),
        FileNumbering::Absolute(absolute) => format!("episode {absolute}"),
    }
}

/// Whether `found` (already [`comparable`]) spells `name` short: the start of each word
/// in order, a word left out allowed, beginning with the first word or the one after a
/// leading article. `tbbt` is The Big Bang Theory, `ncisla` NCIS: Los Angeles, `tou`
/// and `officeus` The Office US; `angeles` is not NCIS: Los Angeles.
fn abbreviates(name: &str, found: &str) -> bool {
    let words: Vec<Vec<char>> = name
        .split(|c: char| !c.is_alphanumeric() && c != '&')
        .map(|word| comparable(word).chars().collect())
        .filter(|word: &Vec<char>| !word.is_empty())
        .collect();
    let found: Vec<char> = found.chars().collect();
    let article = |word: &[char]| matches!(String::from_iter(word).as_str(), "the" | "a" | "an");
    let from = |start: usize| spells(&words[start..], &found, true);
    !found.is_empty() && (from(0) || (words.first().is_some_and(|w| article(w)) && from(1)))
}

/// Whether `found` is the start of each of `words` in turn: at least one letter of the
/// `first` word, any number of each later one.
fn spells(words: &[Vec<char>], found: &[char], first: bool) -> bool {
    if found.is_empty() {
        return !first;
    }
    let Some((word, rest)) = words.split_first() else {
        return false;
    };
    let shared = word.iter().zip(found).take_while(|(a, b)| a == b).count();
    (usize::from(first)..=shared).any(|n| spells(rest, &found[n..], false))
}

/// Gives each Part the [`largest_or_pieces`] of the videos whose names hold its season
/// and number, its air date, or, given `absolutes` (a show tagged `anime`), its Absolute
/// number in a name with no season and number. A lone video for a lone Part is taken
/// whatever its name says: a single-episode download often names only the show.
/// [`names_another`] refuses one whose name says another episode. A Part in `read_as` is
/// held by the video named its numbers there, not by its own.
pub(crate) fn match_files(
    absolutes: Option<&AbsoluteNumbers>,
    parts: &[Part],
    videos: &[&DownloadFile],
    read_as: &[(PartId, PartNumber)],
) -> Vec<FileMatch> {
    if let ([part], [video]) = (parts, videos) {
        return vec![FileMatch {
            path: video.path.clone(),
            part_id: part.id.clone(),
            piece: None,
        }];
    }
    let named: Vec<(&DownloadFile, ParsedRelease)> = videos
        .iter()
        .map(|file| {
            let name = file.path.file_name().unwrap_or_default().to_string_lossy();
            (*file, ShowParser.parse_file(&name))
        })
        .collect();
    let mut matches = Vec::new();
    for part in parts {
        let (season, number) = match read_as.iter().find(|(id, _)| *id == part.id) {
            Some((_, at)) => (Some(at.season), Some(at.number)),
            None => (part.season, part.number),
        };
        let holding = named.iter().filter(|(_, parsed)| {
            let numbered = season.is_some_and(|s| parsed.seasons.contains(&s))
                && number.is_some_and(|n| parsed.numbers.contains(&n));
            let aired = parsed.air_date.is_some() && parsed.air_date == part.release_dates.air;
            let absolute = parsed.numbers.is_empty()
                && absolutes
                    .and_then(|numbers| numbers.of(part.season, part.number))
                    .is_some_and(|n| parsed.matchable_absolutes().contains(&n));
            numbered || aired || absolute
        });
        let holding: Vec<&DownloadFile> = holding.map(|(file, _)| *file).collect();
        matches.extend(largest_or_pieces(part, holding));
    }
    matches
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use bowerbird_core::id::{PartId, TitleId};
    use bowerbird_core::plugin::ReleaseDates;
    use bowerbird_core::{Kind, PartState, Tag, Title};

    use super::*;

    fn part_id(n: i64) -> PartId {
        format!("part_{n:017}").parse().unwrap()
    }

    fn part(id: i64, season: u32, number: u32) -> Part {
        Part {
            id: part_id(id),
            title_id: TitleId::generate(),
            state: PartState::Missing,
            season: Some(season),
            number: Some(number),
            name: None,
            release_dates: ReleaseDates::default(),
            absolute: None,
            tvdb_id: None,
        }
    }

    fn file(path: &str, bytes: u64) -> DownloadFile {
        DownloadFile {
            path: PathBuf::from(path),
            bytes,
        }
    }

    fn title() -> Title {
        Title {
            id: TitleId::generate(),
            ..Title::new(Kind::Show, "Severance", Some(2022))
        }
    }

    fn matched(parts: &[Part], files: &[DownloadFile]) -> Vec<(i64, String)> {
        matched_as(&title(), parts, parts, files)
    }

    fn matched_as(
        title: &Title,
        parts: &[Part],
        all_parts: &[Part],
        files: &[DownloadFile],
    ) -> Vec<(i64, String)> {
        let found = crate::match_files(title, parts, all_parts, files, &[], Overruled::default());
        found
            .into_iter()
            .map(|m| {
                let number = m.part_id.as_str().trim_start_matches("part_").parse();
                (number.unwrap(), m.path.display().to_string())
            })
            .collect()
    }

    #[test]
    fn matches_episodes_by_their_numbers() {
        let lone = [
            file("/dl/x/sample.mkv", 1),
            file("/dl/x/severance.mkv", 100),
        ];
        assert_eq!(
            matched(&[part(1, 1, 1)], &lone),
            [(1, "/dl/x/severance.mkv".to_owned())],
            "one part, one video: whatever its name"
        );
        let two = [
            file("/dl/S01/Severance.S01E01.1080p.mkv", 100),
            file("/dl/S01/Severance.S01E02.1080p.mkv", 90),
        ];
        assert_eq!(
            matched(&[part(2, 1, 2)], &two),
            [(2, "/dl/S01/Severance.S01E02.1080p.mkv".to_owned())]
        );
        assert_eq!(matched(&[part(3, 2, 1)], &two), [], "no file holds S02E01");
        let unmarked = [
            file("/dl/S01/severance.01e01.avi", 100),
            file("/dl/S01/severance.02e02.avi", 90),
        ];
        assert_eq!(
            matched(&[part(1, 1, 1), part(2, 1, 2)], &unmarked),
            [(1, "/dl/S01/severance.01e01.avi".to_owned())],
            "a file of another season is not S01E02"
        );
        let numbers = file_numbers(&unmarked).into_iter();
        assert_eq!(
            numbers.map(|at| (at.season, at.number)).collect::<Vec<_>>(),
            [(1, 1), (2, 2)],
            "a pack's file list"
        );
    }

    /// An episode in numbered pieces comes back as its pieces, for Place to refuse.
    #[test]
    fn an_episode_in_numbered_pieces_comes_back_as_pieces() {
        let pieces = [
            file("/dl/x/Severance.S01E01.part1.avi", 100),
            file("/dl/x/Severance.S01E01.part2.avi", 90),
        ];
        let found = crate::match_files(
            &title(),
            &[part(1, 1, 1)],
            &[part(1, 1, 1)],
            &pieces,
            &[],
            Overruled::default(),
        );
        let numbers: Vec<u32> = found
            .iter()
            .filter_map(|m| m.piece.map(|(_, n)| n))
            .collect();
        assert_eq!(numbers, [1, 2]);
    }

    /// An anime batch names its files by Absolute number, counted across seasons.
    #[test]
    fn a_batch_named_by_absolute_number_fills_each_part() {
        let all_parts: Vec<Part> = (1..=3)
            .map(|n| part(n, 1, n.try_into().unwrap()))
            .chain((1..=3).map(|n| part(n + 3, 2, n.try_into().unwrap())))
            .collect();
        let season_two = &all_parts[3..];
        let batch = [
            file("/dl/b/[Group] Frieren - 04 (1080p) [ABCD1234].mkv", 100),
            file("/dl/b/[Group] Frieren - 05 (1080p) [ABCD1234].mkv", 100),
            file("/dl/b/[Group] Frieren - 06 (1080p) [ABCD1234].mkv", 100),
        ];
        let mut anime = title();
        anime.tags.extend(Tag::new("anime"));
        assert_eq!(
            matched_as(&anime, season_two, &all_parts, &batch),
            [
                (4, batch[0].path.display().to_string()),
                (5, batch[1].path.display().to_string()),
                (6, batch[2].path.display().to_string()),
            ]
        );
        assert_eq!(
            matched_as(&title(), season_two, &all_parts, &batch),
            [],
            "untagged, a bare number is not an episode"
        );
    }

    /// A season in the name beats an Absolute Numbering.
    #[test]
    fn an_anime_season_and_number_fill_that_part() {
        let all_parts: Vec<Part> = (1..=6)
            .map(|n| part(n, 1, n.try_into().unwrap()))
            .chain((1..=6).map(|n| part(n + 6, 2, n.try_into().unwrap())))
            .collect();
        let files = [
            file("/dl/b/[Group] Frieren S2 - 04 (1080p).mkv", 100),
            file("/dl/b/[Group] Frieren S2 - 05 (1080p).mkv", 100),
        ];
        let mut anime = title();
        anime.tags.extend(Tag::new("anime"));
        assert_eq!(
            matched_as(&anime, &all_parts, &all_parts, &files),
            [
                (10, files[0].path.display().to_string()),
                (11, files[1].path.display().to_string()),
            ],
            "S02E04 and S02E05, not the 4th and 5th overall"
        );
    }

    #[test]
    fn absolute_numbers_count_only_for_a_show_tagged_anime() {
        let parsed = ShowParser.parse("[SubsPlease] Frieren - 13 (1080p) [ABCD1234].mkv");
        let mut show = title();
        assert_eq!(
            identify(show.numbering(), None, &parsed),
            Err(Unmatchable::NoEpisode)
        );
        show.tags.extend(Tag::new("anime"));
        assert_eq!(
            identify(show.numbering(), None, &parsed),
            Ok(vec![FileNumbering::Absolute(13)])
        );
    }

    #[test]
    fn names_another_table() {
        let wanted = part(1, 1, 3);
        let aired = Part {
            season: None,
            number: None,
            release_dates: ReleaseDates {
                air: Some("2024-03-05".into()),
                ..ReleaseDates::default()
            },
            ..part(2, 1, 1)
        };
        let release = "Severance.S01E03.1080p.WEB-DL-X";
        let cases: [(&str, &Part, &str, Option<&str>); 13] = [
            ("the episode", &wanted, "Severance.S01E03.1080p.mkv", None),
            ("only the show", &wanted, "severance.mkv", None),
            ("no name at all", &wanted, "a1b2c3.mkv", None),
            ("a double episode", &wanted, "Severance.S01E03E04.mkv", None),
            (
                "another episode",
                &wanted,
                "Severance.S01E04.1080p.mkv",
                Some("names S01E04, not S01E03"),
            ),
            (
                "another episode, its season without the S",
                &wanted,
                "severance.01e04.avi",
                Some("names S01E04, not S01E03"),
            ),
            (
                "another show",
                &wanted,
                "Loud.Meadow.S01E03.mkv",
                Some("names the show \"Loud Meadow\", not \"Severance\""),
            ),
            (
                "the group, then the show short",
                &wanted,
                "kestrel-sev.s01e03.1080p.mkv",
                None,
            ),
            (
                "the group, then the show whole",
                &wanted,
                "kestrel-severance.s01e03.1080p.mkv",
                None,
            ),
            (
                "the group, then another show",
                &wanted,
                "kestrel-loudmeadow.s01e03.1080p.mkv",
                Some("names the show \"kestrel-loudmeadow\", not \"Severance\""),
            ),
            (
                "the group, then another episode",
                &wanted,
                "kestrel-sev.s01e04.1080p.mkv",
                Some("names S01E04, not S01E03"),
            ),
            (
                "two words before the dash are not a group",
                &wanted,
                "Loud Meadow-Severance.S01E03.mkv",
                Some("names the show \"Loud Meadow-Severance\", not \"Severance\""),
            ),
            (
                "numbers for a part known by air date",
                &aired,
                "Severance.S01E04.mkv",
                None,
            ),
        ];
        for (name, part, file_name, want) in cases {
            let got = names_another(
                &title(),
                &[part],
                release,
                file_name,
                &[],
                Overruled::default(),
            );
            assert_eq!(got.as_deref(), want, "{name}");
        }
        assert_eq!(
            names_another(
                &title(),
                &[&wanted],
                "Severance.S01E04.1080p",
                "Severance.S01E04.mkv",
                &[],
                Overruled::default()
            ),
            None,
            "Decide took the release's name for the part"
        );
        let long = Title {
            name: "The Big Bang Theory".into(),
            ..title()
        };
        assert_eq!(
            names_another(
                &long,
                &[&wanted],
                release,
                "tbbt.s01e03.mkv",
                &[],
                Overruled::default()
            ),
            None,
            "the show abbreviated"
        );
    }

    /// A lone video fills a lone Part whatever its name, but not one that says it is an OVA.
    #[test]
    fn an_ova_is_not_a_numbered_episode() {
        let mut anime = title();
        anime.tags.extend(Tag::new("anime"));
        let titled = Title {
            name: "Severance OVA".into(),
            ..anime.clone()
        };
        let (episode, special) = (part(1, 1, 1), part(2, 0, 4));
        let as_special = [(
            part_id(1),
            PartNumber {
                season: 0,
                number: 4,
            },
        )];
        let none: [(PartId, PartNumber); 0] = [];
        let cases = [
            (
                "numbered",
                &anime,
                &episode,
                "[Grp] Severance - 01 - OVA.mkv",
                &none[..],
                true,
            ),
            (
                "not numbered",
                &anime,
                &episode,
                "[Grp] Severance OVA.mkv",
                &none[..],
                true,
            ),
            (
                "of a season",
                &anime,
                &episode,
                "[Grp] Severance S1 OVA - 01.mkv",
                &none[..],
                true,
            ),
            (
                "an untagged show",
                &title(),
                &episode,
                "Severance OAD.mkv",
                &none[..],
                true,
            ),
            (
                "for a special",
                &anime,
                &special,
                "[Grp] Severance - 01 - OVA.mkv",
                &none[..],
                false,
            ),
            (
                "read as a special",
                &anime,
                &episode,
                "[Grp] Severance OVA.mkv",
                &as_special[..],
                false,
            ),
            (
                "the show's own name",
                &titled,
                &episode,
                "[Grp] Severance OVA.mkv",
                &none[..],
                false,
            ),
            (
                "the episode",
                &anime,
                &episode,
                "[Grp] Severance - 01.mkv",
                &none[..],
                false,
            ),
        ];
        for (name, title, part, file_name, read_as, refused) in cases {
            let release = "Severance.S01E01.1080p.WEB-DL-X";
            let got = names_another(
                title,
                &[part],
                release,
                file_name,
                read_as,
                Overruled::default(),
            );
            assert_eq!(got.is_some(), refused, "{name}: {got:?}");
        }

        let batch = [
            file("/dl/b/[Grp] Severance - 01 - OVA.mkv", 200),
            file("/dl/b/[Grp] Severance - 02.mkv", 100),
        ];
        let parts = [part(1, 1, 1), part(2, 1, 2)];
        assert_eq!(
            matched_as(&anime, &parts, &parts, &batch),
            [(2, batch[1].path.display().to_string())],
            "a pack's OVA fills no episode"
        );
    }

    /// One file in a season pack names the show short.
    #[test]
    fn a_pack_with_one_abbreviated_name_is_placed() {
        let show = Title {
            name: "Quiet Harbor: Night Shift".into(),
            ..title()
        };
        let parts: Vec<Part> = (1..=3).map(|n| part(n, 1, n.try_into().unwrap())).collect();
        let release = "Quiet.Harbor.Night.Shift.S01.1080p.WEB-DL-X";
        let refusals = |second: &str| {
            let files = [
                file("/dl/p/Quiet.Harbor.Night.Shift.S01E01.1080p.mkv", 100),
                file(&format!("/dl/p/{second}"), 100),
                file("/dl/p/Quiet.Harbor.Night.Shift.S01E03.1080p.mkv", 100),
            ];
            let matches =
                crate::match_files(&show, &parts, &parts, &files, &[], Overruled::default());
            assert_eq!(matches.len(), 3, "{second}");
            matches
                .iter()
                .filter_map(|m| {
                    let part = parts.iter().find(|p| p.id == m.part_id)?;
                    let name = m.path.file_name()?.to_string_lossy();
                    crate::names_another(&show, &[part], release, &name, &[], Overruled::default())
                })
                .collect::<Vec<_>>()
        };
        for short in [
            "qh.ns.s01e02.mkv",
            "qhns.s01e02.mkv",
            "quiet.harbor.s01e02.mkv",
        ] {
            assert_eq!(refusals(short), Vec::<String>::new(), "{short}");
        }
        assert_eq!(
            refusals("Loud.Meadow.S01E02.mkv"),
            ["names the show \"Loud Meadow\", not \"Quiet Harbor: Night Shift\""],
            "another show in the pack still refuses it"
        );
    }

    #[test]
    fn abbreviations() {
        let cases = [
            ("NCIS: Los Angeles", "ncisla", true),
            ("The Office US", "tou", true),
            ("The Office US", "officeus", true),
            ("Law & Order", "lao", true),
            ("Severance", "sev", true),
            ("NCIS: Los Angeles", "angeles", false),
            ("NCIS: Los Angeles", "ncislax", false),
            ("Severance", "loudmeadow", false),
            ("Severance", "", false),
        ];
        for (name, found, want) in cases {
            assert_eq!(abbreviates(name, found), want, "{name} as {found}");
        }
    }
}

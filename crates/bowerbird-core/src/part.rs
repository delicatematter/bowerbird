use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::date;
use crate::id::{PartId, TitleId};
use crate::plugin::{PartMetadata, ReleaseDates};
use crate::text_enum;
use crate::want::PartNumber;

text_enum! {
    pub enum PartState ("part state") {
        Unreleased = "unreleased",
        Missing = "missing",
        Searching = "searching",
        Downloading = "downloading",
        Processing = "processing",
        Available = "available",
        NeedsHelp = "needs_help",
        Skipped = "skipped",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Part {
    pub id: PartId,
    pub title_id: TitleId,
    pub state: PartState,
    /// Shows numbered by season; `None` for a film, and for a show Part a scan adopted by
    /// air date or Absolute number before any match.
    pub season: Option<u32>,
    pub number: Option<u32>,
    /// An episode's name from the metadata source.
    pub name: Option<String>,
    pub release_dates: ReleaseDates,
    /// The episode's number across seasons as the metadata source gives it (TheTVDB);
    /// absent where the source gives none, and the count stands in.
    pub absolute: Option<u32>,
    /// TheTVDB's id of the episode, as of the last match or refresh; absent where the
    /// source gives none. Episode orders name episodes by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tvdb_id: Option<u64>,
}

impl Part {
    /// Where it sits in a show; `None` for a film or a Part not numbered by season.
    pub fn part_number(&self) -> Option<PartNumber> {
        Some(PartNumber {
            season: self.season?,
            number: self.number?,
        })
    }
}

/// What [`out_day`] reads of a Part, stored or only listed by the metadata source.
#[derive(Debug, Clone, Copy)]
pub struct Dated<'a> {
    pub season: Option<u32>,
    pub number: Option<u32>,
    pub dates: &'a ReleaseDates,
}

impl<'a> From<&'a Part> for Dated<'a> {
    fn from(part: &'a Part) -> Self {
        Self {
            season: part.season,
            number: part.number,
            dates: &part.release_dates,
        }
    }
}

impl<'a> From<&'a PartMetadata> for Dated<'a> {
    fn from(part: &'a PartMetadata) -> Self {
        Self {
            season: part.season,
            number: part.number,
            dates: &part.release_dates,
        }
    }
}

/// The first day `part` is out: by its own dates ([`ReleaseDates::out_day`]), or, an
/// episode with none, with the first later episode of its season in `listed` (#1789). It
/// aired before that one; the source only lacks its date. Not a special: season 0 is not
/// numbered in airing order. `film_year` is [`ReleaseDates::film_year`] of its Title.
pub fn out_day<'a, D: Into<Dated<'a>>>(
    part: impl Into<Dated<'a>>,
    listed: impl IntoIterator<Item = D>,
    film_year: Option<u16>,
) -> Option<i64> {
    let part = part.into();
    if let Some(day) = part.dates.out_day(film_year) {
        return Some(day);
    }
    let (Some(season @ 1..), Some(number)) = (part.season, part.number) else {
        return None;
    };
    (listed.into_iter().map(Into::into))
        .filter(|later| later.season == Some(season) && later.number > Some(number))
        // Only episodes reach here, so no film year.
        .filter_map(|later| later.dates.out_day(None))
        .min()
}

/// Whether a Part is out on `today`, so Releases of it exist: its stored state says so
/// (any but `unreleased` and `skipped`), or [`out_day`] does. `state` is `None` for a
/// Part not stored.
pub fn is_out<'a, D: Into<Dated<'a>>>(
    part: impl Into<Dated<'a>>,
    listed: impl IntoIterator<Item = D>,
    film_year: Option<u16>,
    state: Option<PartState>,
    today: &str,
) -> bool {
    let out_by_then = || {
        out_day(part, listed, film_year)
            .zip(date::days(today))
            .is_some_and(|(out, today)| out <= today)
    };
    !matches!(
        state,
        None | Some(PartState::Unreleased | PartState::Skipped)
    ) || out_by_then()
}

/// A show's Absolute numbers. The source's own when any Part carries one; else counted
/// from `(season, number)`, where specials, and a Part lacking a season or number, have
/// none. Never a mix: a count beside source numbers would collide with them.
/// Sorted by Absolute number, not by Part number, for `part_number`'s binary search.
#[derive(Debug, Clone, Default)]
pub struct AbsoluteNumbers(Vec<(u32, PartNumber)>);

impl AbsoluteNumbers {
    pub fn from_parts(parts: &[Part]) -> Self {
        Self::new(parts.iter().map(|p| (p.season, p.number, p.absolute)))
    }

    pub fn from_metadata(parts: &[PartMetadata]) -> Self {
        Self::new(parts.iter().map(|p| (p.season, p.number, p.absolute)))
    }

    fn new(parts: impl Iterator<Item = (Option<u32>, Option<u32>, Option<u32>)> + Clone) -> Self {
        let mut numbers: Vec<(u32, PartNumber)> = if parts.clone().any(|(.., a)| a.is_some()) {
            parts
                .filter_map(|(season, number, absolute)| {
                    let at = PartNumber {
                        season: season?,
                        number: number?,
                    };
                    Some((absolute?, at))
                })
                .collect()
        } else {
            let mut counted: Vec<PartNumber> = parts
                .filter_map(|(season, number, _)| counted(season, number))
                .collect();
            counted.sort_unstable();
            counted.dedup();
            (1..).zip(counted).collect()
        };
        numbers.sort_unstable();
        numbers.dedup_by(|(absolute, at), (kept, first)| {
            let duplicate = absolute == kept;
            if duplicate {
                tracing::debug!(absolute = *absolute, ?first, dropped = ?at, "two Parts share an Absolute number");
            }
            duplicate
        });
        Self(numbers)
    }

    pub fn of(&self, season: Option<u32>, number: Option<u32>) -> Option<u32> {
        let at = PartNumber {
            season: season?,
            number: number?,
        };
        self.0
            .iter()
            .find(|(_, p)| *p == at)
            .map(|(absolute, _)| *absolute)
    }

    /// The Part number holding `absolute`.
    pub fn part_number(&self, absolute: u32) -> Option<PartNumber> {
        let index = self.0.binary_search_by_key(&absolute, |(a, _)| *a).ok()?;
        self.0.get(index).map(|(_, at)| *at)
    }
}

fn counted(season: Option<u32>, number: Option<u32>) -> Option<PartNumber> {
    let (season, number) = season.filter(|&s| s > 0).zip(number)?;
    Some(PartNumber { season, number })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_numbers_count_across_seasons_without_specials() {
        let numbers = AbsoluteNumbers::from_parts(&[
            part(Some(2), Some(1), None),
            part(Some(0), Some(1), None),
            part(Some(1), Some(2), None),
            part(Some(1), Some(1), None),
            part(None, Some(7), None),
        ]);
        assert_eq!(numbers.of(Some(1), Some(1)), Some(1));
        assert_eq!(numbers.of(Some(2), Some(1)), Some(3));
        assert_eq!(numbers.of(Some(0), Some(1)), None);
        assert_eq!(numbers.of(None, Some(7)), None);
        assert_eq!(
            numbers.part_number(3),
            Some(PartNumber {
                season: 2,
                number: 1
            })
        );
        assert_eq!(numbers.part_number(0), None);
        assert_eq!(numbers.part_number(4), None);
    }

    #[test]
    fn a_source_number_wins_over_the_count() {
        // The source counts a special in season 1, so season 2 starts at 4, not 3.
        let numbers = AbsoluteNumbers::from_parts(&[
            part(Some(1), Some(1), Some(1)),
            part(Some(1), Some(2), Some(2)),
            part(Some(0), Some(1), Some(3)),
            part(Some(2), Some(1), Some(4)),
            part(Some(2), Some(2), None),
        ]);
        assert_eq!(numbers.of(Some(2), Some(1)), Some(4), "not the counted 3");
        assert_eq!(numbers.of(Some(0), Some(1)), Some(3));
        assert_eq!(numbers.of(Some(2), Some(2)), None, "never counted beside");
        assert_eq!(
            numbers.part_number(4),
            Some(PartNumber {
                season: 2,
                number: 1
            })
        );
        assert_eq!(numbers.part_number(5), None);
    }

    const TODAY: &str = "2026-05-10";

    fn aired(air: Option<&str>) -> ReleaseDates {
        ReleaseDates {
            air: air.map(str::to_owned),
            ..ReleaseDates::default()
        }
    }

    #[test]
    fn a_stored_part_is_out_whatever_its_dates_unless_unreleased_or_skipped() {
        use PartState::{
            Available, Downloading, Missing, NeedsHelp, Processing, Searching, Skipped, Unreleased,
        };
        for dates in [aired(None), aired(Some(TODAY)), aired(Some("2099-01-01"))] {
            for state in [
                Available,
                Downloading,
                Processing,
                Missing,
                Searching,
                NeedsHelp,
            ] {
                assert!(
                    is_out(film(&dates), none(), None, Some(state), TODAY),
                    "{state:?}"
                );
            }
            for state in [None, Some(Unreleased), Some(Skipped)] {
                assert!(
                    !is_out(film(&dates), none(), None, state, TODAY),
                    "{state:?}"
                );
            }
        }
    }

    #[test]
    fn otherwise_its_dates_decide() {
        let yesterday = aired(Some("2026-05-09"));
        assert!(is_out(film(&yesterday), none(), None, None, TODAY));
        let skipped = Some(PartState::Skipped);
        assert!(is_out(film(&yesterday), none(), None, skipped, TODAY));
        let tonight = aired(Some(TODAY));
        assert!(
            !is_out(film(&tonight), none(), None, None, TODAY),
            "out tomorrow"
        );
    }

    fn released(cinema: Option<&str>, digital: Option<&str>) -> ReleaseDates {
        ReleaseDates {
            cinema: cinema.map(str::to_owned),
            digital: digital.map(str::to_owned),
            ..ReleaseDates::default()
        }
    }

    /// 6.1 (#2516). Mutation: the 90-day wait put back: it is not out.
    #[test]
    fn a_film_whose_only_date_is_a_cinema_date_of_yesterday_is_out() {
        let yesterday = released(Some("2026-05-09"), None);
        assert!(is_out(film(&yesterday), none(), None, None, TODAY));
        let today = released(Some(TODAY), None);
        assert!(is_out(film(&today), none(), None, None, TODAY), "today");
    }

    /// 6.1 (#2516). Mutation: the cinema day read a day early: it is out.
    #[test]
    fn a_film_whose_cinema_date_is_tomorrow_is_not_out() {
        let tomorrow = released(Some("2026-05-11"), None);
        assert!(!is_out(film(&tomorrow), none(), None, None, TODAY));
    }

    /// 6.1 (#2516). Mutation: the cinema date read before the others: it is not out.
    #[test]
    fn a_digital_date_earlier_than_the_cinema_date_decides() {
        let streamed_first = released(Some("2026-06-01"), Some("2026-05-09"));
        assert!(is_out(film(&streamed_first), none(), None, None, TODAY));
    }

    #[test]
    fn a_special_follows_the_same_rule() {
        let mut special = part(Some(0), Some(1), None);
        special.state = PartState::Skipped;
        special.release_dates = aired(Some("2026-05-09"));
        let out = |special: &Part| is_out(special, none(), None, Some(special.state), TODAY);
        assert!(out(&special));
        special.release_dates = aired(None);
        assert!(!out(&special));
        special.state = PartState::Available;
        assert!(out(&special));
    }

    /// 6.10.
    #[test]
    fn an_undated_episode_is_out_with_the_first_later_one_of_its_season() {
        let (yesterday, tonight, undated) = (
            aired(Some("2026-05-09")),
            aired(Some(TODAY)),
            ReleaseDates::default(),
        );
        let episode = |season, number, dates| Dated {
            season: Some(season),
            number: Some(number),
            dates,
        };
        let season = [
            episode(1, 1, &yesterday),
            episode(1, 2, &undated),
            episode(1, 3, &yesterday),
            episode(1, 4, &undated),
            episode(1, 5, &tonight),
            episode(1, 6, &undated),
            episode(0, 1, &yesterday),
        ];
        let out = |at: Dated| is_out(at, season, None, None, TODAY);
        assert!(out(season[1]), "before an aired one");
        assert!(!out(season[3]), "before one airing tonight");
        assert_eq!(
            out_day(season[3], season, None),
            out_day(season[4], season, None)
        );
        assert!(!out(season[5]), "after the last");
        assert!(!out(episode(0, 0, &undated)), "a special");
        assert!(!out(episode(2, 1, &undated)), "another season");
    }

    fn film(dates: &ReleaseDates) -> Dated<'_> {
        Dated {
            season: None,
            number: None,
            dates,
        }
    }

    fn none<'a>() -> [Dated<'a>; 0] {
        []
    }

    fn part(season: Option<u32>, number: Option<u32>, absolute: Option<u32>) -> Part {
        Part {
            id: PartId::generate(),
            title_id: TitleId::generate(),
            state: PartState::Missing,
            season,
            number,
            name: None,
            release_dates: ReleaseDates::default(),
            absolute,
            tvdb_id: None,
        }
    }
}

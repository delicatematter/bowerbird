use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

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
    /// The episode's number across seasons as the metadata source gives it (Skyhook);
    /// absent where the source gives none, and the count stands in.
    pub absolute: Option<u32>,
    /// TheTVDB's id of the episode, as of the last match or refresh; absent where the
    /// source gives none. Episode orders name episodes by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tvdb_id: Option<u64>,
}

impl Part {
    /// See [`is_out`].
    pub fn is_out(&self, today: &str) -> bool {
        is_out(&self.release_dates, Some(self.state), today)
    }
}

/// Whether a Part is out on `today`, so Releases of it exist: its stored state says so
/// (any but `unreleased` and `skipped`), or its dates do. `state` is `None` for a Part
/// not stored.
pub fn is_out(dates: &ReleaseDates, state: Option<PartState>, today: &str) -> bool {
    !matches!(
        state,
        None | Some(PartState::Unreleased | PartState::Skipped)
    ) || dates.is_out(today)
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
                assert!(is_out(&dates, Some(state), TODAY), "{state:?} {dates:?}");
            }
            for state in [None, Some(Unreleased), Some(Skipped)] {
                assert!(!is_out(&dates, state, TODAY), "{state:?} {dates:?}");
            }
        }
    }

    #[test]
    fn otherwise_its_dates_decide() {
        let yesterday = aired(Some("2026-05-09"));
        assert!(is_out(&yesterday, None, TODAY));
        assert!(is_out(&yesterday, Some(PartState::Skipped), TODAY));
        assert!(!is_out(&aired(Some(TODAY)), None, TODAY), "out tomorrow");
    }

    #[test]
    fn a_special_follows_the_same_rule() {
        let mut special = part(Some(0), Some(1), None);
        special.state = PartState::Skipped;
        special.release_dates = aired(Some("2026-05-09"));
        assert!(special.is_out(TODAY));
        special.release_dates = aired(None);
        assert!(!special.is_out(TODAY));
        special.state = PartState::Available;
        assert!(special.is_out(TODAY));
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

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::{PartId, TitleId};
use crate::plugin::ReleaseDates;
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
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub release_dates: ReleaseDates,
}

/// A show's Absolute numbers, from its Parts' `(season, number)`. Specials, and a Part
/// lacking a season or number, have none.
#[derive(Debug, Clone, Default)]
pub struct AbsoluteNumbers(Vec<PartNumber>);

impl AbsoluteNumbers {
    pub fn new(parts: impl IntoIterator<Item = (Option<u32>, Option<u32>)>) -> Self {
        let mut numbers: Vec<_> = parts.into_iter().filter_map(counted).collect();
        numbers.sort_unstable();
        numbers.dedup();
        Self(numbers)
    }

    pub fn of(&self, season: Option<u32>, number: Option<u32>) -> Option<u32> {
        let at = counted((season, number))?;
        let before = self.0.partition_point(|p| *p < at);
        u32::try_from(before + 1).ok()
    }

    /// The Part number holding `absolute`; none for 0.
    pub fn part_number(&self, absolute: u32) -> Option<PartNumber> {
        let index = usize::try_from(absolute.checked_sub(1)?).ok()?;
        self.0.get(index).copied()
    }
}

fn counted((season, number): (Option<u32>, Option<u32>)) -> Option<PartNumber> {
    let (season, number) = season.filter(|&s| s > 0).zip(number)?;
    Some(PartNumber { season, number })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_numbers_count_across_seasons_without_specials() {
        let numbers = AbsoluteNumbers::new([
            (Some(2), Some(1)),
            (Some(0), Some(1)),
            (Some(1), Some(2)),
            (Some(1), Some(1)),
            (None, Some(7)),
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
}

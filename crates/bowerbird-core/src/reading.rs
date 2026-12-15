//! A Release's season and number read in each of the show's Episode orders (#1733): the
//! aired reading stands unless evidence rules it out. Why: docs/architecture/choosing.md.

use std::collections::HashMap;

use crate::date;
use crate::id::PartId;
use crate::parsed_release::ParsedRelease;
use crate::part::Part;
use crate::plugin::{EpisodeOrder, EpisodeOrderName};
use crate::title::comparable;
use crate::want::PartNumber;

/// An air date is a day, with no hour and no zone.
const SLACK_DAYS: i64 = 1;
/// A WEB single or a streaming drop is out within days of airing.
const FRESH_DAYS: i64 = 3;
/// Fresh overrules the aired reading only when that episode is long out: a late copy of last
/// week's episode is no sign of another numbering.
const AIRED_LONG_AGO_DAYS: i64 = 30;

/// One order's answer to "which episode is SaEb".
#[derive(Debug, Clone, Copy)]
pub enum Reading<'a> {
    Part(&'a Part),
    /// An episode of an order that no Part is: in no aired season.
    Orphan {
        order: EpisodeOrderName,
        season: u32,
        number: u32,
        tvdb_id: u64,
    },
}

impl<'a> Reading<'a> {
    fn same(&self, other: &Reading<'_>) -> bool {
        match (self, other) {
            (Self::Part(a), Reading::Part(b)) => a.id == b.id,
            (Self::Orphan { tvdb_id: a, .. }, Reading::Orphan { tvdb_id: b, .. }) => a == b,
            _ => false,
        }
    }

    pub fn part(&self) -> Option<&'a Part> {
        match self {
            Self::Part(part) => Some(part),
            Self::Orphan { .. } => None,
        }
    }
}

/// What a season and number read as.
#[derive(Debug, Clone)]
pub enum Read<'a> {
    /// The aired reading, as with no orders.
    Aired,
    /// Another reading's Part.
    Other(&'a Part),
    /// Readings differ and the evidence settles none.
    Unsure(Vec<Reading<'a>>),
    /// Only episodes in no aired season.
    NoPart,
}

/// What a name's numbers read as, number by number.
#[derive(Debug, Clone)]
pub enum Named<'a> {
    /// A Part per number; empty when no reading has one.
    Parts(Vec<&'a Part>),
    /// The readings of every number the evidence left unsettled.
    Unsure(Vec<Reading<'a>>),
    NoPart,
}

/// What a Release says besides its numbers.
#[derive(Debug, Clone, Copy, Default)]
pub struct Evidence<'n> {
    /// Days since 1970 of its publish time.
    pub published: Option<i64>,
    /// The words after its episode tag.
    pub episode_name: Option<&'n str>,
}

impl<'n> Evidence<'n> {
    pub fn of(parsed: &'n ParsedRelease, published_at: Option<&str>) -> Self {
        Self {
            published: published_at.and_then(date::days),
            episode_name: parsed.episode_name.as_deref(),
        }
    }
}

/// A show's other Episode orders by the numbers they give, joined to its Parts.
#[derive(Debug, Default)]
pub struct Orders<'a> {
    by_number: HashMap<(u32, u32), Vec<Reading<'a>>>,
    /// Each Part's numbers in each order, in the orders' stored order.
    by_part: HashMap<&'a PartId, Vec<(EpisodeOrderName, u32, u32)>>,
}

impl<'a> Orders<'a> {
    /// `absolute` is left out: names write absolute numbers bare. An order none of whose
    /// episodes is a Part counts for nothing, as after a fill from a source without ids.
    pub fn new(orders: &[EpisodeOrder], parts: &'a [Part]) -> Self {
        if orders.is_empty() {
            return Self::default();
        }
        let by_id: HashMap<u64, &'a Part> = (parts.iter())
            .filter_map(|part| Some((part.tvdb_id?, part)))
            .collect();
        let mut by_number: HashMap<(u32, u32), Vec<Reading<'a>>> = HashMap::new();
        let mut by_part: HashMap<&'a PartId, Vec<(EpisodeOrderName, u32, u32)>> = HashMap::new();
        let counted = (orders.iter())
            .filter(|order| order.order != EpisodeOrderName::Absolute)
            .filter(|order| (order.episodes.iter()).any(|e| by_id.contains_key(&e.tvdb_id)));
        for order in counted {
            for episode in &order.episodes {
                let reading = by_id.get(&episode.tvdb_id).map_or(
                    Reading::Orphan {
                        order: order.order,
                        season: episode.season,
                        number: episode.number,
                        tvdb_id: episode.tvdb_id,
                    },
                    |part| Reading::Part(part),
                );
                if let Reading::Part(part) = reading {
                    let numbers = (order.order, episode.season, episode.number);
                    by_part.entry(&part.id).or_default().push(numbers);
                }
                let readings = by_number
                    .entry((episode.season, episode.number))
                    .or_default();
                if !readings.iter().any(|known| known.same(&reading)) {
                    readings.push(reading);
                }
            }
        }
        Self { by_number, by_part }
    }

    /// `part`'s season and number in each other order that has it, by order.
    pub fn numbers_of(&self, part: &PartId) -> &[(EpisodeOrderName, u32, u32)] {
        self.by_part.get(part).map_or(&[], Vec::as_slice)
    }

    /// `None` for a name that is not one season and its episode numbers: a pack, an air
    /// date or an Absolute number reads as it always did. `settle` holds a pick's Parts, or
    /// the Parts of the Job a Release was taken for: a number read as none of them is read
    /// as the one of its readings among them, if exactly one is.
    pub fn read_numbers(
        &self,
        parts: &'a [Part],
        parsed: &ParsedRelease,
        evidence: Evidence<'_>,
        settle: &[PartId],
    ) -> Option<Vec<(PartNumber, Read<'a>)>> {
        let [season] = parsed.seasons.as_slice() else {
            return None;
        };
        if parsed.numbers.is_empty() || self.by_number.is_empty() {
            return None;
        }
        let reads = (parsed.numbers.iter()).map(|&number| {
            let read = self.read(parts, *season, number, evidence);
            let aired = aired(parts, *season, number);
            let read = settled(&read, aired, self.others(*season, number), settle).unwrap_or(read);
            let at = PartNumber {
                season: *season,
                number,
            };
            (at, read)
        });
        Some(reads.collect())
    }

    /// [`Self::read_numbers`] for the whole name.
    pub fn read_name(
        &self,
        parts: &'a [Part],
        parsed: &ParsedRelease,
        evidence: Evidence<'_>,
        settle: &[PartId],
    ) -> Option<Named<'a>> {
        let reads = self.read_numbers(parts, parsed, evidence, settle)?;
        let mut named = Vec::new();
        let mut unsure: Vec<Reading<'a>> = Vec::new();
        let mut no_part = true;
        for (at, read) in reads {
            match read {
                Read::Aired => {
                    no_part = false;
                    named.extend(aired(parts, at.season, at.number));
                }
                Read::Other(part) => {
                    no_part = false;
                    named.push(part);
                }
                Read::Unsure(readings) => {
                    no_part = false;
                    unsure.extend(readings);
                }
                Read::NoPart => {}
            }
        }
        // One number's Other can be another number's Aired.
        let mut seen: Vec<&PartId> = Vec::new();
        named.retain(|part: &&'a Part| {
            let first = !seen.contains(&&part.id);
            seen.push(&part.id);
            first
        });
        Some(if no_part {
            Named::NoPart
        } else if unsure.is_empty() {
            Named::Parts(named)
        } else {
            Named::Unsure(unsure)
        })
    }

    fn others(&self, season: u32, number: u32) -> &[Reading<'a>] {
        self.by_number
            .get(&(season, number))
            .map_or(&[], Vec::as_slice)
    }

    /// The rule: the aired reading stands unless evidence rules it out; with no aired
    /// episode, a Lone reading is taken unless it is a special.
    fn read(
        &self,
        parts: &'a [Part],
        season: u32,
        number: u32,
        evidence: Evidence<'_>,
    ) -> Read<'a> {
        let aired = aired(parts, season, number);
        let others: Vec<Reading<'a>> = (self.others(season, number).iter())
            .filter(|reading| !aired.is_some_and(|a| reading.same(&Reading::Part(a))))
            .copied()
            .collect();
        if others.is_empty() {
            return Read::Aired;
        }
        let published = evidence.published;
        let fresh: Vec<&'a Part> = (others.iter())
            .filter_map(Reading::part)
            .filter(|part| {
                published
                    .zip(air_day(part))
                    .is_some_and(|(published, aired)| {
                        (aired - SLACK_DAYS..=aired + FRESH_DAYS).contains(&published)
                    })
            })
            .collect();
        let named = evidence.episode_name.map(comparable);
        let titled = |candidates: &[Reading<'a>]| -> Option<&'a Part> {
            let named = named.as_deref().filter(|named| !named.is_empty())?;
            let mut matching = (candidates.iter())
                .filter_map(Reading::part)
                .filter(|part| part.name.as_deref().map(comparable).as_deref() == Some(named));
            let part = matching.next()?;
            matching.next().is_none().then_some(part)
        };
        let Some(aired) = aired else {
            // Lone: the aired order lacks the numbers.
            if others.iter().all(|reading| reading.part().is_none()) {
                return Read::NoPart;
            }
            let fresh = match fresh.as_slice() {
                [part] => Some(*part),
                _ => None,
            };
            return match agreed([titled(&others), fresh]) {
                Some(Some(part)) => Read::Other(part),
                Some(None) => match others.as_slice() {
                    [Reading::Part(part)] if part.season != Some(0) => Read::Other(part),
                    _ => Read::Unsure(others),
                },
                None => Read::Unsure(others),
            };
        };
        let aired_day = air_day(aired);
        let ruled_out = published
            .zip(aired_day)
            .is_some_and(|(published, aired)| published + SLACK_DAYS < aired);
        let by_time = ruled_out
            .then(|| {
                let aired_by_then: Vec<&'a Part> = (others.iter())
                    .filter_map(Reading::part)
                    .filter(|part| {
                        published
                            .zip(air_day(part))
                            .is_some_and(|(published, aired)| aired <= published + SLACK_DAYS)
                    })
                    .collect();
                match aired_by_then.as_slice() {
                    [part] => Some(*part),
                    _ => None,
                }
            })
            .flatten();
        let long_out = published
            .zip(aired_day)
            .is_some_and(|(published, aired)| aired + AIRED_LONG_AGO_DAYS < published);
        let fresh = match fresh.as_slice() {
            [part] if long_out => Some(*part),
            _ => None,
        };
        let all = [&[Reading::Part(aired)][..], &others].concat();
        match agreed([by_time, fresh, titled(&all)]) {
            Some(Some(part)) if part.id != aired.id => Read::Other(part),
            Some(_) if !ruled_out => Read::Aired,
            // Ruled out with no other reading aired by then (an early leak or a wrong air
            // date is most likely the aired one), or the evidence points two ways.
            _ => Read::Unsure(all),
        }
    }
}

fn aired(parts: &[Part], season: u32, number: u32) -> Option<&Part> {
    (parts.iter()).find(|part| part.season == Some(season) && part.number == Some(number))
}

fn air_day(part: &Part) -> Option<i64> {
    part.release_dates.air.as_deref().and_then(date::days)
}

/// What every piece of evidence that points somewhere points at: `Some(None)` when none
/// points, `None` when two point at different Parts.
fn agreed<'a, const N: usize>(picks: [Option<&'a Part>; N]) -> Option<Option<&'a Part>> {
    let mut picked: Option<&'a Part> = None;
    for pick in picks.into_iter().flatten() {
        match picked {
            Some(known) if known.id != pick.id => return None,
            _ => picked = Some(pick),
        }
    }
    Some(picked)
}

fn settled<'a>(
    read: &Read<'a>,
    aired: Option<&'a Part>,
    others: &[Reading<'a>],
    settle: &[PartId],
) -> Option<Read<'a>> {
    if settle.is_empty() {
        return None;
    }
    let read_part = match read {
        Read::Aired => aired,
        Read::Other(part) => Some(*part),
        Read::Unsure(_) | Read::NoPart => None,
    };
    if read_part.is_some_and(|part| settle.contains(&part.id)) {
        return None;
    }
    let mut among = (aired.into_iter())
        .chain(others.iter().filter_map(Reading::part))
        .filter(|part| settle.contains(&part.id));
    let part = among.next()?;
    if among.any(|other| other.id != part.id) {
        return None;
    }
    Some(if aired.is_some_and(|aired| aired.id == part.id) {
        Read::Aired
    } else {
        Read::Other(part)
    })
}

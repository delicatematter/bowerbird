//! A Release's season and number read in each of the show's Episode orders (#1733): the
//! aired reading stands unless evidence rules it out. Why: docs/architecture/choosing.md.

use std::collections::HashMap;

use crate::date;
use crate::id::PartId;
use crate::parsed_release::ParsedRelease;
use crate::part::{self, Part};
use crate::plugin::{EpisodeOrder, EpisodeOrderName, ShowStatus};
use crate::title::comparable;
use crate::want::{PartNumber, season_closed};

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
    /// A season pack: its aired seasons' Parts, and those each other order's seasons of the
    /// same numbers hold, one list per order. Its file list settles which it is (#1743).
    Pack {
        aired: Vec<&'a Part>,
        other: Vec<Vec<&'a Part>>,
    },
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
    /// Each order on its own, in the orders' stored order.
    by_order: Vec<(EpisodeOrderName, OneOrder<'a>)>,
}

/// One order's episode by its season and number.
type OneOrder<'a> = HashMap<(u32, u32), Reading<'a>>;

/// One order's reading of a season pack's file list: `None` is the aired order.
#[derive(Debug, Clone)]
pub struct PackReading<'a> {
    order: Option<EpisodeOrderName>,
    /// Each file's numbers with the episode they are in this order.
    pub episodes: Vec<(PartNumber, Reading<'a>)>,
}

impl<'a> PackReading<'a> {
    fn parts(&self) -> impl Iterator<Item = &'a Part> + '_ {
        self.episodes
            .iter()
            .filter_map(|(_, reading)| reading.part())
    }

    fn same(&self, other: &PackReading<'_>) -> bool {
        self.episodes.len() == other.episodes.len()
            && (self.episodes.iter().zip(&other.episodes)).all(|((_, a), (_, b))| a.same(b))
    }

    /// A Part of season 0 under a number of another season.
    fn places_a_special(&self) -> bool {
        (self.episodes.iter()).any(|(at, reading)| {
            at.season != 0 && reading.part().is_some_and(|part| part.season == Some(0))
        })
    }
}

/// What a season pack's file list reads as (#1734).
#[derive(Debug, Clone)]
pub enum PackRead<'a> {
    /// By its aired numbers, as with no orders.
    Aired,
    /// Another order's: each Part with the numbers its file carries.
    Other(Vec<(&'a Part, PartNumber)>),
    /// The readings that stand; none when no order has every file.
    Unsure(Vec<PackReading<'a>>),
    /// Only episodes in no aired season.
    NoPart,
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
        let mut by_order = Vec::new();
        let counted = (orders.iter())
            .filter(|order| order.order != EpisodeOrderName::Absolute)
            .filter(|order| (order.episodes.iter()).any(|e| by_id.contains_key(&e.tvdb_id)));
        for order in counted {
            let mut own = HashMap::new();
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
                own.insert((episode.season, episode.number), reading);
                let readings = by_number
                    .entry((episode.season, episode.number))
                    .or_default();
                if !readings.iter().any(|known| known.same(&reading)) {
                    readings.push(reading);
                }
            }
            by_order.push((order.order, own));
        }
        Self {
            by_number,
            by_order,
        }
    }

    /// A season pack's file list read by the rule in BEHAVIORS 4.32 to 4.39. `today` is a
    /// `date::days` day; `settle` holds a pick's Parts, or the Job's at Place.
    pub fn read_pack(
        &self,
        parts: &'a [Part],
        seasons: &[u32],
        files: &[PartNumber],
        status: Option<ShowStatus>,
        today: i64,
        settle: &[PartId],
    ) -> PackRead<'a> {
        if self.by_order.is_empty() {
            return PackRead::Aired;
        }
        let mut numbers: Vec<(u32, u32)> = (files.iter())
            .filter(|at| seasons.contains(&at.season))
            .map(|at| (at.season, at.number))
            .filter(|&(season, number)| {
                aired(parts, season, number).is_some()
                    || self.by_number.contains_key(&(season, number))
            })
            .collect();
        numbers.sort_unstable();
        numbers.dedup();
        if numbers.is_empty() {
            return PackRead::Aired;
        }
        let at = |(season, number): (u32, u32)| PartNumber { season, number };
        let aired_reading: Option<PackReading<'a>> = (numbers.iter())
            .map(|&n| Some((at(n), Reading::Part(aired(parts, n.0, n.1)?))))
            .collect::<Option<Vec<_>>>()
            .map(|episodes| PackReading {
                order: None,
                episodes,
            });
        let fitting = (self.by_order.iter()).filter_map(|(order, own)| {
            let episodes = (numbers.iter())
                .map(|&n| Some((at(n), *own.get(&n)?)))
                .collect::<Option<Vec<_>>>()?;
            Some((
                own,
                PackReading {
                    order: Some(*order),
                    episodes,
                },
            ))
        });
        let mut readings: Vec<PackReading<'a>> = Vec::new();
        match aired_reading {
            Some(aired_reading) => {
                let whole = |own: &OneOrder<'a>| {
                    let mut held: Vec<(u32, u32)> = (own.keys())
                        .filter(|(season, _)| numbers.iter().any(|n| n.0 == *season))
                        .copied()
                        .collect();
                    held.sort_unstable();
                    held == numbers
                };
                let others: Vec<PackReading<'a>> = fitting
                    .filter(|(own, reading)| whole(own) && !reading.same(&aired_reading))
                    .map(|(_, reading)| reading)
                    .collect();
                if others.is_empty() || !part_of_finished(parts, &numbers, status, today) {
                    return PackRead::Aired;
                }
                readings.push(aired_reading);
                for reading in others {
                    if !readings.iter().any(|known| known.same(&reading)) {
                        readings.push(reading);
                    }
                }
            }
            None => {
                for (_, reading) in fitting {
                    if !readings.iter().any(|known| known.same(&reading)) {
                        readings.push(reading);
                    }
                }
            }
        }
        let holds = |all: bool| {
            let held = |reading: &&PackReading<'a>| {
                let held = (reading.parts())
                    .filter(|part| settle.contains(&part.id))
                    .count();
                held > 0 && (!all || held == settle.len())
            };
            match readings.iter().filter(held).collect::<Vec<_>>().as_slice() {
                [one] => Some(*one),
                _ => None,
            }
        };
        let chosen = match (holds(true).or_else(|| holds(false)), readings.as_slice()) {
            (Some(one), _) => one,
            (None, [one]) if !one.places_a_special() => one,
            _ => return PackRead::Unsure(readings),
        };
        if chosen.order.is_none() {
            return PackRead::Aired;
        }
        let read: Vec<(&'a Part, PartNumber)> = (chosen.episodes.iter())
            .filter_map(|(at, reading)| Some((reading.part()?, *at)))
            .collect();
        if read.is_empty() {
            PackRead::NoPart
        } else {
            PackRead::Other(read)
        }
    }

    /// `part`'s season and number in each other order that has it, by order.
    pub fn numbers_of(&self, part: &PartId) -> Vec<(EpisodeOrderName, u32, u32)> {
        let mut numbers = Vec::new();
        for (order, own) in &self.by_order {
            let mut found: Vec<(u32, u32)> = (own.iter())
                .filter(|(_, reading)| reading.part().is_some_and(|p| &p.id == part))
                .map(|(&at, _)| at)
                .collect();
            found.sort_unstable();
            numbers.extend(
                found
                    .into_iter()
                    .map(|(season, number)| (*order, season, number)),
            );
        }
        numbers
    }

    /// The Parts each other order puts in `seasons`, one list per order that has any, in the
    /// orders' stored order.
    pub fn season_parts(&self, seasons: &[u32]) -> Vec<Vec<&'a Part>> {
        let mut found = Vec::new();
        for (_, own) in &self.by_order {
            let mut in_seasons: Vec<(&(u32, u32), &'a Part)> = (own.iter())
                .filter(|((season, _), _)| seasons.contains(season))
                .filter_map(|(at, reading)| Some((at, reading.part()?)))
                .collect();
            in_seasons.sort_unstable_by_key(|(at, _)| **at);
            let mut parts: Vec<&'a Part> = Vec::new();
            for (_, part) in in_seasons {
                if !parts.iter().any(|known| known.id == part.id) {
                    parts.push(part);
                }
            }
            if !parts.is_empty() {
                found.push(parts);
            }
        }
        found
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

/// Whether the files are only part of their aired seasons, and each of those is Closed with
/// every episode out by `today` (a `date::days` day) per [`part::out_day`]. The source may
/// not list a running season's later episodes yet.
fn part_of_finished(
    parts: &[Part],
    numbers: &[(u32, u32)],
    status: Option<ShowStatus>,
    today: i64,
) -> bool {
    let mut seasons: Vec<u32> = numbers.iter().map(|n| n.0).collect();
    seasons.dedup();
    let of = |season: u32| (parts.iter()).filter(move |part| part.season == Some(season));
    let files_in = |season: u32| numbers.iter().filter(|n| n.0 == season).count();
    let partial = (seasons.iter()).any(|&s| of(s).count() > files_in(s));
    let finished = |season: u32| {
        season_closed(season, status, parts)
            // Seasons are a show's, so no film year.
            && of(season)
                .all(|part| part::out_day(part, parts, None).is_some_and(|out| out <= today))
    };
    partial && seasons.iter().all(|&s| finished(s))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::TitleId;
    use crate::part::PartState;
    use crate::plugin::{OrderedEpisode, ReleaseDates};

    fn part(number: u32) -> Part {
        Part {
            id: format!("part_{number:017}").parse().unwrap(),
            title_id: TitleId::generate(),
            state: PartState::Missing,
            season: Some(1),
            number: Some(number),
            name: None,
            release_dates: ReleaseDates {
                air: Some("2024-02-05".to_owned()),
                ..ReleaseDates::default()
            },
            absolute: None,
            tvdb_id: Some(500 + u64::from(number)),
        }
    }

    /// A bonus video numbered past every order, the aired one included, is no sign of any
    /// order: a disc order that swaps two episodes reads the pack by its aired numbers.
    ///
    /// Mutation: the filter on numbers no order has removed: the pack reads Unsure.
    #[test]
    fn a_file_no_order_numbers_says_nothing() {
        let parts: Vec<Part> = (1..=6).map(part).collect();
        let swapped = |n: u32| match n {
            3 => 4,
            4 => 3,
            n => n,
        };
        let dvd = EpisodeOrder {
            order: EpisodeOrderName::Dvd,
            episodes: (1..=6)
                .map(|n| OrderedEpisode {
                    tvdb_id: 500 + u64::from(n),
                    season: 1,
                    number: swapped(n),
                })
                .collect(),
        };
        let orders = Orders::new(std::slice::from_ref(&dvd), &parts);
        let files: Vec<PartNumber> = (1..=6)
            .chain([99])
            .map(|number| PartNumber { season: 1, number })
            .collect();
        let ended = Some(ShowStatus::Ended);
        let read = orders.read_pack(&parts, &[1], &files, ended, 30_000, &[]);
        assert!(matches!(read, PackRead::Aired), "{read:?}");
    }
}

//! When the worker matches a Want or searches a Part on its own. Pure: every function
//! takes the clock as Unix seconds.

use std::collections::{HashMap, HashSet};

use bowerbird_core::date;
use bowerbird_core::id::{PartId, TitleId};
use bowerbird_core::plugin::{ReleaseDates, ShowStatus};
use bowerbird_core::title::{METADATA_LIMIT, METADATA_REFRESH_AGE};
use bowerbird_core::{Frequency, Kind, Numbering, Part, PartState, Title, part};
use serde::{Deserialize, Serialize};

use crate::job::JobState;

/// The wait before matching a Title again: `first` after up to one failed try, doubling
/// with each one after, up to `max`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Backoff {
    pub first: i64,
    pub max: i64,
}

impl Backoff {
    pub fn wait(self, fruitless: u32) -> i64 {
        let doublings = fruitless.saturating_sub(1).min(62);
        let doubled = 1_i64.checked_shl(doublings).unwrap_or(i64::MAX);
        self.first
            .saturating_mul(doubled)
            .min(self.max)
            .max(self.first)
    }
}

/// One of a Part's Jobs, as pacing reads it; Unix seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PastJob {
    pub state: JobState,
    pub updated_at: i64,
}

/// When a Part was last searched, from its Jobs newest first. A canceled Job never
/// searched to the end, so it does not count: a Part back in its Scope is searched again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Searched {
    Never,
    Running,
    At(i64),
}

impl Searched {
    pub fn of(jobs: &[PastJob]) -> Self {
        match jobs.iter().find(|job| job.state != JobState::Canceled) {
            None => Self::Never,
            Some(job) if job.state == JobState::Running => Self::Running,
            Some(job) => Self::At(job.updated_at),
        }
    }
}

/// When the worker searches a missing Part outside the backlog search: at once if never searched (a
/// new Want, or a Part just out) or `asked` into its Want's Scope since its last search, and
/// when last searched before the last `missing_search` run started at `since`. Release
/// dates play no part: nobody knows when a Release appears.
pub(crate) fn search_due_at(searched: Searched, asked: bool, since: Option<i64>) -> Option<i64> {
    match searched {
        Searched::Running => None,
        Searched::Never => Some(0),
        Searched::At(_) if asked => Some(0),
        Searched::At(at) => since.filter(|since| at < *since),
    }
}

/// The Trackers a search asks. One whose Feed is off is not monitored: only what a person, an
/// agent or a new Want asks for reaches it (BEHAVIORS.md 3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asks {
    Every,
    /// Those whose Feed is on.
    Followed,
}

/// When the `missing_search` runs started, Unix seconds.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct MissingRuns {
    pub last: Option<i64>,
    /// The last one a person or the first Tracker started.
    pub asked: Option<i64>,
}

/// What says when Parts are due, and whom their searches ask.
pub(crate) struct SearchClock<'a> {
    pub history: HashMap<PartId, Vec<PastJob>>,
    /// [`bowerbird_wants::want::asked`].
    pub asked: &'a HashSet<PartId>,
    pub runs: MissingRuns,
}

impl SearchClock<'_> {
    pub fn searched(&self, id: &PartId) -> Searched {
        Searched::of(self.history.get(id).map_or(&[][..], Vec::as_slice))
    }

    /// [`search_due_at`], for a missing Part.
    pub fn due_at(&self, id: &PartId) -> Option<i64> {
        search_due_at(self.searched(id), self.asked.contains(id), self.runs.last)
    }

    /// Whom the worker's next search for the Part asks: every Tracker for a missing Part's first
    /// search, and for one an ask still waits on.
    pub fn asks(&self, part: &Part) -> Asks {
        let id = &part.id;
        let owed = part.state == PartState::Missing
            && search_due_at(self.searched(id), self.asked.contains(id), self.runs.asked).is_some();
        if owed { Asks::Every } else { Asks::Followed }
    }
}

/// A Part in its search group, and when it was searched: what [`BacklogSearch::starts`] queues.
pub(crate) type GroupedPart<G> = (G, PartId, Searched);

/// What the backlog search takes next: Parts last searched `min_interval` ago or longer, or before
/// `gap_opened_at` while catching up after a gap; never searched first, then oldest searched.
pub(crate) fn backlog_queue<T>(
    now: i64,
    items: impl IntoIterator<Item = (T, Searched)>,
    min_interval: i64,
    gap_opened_at: Option<i64>,
) -> Vec<T> {
    let mut queue: Vec<(i64, T)> = items
        .into_iter()
        .filter_map(|(item, searched)| {
            let (order, due) = backlog_due(searched, now, min_interval, gap_opened_at)?;
            (due <= now).then_some((order, item))
        })
        .collect();
    queue.sort_by_key(|(order, _)| *order);
    queue.into_iter().map(|(_, item)| item).collect()
}

/// A Part's place in the backlog search's queue and when it is due there, `now` at the
/// earliest; None while a search runs.
fn backlog_due(
    searched: Searched,
    now: i64,
    min_interval: i64,
    gap_opened_at: Option<i64>,
) -> Option<(i64, i64)> {
    match searched {
        Searched::Never => Some((i64::MIN, now)),
        Searched::Running => None,
        Searched::At(at) if gap_opened_at.is_some_and(|opened| at < opened) => Some((at, now)),
        Searched::At(at) => Some((at, at.saturating_add(min_interval).max(now))),
    }
}

/// The backlog search's clock: when it last searched. The spacing is read at each check, so a gap's
/// faster rate and a saved `schedules.search_every` both count from that search. Idle time
/// is not saved up. Stored whole (`backlog_search::write`), so a restart repeats no search (#1784).
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BacklogSearch {
    #[serde(with = "date::stored_option")]
    last: Option<i64>,
    /// The Parts each season search asked for, and when.
    after_season: Vec<SeasonLeftover>,
    /// When it last took a Part of `after_season` alone. Absent in a row an older build stored.
    #[serde(default, with = "date::stored_option")]
    last_alone: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SeasonLeftover {
    part_id: PartId,
    #[serde(with = "date::stored")]
    at: i64,
}

impl BacklogSearch {
    /// Remembers that one search at `now` asked for the season of `parts`. A search for
    /// one Part is no season search, so it is not remembered.
    pub fn searched_season(&mut self, now: i64, parts: &[PartId]) {
        if parts.len() < 2 {
            return;
        }
        self.after_season
            .retain(|left| !parts.contains(&left.part_id));
        self.after_season
            .extend(parts.iter().map(|id| SeasonLeftover {
                part_id: id.clone(),
                at: now,
            }));
    }

    /// The first Part a season search left wanting, which the backlog search takes alone before
    /// its queue. `searched` is None for a Part that no longer wants anything. Forgets
    /// those, and those asked for `min_interval` ago or more: by then the queue asks for
    /// their season again. `usual` is given only while hurrying after a gap: these searches
    /// then keep the usual spacing, after their season search and after each other, so the
    /// hurried turns go to what a feed may have missed (#3115).
    pub fn next_alone(
        &mut self,
        now: i64,
        (min_interval, usual): (i64, Option<i64>),
        searched: impl Fn(&PartId) -> Option<Searched>,
    ) -> Option<PartId> {
        self.after_season.retain(|left| {
            left.at.saturating_add(min_interval) > now && searched(&left.part_id).is_some()
        });
        let waited = |since: i64| usual.is_none_or(|usual| now >= since.saturating_add(usual));
        if !self
            .last_alone
            .is_none_or(|last| last > now || waited(last))
        {
            return None;
        }
        let at = (self.after_season.iter()).position(|left| {
            waited(left.at) && searched(&left.part_id).is_some_and(|s| s != Searched::Running)
        })?;
        self.last_alone = Some(now);
        Some(self.after_season.remove(at).part_id)
    }

    /// A stored `last` ahead of `now` (a wall clock set back) is ready, not waited out.
    pub fn ready(&self, now: i64, spacing: i64) -> bool {
        self.last
            .is_none_or(|last| last > now || now >= last.saturating_add(spacing))
    }

    /// Whether one search may start at `now`.
    pub fn take(&mut self, now: i64, spacing: i64) -> bool {
        let ready = self.ready(now, spacing);
        if ready {
            self.last = Some(now);
        }
        ready
    }

    /// When the backlog search starts each group's first search from `now`, if nothing else
    /// changes: the Parts [`BacklogSearch::next_alone`] holds first, then [`backlog_queue`]'s order, one search
    /// per `spacing`, a group's Parts due by then in one search. `parts` gives each Part its
    /// group, as [`search_groups`] would join it; `last` are queued after all of them. `usual`
    /// as for [`BacklogSearch::next_alone`].
    pub fn starts<G: Clone + Eq + std::hash::Hash>(
        &self,
        now: i64,
        (spacing, usual): (i64, Option<i64>),
        min_interval: i64,
        gap_opened_at: Option<i64>,
        (parts, last): (&[GroupedPart<G>], &[GroupedPart<G>]),
    ) -> HashMap<G, i64> {
        let mut starts: HashMap<G, i64> = HashMap::new();
        let mut slot = match self.last {
            Some(last) if last <= now => last.saturating_add(spacing).max(now),
            _ => now,
        };
        let mut alone_slot = match (usual, self.last_alone) {
            (Some(usual), Some(last)) if last <= now => last.saturating_add(usual).max(slot),
            _ => slot,
        };
        for left in &self.after_season {
            let searched = (parts.iter().chain(last)).find(|(_, id, _)| *id == left.part_id);
            let Some((group, _, searched)) = searched else {
                continue;
            };
            if left.at.saturating_add(min_interval) <= now || *searched == Searched::Running {
                continue;
            }
            match usual {
                Some(usual) => {
                    let at = alone_slot.max(left.at.saturating_add(usual));
                    starts.entry(group.clone()).or_insert(at);
                    alone_slot = at.saturating_add(usual);
                }
                None => {
                    starts.entry(group.clone()).or_insert(slot);
                    slot = slot.saturating_add(spacing);
                }
            }
        }
        let tiers =
            (parts.iter().map(|part| (false, part))).chain(last.iter().map(|part| (true, part)));
        let mut queue: Vec<((bool, i64), i64, &G)> = tiers
            .filter_map(|(last, (group, _, searched))| {
                let (order, due) = backlog_due(*searched, now, min_interval, gap_opened_at)?;
                Some(((last, order), due, group))
            })
            .collect();
        queue.sort_by_key(|(at, _, _)| *at);
        // Each group's dues in queue order, and how many of them a search took.
        let mut dues: HashMap<&G, (Vec<i64>, usize)> = HashMap::new();
        for (_, due, group) in &queue {
            dues.entry(*group).or_default().0.push(*due);
        }
        for (_, due, group) in &queue {
            let Some((group_dues, taken)) = dues.get_mut(group) else {
                continue;
            };
            if group_dues.get(*taken).is_none_or(|first| first != due) {
                continue;
            }
            let at = slot.max(*due);
            starts.entry((*group).clone()).or_insert(at);
            *taken += group_dues[*taken..]
                .iter()
                .take_while(|d| **d <= at)
                .count();
            slot = at.saturating_add(spacing);
        }
        starts
    }
}

/// When a pending Want is due for another match, after `attempts` in a row.
pub(crate) fn match_due_at(attempted_at: i64, attempts: u32, backoff: Backoff) -> i64 {
    attempted_at.saturating_add(backoff.wait(attempts))
}

/// The least time between two `title_refresh` lookups of a show with something to come.
pub(crate) const TO_COME_REST: i64 = 7 * DAY;

/// The least time between two `title_refresh` lookups of a film not out yet: a digital
/// date can appear any day (#2500). A whole day, not nothing, so a run started by hand the
/// day of a lookup does not look it up again. A daily run started just before the day is
/// up still catches it: the run's rounds pick it up minutes later, so not 23 hours.
pub(crate) const FILM_TO_COME_REST: i64 = DAY;

/// How many days ahead an episode's air date makes its show's lookup daily.
const AIRING_SOON_DAYS: i64 = 7;

/// The least time between two `title_refresh` lookups of `title` and its stored `parts`,
/// by release date (#2245). `None` once the Title is out: only its age refreshes it
/// ([`AgedRefresh`]). A show with an episode airing within [`AIRING_SOON_DAYS`] rests nothing.
/// A film not out rests [`FILM_TO_COME_REST`].
pub(crate) fn refresh_rest(title: &Title, parts: &[Part], now: i64) -> Option<i64> {
    let today = now.div_euclid(DAY);
    let today_iso = date::date(today);
    let film_year = ReleaseDates::film_year(title.kind, title.year);
    let every_part_out = !parts.is_empty()
        && (parts.iter()).all(|p| part::is_out(p, parts, film_year, Some(p.state), &today_iso));
    let film = title.kind == Kind::Film;
    if every_part_out && (film || title.status == Some(ShowStatus::Ended)) {
        return None;
    }
    if film {
        return Some(FILM_TO_COME_REST);
    }
    let airing_soon = (parts.iter())
        .filter_map(|p| p.release_dates.air.as_deref().and_then(date::days))
        .any(|air| (today..=today + AIRING_SOON_DAYS).contains(&air));
    Some(if airing_soon { 0 } else { TO_COME_REST })
}

/// When a Title is due for a refresh, given the start of the last `title_refresh` run: if
/// it was last looked up or filled (`last_at`) before then and at least `rest` before
/// `now`, or never.
pub(crate) fn refresh_due_at(last_at: Option<i64>, rest: i64, since: i64, now: i64) -> Option<i64> {
    let Some(at) = last_at else {
        return Some(since);
    };
    (at < since && at.saturating_add(rest) <= now).then_some(since)
}

const DAY: i64 = 86_400;

/// What refreshes by age are spread over: a whole library aging on one day is refreshed
/// within it, so before the limit.
const AGE_SPREAD: i64 = METADATA_LIMIT - METADATA_REFRESH_AGE;

/// The wait before a Title whose refresh by age failed is tried again.
const AGE_BACKOFF: Backoff = Backoff {
    first: DAY,
    max: 7 * DAY,
};

/// Refreshes by age (#2140): one Title at a time, [`AGE_SPREAD`] over the count of filled
/// Titles apart, oldest first. 1,000 Titles is at most one each 43 minutes, 33 a day. Kept in memory: a restart owes no wait, so its first refresh is at once.
#[derive(Debug, Default)]
pub(crate) struct AgedRefresh {
    next: i64,
    /// Failed tries in a row and the last one's time, by Title.
    failed: HashMap<TitleId, (u32, i64)>,
}

impl AgedRefresh {
    /// The Title to refresh by age at `now`, given every filled Title and when it was last
    /// filled, Unix seconds; `None` before the spacing has passed.
    pub fn due(&mut self, now: i64, filled: &[(Title, i64)]) -> Option<Title> {
        self.failed
            .retain(|id, _| filled.iter().any(|(title, _)| title.id == *id));
        if now < self.next {
            return None;
        }
        let count = i64::try_from(filled.len()).unwrap_or(i64::MAX).max(1);
        let (title, _) = (filled.iter())
            .filter(|(title, at)| {
                let retry = (self.failed.get(&title.id)).map_or(i64::MIN, |&(fails, tried)| {
                    tried.saturating_add(AGE_BACKOFF.wait(fails))
                });
                at.saturating_add(METADATA_REFRESH_AGE) <= now && retry <= now
            })
            .min_by_key(|(_, at)| *at)?;
        self.next = now.saturating_add(AGE_SPREAD / count);
        Some(title.clone())
    }

    /// The refresh of `id` at `now` ended, `refreshed` or not.
    pub fn tried(&mut self, id: &TitleId, now: i64, refreshed: bool) {
        if refreshed {
            self.failed.remove(id);
        } else {
            let fails = self.failed.get(id).map_or(0, |(fails, _)| *fails);
            self.failed
                .insert(id.clone(), (fails.saturating_add(1), now));
        }
    }
}

/// Whether stored metadata filled at `at` is past [`METADATA_LIMIT`] at `now`.
pub(crate) fn expired(at: i64, now: i64) -> bool {
    at.saturating_add(METADATA_LIMIT) < now
}

/// The due items, most overdue first.
pub(crate) fn due<T>(now: i64, items: impl IntoIterator<Item = (T, Option<i64>)>) -> Vec<T> {
    let mut due: Vec<(i64, T)> = items
        .into_iter()
        .filter_map(|(item, at)| at.filter(|at| *at <= now).map(|at| (at, item)))
        .collect();
    due.sort_by_key(|(at, _)| *at);
    due.into_iter().map(|(_, item)| item).collect()
}

/// The Parts each Job searches for, in the order of `due`, a Title's Parts due now. A
/// season's due Parts in one state, missing or held and wanting better, are one Job when
/// there is more than one, so Search asks for the season and a pack can fill or better
/// them; any other Part is a Job of its own. Never specials, and never a show numbered by
/// air date, whose releases name the day.
pub(crate) fn search_groups(
    numbering: Numbering,
    parts: &[Part],
    due: &[PartId],
) -> Vec<Vec<PartId>> {
    let packs = numbering != Numbering::AirDate;
    let mut groups: Vec<Vec<PartId>> = Vec::new();
    for id in due {
        if groups.iter().any(|group| group.contains(id)) {
            continue;
        }
        let part = parts.iter().find(|part| part.id == *id);
        let season = part
            .and_then(|part| part.season.map(|season| (season, part.state)))
            .filter(|(season, _)| packs && *season > 0);
        let of_season: Option<Vec<PartId>> = season.and_then(|(season, state)| {
            let alike: Vec<PartId> = parts
                .iter()
                .filter(|p| p.season == Some(season) && p.state == state && due.contains(&p.id))
                .map(|p| p.id.clone())
                .collect();
            (alike.len() > 1).then_some(alike)
        });
        groups.push(of_season.unwrap_or_else(|| vec![id.clone()]));
    }
    groups
}

/// Spreads starts out: never more than `per_tick` at once, and then nothing until
/// `spacing` has passed for each, so hundreds of due Parts never burst at an Indexer.
#[derive(Debug)]
pub(crate) struct Pacer {
    spacing: i64,
    per_tick: usize,
    next: i64,
}

impl Pacer {
    pub fn new(spacing: i64, per_tick: usize) -> Self {
        Self {
            spacing: spacing.max(1),
            per_tick: per_tick.max(1),
            next: 0,
        }
    }

    /// Whether anything may start at `now`; cheap, so the worker asks before reading.
    pub fn ready(&self, now: i64) -> bool {
        now >= self.next
    }

    /// How many of `due` may start at `now`. Idle time is not saved up for a burst later.
    pub fn take(&mut self, now: i64, due: usize) -> usize {
        if !self.ready(now) || due == 0 {
            return 0;
        }
        let taken = due.min(self.per_tick);
        let spaced = self
            .spacing
            .saturating_mul(i64::try_from(taken).unwrap_or(i64::MAX));
        self.next = now.saturating_add(spaced);
        taken
    }

    /// When each item starts, given when each is due, ascending: as [`Pacer::take`] would
    /// hand them out from `now` if it paced nothing else.
    pub fn starts(&self, now: i64, due: &[i64]) -> Vec<i64> {
        let mut next = self.next.max(now);
        let mut starts = Vec::with_capacity(due.len());
        while let Some(&first) = due.get(starts.len()) {
            let at = next.max(first);
            let batch = (due[starts.len()..].iter())
                .take(self.per_tick)
                .take_while(|due| **due <= at)
                .count();
            starts.extend(std::iter::repeat_n(at, batch));
            let spaced = self
                .spacing
                .saturating_mul(i64::try_from(batch).unwrap_or(i64::MAX));
            next = at.saturating_add(spaced);
        }
        starts
    }
}

/// Calls to a service, refilled at `calls` up to `burst`: a token bucket. Spending may
/// overdraw it, since a call's cost is known only after it (a show's seasons); the debt is
/// waited out before the next.
#[derive(Debug)]
pub(crate) struct CallBudget {
    /// Calls gained per `per` seconds; a count of 0 reads as 1, as the HTTP rate limiter
    /// reads it.
    count: i64,
    /// The unit: a call is `per` of them, so a second refills exactly `count`.
    per: i64,
    burst: i64,
    available: i64,
    /// Unix seconds of the last refill; `None` until first asked, so it starts full.
    at: Option<i64>,
}

impl CallBudget {
    pub fn new(calls: Frequency, burst: u32) -> Self {
        let mut budget = Self {
            count: 1,
            per: 1,
            burst: i64::from(burst.max(1)),
            available: 0,
            at: None,
        };
        budget.set_calls(calls);
        budget.available = budget.burst * budget.per;
        budget
    }

    /// From now on it refills at `calls`; what it holds stays.
    pub fn set_calls(&mut self, calls: Frequency) {
        let per = calls.per().as_i64().max(1);
        self.available = self.available.saturating_mul(per) / self.per;
        self.count = i64::from(calls.count().max(1));
        self.per = per;
    }

    /// Whether one more call fits at `now`.
    pub fn has_room(&mut self, now: i64) -> bool {
        let elapsed = self.at.map_or(0, |at| now.saturating_sub(at).max(0));
        self.available = self
            .available
            .saturating_add(elapsed.saturating_mul(self.count))
            .min(self.burst.saturating_mul(self.per));
        self.at = Some(self.at.map_or(now, |at| at.max(now)));
        self.available >= self.per
    }

    pub fn spend(&mut self, calls: u32) {
        self.available = self
            .available
            .saturating_sub(i64::from(calls).saturating_mul(self.per));
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::PartState;
    use bowerbird_core::id::TitleId;

    use super::*;

    fn part_id(n: i64) -> PartId {
        format!("part_{n:017}").parse().unwrap()
    }

    const HOUR: i64 = 3600;
    const DAY: i64 = 24 * HOUR;
    const BACKOFF: Backoff = Backoff {
        first: 6 * HOUR,
        max: 48 * HOUR,
    };

    fn job(state: JobState, updated_at: i64) -> PastJob {
        PastJob { state, updated_at }
    }

    #[test]
    fn backoff_doubles_from_the_second_miss_up_to_max() {
        let waits: Vec<i64> = (0..7).map(|n| BACKOFF.wait(n) / HOUR).collect();
        assert_eq!(waits, [6, 6, 12, 24, 48, 48, 48]);
        assert_eq!(BACKOFF.wait(u32::MAX), 48 * HOUR, "no overflow");
    }

    #[test]
    fn never_searched_is_due_at_once_and_running_is_not_due() {
        assert_eq!(search_due_at(Searched::of(&[]), false, None), Some(0));
        let running = [job(JobState::Running, 100)];
        assert_eq!(
            search_due_at(Searched::of(&running), true, Some(HOUR)),
            None
        );
    }

    #[test]
    fn a_searched_part_waits_for_a_missing_search_run_after_it_unless_asked() {
        let failed = [job(JobState::Failed, 1000)];
        let due = |asked, since| search_due_at(Searched::of(&failed), asked, since);
        assert_eq!(due(false, None), None, "no run yet");
        assert_eq!(due(false, Some(1000)), None, "run before it");
        assert_eq!(due(false, Some(1001)), Some(1001), "due from that run");
        assert_eq!(due(true, None), Some(0), "asked again");
    }

    #[test]
    fn a_canceled_job_is_not_a_search() {
        let canceled = |at| job(JobState::Canceled, at);
        assert_eq!(Searched::of(&[canceled(1000)]), Searched::Never);
        assert_eq!(
            Searched::of(&[canceled(2000), job(JobState::Failed, 1000)]),
            Searched::At(1000),
            "the last search counts"
        );
    }

    #[test]
    fn the_backlog_search_takes_the_oldest_searched_first_and_rests_the_rest() {
        let parts = [
            ("yesterday", Searched::At(0)),
            ("never", Searched::Never),
            ("running", Searched::Running),
            ("last week", Searched::At(-6 * 24 * HOUR)),
            ("an hour ago", Searched::At(23 * HOUR)),
        ];
        let now = 24 * HOUR;
        assert_eq!(
            backlog_queue(now, parts, 24 * HOUR, None),
            ["never", "last week", "yesterday"]
        );
        assert_eq!(
            backlog_queue(now, parts, 24 * HOUR, Some(23 * HOUR + 1)),
            ["never", "last week", "yesterday", "an hour ago"],
            "searched before the gap opened: due again"
        );
    }

    #[test]
    fn the_backlog_search_foresees_one_search_per_spacing_in_its_queue_order() {
        let (now, spacing, rest) = (1000, 100, 500);
        let parts = [
            ("a", part_id(1), Searched::At(400)),
            ("a", part_id(2), Searched::At(450)),
            ("b", part_id(3), Searched::Never),
            ("c", part_id(4), Searched::At(900)),
            ("d", part_id(5), Searched::Running),
        ];
        let starts = |backlog: &BacklogSearch, gap| {
            let starts = backlog.starts(now, (spacing, None), rest, gap, (&parts, &[]));
            let mut starts: Vec<(&str, i64)> = starts.into_iter().collect();
            starts.sort_unstable();
            starts
        };
        let idle = BacklogSearch::default();
        assert_eq!(
            starts(&idle, None),
            [("a", 1100), ("b", 1000), ("c", 1400)],
            "never searched first; a's second Part goes with its first; c waits out its rest"
        );
        assert_eq!(
            starts(&idle, Some(950)),
            [("a", 1100), ("b", 1000), ("c", 1200)],
            "searched before the gap: due now"
        );
        let busy = BacklogSearch {
            last: Some(980),
            after_season: vec![SeasonLeftover {
                part_id: part_id(4),
                at: 990,
            }],
            last_alone: None,
        };
        assert_eq!(
            starts(&busy, None),
            [("a", 1280), ("b", 1180), ("c", 1080)],
            "a Part a season search left goes first, a spacing after the last search"
        );
    }

    /// #3115: while hurrying, what a season search left is foreseen at the usual spacing
    /// after it, while the queue keeps the hurried one.
    #[test]
    fn while_hurrying_the_backlog_search_foresees_what_a_season_left_at_the_usual_pace() {
        let mut backlog = BacklogSearch::default();
        backlog.searched_season(1000, &[part_id(1), part_id(2)]);
        let parts = [
            ("a", part_id(1), Searched::At(1000)),
            ("b", part_id(2), Searched::At(1000)),
            ("c", part_id(3), Searched::Never),
        ];
        let starts = backlog.starts(1000, (120, Some(900)), 86_400, Some(0), (&parts, &[]));
        assert_eq!(starts.get("a"), Some(&1900));
        assert_eq!(starts.get("b"), Some(&2800));
        assert_eq!(
            starts.get("c"),
            Some(&1000),
            "the queue keeps the hurried pace"
        );
    }

    /// #2142: a done Want's off-target Part, never searched, still waits behind a Part
    /// searched yesterday.
    #[test]
    fn the_backlog_search_foresees_the_last_parts_after_every_other() {
        let parts = [("a", part_id(1), Searched::At(0))];
        let last = [("off", part_id(2), Searched::Never)];
        let starts = BacklogSearch::default().starts(1000, (100, None), 500, None, (&parts, &last));
        assert_eq!(starts.get("a"), Some(&1000));
        assert_eq!(starts.get("off"), Some(&1100));
    }

    #[test]
    fn the_backlog_search_keeps_its_spacing_and_speeds_up_after_a_gap() {
        // 25 min, not 15: the search at 50 min would owe a wait until 75, so only a clock
        // that counts from the last search starts at HOUR.
        let slow = 25 * 60;
        let fast = 2 * 60;
        let mut backlog = BacklogSearch::default();
        let mut started = Vec::new();
        for now in (0..2 * HOUR).step_by(30) {
            let spacing = if now < HOUR { slow } else { fast };
            if backlog.take(now, spacing) {
                started.push(now);
            }
        }
        let first_hour = started.iter().filter(|at| **at < HOUR).count();
        assert_eq!(first_hour, 3, "{started:?}");
        assert_eq!(started.len() - first_hour, 30, "thirty an hour catching up");
        assert!(started.contains(&HOUR), "the gap is felt at once");
    }

    #[test]
    fn a_season_s_missing_episodes_are_one_search() {
        use PartState::{Available, Missing};
        let episode = |id, season, number, state| Part {
            id: part_id(id),
            title_id: TitleId::generate(),
            state,
            season: Some(season),
            number: Some(number),
            name: None,
            release_dates: Default::default(),
            absolute: None,
            tvdb_id: None,
        };
        let parts = [
            episode(1, 0, 1, Missing),
            episode(2, 0, 2, Missing),
            episode(3, 1, 1, Available),
            episode(4, 1, 2, Missing),
            episode(5, 2, 1, Missing),
            episode(6, 2, 2, Missing),
            episode(7, 3, 1, Missing),
            episode(8, 3, 2, Missing),
            episode(9, 4, 1, Missing),
            episode(10, 5, 1, Available),
            episode(11, 5, 2, Missing),
            episode(12, 5, 3, Missing),
        ];
        let ids = |ids: &[i64]| ids.iter().map(|id| part_id(*id)).collect::<Vec<_>>();
        // S03E02 is not due yet.
        let due = ids(&[6, 1, 2, 4, 5, 7, 9, 12, 11]);
        let groups: Vec<Vec<PartId>> = [&[5, 6][..], &[1], &[2], &[4], &[7], &[9], &[11, 12]]
            .into_iter()
            .map(ids)
            .collect();
        assert_eq!(search_groups(Numbering::Seasons, &parts, &due), groups);
        let alone: Vec<Vec<PartId>> = due.iter().map(|id| vec![id.clone()]).collect();
        assert_eq!(search_groups(Numbering::AirDate, &parts, &due), alone);
    }

    #[test]
    fn a_season_s_held_episodes_are_one_search_apart_from_its_missing() {
        use PartState::{Available, Missing};
        let episode = |id, number, state| Part {
            id: part_id(id),
            title_id: TitleId::generate(),
            state,
            season: Some(1),
            number: Some(number),
            name: None,
            release_dates: Default::default(),
            absolute: None,
            tvdb_id: None,
        };
        let parts = [
            episode(1, 1, Available),
            episode(2, 2, Missing),
            episode(3, 3, Available),
            episode(4, 4, Missing),
            episode(5, 5, Available),
        ];
        let ids = |ids: &[i64]| ids.iter().map(|id| part_id(*id)).collect::<Vec<_>>();
        let due = ids(&[1, 2, 3, 4, 5]);
        let groups: Vec<Vec<PartId>> = [&[1, 3, 5][..], &[2, 4]].into_iter().map(ids).collect();
        assert_eq!(search_groups(Numbering::Seasons, &parts, &due), groups);
    }

    #[test]
    fn what_a_season_search_left_is_searched_alone_once_until_the_queue_comes_round() {
        let mut backlog = BacklogSearch::default();
        backlog.searched_season(0, &[part_id(1), part_id(2), part_id(3)]);
        let stands = |id: &PartId| match id {
            id if *id == part_id(1) => None,
            id if *id == part_id(2) => Some(Searched::Running),
            _ => Some(Searched::At(0)),
        };
        assert_eq!(
            backlog.next_alone(HOUR, (DAY, None), stands),
            Some(part_id(3))
        );
        assert_eq!(
            backlog.next_alone(HOUR, (DAY, None), stands),
            None,
            "each once"
        );
        let back = |_: &PartId| Some(Searched::At(HOUR));
        assert_eq!(
            backlog.next_alone(HOUR, (DAY, None), back),
            Some(part_id(2)),
            "its Job let it go"
        );
        backlog.searched_season(0, &[part_id(4), part_id(5)]);
        assert_eq!(
            backlog.next_alone(DAY, (DAY, None), back),
            None,
            "by then the queue asks for the season"
        );
    }

    #[test]
    fn due_is_most_overdue_first_and_skips_the_rest() {
        let items = [("later", Some(50)), ("running", None), ("first", Some(10))];
        assert_eq!(due(40, items), ["first"]);
        assert_eq!(due(50, items), ["first", "later"]);
    }

    #[test]
    fn match_waits_grow_from_the_first_retry() {
        let backoff = Backoff {
            first: HOUR,
            max: 24 * HOUR,
        };
        assert_eq!(match_due_at(0, 1, backoff), HOUR);
        assert_eq!(match_due_at(0, 3, backoff), 4 * HOUR);
        assert_eq!(match_due_at(0, 0, backoff), HOUR, "never below the first");
    }

    #[test]
    fn a_title_refreshes_once_per_run_and_one_resting_a_week_waits_it() {
        let titles = |since, now| {
            [
                ("yesterday", refresh_due_at(Some(0), 0, since, now)),
                ("never", refresh_due_at(None, TO_COME_REST, since, now)),
                ("just now", refresh_due_at(Some(20 * HOUR), 0, since, now)),
                (
                    "a week's rest from yesterday",
                    refresh_due_at(Some(0), TO_COME_REST, since, now),
                ),
            ]
        };
        assert_eq!(
            due(24 * HOUR, titles(10 * HOUR, 24 * HOUR)),
            ["yesterday", "never"]
        );
        assert_eq!(
            due(24 * HOUR, titles(24 * HOUR, 24 * HOUR)),
            ["yesterday", "never", "just now"],
            "a run after the last refresh"
        );
        assert_eq!(
            due(7 * 24 * HOUR, titles(7 * 24 * HOUR, 7 * 24 * HOUR)),
            [
                "yesterday",
                "never",
                "just now",
                "a week's rest from yesterday"
            ],
            "a week on"
        );
    }

    #[test]
    fn pacer_spaces_starts_and_never_bursts_after_idle() {
        let mut pacer = Pacer::new(60, 2);
        assert_eq!(pacer.take(0, 500), 2, "per tick at most");
        assert!(!pacer.ready(119), "two starts owe 120 seconds");
        assert_eq!(pacer.take(119, 500), 0);
        assert_eq!(pacer.take(120, 1), 1);
        assert_eq!(pacer.take(100_000, 500), 2, "a long idle is not saved up");
        assert_eq!(pacer.take(200_000, 0), 0);
        assert!(pacer.ready(200_000), "nothing due spends nothing");
    }

    #[test]
    fn pacer_starts_are_when_take_hands_them_out() {
        let mut pacer = Pacer::new(60, 1);
        pacer.take(0, 1);
        assert_eq!(
            pacer.starts(10, &[0, 0, 0]),
            [60, 120, 180],
            "one a spacing"
        );
        assert_eq!(
            pacer.starts(10, &[0, 1000]),
            [60, 1000],
            "not before it is due"
        );
        let pacer = Pacer::new(60, 2);
        assert_eq!(pacer.starts(0, &[0, 0, 0]), [0, 0, 120], "per tick at most");
        assert_eq!(
            pacer.starts(0, &[0, 50]),
            [0, 60],
            "a tick takes only the due"
        );
    }

    #[test]
    fn a_call_budget_refills_by_the_minute_and_waits_out_an_overdraw() {
        let mut budget = CallBudget::new("120/m".parse().unwrap(), 3);
        let mut spent = 0;
        while budget.has_room(0) {
            budget.spend(1);
            spent += 1;
        }
        assert_eq!(spent, 3, "the burst, at once");
        assert!(budget.has_room(1), "two a second come back");
        budget.spend(5);
        assert!(!budget.has_room(2), "a show's seasons overdrew it");
        assert!(budget.has_room(4));
        assert!(budget.has_room(1_000));
        budget.spend(3);
        assert!(
            !budget.has_room(1_000),
            "a long idle refills only the burst"
        );
    }

    #[test]
    fn a_slower_frequency_refills_slower_and_keeps_what_is_left() {
        let mut budget = CallBudget::new("120/m".parse().unwrap(), 3);
        assert!(budget.has_room(0));
        budget.spend(3);
        assert!(budget.has_room(1), "two a second");
        budget.set_calls("30/m".parse().unwrap());
        budget.spend(2);
        assert!(!budget.has_room(2), "one every two seconds now");
        assert!(budget.has_room(3));
    }

    #[test]
    fn a_slow_frequency_is_not_rounded_up() {
        let mut budget = CallBudget::new("1/h".parse().unwrap(), 1);
        assert!(budget.has_room(0));
        budget.spend(1);
        assert!(!budget.has_room(3599));
        assert!(budget.has_room(3600));
    }
}

//! When the worker matches a Want or searches a Part on its own. Pure: every function
//! takes the clock as Unix seconds.

use std::collections::{HashMap, HashSet};

use bowerbird_core::date;
use bowerbird_core::id::{PartId, TitleId};
use bowerbird_core::plugin::{ReleaseDates, ShowStatus};
use bowerbird_core::title::{METADATA_LIMIT, METADATA_REFRESH_AGE};
use bowerbird_core::{Frequency, Kind, Numbering, Part, Title, part};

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

/// Whether the worker searches a missing Part now: never searched (a new Want, or a Part just
/// out), or `asked` into its Want's Scope since its last search. Release dates play no part:
/// nobody knows when a Release appears.
pub(crate) fn search_due(searched: Searched, asked: bool) -> bool {
    match searched {
        Searched::Running => false,
        Searched::Never => true,
        Searched::At(_) => asked,
    }
}

/// How long one Tracker's answer for a season, or a stuck Download's search for another Release,
/// stands: neither is asked again sooner.
pub(crate) const SEARCH_REST: i64 = DAY;

/// The Trackers a search asks. One whose Feed is off is not monitored: only what a person, an
/// agent or a new Want asks for reaches it (BEHAVIORS.md 3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asks {
    Every,
    /// Those whose Feed is on.
    Followed,
}

/// What says which Parts are due.
pub(crate) struct SearchClock<'a> {
    pub history: HashMap<PartId, Vec<PastJob>>,
    /// [`bowerbird_wants::want::asked`].
    pub asked: &'a HashSet<PartId>,
    /// [`bowerbird_wants::want::StoredParts::found_missing`].
    pub found_missing: &'a HashMap<PartId, i64>,
}

impl SearchClock<'_> {
    /// A Part an import or a scan found missing counts as searched then: neither starts a
    /// search (BEHAVIORS.md 3.2).
    pub fn searched(&self, id: &PartId) -> Searched {
        let searched = Searched::of(self.history.get(id).map_or(&[][..], Vec::as_slice));
        match (searched, self.found_missing.get(id)) {
            (Searched::Never, Some(found)) => Searched::At(*found),
            (Searched::At(at), Some(found)) => Searched::At(at.max(*found)),
            (searched, _) => searched,
        }
    }

    /// [`search_due`], for a missing Part.
    pub fn due(&self, id: &PartId) -> bool {
        search_due(self.searched(id), self.asked.contains(id))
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

    /// A Part searched before is left to the Feeds until it is asked for.
    #[test]
    fn only_a_part_never_searched_or_asked_for_is_due() {
        let failed = [job(JobState::Failed, 1000)];
        let running = [job(JobState::Running, 1000)];
        let due =
            |jobs: &[PastJob]| [false, true].map(|asked| search_due(Searched::of(jobs), asked));
        assert_eq!(due(&[]), [true, true], "never searched");
        assert_eq!(due(&failed), [false, true], "searched");
        assert_eq!(due(&running), [false, false], "being searched");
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

//! When the worker matches a Want or searches a Part on its own. Pure: every function
//! takes the clock as Unix seconds.

use std::collections::{HashMap, HashSet};

use bowerbird_core::id::{PartId, TitleId};
use bowerbird_core::plugin::{ReleaseDates, ShowStatus};
use bowerbird_core::{Frequency, Numbering, Part, Title};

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

/// How long one Tracker's answer for a season stands: it is not asked again sooner.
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

const DAY: i64 = 86_400;

/// How old the stored facts of `title`, its Parts `parts`, may get before `metadata_refresh`
/// looks it up again, in seconds (metadata.md). A film counts from its earliest date, an ended
/// show from its last air date: the year a show began says nothing of its news.
pub(crate) fn refresh_age(title: &Title, parts: &[Part], now: i64) -> i64 {
    const MONTH: i64 = 30;
    const FIVE_YEARS: i64 = 1826;
    if title.removed {
        return 180 * DAY;
    }
    let show = title.kind.is_show();
    if show && title.status != Some(ShowStatus::Ended) {
        return DAY;
    }
    let film_year = ReleaseDates::film_year(title.kind, title.year);
    let out = (parts.iter())
        .filter_map(|part| part.release_dates.out_day(film_year))
        .max();
    match out.map(|day| now.div_euclid(DAY) - day) {
        Some(FIVE_YEARS..) => 180 * DAY,
        Some(MONTH..) => 30 * DAY,
        _ if show => 30 * DAY,
        _ => 7 * DAY,
    }
}

/// The wait before a Title whose lookup failed is tried again.
const FAILED_BACKOFF: Backoff = Backoff {
    first: DAY,
    max: 7 * DAY,
};

/// This process's last lookup of each Title, Unix seconds, and how many failed in a row.
#[derive(Debug, Default)]
pub(crate) struct Lookups(HashMap<TitleId, (i64, u32)>);

impl Lookups {
    /// The lookup of `id` at `now` ended, `refreshed` or not.
    pub fn ended(&mut self, id: &TitleId, now: i64, refreshed: bool) {
        let failed = self.0.get(id).map_or(0, |(_, failed)| *failed);
        let failed = if refreshed {
            0
        } else {
            failed.saturating_add(1)
        };
        self.0.insert(id.clone(), (now, failed));
    }

    /// When `id` was last looked up, failed or not.
    pub fn last(&self, id: &TitleId) -> Option<i64> {
        self.0.get(id).map(|(at, _)| *at)
    }

    /// When `id`, last filled at `filled_at`, is due with facts good for `age`.
    pub fn due_at(&self, id: &TitleId, filled_at: i64, age: i64) -> i64 {
        match self.0.get(id) {
            None => filled_at.saturating_add(age),
            Some((at, 0)) => filled_at.max(*at).saturating_add(age),
            Some((at, failed)) => {
                (filled_at.saturating_add(age)).max(at.saturating_add(FAILED_BACKOFF.wait(*failed)))
            }
        }
    }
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
/// season's due Parts in one state, missing or held, are one Job when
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
    use bowerbird_core::id::TitleId;
    use bowerbird_core::{Kind, PartState, date};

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

    /// How many days the facts of a Title are good for, by how long ago it came out.
    #[test]
    fn facts_age_by_release_date() {
        const TODAY: i64 = 20_000;
        let title = |kind, year, status| Title {
            status,
            ..Title::new(kind, "Quay", year)
        };
        let part = |dates: ReleaseDates| Part {
            id: part_id(1),
            title_id: TitleId::generate(),
            state: PartState::Available,
            season: None,
            number: None,
            name: None,
            release_dates: dates,
            absolute: None,
            tvdb_id: None,
        };
        let film = |ago: Option<i64>, year| {
            let digital = ago.map(|ago| date::date(TODAY - ago));
            let dates = ReleaseDates {
                digital,
                ..ReleaseDates::default()
            };
            (title(Kind::Film, year, None), vec![part(dates)])
        };
        // An episode is out the day after it airs.
        let show = |status, aired: &[i64]| {
            let parts = (aired.iter())
                .map(|ago| {
                    part(ReleaseDates {
                        air: Some(date::date(TODAY - ago)),
                        ..ReleaseDates::default()
                    })
                })
                .collect();
            (title(Kind::Show, Some(1990), Some(status)), parts)
        };
        let (running, ended) = (ShowStatus::Continuing, ShowStatus::Ended);
        for (case, (title, parts), days) in [
            ("film with no date or year", film(None, None), 7),
            ("film of this year, no date", film(None, Some(2024)), 7),
            ("film of an old year, no date", film(None, Some(2004)), 180),
            ("film not out yet", film(Some(-90), None), 7),
            ("film out 29 days", film(Some(29), None), 7),
            ("film out 30 days", film(Some(30), None), 30),
            ("film out just under 5 years", film(Some(1825), None), 30),
            ("film out 5 years", film(Some(1826), None), 180),
            (
                "running show, old episodes",
                show(running, &[9000, 8000]),
                1,
            ),
            ("running show, none listed", show(running, &[]), 1),
            ("show ended last week", show(ended, &[9000, 7]), 30),
            (
                "show ended just under 5 years ago",
                show(ended, &[9000, 1826]),
                30,
            ),
            ("show ended 5 years ago", show(ended, &[9000, 1827]), 180),
            ("ended show, no dates", show(ended, &[]), 30),
        ] {
            let age = refresh_age(&title, &parts, TODAY * DAY + HOUR);
            assert_eq!(age / DAY, days, "{case}");
        }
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

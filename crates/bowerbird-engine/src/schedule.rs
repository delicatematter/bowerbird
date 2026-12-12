//! When the worker matches a Want or searches a Part on its own. Pure: every function
//! takes the clock as Unix seconds.

use bowerbird_core::id::PartId;
use bowerbird_core::plugin::{ShowStatus, TitleMetadata};
use bowerbird_core::title::comparable;
use bowerbird_core::{ExternalIds, Kind, Part, PartState, Title};

use crate::job::JobState;

/// A wait of `first` after up to one fruitless try, doubling with each one after, up to
/// `max`: one miss says little, as a Release may be minutes away.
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

/// One of a Part's Jobs, as the schedule reads it; Unix seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PastJob {
    pub state: JobState,
    pub updated_at: i64,
}

/// When a Part was last searched, from its Jobs newest first. A cancelled Job never
/// searched to the end, so it does not count: a Part back in its Scope is searched again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Searched {
    Never,
    Running,
    At(i64),
}

impl Searched {
    pub fn of(jobs: &[PastJob]) -> Self {
        match jobs.iter().find(|job| job.state != JobState::Cancelled) {
            None => Self::Never,
            Some(job) if job.state == JobState::Running => Self::Running,
            Some(job) => Self::At(job.updated_at),
        }
    }
}

/// When the worker searches a missing Part outside the comb: at once if never searched (a
/// new Want, or a Part just out), and `fallback` after its last search while an Indexer
/// has no usable Feed. Release dates play no part: nobody knows when a Release appears.
pub(crate) fn search_due_at(searched: Searched, fallback: Option<i64>) -> Option<i64> {
    match searched {
        Searched::Never => Some(0),
        Searched::Running => None,
        Searched::At(at) => fallback.map(|interval| at.saturating_add(interval)),
    }
}

/// What the comb searches next: Parts last searched `min_interval` ago or longer, or before
/// `gap_opened_at` while catching up after a gap; never searched first, then oldest searched.
pub(crate) fn comb_queue<T>(
    now: i64,
    items: impl IntoIterator<Item = (T, Searched)>,
    min_interval: i64,
    gap_opened_at: Option<i64>,
) -> Vec<T> {
    let mut queue: Vec<(i64, T)> = items
        .into_iter()
        .filter_map(|(item, searched)| match searched {
            Searched::Never => Some((i64::MIN, item)),
            Searched::Running => None,
            Searched::At(at) => {
                let rested = at.saturating_add(min_interval) <= now;
                let before_gap = gap_opened_at.is_some_and(|opened| at < opened);
                (rested || before_gap).then_some((at, item))
            }
        })
        .collect();
    queue.sort_by_key(|(at, _)| *at);
    queue.into_iter().map(|(_, item)| item).collect()
}

/// The comb's clock: one search per `spacing`, the spacing read at each start so a gap
/// speeds it up at once. Idle time is not saved up.
#[derive(Debug, Default)]
pub(crate) struct Comb {
    next: i64,
}

impl Comb {
    pub fn ready(&self, now: i64) -> bool {
        now >= self.next
    }

    /// Whether one search may start at `now`; if so, the next waits `spacing`.
    pub fn take(&mut self, now: i64, spacing: i64) -> bool {
        if now < self.next {
            return false;
        }
        self.next = now.saturating_add(spacing);
        true
    }

    /// A faster rate takes effect now rather than after the slow wait already owed.
    pub fn hurry(&mut self, now: i64, spacing: i64) {
        self.next = self.next.min(now.saturating_add(spacing));
    }
}

/// When a pending Want is due for another match, after `attempts` in a row.
pub(crate) fn match_due_at(attempted_at: i64, attempts: u32, backoff: Backoff) -> i64 {
    attempted_at.saturating_add(backoff.wait(attempts))
}

/// Seconds between two refreshes of a show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RefreshIntervals {
    pub continuing: i64,
    pub ended: i64,
}

/// This process's last refresh of a show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LastRefresh {
    pub at: i64,
    /// What that refresh, or an earlier one, learned; `None` until a lookup said.
    pub status: Option<ShowStatus>,
}

/// When a matched show is due for a refresh; never refreshed by this process: at once.
/// A show of unknown status counts as continuing.
pub(crate) fn refresh_due_at(last: Option<LastRefresh>, intervals: RefreshIntervals) -> i64 {
    last.map_or(0, |last| {
        let interval = match last.status {
            Some(ShowStatus::Ended) => intervals.ended,
            Some(ShowStatus::Continuing) | None => intervals.continuing,
        };
        last.at.saturating_add(interval)
    })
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
/// season whose every Part is missing and due is one Job, so Search asks for the season
/// and a pack can win; any other Part is a Job of its own. Never specials or a one-episode
/// season, and never a daily show, whose releases name air dates.
pub(crate) fn search_groups(kind: Kind, parts: &[Part], due: &[PartId]) -> Vec<Vec<PartId>> {
    let packs = matches!(kind, Kind::Series | Kind::Anime);
    let mut groups: Vec<Vec<PartId>> = Vec::new();
    for id in due {
        if groups.iter().any(|group| group.contains(id)) {
            continue;
        }
        let season = parts
            .iter()
            .find(|part| part.id == *id)
            .and_then(|part| part.season)
            .filter(|season| packs && *season > 0);
        let whole: Option<Vec<PartId>> = season.and_then(|season| {
            let of_season: Vec<&Part> = parts.iter().filter(|p| p.season == Some(season)).collect();
            let missing = of_season
                .iter()
                .all(|p| p.state == PartState::Missing && due.contains(&p.id));
            (missing && of_season.len() > 1)
                .then(|| of_season.iter().map(|p| p.id.clone()).collect())
        });
        groups.push(whole.unwrap_or_else(|| vec![id.clone()]));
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
}

/// What the worker does with a metadata source's answer for a pending Want.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Pick {
    /// Exactly one result has the Want's name and, if it has one, its year.
    One(ExternalIds),
    /// Left for an agent; the reason names why.
    Ask(String),
}

/// A wrong film is worse than asking, so only an unambiguous result is taken: name equal
/// as `comparable` sees it, year equal when the Want has one.
pub(crate) fn pick(title: &Title, found: &[TitleMetadata]) -> Pick {
    let name = comparable(&title.name);
    let agree: Vec<&TitleMetadata> = found
        .iter()
        .filter(|t| comparable(&t.name) == name)
        .filter(|t| title.year.is_none_or(|year| t.year == Some(year)))
        .collect();
    match agree.as_slice() {
        [one] => Pick::One(one.ids.clone()),
        [] if found.is_empty() => Pick::Ask("the metadata source found nothing".into()),
        [] => Pick::Ask(format!(
            "none of {} results has this name and year",
            found.len()
        )),
        many => Pick::Ask(format!("{} results have this name and year", many.len())),
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::Kind;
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

    #[test]
    fn never_searched_is_due_at_once_and_running_is_not_due() {
        assert_eq!(search_due_at(Searched::of(&[]), None), Some(0));
        let running = [job(JobState::Running, 100)];
        assert_eq!(search_due_at(Searched::of(&running), Some(HOUR)), None);
    }

    #[test]
    fn with_feeds_a_searched_part_waits_for_the_feed_and_the_comb() {
        let failed = [job(JobState::Failed, 1000)];
        assert_eq!(search_due_at(Searched::of(&failed), None), None);
        assert_eq!(
            search_due_at(Searched::of(&failed), Some(24 * HOUR)),
            Some(1000 + 24 * HOUR),
            "without a usable Feed: daily"
        );
    }

    #[test]
    fn a_cancelled_job_is_not_a_search() {
        let cancelled = |at| job(JobState::Cancelled, at);
        assert_eq!(Searched::of(&[cancelled(1000)]), Searched::Never);
        assert_eq!(
            Searched::of(&[cancelled(2000), job(JobState::Failed, 1000)]),
            Searched::At(1000),
            "the last search counts"
        );
    }

    #[test]
    fn the_comb_takes_the_oldest_searched_first_and_rests_the_rest() {
        let parts = [
            ("yesterday", Searched::At(0)),
            ("never", Searched::Never),
            ("running", Searched::Running),
            ("last week", Searched::At(-6 * 24 * HOUR)),
            ("an hour ago", Searched::At(23 * HOUR)),
        ];
        let now = 24 * HOUR;
        assert_eq!(
            comb_queue(now, parts, 24 * HOUR, None),
            ["never", "last week", "yesterday"]
        );
        assert_eq!(
            comb_queue(now, parts, 24 * HOUR, Some(23 * HOUR + 1)),
            ["never", "last week", "yesterday", "an hour ago"],
            "searched before the gap opened: due again"
        );
    }

    #[test]
    fn the_comb_runs_at_its_rate_and_hurries_after_a_gap() {
        let slow = 15 * 60;
        let fast = 2 * 60;
        let mut comb = Comb::default();
        let mut started = Vec::new();
        for now in (0..2 * HOUR).step_by(30) {
            if now == HOUR {
                comb.hurry(now, fast);
            }
            let spacing = if now < HOUR { slow } else { fast };
            if comb.take(now, spacing) {
                started.push(now);
            }
        }
        let first_hour = started.iter().filter(|at| **at < HOUR).count();
        assert_eq!(first_hour, 4, "four an hour: {started:?}");
        assert_eq!(started.len() - first_hour, 30, "thirty an hour catching up");
        assert!(started.contains(&HOUR), "the gap is felt at once");
    }

    #[test]
    fn a_whole_missing_season_is_one_search() {
        use PartState::{Available, Missing};
        let episode = |id, season, number, state| Part {
            id: part_id(id),
            title_id: TitleId::generate(),
            state,
            season: Some(season),
            number: Some(number),
            name: None,
            release_dates: Default::default(),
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
        ];
        let ids = |ids: &[i64]| ids.iter().map(|id| part_id(*id)).collect::<Vec<_>>();
        // S03E02 is not due yet.
        let due = ids(&[6, 1, 2, 4, 5, 7, 9]);
        let groups: Vec<Vec<PartId>> = [&[5, 6][..], &[1], &[2], &[4], &[7], &[9]]
            .into_iter()
            .map(ids)
            .collect();
        assert_eq!(search_groups(Kind::Series, &parts, &due), groups);
        let alone: Vec<Vec<PartId>> = due.iter().map(|id| vec![id.clone()]).collect();
        assert_eq!(search_groups(Kind::DailyShow, &parts, &due), alone);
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
    fn shows_refresh_once_per_interval_never_refreshed_first() {
        let intervals = RefreshIntervals {
            continuing: 24 * HOUR,
            ended: 7 * 24 * HOUR,
        };
        let last = |at, status| Some(LastRefresh { at, status });
        let shows = [
            ("yesterday", Some(refresh_due_at(last(0, None), intervals))),
            ("never", Some(refresh_due_at(None, intervals))),
            (
                "just now",
                Some(refresh_due_at(
                    last(20 * HOUR, Some(ShowStatus::Continuing)),
                    intervals,
                )),
            ),
            (
                "ended yesterday",
                Some(refresh_due_at(last(0, Some(ShowStatus::Ended)), intervals)),
            ),
        ];
        assert_eq!(due(24 * HOUR, shows), ["never", "yesterday"]);
        assert_eq!(due(HOUR, shows), ["never"]);
        assert_eq!(
            due(7 * 24 * HOUR, shows),
            ["never", "yesterday", "just now", "ended yesterday"],
            "an ended show waits a week"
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

    fn title(name: &str, year: Option<u16>) -> Title {
        Title {
            id: TitleId::generate(),
            kind: Kind::Film,
            name: name.into(),
            year,
            ids: ExternalIds::default(),
            poster: None,
            aliases: Vec::new(),
            profile_id: None,
            follow: false,
            removed: false,
            tags: Vec::new(),
        }
    }

    fn found(name: &str, year: u16, tmdb_id: u64) -> TitleMetadata {
        TitleMetadata {
            kind: Kind::Film,
            status: None,
            name: name.into(),
            year: Some(year),
            ids: ExternalIds {
                tmdb_id: Some(tmdb_id),
                ..ExternalIds::default()
            },
            parts: Vec::new(),
            poster: None,
            aliases: Vec::new(),
            original_name: None,
            overview: None,
            facts: Default::default(),
        }
    }

    #[test]
    fn picks_only_an_unambiguous_result() {
        let results = [
            found("Dune", 2021, 438_631),
            found("Dune", 1984, 841),
            found("Dune: Part Two", 2024, 693_134),
        ];
        let Pick::One(ids) = pick(&title("dune", Some(2021)), &results) else {
            panic!("name and year agree with one result");
        };
        assert_eq!(ids.tmdb_id, Some(438_631));
        assert!(
            matches!(pick(&title("Dune", None), &results), Pick::Ask(_)),
            "two films named Dune and no year"
        );
        assert!(
            matches!(pick(&title("Dune", Some(2000)), &results), Pick::Ask(_)),
            "no year agrees"
        );
        let one = [found("Spider-Man: No Way Home", 2021, 634_649)];
        assert!(
            matches!(
                pick(&title("Spider Man No Way Home", None), &one),
                Pick::One(_)
            ),
            "punctuation does not count"
        );
        assert!(matches!(pick(&title("Dune", None), &[]), Pick::Ask(_)));
    }
}

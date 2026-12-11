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

/// A Part just out is searched every `interval` until `until` (Unix seconds): Releases
/// of a new episode or film appear over its first days. The back-off starts after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Fresh {
    pub until: i64,
    pub interval: i64,
}

/// One of a Part's Jobs, as the schedule reads it; Unix seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PastJob {
    pub state: JobState,
    pub updated_at: i64,
}

impl PastJob {
    /// Ended without the Part: nothing acceptable, shadowed, or a grab that failed.
    fn fruitless(&self) -> bool {
        matches!(self.state, JobState::Failed | JobState::Shadowed)
    }
}

/// When a Part is due for a search, given its Jobs newest first; `None` while one runs.
/// Never searched: due at once. A cancelled Job never searched to the end, so it does
/// not count: a Part back in its Scope is searched at once. While `fresh`, every
/// `fresh.interval`; after, the misses inside the fresh window count as one.
pub(crate) fn search_due_at(
    jobs: &[PastJob],
    backoff: Backoff,
    fresh: Option<Fresh>,
) -> Option<i64> {
    let searched = jobs.iter().filter(|job| job.state != JobState::Cancelled);
    let Some(last) = searched.clone().next() else {
        return Some(0);
    };
    if last.state == JobState::Running {
        return None;
    }
    if let Some(fresh) = fresh {
        let next = last.updated_at.saturating_add(fresh.interval);
        if next < fresh.until {
            return Some(next);
        }
    }
    let until = fresh.map_or(i64::MIN, |fresh| fresh.until);
    let misses: Vec<&PastJob> = searched.take_while(|job| job.fruitless()).collect();
    let after = misses.iter().filter(|job| job.updated_at >= until).count();
    let during = usize::from(misses.len() > after);
    let fruitless = u32::try_from(after + during).unwrap_or(u32::MAX);
    Some(last.updated_at.saturating_add(backoff.wait(fruitless)))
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

/// The searches to start, missing Parts before any upgrade however overdue: a Part
/// without a file matters more than a better copy of one.
pub(crate) fn search_queue<T>(
    now: i64,
    missing: impl IntoIterator<Item = (T, Option<i64>)>,
    upgrades: impl IntoIterator<Item = (T, Option<i64>)>,
) -> Vec<T> {
    let mut queue = due(now, missing);
    queue.extend(due(now, upgrades));
    queue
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
        assert_eq!(search_due_at(&[], BACKOFF, None), Some(0));
        let running = [job(JobState::Running, 100)];
        assert_eq!(search_due_at(&running, BACKOFF, None), None);
    }

    /// Searches a Part on a clock from `start`, each search finding nothing, and
    /// returns the hours between them.
    fn gaps(start: i64, fresh: Option<Fresh>, searches: usize) -> Vec<f64> {
        let mut jobs: Vec<PastJob> = Vec::new();
        let mut now = start;
        let mut gaps = Vec::new();
        for _ in 0..searches {
            let due = search_due_at(&jobs, BACKOFF, fresh).unwrap().max(now);
            #[allow(clippy::cast_precision_loss, reason = "a test's hours")]
            gaps.push((due - now) as f64 / HOUR as f64);
            now = due;
            jobs.insert(0, job(JobState::Failed, now));
        }
        gaps
    }

    #[test]
    fn a_film_with_no_release_is_retried_after_6_12_24_then_48_hours() {
        assert_eq!(
            gaps(1000, None, 7),
            [0.0, 6.0, 12.0, 24.0, 48.0, 48.0, 48.0]
        );
    }

    #[test]
    fn a_fresh_part_is_retried_every_half_hour_then_backs_off() {
        let fresh = Fresh {
            until: 48 * HOUR,
            interval: HOUR / 2,
        };
        let gaps = gaps(0, Some(fresh), 100);
        assert_eq!(gaps[0], 0.0, "searched as soon as it is out");
        assert!(gaps[1..96].iter().all(|gap| *gap == 0.5), "{gaps:?}");
        assert_eq!(
            gaps[96..],
            [6.0, 12.0, 24.0, 48.0],
            "two days of misses count as one"
        );
    }

    #[test]
    fn fruitless_searches_in_a_row_grow_the_wait() {
        let nothing = |at| job(JobState::Failed, at);
        let shadowed = |at| job(JobState::Shadowed, at);
        assert_eq!(
            search_due_at(&[nothing(1000)], BACKOFF, None),
            Some(1000 + 6 * HOUR),
            "one miss waits the base interval"
        );
        assert_eq!(
            search_due_at(&[shadowed(1000), nothing(500), nothing(0)], BACKOFF, None),
            Some(1000 + 24 * HOUR),
            "shadowed counts as a miss: the Part is still missing"
        );
        let download_failed = job(JobState::Failed, 2000);
        assert_eq!(
            search_due_at(
                &[download_failed, nothing(1000), nothing(0), nothing(0)],
                BACKOFF,
                None
            ),
            Some(2000 + 48 * HOUR),
            "a Release that keeps failing backs off too"
        );
        let found = job(JobState::Succeeded, 500);
        assert_eq!(
            search_due_at(&[nothing(1000), nothing(800), found], BACKOFF, None),
            Some(1000 + 12 * HOUR),
            "only misses in a row count"
        );
    }

    #[test]
    fn a_cancelled_job_is_not_a_search() {
        let cancelled = |at| job(JobState::Cancelled, at);
        assert_eq!(search_due_at(&[cancelled(1000)], BACKOFF, None), Some(0));
        assert_eq!(
            search_due_at(
                &[cancelled(2000), job(JobState::Failed, 1000)],
                BACKOFF,
                None
            ),
            Some(1000 + 6 * HOUR),
            "the wait runs from the last search"
        );
    }

    #[test]
    fn upgrades_wait_longer_and_back_off_on_their_own() {
        let upgrade = Backoff {
            first: 24 * HOUR,
            max: 7 * 24 * HOUR,
        };
        let placed = job(JobState::Succeeded, 0);
        assert_eq!(search_due_at(&[placed], upgrade, None), Some(24 * HOUR));
        let no_better = job(JobState::Failed, 1000);
        assert_eq!(
            search_due_at(&[no_better, placed], upgrade, None),
            Some(1000 + 24 * HOUR),
            "the first empty search does not double"
        );
        assert_eq!(
            search_due_at(&[no_better, no_better, placed], upgrade, None),
            Some(1000 + 48 * HOUR)
        );
        assert_eq!(
            search_due_at(&[no_better; 5], upgrade, None),
            Some(1000 + 7 * 24 * HOUR)
        );
        let every_time = Backoff { first: 0, max: 0 };
        assert_eq!(search_due_at(&[placed], every_time, None), Some(0));
    }

    #[test]
    fn missing_parts_go_before_any_upgrade() {
        let missing = [("missing late", Some(90)), ("missing", Some(50))];
        let upgrades = [
            ("upgrade", Some(0)),
            ("not due", Some(200)),
            ("running", None),
        ];
        assert_eq!(
            search_queue(100, missing, upgrades),
            ["missing", "missing late", "upgrade"]
        );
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
            library_id: None,
            follow: false,
            removed: false,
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

//! Following Feeds: each new Release is parsed once and judged against every Title that
//! could use it, and a match becomes a Job that judges the Releases the Feed offered.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use bowerbird_core::date;
use bowerbird_core::id::{IndexerId, JobId, PartId, ProfileId, ReleaseId, TitleId};
use bowerbird_core::plugin::{Dropped, FeedPace, FeedPaces, IndexerProtocol};
use bowerbird_core::reading::Orders;
use bowerbird_core::schedule::ScheduleName;
use bowerbird_core::store::feed_reject::{self, FeedReject};
use bowerbird_core::store::{Store, StoreError};
use bowerbird_core::title::comparable;
use bowerbird_core::{
    Announced, Kind, Nudge, OperationError, ParsedRelease, Part, Release, Scope, Title,
};
use bowerbird_profiles::{CompiledProfile, Rank, TrackerOrder};
use bowerbird_settings::Live;
use bowerbird_wants::want::{self, Unplaceable};
use futures::future::BoxFuture;

use crate::decide::{self, Judged, Wanted};
use crate::engine::{Engine, decide_inputs, feed_replaceable};
use crate::engine::{asked_to_wait, failing_cause, unanswered};
use crate::feed::{self, Feed, Read, Worked};
use crate::job::{self, JobRow, Ranking, RuledOut, StepOutcome};
use crate::pacing::Asks;
use crate::schedule_settings::ScheduleSettings;
use crate::schedules;
use crate::task;

/// A Title with something a Release could bring: missing Parts, or files its Profile wants
/// better than.
#[derive(Clone)]
struct Target {
    profile_id: ProfileId,
    title: Title,
    parts: Vec<Part>,
    /// The Parts a Release is judged for.
    wanted: Vec<PartId>,
    /// The Job for `wanted`, as read, choosing, [`JobRow::unjudged`], [`JobRow::unsearched`] or
    /// [`JobRow::chosen`]: what the Feed brings joins it.
    job: Option<JobRow>,
}

/// What a Target's Profile accepted from a Feed.
struct Accepted {
    judged: Vec<Judged>,
    wait_for_better: i64,
    /// Read once per pass, so a Config change cannot split it.
    order: TrackerOrder,
    profile: CompiledProfile,
}

/// Whether a judgment keeps what it turns down as Feed rejects. A placed Job's alternatives
/// are not: its own Decide accepted them, and some came from a search.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rejects {
    Keep,
    Skip,
}

/// Every Target by each of its names as `comparable` writes them, so a poll looks each
/// Release up instead of comparing it with thousands of Titles.
struct Targets {
    targets: Vec<Target>,
    by_name: HashMap<String, Vec<usize>>,
}

impl Targets {
    fn new(targets: Vec<Target>) -> Self {
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, target) in targets.iter().enumerate() {
            for name in target.title.release_names() {
                let indices = by_name.entry(name).or_default();
                if !indices.contains(&index) {
                    indices.push(index);
                }
            }
        }
        Self { targets, by_name }
    }

    /// The Targets whose name the Release gives, parsed once per Parser a Target needs.
    fn named_in(&self, release: &Release) -> Vec<usize> {
        let mut found = Vec::new();
        for show in [false, true] {
            if !self.targets.iter().any(|t| t.title.kind.is_show() == show) {
                continue;
            }
            let kind = if show { Kind::Show } else { Kind::Film };
            let parsed = bowerbird_profiles::parser::for_kind(kind).parse_release(release);
            for name in &parsed.titles {
                let indices = self.by_name.get(&comparable(name)).into_iter().flatten();
                for index in indices {
                    if self.targets[*index].title.kind.is_show() == show && !found.contains(index) {
                        found.push(*index);
                    }
                }
            }
        }
        found
    }
}

/// How long a Feed's staggered search stands: a Tracker whose Feed is one short page may miss a
/// stretch at every poll.
const MISSING_SEARCH_REST: i64 = 24 * 60 * 60;

/// The shortest stretch a Gap must miss to be logged and searched for.
const GAP_SEARCHED_FROM: i64 = 2 * 60 * 60;

/// What one [`Engine::follow`] did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Polls {
    /// Indexers with a Feed.
    pub feeds: u32,
    pub read: u32,
    pub failed: u32,
    /// Refused for a spent daily quota or a pause the site asked for: neither read nor failed.
    pub waiting: u32,
    /// Unix seconds: the first quota's reset among the `waiting`.
    pub quota_resets_at: Option<i64>,
}

/// How reading one Feed's pages ended.
enum Poll {
    Read(Box<Polled>),
    /// Recorded in the Feed's row.
    Failed,
    /// Its daily quota is spent until then, Unix seconds.
    QuotaSpent(i64),
    /// The site asked for a pause, or the Tracker's pace has no free turn soon.
    Paused,
}

/// A Feed read in this pass, its new Releases waiting to be judged with every other Feed's.
struct Polled {
    indexer_id: IndexerId,
    row: feed::FeedRow,
    unseen: Vec<Release>,
    seen: Vec<ReleaseId>,
    gap: bool,
    /// The Gap missed at least [`GAP_SEARCHED_FROM`].
    long_gap: bool,
    pages: u32,
}

/// Each Feed's pace: the `new_releases` Schedule, and the last poll's pages from the Store.
pub struct StoredFeedPaces {
    store: Store,
    schedules: Live<ScheduleSettings>,
}

impl StoredFeedPaces {
    pub fn new(store: Store, schedules: Live<ScheduleSettings>) -> Self {
        Self { store, schedules }
    }
}

impl FeedPaces for StoredFeedPaces {
    fn of<'a>(&'a self, indexer: &'a IndexerId) -> BoxFuture<'a, Option<FeedPace>> {
        let id = indexer.clone();
        Box::pin(async move {
            let (on, every) = schedules::timing(&self.schedules.get(), ScheduleName::NewReleases);
            if !on {
                return None;
            }
            let pace = (self.store)
                .read(move |c| {
                    let pages = feed::get(c, &id)?.row.pages.max(1);
                    Ok(Some(FeedPace { every, pages }))
                })
                .await;
            pace.unwrap_or_else(|error| {
                tracing::error!(indexer_id = %indexer, %error, "reading a feed's pace");
                None
            })
        })
    }
}

impl Engine {
    /// Polls every Feed at `now`, Unix seconds: the `new_releases` Schedule's run. Errors are
    /// logged; the next run retries. Every Feed's new Releases are judged together.
    pub async fn follow(&self, now: i64) -> Polls {
        let indexers = (self.inner.plugins.indexers)();
        let mut polls = Polls::default();
        let mut polled = Vec::new();
        // Side by side: a slow Tracker holds back no other one's poll.
        let reading = (indexers.into_iter())
            .filter(|(_, indexer)| indexer.has_feed())
            .map(|(id, indexer)| async move {
                let poll = self.poll_feed(&id, indexer, now).await;
                (id, poll)
            });
        for (id, poll) in futures::future::join_all(reading).await {
            polls.feeds += 1;
            match poll {
                Ok(Poll::Read(feed)) => polled.push(*feed),
                Ok(Poll::Failed) => polls.failed += 1,
                Ok(Poll::QuotaSpent(at)) => {
                    polls.waiting += 1;
                    let first = polls.quota_resets_at.map_or(at, |first| first.min(at));
                    polls.quota_resets_at = Some(first);
                }
                Ok(Poll::Paused) => polls.waiting += 1,
                Err(error) => {
                    polls.failed += 1;
                    tracing::error!(indexer_id = %id, %error, "following a feed");
                }
            }
        }
        let unseen: Vec<Release> = polled
            .iter_mut()
            .flat_map(|feed| std::mem::take(&mut feed.unseen))
            .collect();
        // Like `matched`, before they are marked seen.
        if let Err(error) = self.cross_seeds_in(&unseen, now).await {
            tracing::error!(%error, "finding cross-seeds in the feeds' releases");
        }
        // Marked seen only once judged, so a failed judgment leaves them for the next poll.
        let matched = match self.judge(unseen, now, Rejects::Keep).await {
            Ok(matched) => matched,
            Err(error) => {
                polls.failed += u32::try_from(polled.len()).unwrap_or(u32::MAX);
                tracing::error!(%error, "judging the feeds' releases");
                return polls;
            }
        };
        for feed in polled {
            let id = feed.indexer_id.clone();
            match self.feed_read(feed, &matched, now).await {
                Ok(()) => polls.read += 1,
                Err(error) => {
                    polls.failed += 1;
                    tracing::error!(indexer_id = %id, %error, "following a feed");
                }
            }
        }
        polls
    }

    /// Reads the Feed's new pages.
    async fn poll_feed(
        &self,
        id: &IndexerId,
        indexer: Arc<dyn IndexerProtocol>,
        now: i64,
    ) -> Result<Poll, StoreError> {
        let settings = self.inner.schedule_settings.get();
        let read_id = id.clone();
        let stored = self
            .inner
            .store
            .call(move |c| feed::get(c, &read_id))
            .await?;
        let mut row = stored.row;
        // A first poll has nothing to page back to.
        let max_pages = if row.cursor.is_some() {
            settings.feed_max_pages
        } else {
            1
        };
        let mut read = Read::default();
        let mut pages = 0;
        let mut failed = None;
        let mut next = None;
        let mut dropped = Dropped::new();
        while pages < max_pages {
            match indexer.feed_page(next.as_ref()).await {
                Ok(page) => {
                    pages += 1;
                    for (reason, count) in page.dropped {
                        *dropped.entry(reason).or_default() += count;
                    }
                    let end_seen = match page.releases.last() {
                        Some(last) if page.ahead.contains(&last.id) => {
                            let last = last.id.clone();
                            let seen = move |c: &mut _| feed::is_seen(c, &last);
                            self.inner.store.call(seen).await?
                        }
                        _ => false,
                    };
                    let cursor = row.cursor.as_ref();
                    if !read.page(page.releases, &page.ahead, end_seen, cursor) {
                        break;
                    }
                    match page.next {
                        Some(token) => next = Some(token),
                        None => break,
                    }
                }
                Err(error) => {
                    failed = Some(error);
                    break;
                }
            }
        }
        row.polled_at = Some(now);
        row.dropped = dropped;
        row.quota_resets_at = None;
        row.waits_until = None;
        if let Some(error) = failed {
            // Told from a site's own refusal by its wait: a 5xx on the day's last call has none.
            if let Some(left) = asked_to_wait(&error) {
                row.quota_resets_at = indexer.quota_resets_at().await;
                if row.quota_resets_at.is_none() {
                    row.waits_until = Some(date::now_seconds().saturating_add(left));
                }
            }
            let ended = match (row.quota_resets_at, row.waits_until) {
                (Some(at), _) => {
                    tracing::debug!(indexer_id = %id, error = %error.message, "a feed waits");
                    row.error = None;
                    Poll::QuotaSpent(at)
                }
                (None, Some(_)) => {
                    tracing::debug!(indexer_id = %id, error = %error.message, "a feed waits");
                    self.tracker_refused(id, &error.message, now).await;
                    row.error = None;
                    Poll::Paused
                }
                (None, None) => {
                    self.poll_failed(id, &error, now).await;
                    row.error = Some(error.message);
                    Poll::Failed
                }
            };
            row.seen = 0;
            row.matched = 0;
            let put_id = id.clone();
            self.inner
                .store
                .call(move |c| feed::put(c, &put_id, &row))
                .await?;
            self.inner.bus.nudge(Nudge::Feed {
                indexer_id: id.clone(),
            });
            return Ok(ended);
        }
        let gap = row.cursor.is_some() && !read.reached;
        let missed = (row.succeeded_at).map_or(0, |last_read| read.missed(last_read, now));
        let long_gap = gap && missed >= GAP_SEARCHED_FROM;
        row.cursor = read.cursor(row.cursor.take());
        self.indexer_worked(id, Worked::Read, now).await;
        let releases = read.releases;
        let unseen = self
            .inner
            .store
            .call(move |c| feed::unseen(c, releases))
            .await?;
        let seen = unseen.iter().map(|r| r.id.clone()).collect();
        tracing::debug!(
            indexer_id = %id,
            pages,
            max_pages,
            unseen = unseen.len(),
            reached = read.reached,
            gap,
            long_gap,
            "read a feed"
        );
        Ok(Poll::Read(Box::new(Polled {
            indexer_id: id.clone(),
            row,
            unseen,
            seen,
            gap,
            long_gap,
            pages,
        })))
    }

    async fn poll_failed(&self, id: &IndexerId, error: &OperationError, now: i64) {
        tracing::warn!(indexer_id = %id, error = %error.message, "polling a feed");
        metrics::counter!("bowerbird_new_releases_failures_total", "indexer" => id.to_string())
            .increment(1);
        if let Some(cause) = failing_cause(error) {
            self.indexer_failed(id, cause, error.message.clone()).await;
        } else if unanswered(error) {
            self.tracker_unanswered(id, &error.message, now).await;
        }
    }

    /// Stores a Feed's read once the pass judged it. `matched`: the pass's Releases that went
    /// to a Job; a ReleaseId includes its Indexer, so no two Feeds share one.
    async fn feed_read(
        &self,
        polled: Polled,
        matched: &HashSet<ReleaseId>,
        now: i64,
    ) -> Result<(), StoreError> {
        let Polled {
            indexer_id: id,
            mut row,
            seen,
            gap,
            long_gap,
            pages,
            ..
        } = polled;
        row.pages = pages;
        row.seen = u32::try_from(seen.len()).unwrap_or(u32::MAX);
        let matched = seen.iter().filter(|id| matched.contains(*id)).count();
        row.matched = u32::try_from(matched).unwrap_or(u32::MAX);
        let first = row.succeeded_at.is_none();
        row.error = None;
        row.succeeded_at = Some(now);
        row.gap_opened_at = gap.then_some(now);
        if long_gap {
            tracing::warn!(indexer_id = %id, pages, "the feed moved past its cursor");
        }
        // The first poll of an added Tracker, or a long stretch missed: what is missing may be there.
        let rested = (row.missing_searched_at)
            .is_none_or(|at| at.saturating_add(MISSING_SEARCH_REST) <= now);
        let missing = if first || (long_gap && rested) {
            row.missing_searched_at = Some(now);
            self.missing_searches(&id).await?
        } else {
            Vec::new()
        };
        let (kinds, spacing) = (self.kinds(), self.inner.settings.get().start_spacing());
        let (seen_count, matched_count) = (u64::from(row.seen), u64::from(row.matched));
        let forget_before = now.saturating_sub(feed::SEEN_FOR);
        let put_id = id.clone();
        let queued = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                feed::see(&transaction, &seen, now, forget_before)?;
                feed::put(&transaction, &put_id, &row)?;
                let queued =
                    task::queue_missing(&transaction, &kinds, &put_id, missing, now, spacing)?;
                transaction.commit()?;
                Ok(queued)
            })
            .await?;
        if queued > 0 {
            tracing::info!(indexer_id = %id, queued, "queued the staggered search");
            self.tasks_changed();
        }
        let indexer = id.to_string();
        metrics::counter!("bowerbird_feed_releases_seen_total", "indexer" => indexer.clone())
            .increment(seen_count);
        metrics::counter!("bowerbird_feed_releases_matched_total", "indexer" => indexer)
            .increment(matched_count);
        self.inner.bus.nudge(Nudge::Feed { indexer_id: id });
        Ok(())
    }

    /// Judges each placed Job's left `alternatives` as a Feed's new Releases against what is
    /// now held, then forgets them: one still better starts a Feed's Job (BEHAVIORS.md 3.3,
    /// 4.6). Judged again after a restart that cut this short; a Release joins a Job once.
    /// One Job's failure leaves its alternatives for the next round, not the others'. Each
    /// Job's are judged beside the round, as a file list can be read.
    pub(crate) async fn judge_left_alternatives(
        &self,
        now: i64,
        in_line: bool,
    ) -> Result<(), StoreError> {
        let left = self.inner.store.call(|c| job::left_alternatives(c)).await?;
        let judging = &self.inner.left_alternatives;
        judging.retain(|id| left.iter().any(|(job_id, _)| job_id == id));
        for (job_id, releases) in left {
            let (engine, id) = (self.clone(), job_id.clone());
            let work = async move { engine.judge_left(id, releases, now).await };
            judging.step(job_id, (), in_line, work).await;
        }
        Ok(())
    }

    async fn judge_left(&self, job_id: JobId, releases: Vec<Release>, now: i64) {
        let id = job_id.clone();
        let judged = match self.judge(releases, now, Rejects::Skip).await {
            Ok(_) => {
                self.inner
                    .store
                    .call(move |c| job::forget_alternatives(c, &id))
                    .await
            }
            Err(error) => Err(error),
        };
        match judged {
            Ok(()) => tracing::debug!(%job_id, "judged a placed job's alternatives"),
            Err(error) => {
                tracing::error!(%job_id, %error, "judging a placed job's alternatives");
            }
        }
    }

    /// Starts a Job for each Title the Releases bring something to, with the Releases its
    /// Profile accepts, or hands them to the Job already running for those Parts; returns
    /// those that went to a Job.
    async fn judge(
        &self,
        releases: Vec<Release>,
        now: i64,
        rejects: Rejects,
    ) -> Result<HashSet<ReleaseId>, StoreError> {
        if releases.is_empty() {
            return Ok(HashSet::new());
        }
        let releases: Arc<[Release]> = releases.into();
        if rejects == Rejects::Keep {
            self.refresh_not_listed(&releases, now).await?;
        }
        let targets = Arc::new(Targets::new(self.targets().await?));
        let indexers = (self.inner.plugins.indexers)();
        let released = releases.len();
        let mut found: HashMap<usize, Vec<Release>> = HashMap::new();
        let mut passed_over: HashMap<TitleId, Vec<FeedReject>> = HashMap::new();
        let named = {
            let (targets, releases) = (Arc::clone(&targets), Arc::clone(&releases));
            // Parses every Release: CPU work.
            tokio::task::spawn_blocking(move || {
                (releases.iter())
                    .map(|release| targets.named_in(release))
                    .collect::<Vec<_>>()
            })
            .await?
        };
        for (release, named) in releases.iter().zip(named) {
            for index in named {
                let title = &targets.targets[index].title;
                // A Tracker switched off or removed since the poll: its Release is left out, not
                // passed over, so it counts once the Tracker is on again.
                let Some(indexer) = indexers.get(&release.indexer_id) else {
                    continue;
                };
                if indexer.used_for(title) {
                    found.entry(index).or_default().push(release.clone());
                } else {
                    (passed_over.entry(title.id.clone()).or_default())
                        .push(FeedReject::passed_over(&title.id, release, now));
                }
            }
        }
        for (title_id, rejects) in passed_over {
            self.keep_feed_rejects(&title_id, rejects).await;
        }
        tracing::debug!(
            releases = released,
            targets = targets.targets.len(),
            named = found.len(),
            "judging the feeds' new releases"
        );
        // A Title's Targets in turn, and the Titles side by side: one can wait for a link, to
        // read a file list.
        let mut by_title: HashMap<&TitleId, Vec<(Target, Vec<Release>)>> = HashMap::new();
        for (index, releases) in found {
            let target = &targets.targets[index];
            let of_title = by_title.entry(&target.title.id).or_default();
            of_title.push((target.clone(), releases));
        }
        let offering = (by_title.into_values()).map(|of_title| async move {
            let mut matched = Vec::new();
            for (target, releases) in of_title {
                matched.extend(self.offer(target, releases, now, rejects).await?);
            }
            Ok::<_, StoreError>(matched)
        });
        let mut matched = HashSet::new();
        for offered in futures::future::join_all(offering).await {
            matched.extend(offered?);
        }
        Ok(matched)
    }

    /// Refreshes each show a Release names a season or episode of that its Title lacks and
    /// its Want would take, so the Release is judged against the fresh list. What the
    /// source still lacks is kept as a `not_listed` Feed reject before Decide keeps its own,
    /// which would carry no flag.
    async fn refresh_not_listed(
        &self,
        releases: &Arc<[Release]>,
        now: i64,
    ) -> Result<(), StoreError> {
        let shows = self.inner.store.call(|c| want::refreshed_shows(c)).await?;
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, show) in shows.iter().enumerate() {
            for name in show.release_names() {
                by_name.entry(name).or_default().push(index);
            }
        }
        let indexers = (self.inner.plugins.indexers)();
        let reading = Arc::clone(releases);
        // Parses every Release: CPU work.
        let naming = tokio::task::spawn_blocking(move || {
            let parser = bowerbird_profiles::parser::for_kind(Kind::Show);
            let mut naming = Vec::new();
            for (at, release) in reading.iter().enumerate() {
                let parsed = parser.parse_release(release);
                let mut shown: Vec<usize> = (parsed.titles.iter())
                    .flat_map(|name| by_name.get(&comparable(name)).into_iter().flatten())
                    .copied()
                    .collect();
                shown.sort_unstable();
                shown.dedup();
                if !shown.is_empty() {
                    naming.push((at, shown, parsed));
                }
            }
            naming
        })
        .await?;
        let mut named: BTreeMap<usize, Vec<(&Release, ParsedRelease)>> = BTreeMap::new();
        for (at, shown, parsed) in naming {
            let release = &releases[at];
            for index in shown {
                // A Tracker not used for the show: judge() keeps it as Passed over.
                let used = indexers.get(&release.indexer_id);
                if used.is_some_and(|indexer| indexer.used_for(&shows[index])) {
                    named
                        .entry(index)
                        .or_default()
                        .push((release, parsed.clone()));
                }
            }
        }
        for (index, found) in named {
            let title = shows[index].clone();
            let id = title.id.clone();
            let title_id = id.clone();
            let (want, mut parts) = self
                .inner
                .store
                .call(move |c| Ok((want::of_title(c, &title_id)?, want::parts(c, &title_id)?)))
                .await?;
            let Some(want) = want else {
                continue;
            };
            let not_listed = |parts: &[Part]| -> Vec<&Release> {
                (found.iter())
                    .filter(|(_, parsed)| names_not_listed(parsed, &want.scope, parts))
                    .map(|(release, _)| *release)
                    .collect()
            };
            if not_listed(&parts).is_empty() {
                continue;
            }
            if self.refresh_past_the_cache(title, now).await? {
                let title_id = id.clone();
                parts = self
                    .inner
                    .store
                    .call(move |c| want::parts(c, &title_id))
                    .await?;
            }
            let still: Vec<FeedReject> = (not_listed(&parts).into_iter())
                .map(|release| FeedReject::not_listed(&id, release, now))
                .collect();
            if !still.is_empty() {
                tracing::info!(title_id = %id, releases = still.len(),
                    "a feed named episodes the source does not list");
            }
            self.keep_feed_rejects(&id, still).await;
        }
        Ok(())
    }

    /// Hands the Title's running Jobs, but those `judging` them already, what a search found
    /// for their Parts, as a Feed's.
    pub(crate) async fn offer_to_jobs(
        &self,
        title_id: &TitleId,
        judging: &[JobId],
        releases: Vec<Release>,
        now: i64,
    ) -> Result<(), StoreError> {
        if releases.is_empty() {
            return Ok(());
        }
        for target in self.targets().await? {
            let takes = |row: &JobRow| {
                (row.job.choosing() || row.chosen()) && !judging.contains(&row.job.id)
            };
            if target.title.id == *title_id && target.job.as_ref().is_some_and(takes) {
                self.offer(target, releases.clone(), now, Rejects::Skip)
                    .await?;
            }
        }
        Ok(())
    }

    /// Hands the Releases the Target's Profile accepts to its Job, which collects them,
    /// keeps them as alternatives while downloading or, not yet judged, judges them with
    /// what it was offered or, yet to search, with what it finds; without one,
    /// starts the Jobs [`decide::jobs`] splits them into. Answers those that went to a Job.
    /// The Job is written only while its Title's Profile, its `choose_at` and its state are
    /// as read: otherwise they are judged again on a fresh read, so a Profile change that
    /// committed meanwhile governs.
    async fn offer(
        &self,
        mut target: Target,
        releases: Vec<Release>,
        now: i64,
        rejects: Rejects,
    ) -> Result<Vec<ReleaseId>, StoreError> {
        loop {
            let Some(Accepted {
                judged,
                wait_for_better,
                order,
                profile,
            }) = self
                .accepted(&target, releases.clone(), now, rejects)
                .await?
            else {
                return Ok(Vec::new());
            };
            let Some(row) = target.job.clone() else {
                let passed: Vec<FeedReject> = (judged.iter())
                    .map(|judged| FeedReject::not_loaded(&target.title.id, &judged.release, now))
                    .collect();
                let mut started = Vec::new();
                for (held, judged) in decide::jobs(judged) {
                    let ids = judged.iter().map(|j| j.release.id.clone());
                    let ids: Vec<_> = ids.collect();
                    let offered = judged.into_iter().map(|judged| judged.release).collect();
                    let start = vec![(target.title.id.clone(), held.clone(), Asks::Followed)];
                    if self.start_jobs(start, offered).await? > 0 {
                        tracing::info!(title_id = %target.title.id, title = %target.title.name,
                            parts = ?held, "a feed offered something wanted");
                        started.extend(ids);
                    }
                }
                if started.is_empty() {
                    let id = target.title.id.clone();
                    let unplaceable = self.unplaceable([id.clone()].into()).await?;
                    if matches!(unplaceable.get(&id), Some(Unplaceable::NotLoaded(_))) {
                        self.keep_feed_rejects(&id, passed).await;
                    }
                }
                return Ok(started);
            };
            let ids: Vec<_> = judged.iter().map(|j| j.release.id.clone()).collect();
            // A downloading Job keeps its best alternatives: rank what it kept beside these.
            // Not `decide::best_first`: `job::offer` merges against the alternatives it reads in its
            // own transaction, so it needs a Rank per id.
            let mut ranks: HashMap<ReleaseId, Rank> = HashMap::new();
            if row.chosen() {
                let kept = self
                    .accepted(&target, row.alternatives.clone(), now, Rejects::Skip)
                    .await?;
                for kept in kept.iter().flat_map(|kept| &kept.judged) {
                    ranks.insert(kept.release.id.clone(), kept.rank());
                }
            }
            for judged in &judged {
                ranks.insert(judged.release.id.clone(), judged.rank());
            }
            let collect = row.job.choosing().then(|| {
                let published = |judged: &Judged| {
                    (judged.release.published_at.as_deref())
                        .and_then(date::seconds)
                        .unwrap_or(now)
                };
                let ranking = Ranking {
                    profile,
                    kind: target.title.kind,
                    languages: self.languages(&target.title),
                    order,
                };
                decide::collect(&judged, published, wait_for_better, now, ranking)
            });
            let offered: Vec<Release> = judged.into_iter().map(|judged| judged.release).collect();
            let (parts, profile_id) = (target.wanted.clone(), target.profile_id.clone());
            let job = row.job;
            let moved = self
                .inner
                .store
                .call(move |c| {
                    let transaction = c.transaction()?;
                    let joined = !job::judged_stale(&transaction, &job, Some(&profile_id))?
                        && match &collect {
                            Some(collect) => {
                                job::collect(&transaction, &job.id, &parts, collect)?;
                                true
                            }
                            None => job::offer(&transaction, &job.id, &offered, &ranks)?,
                        };
                    if !joined {
                        let title = want::title(&transaction, &job.title_id)?;
                        let parts = want::parts(&transaction, &job.title_id)?;
                        return Ok(Some((title, parts, job::get(&transaction, &job.id)?)));
                    }
                    transaction.commit()?;
                    Ok(None)
                })
                .await?;
            let Some((title, title_parts, latest)) = moved else {
                tracing::info!(title_id = %target.title.id, title = %target.title.name,
                    "a feed offered something to a running job");
                return Ok(ids);
            };
            // A Job that chose or ended meanwhile keeps its choice.
            if !latest.job.choosing()
                && !latest.unjudged()
                && !latest.search_open()
                && !latest.chosen()
            {
                tracing::debug!(job_id = %latest.job.id, stage = %latest.job.stage,
                    "a feed's offer came after the job chose; dropped");
                return Ok(Vec::new());
            }
            // A Title without a Profile wants nothing.
            let Some(profile_id) = title.profile_id.clone() else {
                return Ok(Vec::new());
            };
            tracing::info!(job_id = %latest.job.id, "the job or its title changed while judging; judging again");
            target.profile_id = profile_id;
            target.title = title;
            target.parts = title_parts;
            target.job = Some(latest);
        }
    }

    /// Decide over the Releases for the Target: every accepted Release, which the Job
    /// judges again with its step results. A Job that chose also keeps a pack refused only for
    /// bringing one episode: once placed, others may want it too. The rejected become Feed
    /// rejects while the Title's Want is open.
    async fn accepted(
        &self,
        target: &Target,
        releases: Vec<Release>,
        now: i64,
        rejects: Rejects,
    ) -> Result<Option<Accepted>, StoreError> {
        let profile = match self.inner.plugins.profiles.compiled(&target.profile_id) {
            Ok(profile) => profile,
            Err(error) => {
                tracing::warn!(profile_id = %target.profile_id, %error,
                    "a feed's releases skipped: no profile to judge them");
                return Ok(None);
            }
        };
        let wait_for_better = self.wait_for_better();
        self.read_file_lists(
            &target.title,
            &target.parts,
            &target.wanted,
            releases.clone(),
            Some(&target.title.id),
        )
        .await;
        let parts = target.parts.clone();
        let inputs = self
            .inner
            .store
            .call(move |c| decide_inputs(c, &parts))
            .await?;
        let title = target.title.clone();
        let parts = target.parts.clone();
        let wanted = target.wanted.clone();
        let order = decide::tracker_order(self.inner.plugins.indexers.as_ref(), &target.title);
        let used = decide::used(self.inner.plugins.indexers.as_ref(), &target.title);
        let languages = self.languages(&title);
        let allow_unchecked_files = self.allow_unchecked_files();
        let names = self.name_checks();
        // Decide parses and judges every Release: CPU work.
        let decided = tokio::task::spawn_blocking(move || {
            let wanted = Wanted {
                title: &title,
                languages: &languages,
                allow_unchecked_files,
                names,
                job_parts: &wanted,
                pack_for: None,
                parts: &parts,
                orders: &Orders::new(&inputs.orders, &parts),
                on_disk: &inputs.on_disk,
                incomplete: &inputs.incomplete,
                sharing: &inputs.sharing,
                refused: &inputs.refused,
                running: &inputs.running,
                holders: &inputs.holders,
                uncounted: &inputs.uncounted,
                left_out: &inputs.left_out,
                same_named: &inputs.same_named,
                file_lists: &inputs.file_lists,
                in_client: &inputs.in_client,
            };
            let parser = bowerbird_profiles::parser::for_kind(title.kind);
            let decided = decide::decide(parser, &profile, &wanted, &order, &used, releases);
            (decided, order, profile)
        })
        .await;
        let ((judged, best), order, profile) = match decided {
            Ok(decided) => decided,
            Err(error) => {
                tracing::warn!(title = %target.title.name, %error,
                    "a feed's releases skipped: judging them failed");
                return Ok(None);
            }
        };
        if rejects == Rejects::Keep {
            self.keep_rejects(&target.title.id, &judged, now).await;
        }
        if best.is_none() {
            self.recognize(&judged).await;
        }
        let chosen = target.job.as_ref().is_some_and(JobRow::chosen);
        let judged: Vec<Judged> = judged
            .into_iter()
            .filter(|judged| {
                judged.outcome == StepOutcome::Accepted
                    || (chosen && judged.ruled_out == Some(RuledOut::OneMissing))
            })
            .collect();
        if judged.is_empty() {
            return Ok(None);
        }
        Ok(Some(Accepted {
            judged,
            wait_for_better,
            order,
            profile,
        }))
    }

    /// A failure is logged, not passed on: it must not stop the Feed's Releases being judged.
    async fn keep_rejects(&self, title_id: &TitleId, judged: &[Judged], now: i64) {
        let rejects: Vec<FeedReject> = judged
            .iter()
            .filter(|judged| judged.outcome == StepOutcome::Rejected)
            .map(|judged| FeedReject::of(title_id, &judged.release, now))
            .collect();
        self.keep_feed_rejects(title_id, rejects).await;
    }

    /// Kept while the Title's Want is open. A failure is logged, as in [`Self::keep_rejects`].
    async fn keep_feed_rejects(&self, title_id: &TitleId, rejects: Vec<FeedReject>) {
        if rejects.is_empty() {
            return;
        }
        let id = title_id.clone();
        let kept = self
            .inner
            .store
            .call(move |c| {
                if want::is_open(c, &id)? {
                    feed_reject::keep(c, &rejects)?;
                }
                Ok(())
            })
            .await;
        if let Err(error) = kept {
            tracing::error!(%title_id, %error, "keeping a feed's rejected releases");
        }
    }

    /// Every Title with missing Parts or held files a Release may replace, and every choosing
    /// Job, whose Parts the others leave out. A Feed costs no Tracker call, so it judges every
    /// held file, wanting better or not.
    async fn targets(&self) -> Result<Vec<Target>, StoreError> {
        let profiles = self.inner.plugins.profiles.clone();
        self.inner
            .store
            .call(move |c| {
                let joinable = job::joinable(c)?;
                let mut wanted = want::missing(c)?;
                wanted.extend(feed_replaceable(c, &profiles)?);
                let mut by_title: Vec<(TitleId, Target)> = Vec::new();
                for part in wanted {
                    let held = |row: &JobRow| row.job.part_ids.contains(&part.part.id);
                    if joinable.iter().any(held) {
                        continue;
                    }
                    let title_id = part.part.title_id.clone();
                    if let Some((_, target)) = by_title.iter_mut().find(|(id, _)| *id == title_id) {
                        target.wanted.push(part.part.id);
                        continue;
                    }
                    let target = Target {
                        profile_id: part.profile_id,
                        title: want::title(c, &title_id)?,
                        parts: want::parts(c, &title_id)?,
                        wanted: vec![part.part.id],
                        job: None,
                    };
                    by_title.push((title_id, target));
                }
                let mut targets: Vec<Target> =
                    by_title.into_iter().map(|(_, target)| target).collect();
                for row in joinable {
                    let title = want::title(c, &row.job.title_id)?;
                    let Some(profile_id) = title.profile_id.clone() else {
                        continue;
                    };
                    targets.push(Target {
                        profile_id,
                        parts: want::parts(c, &title.id)?,
                        title,
                        wanted: row.job.part_ids.clone(),
                        job: Some(row),
                    });
                }
                Ok(targets)
            })
            .await
    }
    pub async fn feeds(&self) -> Result<Vec<Feed>, StoreError> {
        let indexers = (self.inner.plugins.indexers)();
        let rows = self.inner.store.read(|c| feed::all(c)).await?;
        let mut feeds = Vec::new();
        for (id, indexer) in indexers {
            let stored = rows.iter().find(|stored| stored.indexer_id == id);
            let row = stored.map(|stored| stored.row.clone()).unwrap_or_default();
            let has_feed = indexer.has_feed();
            let read = row.polled_at.is_some() && row.polled_at == row.succeeded_at;
            feeds.push(Feed {
                indexer_id: id,
                has_feed,
                polled_at: row.polled_at.map(date::timestamp),
                error: row.error,
                quota_resets_at: row.quota_resets_at.map(date::timestamp),
                waits_until: row.waits_until.map(date::timestamp),
                failing: stored.and_then(|stored| stored.failing.clone()),
                unanswered_since: stored
                    .and_then(|stored| stored.unanswered_since)
                    .map(date::timestamp),
                worked_at: stored
                    .and_then(|stored| stored.worked_at)
                    .map(date::timestamp),
                seen: read.then_some(row.seen),
                matched: read.then_some(row.matched),
                dropped: row.dropped,
                gap_open: row.gap_opened_at.is_some(),
                gap_opened_at: row.gap_opened_at.map(date::timestamp),
            });
        }
        Ok(feeds)
    }
}

/// Whether `parsed` names a season or episode `parts` lack that `scope` would take once the
/// source lists it. A name with only an air date or an Absolute number names neither.
fn names_not_listed(parsed: &ParsedRelease, scope: &Scope, parts: &[Part]) -> bool {
    let announced = Announced::Later.given(Kind::Show, parts.is_empty());
    let takes = |season| scope.includes_season(Some(season), announced);
    if parsed.numbers.is_empty() {
        return (parsed.seasons.iter())
            .any(|&season| takes(season) && !parts.iter().any(|part| part.season == Some(season)));
    }
    let [season] = parsed.seasons[..] else {
        return false;
    };
    parsed.numbers.iter().any(|&number| {
        takes(season)
            && !(parts.iter())
                .any(|part| part.season == Some(season) && part.number == Some(number))
    })
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::PartId;
    use bowerbird_core::plugin::ReleaseDates;
    use bowerbird_core::{PartState, Selection};

    use super::*;

    fn episode(season: u32, number: u32) -> Part {
        Part {
            id: PartId::generate(),
            title_id: TitleId::generate(),
            state: PartState::Missing,
            season: Some(season),
            number: Some(number),
            name: None,
            release_dates: ReleaseDates::default(),
            absolute: None,
            tvdb_id: None,
        }
    }

    #[test]
    fn a_name_is_not_listed_when_the_scope_would_take_what_the_title_lacks() {
        let parse = |name: &str| bowerbird_profiles::parser::for_kind(Kind::Show).parse(name);
        let follows = Scope::default();
        let whole_only = Scope {
            future: false,
            ..Scope::default()
        };
        let season_2 = Scope {
            selection: Selection::Chosen {
                seasons: [2].into(),
                seasonless: false,
            },
            future: false,
            specials: false,
        };
        let s1 = [episode(1, 1), episode(1, 2)];
        let cases = [
            ("Show.S01.1080p-G", &follows, &[][..], true),
            ("Show.S01.1080p-G", &follows, &s1[..], false),
            ("Show.S01E02.1080p-G", &follows, &s1[..], false),
            ("Show.S01E03.1080p-G", &follows, &s1[..], true),
            ("Show.S02.1080p-G", &follows, &s1[..], true),
            ("Show.S02.1080p-G", &whole_only, &s1[..], false),
            ("Show.S01E01.1080p-G", &whole_only, &[][..], true),
            ("Show.S02E01.1080p-G", &season_2, &s1[..], true),
            ("Show.S03E01.1080p-G", &season_2, &s1[..], false),
            ("Show.2025.03.01.1080p-G", &follows, &[][..], false),
        ];
        for (name, scope, parts, not_listed) in cases {
            assert_eq!(
                names_not_listed(&parse(name), scope, parts),
                not_listed,
                "{name}"
            );
        }
    }
}

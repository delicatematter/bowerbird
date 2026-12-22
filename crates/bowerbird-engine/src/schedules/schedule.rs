use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bowerbird_core::Span;
use bowerbird_core::id::{IndexerId, ScheduleId, ScheduleRunId};
use bowerbird_core::schedule::{self, RunCause, ScheduleName};
use bowerbird_core::store::{Store, StoreError, event_log, record};
use bowerbird_core::{ErrorKind, Event, EventBus, Nudge, OperationError, date};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::schedules::defaults::{SCHEDULE_DEFAULTS, ScheduleDefault};

/// Runs kept per Schedule.
const KEEP_RUNS: i64 = 10;
/// The loop looks again at least this often, in clock seconds, in case the clock jumped.
const LOOK_AGAIN: i64 = 60;

/// One run as the work sees it.
#[derive(Debug, Clone, Copy)]
pub struct Run {
    /// Unix seconds.
    pub started_at: i64,
    /// Asked for with `schedule_run`, rather than on time.
    pub asked: bool,
    pub cause: Option<RunCause>,
}

/// What a run did, in a few words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub said: String,
    /// Log no `schedule_ran`, only the `schedule_run` row.
    pub nothing: bool,
    /// Unix seconds: when the first spent daily quota the run met resets.
    pub quota_resets_at: Option<i64>,
}

impl Outcome {
    pub fn nothing_if(nothing: bool, said: impl Into<String>) -> Self {
        Self {
            said: said.into(),
            nothing,
            quota_resets_at: None,
        }
    }
}

/// A Schedule's work: what it did, or why it failed.
pub type Work =
    Arc<dyn Fn(Run) -> Pin<Box<dyn Future<Output = Result<Outcome, String>> + Send>> + Send + Sync>;

pub fn work<F, Fut>(f: F) -> Work
where
    F: Fn(Run) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<Outcome, String>> + Send + 'static,
{
    Arc::new(move |run| Box::pin(f(run)))
}

/// A Schedule as the operations answer it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Schedule {
    pub id: ScheduleId,
    pub name: ScheduleName,
    pub description: String,
    pub on: bool,
    /// On exactly while its feature is set up: `schedule_set` cannot switch it.
    pub follows: bool,
    pub when: Span,
    /// RFC 3339, UTC. Absent while off.
    pub next_run_at: Option<String>,
    /// RFC 3339, UTC: when the run going on now started. Absent when none is.
    pub running_since: Option<String>,
    /// The last few, newest first; the first may still be running.
    pub runs: Vec<ScheduleRun>,
}

/// A Schedule as a caller names it: by its name, as a person would, or by its id.
#[derive(Debug, Clone, PartialEq, Eq, JsonSchema)]
#[schemars(untagged)]
pub enum ScheduleRef {
    Name(ScheduleName),
    Id(ScheduleId),
}

impl ScheduleRef {
    fn names(&self, schedule: &ScheduleRecord) -> bool {
        match self {
            Self::Name(name) => schedule.name == *name,
            Self::Id(id) => schedule.id == *id,
        }
    }
}

impl std::fmt::Display for ScheduleRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Name(name) => name.fmt(f),
            Self::Id(id) => id.fmt(f),
        }
    }
}

// By hand: serde's untagged error names neither the names nor the id's shape.
impl<'de> Deserialize<'de> for ScheduleRef {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        if let Ok(name) = text.parse() {
            return Ok(Self::Name(name));
        }
        text.parse().map(Self::Id).map_err(|_| {
            let names: Vec<&str> = ScheduleName::ALL.iter().map(|n| n.as_str()).collect();
            serde::de::Error::custom(format!(
                "{text:?} is no Schedule: give its name ({}) or its id",
                names.join(", ")
            ))
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ScheduleRun {
    pub id: ScheduleRunId,
    pub schedule_id: ScheduleId,
    /// RFC 3339, UTC.
    pub started_at: String,
    /// RFC 3339, UTC; absent while it runs.
    pub finished_at: Option<String>,
    pub failed: bool,
    /// What it did, or why it failed, in a few words; absent while it runs.
    pub outcome: Option<String>,
    /// The Caller of `schedule_run`; absent when it ran on time.
    pub by: Option<String>,
    /// What started it, when neither its time nor a Caller did.
    pub cause: Option<RunCause>,
    /// RFC 3339, UTC: when the first Tracker's spent daily quota that kept it waiting resets;
    /// absent when none did. Waiting is no failure.
    #[serde(default)]
    pub quota_resets_at: Option<String>,
}

/// A Schedule as stored; [`Schedule`] adds its description and runs.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ScheduleRecord {
    id: ScheduleId,
    name: ScheduleName,
    on: bool,
    #[serde(deserialize_with = "schedule::read_when")]
    when: Span,
    /// Unix seconds.
    #[serde(with = "date::stored_option")]
    next_run_at: Option<i64>,
}

/// Every Schedule, its work, and what runs now. Cheap to clone.
#[derive(Clone)]
pub struct Schedules {
    inner: Arc<Inner>,
}

struct Inner {
    store: Store,
    bus: EventBus,
    defaults: Vec<(ScheduleDefault, Work)>,
    /// The runs going on, by name, with when each started: a name here keeps out a
    /// second run.
    running: Mutex<HashMap<ScheduleName, i64>>,
    wake: Notify,
    trackers_on: TrackersOn,
    follows: Follows,
    first_tracker: Mutex<FirstTracker>,
    new_feeds: Mutex<NewFeeds>,
}

/// The Trackers on now, each with whether it has a Feed: `missing_search` answers
/// `no Tracker` by none on.
pub type TrackersOn = Arc<dyn Fn() -> BTreeMap<IndexerId, bool> + Send + Sync>;
/// Whether the feature a Schedule follows ([`ScheduleDefault::follows`]) is set up now; `None` for a
/// Schedule that follows none.
pub type Follows = Arc<dyn Fn(ScheduleName) -> Option<bool> + Send + Sync>;

/// `missing_search` runs once when no Tracker is on and then one is (#2216). `were` starts
/// as the start found it, so a restart runs nothing.
struct FirstTracker {
    were: bool,
    due: bool,
}

/// `new_releases` runs at once when a Feed is on that was not at the last look (#2636).
/// `seen` starts empty, so a start reads every Feed.
#[derive(Default)]
struct NewFeeds {
    seen: BTreeSet<IndexerId>,
    due: bool,
}

impl Schedules {
    /// `works` gives each Schedule its work.
    pub fn new(
        store: Store,
        bus: EventBus,
        works: impl Fn(ScheduleName) -> Work,
        trackers_on: TrackersOn,
        follows: Follows,
    ) -> Self {
        let defaults = SCHEDULE_DEFAULTS
            .iter()
            .copied()
            .map(|default| (default, works(default.name)))
            .collect();
        Self {
            inner: Arc::new(Inner {
                store,
                bus,
                defaults,
                running: Mutex::default(),
                wake: Notify::new(),
                first_tracker: Mutex::new(FirstTracker {
                    were: !trackers_on().is_empty(),
                    due: false,
                }),
                new_feeds: Mutex::default(),
                trackers_on,
                follows,
            }),
        }
    }

    /// For the life of the process; only `serve` starts it, before it answers a call. A
    /// Schedule due while Bowerbird was down runs once now, not once per slot it missed.
    pub async fn start(&self) {
        if let Err(error) = self.end_interrupted().await {
            tracing::error!(%error, "ending interrupted Schedule runs");
        }
        let schedules = self.clone();
        tokio::spawn(async move {
            loop {
                let now = date::now_seconds();
                let wait = match schedules.start_due(now).await {
                    Ok(next) => next.map_or(LOOK_AGAIN, |at| (at - now).clamp(1, LOOK_AGAIN)),
                    Err(error) => {
                        tracing::error!(%error, "starting due Schedules");
                        LOOK_AGAIN
                    }
                };
                let wait = Duration::from_secs(wait.unsigned_abs());
                tokio::select! {
                    () = schedules.inner.wake.notified() => {}
                    () = tokio::time::sleep(wait) => {}
                }
            }
        });
    }

    /// Starts every Schedule that is on and due at `now` and waits for those runs: for
    /// tests on the test clock.
    #[cfg(feature = "testing")]
    pub async fn run_due_at(&self, now: i64) -> Result<Vec<ScheduleRun>, StoreError> {
        let (started, _) = self.start_runs(now).await?;
        let mut runs = Vec::new();
        for handle in started {
            if let Ok(run) = handle.await {
                runs.push(run);
            }
        }
        Ok(runs)
    }

    /// Starts what is due; answers the earliest next run of one not running.
    async fn start_due(&self, now: i64) -> Result<Option<i64>, StoreError> {
        Ok(self.start_runs(now).await?.1)
    }

    async fn start_runs(
        &self,
        now: i64,
    ) -> Result<(Vec<JoinHandle<ScheduleRun>>, Option<i64>), StoreError> {
        let rows = self.records(now).await?;
        let trackers = (self.inner.trackers_on)();
        let first_tracker = self.first_tracker_due(!trackers.is_empty());
        let new_feed = self.new_feed_due(&trackers);
        let mut started = Vec::new();
        let mut next = None::<i64>;
        for (record, (_, work)) in rows {
            let cause = (first_tracker && record.name == ScheduleName::MissingSearch)
                .then_some(RunCause::FirstTracker);
            let feed = new_feed && record.name == ScheduleName::NewReleases;
            let Some(at) = record.next_run_at.filter(|_| record.on) else {
                self.at_once_ran(cause, feed);
                continue;
            };
            // Kept due: it starts once the run going on ends.
            if self.is_running(record.name) {
                continue;
            }
            if at > now && cause.is_none() && !feed {
                next = Some(next.map_or(at, |next| next.min(at)));
                continue;
            }
            match self.begin(&record, work, now, None, cause).await {
                Ok((_, handle)) => {
                    self.at_once_ran(cause, feed);
                    started.push(handle);
                }
                // `schedule_run` started it since `is_running`; looked at again within `LOOK_AGAIN`.
                Err(error) if error.kind == ErrorKind::Conflict => {
                    tracing::debug!(schedule = %record.name, %error, "due, running already");
                }
                Err(error) => tracing::error!(schedule = %record.name, %error, "starting a run"),
            }
        }
        Ok((started, next))
    }

    /// Whether `missing_search` is owed its first Tracker's run. A Tracker gone again
    /// before it starts owes none.
    fn first_tracker_due(&self, any: bool) -> bool {
        let Ok(mut first) = self.inner.first_tracker.lock() else {
            return false;
        };
        first.due = any && (first.due || !first.were);
        first.were = any;
        first.due
    }

    /// Whether `new_releases` is owed a run for a Feed on since the last look. Every Feed gone
    /// again before it starts owes none.
    fn new_feed_due(&self, trackers: &BTreeMap<IndexerId, bool>) -> bool {
        let feeds: BTreeSet<IndexerId> = (trackers.iter())
            .filter(|(_, feed)| **feed)
            .map(|(id, _)| id.clone())
            .collect();
        let Ok(mut new) = self.inner.new_feeds.lock() else {
            return false;
        };
        new.due = !feeds.is_empty() && (new.due || !feeds.is_subset(&new.seen));
        new.seen = feeds;
        new.due
    }

    /// The first Tracker's `missing_search` run (`cause`) or a new Feed's `new_releases` run
    /// (`feed`) started, or is owed no more: that Schedule is off.
    fn at_once_ran(&self, cause: Option<RunCause>, feed: bool) {
        if cause.is_some()
            && let Ok(mut first) = self.inner.first_tracker.lock()
        {
            first.due = false;
        }
        if feed && let Ok(mut new) = self.inner.new_feeds.lock() {
            new.due = false;
        }
    }

    /// Looks again now. A saved Tracker counts once the Indexers rebuild, so the run may
    /// wait for the next look.
    pub fn wake(&self) {
        self.inner.wake.notify_one();
    }

    fn is_running(&self, name: ScheduleName) -> bool {
        self.inner
            .running
            .lock()
            .map_or(true, |running| running.contains_key(&name))
    }

    /// Records the run, counts the next one from its start, and runs the work in a
    /// task of its own, so a panic in it still ends the run. Answers the run as started.
    async fn begin(
        &self,
        schedule: &ScheduleRecord,
        work: &Work,
        now: i64,
        by: Option<String>,
        cause: Option<RunCause>,
    ) -> Result<(ScheduleRun, JoinHandle<ScheduleRun>), OperationError> {
        let work = Arc::clone(work);
        let claim = self.claim(schedule.name, now)?;
        let asked = by.is_some();
        let next = schedule
            .on
            .then(|| schedule::next_after(schedule.when, now));
        let run = ScheduleRun {
            id: ScheduleRunId::generate(),
            schedule_id: schedule.id.clone(),
            started_at: date::timestamp(now),
            finished_at: None,
            failed: false,
            outcome: None,
            by,
            cause,
            quota_resets_at: None,
        };
        let started = run.clone();
        let (schedule_id, when) = (schedule.id.clone(), schedule.when);
        let recorded = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                write_run(&transaction, &run)?;
                // Guarded: a `schedule_set` since `records()` read it keeps its own timing.
                let mut moved_on = false;
                if let Some(next) = next
                    && let Some(mut stored) = read_schedule(&transaction, &schedule_id)?
                    && stored.on
                    && stored.when == when
                {
                    stored.next_run_at = Some(next);
                    write_schedule(&transaction, &stored)?;
                    moved_on = true;
                }
                transaction.commit()?;
                Ok(moved_on)
            })
            .await;
        let moved_on = recorded?;
        tracing::debug!(
            schedule = %schedule.name,
            asked,
            late = (schedule.next_run_at)
                .filter(|_| !asked && cause.is_none())
                .map(|at| now.saturating_sub(at)),
            next,
            next_not_written = next.is_some() && !moved_on,
            "a Schedule's run started"
        );
        self.inner.bus.nudge(Nudge::Schedule {
            schedule_id: schedule.id.clone(),
            running: true,
        });
        let schedules = self.clone();
        let begun = started.clone();
        let handle = tokio::spawn(async move {
            let job = tokio::spawn(work(Run {
                started_at: now,
                asked,
                cause,
            }));
            let result = match job.await {
                Ok(result) => result,
                Err(error) => Err(format!("the run panicked: {error}")),
            };
            schedules.finish(claim, begun, result).await
        });
        Ok((started, handle))
    }

    async fn finish(
        &self,
        claim: Claim,
        started: ScheduleRun,
        result: Result<Outcome, String>,
    ) -> ScheduleRun {
        let ScheduleRun {
            id: run_id,
            schedule_id,
            started_at,
            by,
            cause,
            ..
        } = started;
        let name = claim.name;
        let finished_at = date::now_seconds();
        let (failed, outcome, nothing, quota_resets_at) = match result {
            Ok(Outcome {
                said,
                nothing,
                quota_resets_at,
            }) => (false, said, nothing, quota_resets_at),
            Err(why) => (true, why, false, None),
        };
        if failed {
            tracing::warn!(schedule = %name, %outcome, "a Schedule's run failed");
        } else {
            tracing::info!(schedule = %name, %outcome, "a Schedule ran");
        }
        let run = ScheduleRun {
            id: run_id.clone(),
            schedule_id: schedule_id.clone(),
            started_at,
            finished_at: Some(date::timestamp(finished_at)),
            failed,
            outcome: Some(outcome.clone()),
            by: by.clone(),
            cause,
            quota_resets_at: quota_resets_at.map(date::timestamp),
        };
        let event = (!nothing).then(|| Event::ScheduleRan {
            schedule_id: schedule_id.clone(),
            schedule: name,
            run_id,
            by,
            cause,
            started_at: run.started_at.clone(),
            failed,
            outcome,
        });
        let nudge = Nudge::Schedule {
            schedule_id: schedule_id.clone(),
            running: false,
        };
        let stored = run.clone();
        let logged = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                write_run(&transaction, &stored)?;
                transaction.execute(
                    "DELETE FROM schedule_run WHERE schedule_id = ?1 AND id NOT IN \
                     (SELECT id FROM schedule_run WHERE schedule_id = ?1 \
                      ORDER BY json_extract(body, '$.started_at') DESC, id DESC LIMIT ?2)",
                    params![schedule_id.as_str(), KEEP_RUNS],
                )?;
                let logged = event
                    .map(|event| event_log::append(&transaction, &event))
                    .transpose()?;
                transaction.commit()?;
                // Released while the store's one connection is held: whoever reads the run
                // as ended finds the Schedule free to run again (#1588).
                drop(claim);
                Ok(logged)
            })
            .await;
        match logged {
            Ok(Some(logged)) => self.inner.bus.publish(logged),
            Ok(None) => self.inner.bus.nudge(nudge),
            Err(error) => tracing::error!(schedule = %name, %error, "recording a run"),
        }
        self.inner.wake.notify_one();
        run
    }

    /// Marks the Schedule running from `now` until the [`Claim`] drops; refused while a run
    /// of it is.
    fn claim(&self, name: ScheduleName, now: i64) -> Result<Claim, OperationError> {
        let mut running = self.inner.running.lock().map_err(|_| {
            OperationError::new(ErrorKind::Internal, "the running Schedules are unusable")
        })?;
        if let Some(&since) = running.get(&name) {
            return Err(overlap(name, since));
        }
        running.insert(name, now);
        Ok(Claim {
            schedules: self.clone(),
            name,
        })
    }

    /// Before any run starts, so an unfinished run is one the last process stopped in the
    /// middle of: ended as failed, so none shows running.
    async fn end_interrupted(&self) -> Result<(), StoreError> {
        let ids: Vec<ScheduleId> = (self.records(date::now_seconds()).await?)
            .into_iter()
            .map(|(schedule, _)| schedule.id)
            .collect();
        let now = date::now_seconds();
        self.inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                for id in &ids {
                    end_unfinished(&transaction, id, now)?;
                }
                transaction.commit()?;
                Ok(())
            })
            .await
    }

    /// Every Schedule, seeded on first sight, in [`SCHEDULE_DEFAULTS`]'s order.
    pub async fn list(&self) -> Result<Vec<Schedule>, StoreError> {
        let rows = self.records(date::now_seconds()).await?;
        let mut schedules = Vec::new();
        for (schedule, (default, _)) in rows {
            schedules.push(self.schedule(schedule, default).await?);
        }
        Ok(schedules)
    }

    /// Switches a Schedule on or off, or retimes it. Turned on or retimed, it next runs one
    /// `when` from now. Answers what changed in words, e.g. `on · every 2h`: the `on`
    /// and `when` it already has change nothing, answer `None` and log nothing.
    pub async fn set(
        &self,
        id: &ScheduleRef,
        on: Option<bool>,
        when: Option<Span>,
        by: String,
    ) -> Result<(Schedule, Option<String>), OperationError> {
        if let Some(when) = when {
            schedule::check(when)
                .map_err(|why| OperationError::new(ErrorKind::InvalidInput, why))?;
        }
        let (mut schedule, (default, _)) = self.record(id).await?;
        if let (Some(on), Some(feature)) = (on, default.follows)
            && on != schedule.on
        {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("on: {} is on exactly while {feature}", schedule.name),
            ));
        }
        let on = on.filter(|on| *on != schedule.on);
        let when = when.filter(|when| *when != schedule.when);
        if on.is_none() && when.is_none() && (!schedule.on || schedule.next_run_at.is_some()) {
            return Ok((self.schedule(schedule, default).await?, None));
        }
        let mut change: Vec<String> = Vec::new();
        if let Some(on) = on {
            change.push(if on { "on" } else { "off" }.into());
        }
        if let Some(when) = when {
            change.push(format!("every {when}"));
        }
        if change.is_empty() {
            change.push("next run set".into());
        }
        let now = date::now_seconds();
        let turned_on = on == Some(true);
        if let Some(on) = on {
            schedule.on = on;
        }
        if let Some(when) = when {
            schedule.when = when;
        }
        if !schedule.on {
            schedule.next_run_at = None;
        } else if turned_on || when.is_some() || schedule.next_run_at.is_none() {
            schedule.next_run_at = Some(schedule::next_after(schedule.when, now));
        }
        let event = Event::ScheduleChanged {
            schedule_id: schedule.id.clone(),
            schedule: schedule.name,
            by,
            on: schedule.on,
            when: schedule.when,
            next_run_at: schedule.next_run_at.map(date::timestamp),
        };
        let stored = schedule.clone();
        let logged = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                write_schedule(&transaction, &stored)?;
                let logged = event_log::append(&transaction, &event)?;
                transaction.commit()?;
                Ok(logged)
            })
            .await?;
        self.inner.bus.publish(logged);
        self.inner.wake.notify_one();
        Ok((
            self.schedule(schedule, default).await?,
            Some(change.join(" · ")),
        ))
    }

    /// Starts a run of a Schedule now, whether on or off, and answers it as started: a
    /// library scan outlasts an MCP call (#1524). Refused while it runs: two runs never
    /// overlap.
    pub async fn run(&self, id: &ScheduleRef, by: String) -> Result<ScheduleRun, OperationError> {
        let (schedule, (_, work)) = self.record(id).await?;
        let (started, _) = self
            .begin(&schedule, work, date::now_seconds(), Some(by), None)
            .await?;
        Ok(started)
    }

    /// Starts a run of `name` now for `cause`, on or off; refused while it runs.
    pub async fn run_for(
        &self,
        name: ScheduleName,
        cause: RunCause,
    ) -> Result<ScheduleRun, OperationError> {
        let (schedule, (_, work)) = self.record(&ScheduleRef::Name(name)).await?;
        let (started, _) = self
            .begin(&schedule, work, date::now_seconds(), None, Some(cause))
            .await?;
        Ok(started)
    }

    /// Waits for the run to end and answers it as stored, for tests. Watches the bus, as an
    /// open page does: `finish` publishes after it writes. A run pruned past [`KEEP_RUNS`]
    /// answers NotFound.
    #[cfg(feature = "testing")]
    pub async fn ended(&self, run_id: &ScheduleRunId) -> Result<ScheduleRun, StoreError> {
        use tokio::sync::broadcast::error::RecvError;
        let mut events = self.inner.bus.subscribe();
        let mut nudges = self.inner.bus.subscribe_nudges();
        loop {
            let id = run_id.clone();
            match self.inner.store.call(move |c| read_run(c, &id)).await? {
                Some(run) if run.finished_at.is_some() => return Ok(run),
                Some(_) => {}
                None => return Err(StoreError::NotFound(format!("run {run_id}"))),
            }
            let closed = tokio::select! {
                event = events.recv() => matches!(event, Err(RecvError::Closed)),
                nudge = nudges.recv() => matches!(nudge, Err(RecvError::Closed)),
            };
            if closed {
                return Err(StoreError::Conflict(format!(
                    "the bus closed before run {run_id} ended"
                )));
            }
        }
    }

    async fn schedule(
        &self,
        schedule: ScheduleRecord,
        default: &ScheduleDefault,
    ) -> Result<Schedule, StoreError> {
        let id = schedule.id.clone();
        let runs = self.inner.store.call(move |c| runs(c, &id)).await?;
        // Both the claim and an unfinished run: a read between claim and write, or between
        // the run's end and the release, sees one without the other (#831).
        let claimed = self
            .inner
            .running
            .lock()
            .is_ok_and(|running| running.contains_key(&schedule.name));
        let running_since = runs
            .first()
            .filter(|run| claimed && run.finished_at.is_none())
            .map(|run| run.started_at.clone());
        Ok(Schedule {
            id: schedule.id,
            description: default.description.to_owned(),
            name: schedule.name,
            on: schedule.on,
            follows: default.follows.is_some(),
            when: schedule.when,
            next_run_at: schedule
                .next_run_at
                .filter(|_| schedule.on)
                .map(date::timestamp),
            running_since,
            runs,
        })
    }

    async fn record(
        &self,
        id: &ScheduleRef,
    ) -> Result<(ScheduleRecord, &(ScheduleDefault, Work)), StoreError> {
        let rows = self.records(date::now_seconds()).await?;
        rows.into_iter()
            .find(|(schedule, _)| id.names(schedule))
            .ok_or_else(|| StoreError::NotFound(format!("Schedule {id}")))
    }

    /// Seeds any Schedule the store has not seen, due at `now`, then reads them
    /// all, each beside its default and work. A run's `now` seeds, so what it seeds is
    /// due in that same run.
    async fn records(
        &self,
        now: i64,
    ) -> Result<Vec<(ScheduleRecord, &(ScheduleDefault, Work))>, StoreError> {
        let defaults: Vec<(ScheduleDefault, Option<bool>)> = (self.inner.defaults.iter())
            .map(|(default, _)| {
                let feature = default
                    .follows
                    .and_then(|_| (self.inner.follows)(default.name));
                (*default, feature)
            })
            .collect();
        let stored = self
            .inner
            .store
            .call(move |c| {
                let mut stored = Vec::new();
                for (default, feature) in &defaults {
                    let mut schedule = match read_schedule_named(c, default.name)? {
                        Some(schedule) => schedule,
                        None => seed(c, default, *feature, now)?,
                    };
                    // A feature switched on or off since the last look moves the Schedule with it.
                    if let Some(on) = feature.filter(|on| *on != schedule.on) {
                        schedule.on = on;
                        schedule.next_run_at = on.then(|| schedule::next_after(schedule.when, now));
                        write_schedule(c, &schedule)?;
                    }
                    stored.push(schedule);
                }
                Ok(stored)
            })
            .await?;
        Ok(stored.into_iter().zip(&self.inner.defaults).collect())
    }
}

/// A Schedule's place in the running map. Dropped, it leaves the map: so a `run` future
/// dropped mid-write (a client hanging up), a failed write and a panic all end the run.
struct Claim {
    schedules: Schedules,
    name: ScheduleName,
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Ok(mut running) = self.schedules.inner.running.lock() {
            running.remove(&self.name);
        }
    }
}

/// A new Schedule runs at once.
fn seed(
    c: &Connection,
    default: &ScheduleDefault,
    feature: Option<bool>,
    now: i64,
) -> Result<ScheduleRecord, StoreError> {
    let on = feature.unwrap_or(default.on);
    let schedule = ScheduleRecord {
        id: ScheduleId::generate(),
        name: default.name,
        on,
        when: default.when,
        next_run_at: on.then_some(now),
    };
    write_schedule(c, &schedule)?;
    Ok(schedule)
}

fn write_schedule(c: &Connection, schedule: &ScheduleRecord) -> Result<(), StoreError> {
    c.execute(
        "INSERT INTO schedule (id, name, body) VALUES (?1, ?2, ?3)
         ON CONFLICT (id) DO UPDATE SET body = excluded.body",
        params![
            schedule.id.as_str(),
            schedule.name.as_str(),
            record::encode(schedule)?
        ],
    )?;
    Ok(())
}

fn read_schedule(c: &Connection, id: &ScheduleId) -> Result<Option<ScheduleRecord>, StoreError> {
    c.query_row(
        "SELECT body FROM schedule WHERE id = ?1",
        [id.as_str()],
        |r| r.get::<_, String>(0),
    )
    .optional()?
    .map(|body| record::decode("schedule", id.as_str(), &body))
    .transpose()
}

/// By the parsed name: a Store keeps the word an older build stored.
fn read_schedule_named(
    c: &Connection,
    name: ScheduleName,
) -> Result<Option<ScheduleRecord>, StoreError> {
    let mut rows = c.prepare("SELECT id, name, body FROM schedule")?;
    let mut rows = rows.query([])?;
    while let Some(row) = rows.next()? {
        if row.get::<_, String>(1)?.parse() == Ok(name) {
            let (id, body): (String, String) = (row.get(0)?, row.get(2)?);
            return record::decode("schedule", &id, &body).map(Some);
        }
    }
    Ok(None)
}

/// How often `new_releases` runs; `None` while it is off.
pub(crate) fn new_releases_every(c: &Connection) -> Result<Option<Span>, StoreError> {
    let (on, when) = match read_schedule_named(c, ScheduleName::NewReleases)? {
        Some(schedule) => (schedule.on, schedule.when),
        None => (SCHEDULE_DEFAULTS.iter())
            .find(|default| default.name == ScheduleName::NewReleases)
            .map_or((false, Span::ZERO), |default| (default.on, default.when)),
    };
    Ok(on.then_some(when))
}

fn write_run(c: &Connection, run: &ScheduleRun) -> Result<(), StoreError> {
    c.execute(
        "INSERT INTO schedule_run (id, schedule_id, body) VALUES (?1, ?2, ?3)
         ON CONFLICT (id) DO UPDATE SET body = excluded.body",
        params![
            run.id.as_str(),
            run.schedule_id.as_str(),
            record::encode(run)?
        ],
    )?;
    Ok(())
}

#[cfg(feature = "testing")]
fn read_run(c: &Connection, id: &ScheduleRunId) -> Result<Option<ScheduleRun>, StoreError> {
    c.query_row(
        "SELECT body FROM schedule_run WHERE id = ?1",
        [id.as_str()],
        |r| r.get::<_, String>(0),
    )
    .optional()?
    .map(|body| record::decode("schedule_run", id.as_str(), &body))
    .transpose()
}

/// Every run of the Schedule, newest first: at most [`KEEP_RUNS`] and the one going on.
fn read_runs(c: &Connection, id: &ScheduleId) -> Result<Vec<ScheduleRun>, StoreError> {
    let mut statement = c.prepare(
        "SELECT id, body FROM schedule_run WHERE schedule_id = ?1 \
         ORDER BY json_extract(body, '$.started_at') DESC, id DESC",
    )?;
    let rows = statement
        .query_map([id.as_str()], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.iter()
        .map(|(id, body)| record::decode("schedule_run", id, body))
        .collect()
}

fn unfinished(c: &Connection, id: &ScheduleId) -> Result<Vec<ScheduleRun>, StoreError> {
    let mut runs = read_runs(c, id)?;
    runs.retain(|run| run.finished_at.is_none());
    Ok(runs)
}

fn runs(c: &Connection, id: &ScheduleId) -> Result<Vec<ScheduleRun>, StoreError> {
    let mut runs = read_runs(c, id)?;
    runs.truncate(KEEP_RUNS as usize);
    Ok(runs)
}

fn end_unfinished(c: &Connection, id: &ScheduleId, now: i64) -> Result<(), StoreError> {
    for mut run in unfinished(c, id)? {
        run.finished_at = Some(date::timestamp(now));
        run.failed = true;
        run.outcome = Some("interrupted: Bowerbird stopped".to_owned());
        write_run(c, &run)?;
    }
    Ok(())
}

fn overlap(name: ScheduleName, since: i64) -> OperationError {
    OperationError::new(
        ErrorKind::Conflict,
        format!(
            "{name} is running since {}; two runs never overlap",
            date::timestamp(since)
        ),
    )
    .with_hint("schedule_list shows its running_since until it ends")
}

#[cfg(test)]
mod tests {
    use bowerbird_wants::testing;

    use super::*;

    /// A `schedule_run` whose client hangs up while the run's row waits on the store.
    #[tokio::test]
    async fn a_begin_dropped_mid_write_leaves_the_schedule_free() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let nothing = work(|_| async { Ok(Outcome::nothing_if(true, "")) });
        let schedules = Schedules::new(
            store.clone(),
            EventBus::default(),
            move |_| nothing.clone(),
            Arc::new(BTreeMap::new),
            Arc::new(|_| None),
        );
        let rows = schedules.records(date::now_seconds()).await.unwrap();
        let (record, (_, work)) = &rows[0];

        let (locked, held) = tokio::sync::oneshot::channel();
        let (release, released) = tokio::sync::oneshot::channel::<()>();
        let holder = store.call(move |_| {
            let _ = locked.send(());
            let _ = released.blocking_recv();
            Ok(())
        });
        let holder = tokio::spawn(holder);
        held.await.unwrap();
        let begun = schedules.begin(record, work, date::now_seconds(), Some("user".into()), None);
        let dropped = tokio::time::timeout(Duration::from_millis(50), begun).await;
        assert!(dropped.is_err(), "the write waits on the held store");
        assert!(!schedules.is_running(record.name));

        release.send(()).unwrap();
        holder.await.unwrap().unwrap();
        let listed = schedules.list().await.unwrap();
        assert_eq!(listed[0].running_since, None);
    }

    /// A run that reads as ended leaves its Schedule free, even before `finish` resumes: a
    /// `schedule_run` right after is not refused (#1588).
    #[tokio::test]
    async fn a_run_read_as_ended_leaves_the_schedule_free() {
        use std::task::Poll;

        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let nothing = work(|_| async { Ok(Outcome::nothing_if(true, "")) });
        let schedules = Schedules::new(
            store.clone(),
            EventBus::default(),
            move |_| nothing.clone(),
            Arc::new(BTreeMap::new),
            Arc::new(|_| None),
        );
        let listed = schedules.list().await.unwrap();
        let (id, name) = (listed[0].id.clone(), listed[0].name);
        let now = date::now_seconds();
        let claim = schedules.claim(name, now).unwrap();

        // The store held, so `finish`'s write cannot land within its first poll.
        let (locked, held) = tokio::sync::oneshot::channel();
        let (release, released) = tokio::sync::oneshot::channel::<()>();
        let holder = tokio::spawn(store.call(move |_| {
            let _ = locked.send(());
            let _ = released.blocking_recv();
            Ok(())
        }));
        held.await.unwrap();
        let run_id = ScheduleRunId::generate();
        let ok = Ok(Outcome::nothing_if(true, ""));
        let started = ScheduleRun {
            id: run_id.clone(),
            schedule_id: id,
            started_at: date::timestamp(now),
            finished_at: None,
            failed: false,
            outcome: None,
            by: None,
            cause: None,
            quota_resets_at: None,
        };
        let finish = schedules.finish(claim, started, ok);
        let mut finish = std::pin::pin!(finish);
        let first = std::future::poll_fn(|cx| Poll::Ready(finish.as_mut().poll(cx))).await;
        assert!(first.is_pending());
        release.send(()).unwrap();
        holder.await.unwrap().unwrap();

        // `finish` is not polled again: only its write has run.
        let ended = async {
            loop {
                let id = run_id.clone();
                let run = store.call(move |c| read_run(c, &id)).await.unwrap();
                if run.is_some_and(|run| run.finished_at.is_some()) {
                    break;
                }
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(Duration::from_secs(5), ended)
            .await
            .expect("the run never read as ended");
        assert!(!schedules.is_running(name));
    }

    /// Claimed, its run not yet written: not running yet (#831).
    #[tokio::test]
    async fn a_schedule_shows_running_only_with_its_run() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let nothing = work(|_| async { Ok(Outcome::nothing_if(true, "")) });
        let schedules = Schedules::new(
            store.clone(),
            EventBus::default(),
            move |_| nothing.clone(),
            Arc::new(BTreeMap::new),
            Arc::new(|_| None),
        );
        let listed = schedules.list().await.unwrap();
        let name = listed[0].name;
        let claim = schedules.claim(name, date::now_seconds()).unwrap();
        let listed = schedules.list().await.unwrap();
        assert_eq!(listed[0].running_since, None, "no run yet");
        assert!(listed[0].runs.is_empty());
        drop(claim);
    }
}

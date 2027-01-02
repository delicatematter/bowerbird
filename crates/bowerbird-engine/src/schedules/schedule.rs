use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use bowerbird_core::Span;
use bowerbird_core::config::ChangedValue;
use bowerbird_core::id::{IndexerId, ScheduleId, ScheduleRunId};
use bowerbird_core::schedule::{self, RunCause, ScheduleName};
use bowerbird_core::store::{Store, StoreError, event_log, record};
use bowerbird_core::{ErrorKind, Event, EventBus, Nudge, OperationError, date, text_enum};
use bowerbird_settings::{Live, SaveError, SavedSettings, SettingsSection as _};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::schedule_settings::ScheduleSettings;
use crate::schedules::defaults::{LAUNCH_WAIT, SCHEDULE_DEFAULTS, ScheduleDefault};

/// Runs kept per Schedule.
const KEEP_RUNS: i64 = 10;
/// The loop looks again at least this often, in clock seconds, in case the clock jumped.
const LOOK_AGAIN: i64 = 60;

/// One run as the work sees it: never whether a person asked for it, as Run now only starts
/// the run early.
#[derive(Debug, Clone, Copy)]
pub struct Run {
    /// Unix seconds.
    pub started_at: i64,
    /// Unix seconds: when the wait after a launch ends, for a Schedule that has one
    /// ([`ScheduleDefault::waits_at_launch`]) while it lasts.
    pub waits_until: Option<i64>,
    pub cause: Option<RunCause>,
}

text_enum! {
    /// Why a run had nothing to do.
    pub enum Idle ("idle reason") {
        /// No tracker is read for new releases.
        NoFeed = "no_feed",
        /// No download client is set up, or it did not answer.
        NoClient = "no_client",
    }
}

impl Idle {
    fn words(self) -> &'static str {
        match self {
            Self::NoFeed => "no feed",
            Self::NoClient => "no download client answered",
        }
    }
}

/// What a run did, in a few words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub said: String,
    /// Log no `schedule.ran`, only the `schedule_run` row.
    pub nothing: bool,
    pub idle: Option<Idle>,
    /// Unix seconds: when the first spent daily quota the run met resets.
    pub quota_resets_at: Option<i64>,
    /// Unix seconds: it did nothing before this, so the Schedule's next run is then.
    pub waits_until: Option<i64>,
}

impl Outcome {
    pub fn nothing_if(nothing: bool, said: impl Into<String>) -> Self {
        Self {
            said: said.into(),
            nothing,
            idle: None,
            quota_resets_at: None,
            waits_until: None,
        }
    }

    pub fn idle(why: Idle) -> Self {
        Self {
            idle: Some(why),
            ..Self::nothing_if(true, why.words())
        }
    }

    /// It did nothing, as it may not before `until`, in Unix seconds. The Schedule runs then,
    /// once even while it is off.
    pub fn waiting(until: i64) -> Self {
        Self {
            waits_until: Some(until),
            ..Self::nothing_if(true, format!("waiting until {}", date::timestamp(until)))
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

/// A schedule as the operations answer it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Schedule {
    pub id: ScheduleId,
    pub name: ScheduleName,
    pub description: String,
    pub enabled: bool,
    /// On exactly while its feature is set up: `schedule_set` cannot switch it.
    pub follows: bool,
    /// Always on at its own `when`: `schedule_set` cannot change it.
    pub fixed: bool,
    pub when: Span,
    /// RFC 3339, UTC. Absent while off, unless a run asked for by hand waits until then.
    pub next_run_at: Option<String>,
    /// RFC 3339, UTC: when the run going on now started. Absent when none is.
    pub running_since: Option<String>,
    /// The last few, newest first; the first may still be running.
    pub runs: Vec<ScheduleRun>,
}

/// A schedule as a caller names it: by its name, as a person would, or by its id.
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
                "{text:?} is no schedule: give its name ({}) or its id",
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
    /// The caller of `schedule_run`; absent when it ran on time.
    pub by: Option<String>,
    /// What started it, when neither its time nor a caller did.
    pub cause: Option<RunCause>,
    /// RFC 3339, UTC: when the first tracker's spent daily quota that kept it waiting resets;
    /// absent when none did. Waiting is no failure.
    pub quota_resets_at: Option<String>,
    /// Why it had nothing to do; `outcome` holds its words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle: Option<Idle>,
    /// RFC 3339, UTC: it did nothing before this, and runs then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits_until: Option<String>,
}

/// A Schedule as stored, with its timing; [`Schedule`] adds its description and runs.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ScheduleRecord {
    id: ScheduleId,
    name: ScheduleName,
    /// From the settings, its feature or its default.
    #[serde(skip)]
    enabled: bool,
    #[serde(skip, default = "no_time")]
    when: Span,
    /// Unix seconds. While off, only what [`Outcome::waiting`] put there.
    #[serde(with = "date::stored_option")]
    next_run_at: Option<i64>,
    /// The last run said it waits until `next_run_at`: nothing moves that but a run.
    promised: bool,
}

fn no_time() -> Span {
    Span::ZERO
}

impl ScheduleRecord {
    /// Counts the next run from a run that started at `ran`, or keeps the one promised, on or off.
    fn count_from(&mut self, ran: i64) {
        if !self.promised {
            self.next_run_at = self.enabled.then(|| schedule::next_after(self.when, ran));
        }
    }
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
    settings: Live<ScheduleSettings>,
    saved: Arc<SavedSettings>,
    /// The `enabled` and `when` each next run is counted with. Empty at a start, which counts each
    /// from its last run.
    counted: Mutex<HashMap<ScheduleName, (bool, Span)>>,
    /// The runs going on, by name, with when each started: a name here keeps out a
    /// second run.
    running: Mutex<HashMap<ScheduleName, i64>>,
    /// The Schedules asked for by [`Schedules::run_for`] during a run, each with its cause: one
    /// more run starts once that one ends, whether the Schedule is on or off.
    owed: Mutex<BTreeMap<ScheduleName, RunCause>>,
    wake: Notify,
    /// Unix seconds: when [`Schedules::start`] ran.
    launched_at: OnceLock<i64>,
    trackers_on: TrackersOn,
    follows: Follows,
    new_feeds: Mutex<NewFeeds>,
}

/// The Trackers on now, each with whether it has a Feed.
pub type TrackersOn = Arc<dyn Fn() -> BTreeMap<IndexerId, bool> + Send + Sync>;
/// Whether the feature a Schedule follows ([`ScheduleDefault::follows`]) is set up now; `None` for a
/// Schedule that follows none.
pub type Follows = Arc<dyn Fn(ScheduleName) -> Option<bool> + Send + Sync>;

/// `new_releases` runs at once when a Feed is on that was not at the last look, or whose
/// Tracker calls its site with other values since.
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
        settings: Live<ScheduleSettings>,
        saved: Arc<SavedSettings>,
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
                settings,
                saved,
                counted: Mutex::default(),
                running: Mutex::default(),
                owed: Mutex::default(),
                wake: Notify::new(),
                launched_at: OnceLock::new(),
                new_feeds: Mutex::default(),
                trackers_on,
                follows,
            }),
        }
    }

    /// For the life of the process; only `serve` starts it, before it answers a call. A
    /// Schedule due while Bowerbird was down runs once, not once per slot it missed: now, or
    /// [`LAUNCH_WAIT`] from now ([`ScheduleDefault::waits_at_launch`]).
    pub async fn start(&self) {
        let launched_at = *self.inner.launched_at.get_or_init(date::now_seconds);
        if let Err(error) = self.launch(launched_at).await {
            tracing::error!(%error, "readying the schedules at launch");
        }
        let schedules = self.clone();
        tokio::spawn(async move {
            loop {
                let now = date::now_seconds();
                let wait = match schedules.start_due(now).await {
                    Ok(next) => next.map_or(LOOK_AGAIN, |at| (at - now).clamp(1, LOOK_AGAIN)),
                    Err(error) => {
                        tracing::error!(%error, "starting due schedules");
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

    /// Starts every Schedule due at `now` and waits for those runs: for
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
        let new_feed = self.new_feed_due(&trackers);
        let mut started = Vec::new();
        let mut next = None::<i64>;
        for (record, (_, work)) in rows {
            let feed = new_feed && record.name == ScheduleName::NewReleases;
            // Kept due, or owed: it starts once the run going on ends.
            if self.is_running(record.name) {
                continue;
            }
            let owed = self.take_owed(record.name);
            if owed.is_none() {
                let Some(at) = record.next_run_at else {
                    if feed {
                        self.new_feed_ran();
                    }
                    continue;
                };
                if at > now && !feed {
                    next = Some(next.map_or(at, |next| next.min(at)));
                    continue;
                }
            }
            match self.begin(&record, work, now, None, owed).await {
                Ok((_, handle)) => {
                    if feed {
                        self.new_feed_ran();
                    }
                    started.push(handle);
                }
                Err(error) => {
                    if let Some(cause) = owed {
                        self.owe(record.name, cause);
                    }
                    // `schedule_run` started it since `is_running`; looked at again within
                    // `LOOK_AGAIN`.
                    if error.kind == ErrorKind::Conflict {
                        tracing::debug!(schedule = %record.name, %error, "due, running already");
                    } else {
                        tracing::error!(schedule = %record.name, %error, "starting a run");
                    }
                }
            }
        }
        Ok((started, next))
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

    /// A new Feed's run started, or is owed no more: that Schedule is off.
    fn new_feed_ran(&self) {
        if let Ok(mut new) = self.inner.new_feeds.lock() {
            new.due = false;
        }
    }

    /// Counts these Trackers' Feeds as new at the next look, so `new_releases` reads them at once.
    pub fn feeds_changed(&self, trackers: &BTreeSet<IndexerId>) {
        if let Ok(mut new) = self.inner.new_feeds.lock() {
            new.seen.retain(|id| !trackers.contains(id));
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

    fn owe(&self, name: ScheduleName, cause: RunCause) {
        let mut owed = (self.inner.owed.lock()).unwrap_or_else(PoisonError::into_inner);
        owed.insert(name, cause);
    }

    fn take_owed(&self, name: ScheduleName) -> Option<RunCause> {
        let mut owed = (self.inner.owed.lock()).unwrap_or_else(PoisonError::into_inner);
        owed.remove(&name)
    }

    /// When the wait after the launch ends, while `name` still has to wait.
    fn waits_until(&self, name: ScheduleName, now: i64) -> Option<i64> {
        let mut defaults = self.inner.defaults.iter().map(|(default, _)| default);
        let waits = defaults.any(|default| default.name == name && default.waits_at_launch);
        let launched_at = self.inner.launched_at.get().filter(|_| waits)?;
        let until = schedule::next_after(LAUNCH_WAIT, *launched_at);
        (now < until).then_some(until)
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
            .enabled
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
            idle: None,
            waits_until: None,
        };
        let started = run.clone();
        let (name, schedule_id) = (schedule.name, schedule.id.clone());
        let timing = (schedule.enabled, schedule.when);
        let inner = Arc::clone(&self.inner);
        let recorded = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                write_run(&transaction, &run)?;
                // Guarded: a `schedule_set` since `records()` read it keeps its own timing.
                let counted = inner.counted.lock().unwrap_or_else(PoisonError::into_inner);
                let same = counted.get(&name).is_none_or(|counted| *counted == timing);
                drop(counted);
                let mut moved_on = false;
                if let Some(mut stored) =
                    read_schedule(&transaction, &schedule_id)?.filter(|_| same)
                {
                    stored.next_run_at = next;
                    stored.promised = false;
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
            "a schedule's run started"
        );
        self.inner.bus.nudge(Nudge::Schedule {
            schedule_id: schedule.id.clone(),
            running: true,
        });
        let schedules = self.clone();
        let begun = started.clone();
        let waits_until = self.waits_until(schedule.name, now);
        let handle = tokio::spawn(async move {
            let job = tokio::spawn(work(Run {
                started_at: now,
                waits_until,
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
        let (failed, ended) = match result {
            Ok(outcome) => (false, outcome),
            Err(why) => (true, Outcome::nothing_if(false, why)),
        };
        let Outcome {
            said: outcome,
            nothing,
            idle,
            quota_resets_at,
            waits_until,
        } = ended;
        if failed {
            tracing::warn!(schedule = %name, %outcome, "a schedule's run failed");
        } else {
            tracing::info!(schedule = %name, %outcome, "a schedule ran");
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
            idle,
            waits_until: waits_until.map(date::timestamp),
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
                if waits_until.is_some()
                    && let Some(mut schedule) = read_schedule(&transaction, &schedule_id)?
                {
                    schedule.next_run_at = waits_until;
                    schedule.promised = true;
                    write_schedule(&transaction, &schedule)?;
                }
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
                // as ended finds the Schedule free to run again.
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
            OperationError::new(ErrorKind::Internal, "the running schedules are unusable")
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
    /// middle of: ended as failed, so none shows running. Also puts off each Schedule that
    /// waits at launch, if due within [`LAUNCH_WAIT`]. A promised run keeps its time: it then
    /// says until when it waits now.
    async fn launch(&self, now: i64) -> Result<(), StoreError> {
        let schedules: Vec<(ScheduleRecord, bool)> = (self.records(now).await?)
            .into_iter()
            .map(|(schedule, (default, _))| (schedule, default.waits_at_launch))
            .collect();
        self.inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                for (mut schedule, waits) in schedules {
                    end_unfinished(&transaction, &schedule.id, now)?;
                    let soonest = schedule::next_after(LAUNCH_WAIT, now);
                    if waits
                        && !schedule.promised
                        && schedule.next_run_at.is_some_and(|at| at < soonest)
                    {
                        schedule.next_run_at = Some(soonest);
                        write_schedule(&transaction, &schedule)?;
                    }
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

    /// Switches a Schedule on or off, or retimes it, in settings.yaml. Turned on or retimed, it next runs one
    /// `when` from now; a run it promised keeps its time. Answers what changed in words, e.g.
    /// `on · every 2h`: the `enabled` and `when` it already has change nothing, answer `None`
    /// and log nothing.
    pub async fn set(
        &self,
        id: &ScheduleRef,
        on: Option<bool>,
        when: Option<Span>,
        by: String,
    ) -> Result<(Schedule, Option<String>), OperationError> {
        if let Some(when) = when {
            schedule::check(when).map_err(|why| {
                OperationError::new(ErrorKind::InvalidInput, format!("when: {why}"))
            })?;
        }
        let (schedule, (default, _)) = self.record(id).await?;
        if let (Some(on), Some(feature)) = (on, default.follows)
            && on != schedule.enabled
        {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("enabled: {} is on exactly while {feature}", schedule.name),
            ));
        }
        let on = on.filter(|on| *on != schedule.enabled);
        let when = when.filter(|when| *when != schedule.when);
        if default.fixed && (on.is_some() || when.is_some()) {
            let field = if on.is_some() { "enabled" } else { "when" };
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("{field}: {} cannot be changed", schedule.name),
            ));
        }
        if on.is_none() && when.is_none() {
            return Ok((self.schedule(schedule, default).await?, None));
        }
        let mut change: Vec<String> = Vec::new();
        let mut values = Vec::new();
        let mut changed = |field: &str, from: Value, to: Value| {
            values.push(ChangedValue {
                key: format!("{}.{}.{field}", ScheduleSettings::KEY, schedule.name),
                from,
                to,
                secret: false,
            });
        };
        if let Some(on) = on {
            change.push(if on { "on" } else { "off" }.into());
            changed("enabled", schedule.enabled.into(), on.into());
        }
        if let Some(when) = when {
            change.push(format!("every {when}"));
            let (from, to) = (schedule.when.to_string(), when.to_string());
            changed("when", from.into(), to.into());
        }
        self.save(&values).await?;
        let (schedule, _) = self.record(id).await?;
        let event = Event::ScheduleChanged {
            schedule_id: schedule.id.clone(),
            schedule: schedule.name,
            by,
            enabled: schedule.enabled,
            when: schedule.when,
            next_run_at: schedule.next_run_at.map(date::timestamp),
            values,
        };
        let logged = (self.inner.store)
            .call(move |c| event_log::append(c, &event))
            .await?;
        self.inner.bus.publish(logged);
        self.inner.wake.notify_one();
        Ok((
            self.schedule(schedule, default).await?,
            Some(change.join(" · ")),
        ))
    }

    /// Writes `values` to settings.yaml.
    async fn save(&self, values: &[ChangedValue]) -> Result<(), OperationError> {
        let set: BTreeMap<String, Value> = (values.iter())
            .map(|value| (value.key.clone(), value.to.clone()))
            .collect();
        let saved = Arc::clone(&self.inner.saved);
        let saving = tokio::task::spawn_blocking(move || {
            loop {
                let prepared = saved.prepare(set.clone(), Vec::new()).map_err(|refused| {
                    let refused: Vec<String> = (refused.iter())
                        .map(|error| format!("{}: {}", error.field, error.message))
                        .collect();
                    OperationError::new(ErrorKind::InvalidInput, refused.join("; "))
                })?;
                match saved.commit(prepared) {
                    // One of another Schedule: the page sends each edited one on its own.
                    Err(SaveError::Conflict) => {}
                    saved => break saved.map_err(OperationError::from),
                }
            }
        });
        (saving.await).map_err(StoreError::from)??;
        Ok(())
    }

    /// Starts a run of a Schedule now, whether on or off, and answers it as started: a
    /// library scan outlasts an MCP call. Refused while it runs: two runs never
    /// overlap.
    pub async fn run(&self, id: &ScheduleRef, by: String) -> Result<ScheduleRun, OperationError> {
        let (schedule, (_, work)) = self.record(id).await?;
        let (started, _) = self
            .begin(&schedule, work, date::now_seconds(), Some(by), None)
            .await?;
        Ok(started)
    }

    /// Runs `name` for `cause`, on or off: now, or once more right after the run going on, which
    /// may have read what the settings were before.
    pub async fn run_for(&self, name: ScheduleName, cause: RunCause) -> Result<(), OperationError> {
        let (schedule, (_, work)) = self.record(&ScheduleRef::Name(name)).await?;
        let started = self.begin(&schedule, work, date::now_seconds(), None, Some(cause));
        match started.await {
            Ok(_) => Ok(()),
            Err(error) if error.kind == ErrorKind::Conflict => {
                self.owe(name, cause);
                // That run may have ended since.
                self.wake();
                Ok(())
            }
            Err(error) => Err(error),
        }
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
        // the run's end and the release, sees one without the other.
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
            enabled: schedule.enabled,
            follows: default.follows.is_some(),
            fixed: default.fixed,
            when: schedule.when,
            next_run_at: schedule.next_run_at.map(date::timestamp),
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
            .ok_or_else(|| StoreError::NotFound(format!("schedule {id}")))
    }

    /// Every Schedule beside its default and work, its next run counted again where its timing is
    /// not the one it was counted with: from its last run at the first look after a start, else
    /// from `now`. One that never ran is due at `now`, so in this same look.
    async fn records(
        &self,
        now: i64,
    ) -> Result<Vec<(ScheduleRecord, &(ScheduleDefault, Work))>, StoreError> {
        let settings = self.inner.settings.get();
        let timings: Vec<(ScheduleName, (bool, Span))> = (self.inner.defaults.iter())
            .map(|(default, _)| {
                let (on, when) = timing(&settings, default.name);
                let feature = default
                    .follows
                    .and_then(|_| (self.inner.follows)(default.name));
                (default.name, (feature.unwrap_or(on), when))
            })
            .collect();
        let inner = Arc::clone(&self.inner);
        let stored = self
            .inner
            .store
            .call(move |c| {
                let mut counted = inner.counted.lock().unwrap_or_else(PoisonError::into_inner);
                let mut stored = Vec::new();
                for (name, timing) in timings {
                    let mut schedule =
                        read_schedule_named(c, name)?.unwrap_or_else(|| ScheduleRecord {
                            id: ScheduleId::generate(),
                            name,
                            enabled: false,
                            when: Span::ZERO,
                            next_run_at: None,
                            promised: false,
                        });
                    (schedule.enabled, schedule.when) = timing;
                    let counted_with = counted.get(&name);
                    if counted_with != Some(&timing) {
                        let last = match counted_with {
                            Some(_) => Some(now),
                            None => (read_runs(c, &schedule.id)?.first())
                                .and_then(|run| date::seconds(&run.started_at)),
                        };
                        match last {
                            Some(last) => schedule.count_from(last),
                            None => schedule.next_run_at = schedule.enabled.then_some(now),
                        }
                        write_schedule(c, &schedule)?;
                        counted.insert(name, timing);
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
    record::get(c, "schedule", "id", id.as_str())
}

fn read_schedule_named(
    c: &Connection,
    name: ScheduleName,
) -> Result<Option<ScheduleRecord>, StoreError> {
    record::get(c, "schedule", "name", name.as_str())
}

/// Whether `name` runs by itself, and how often: its default, and what a person set.
pub(crate) fn timing(settings: &ScheduleSettings, name: ScheduleName) -> (bool, Span) {
    let default = SCHEDULE_DEFAULTS.iter().find(|one| one.name == name);
    let (on, when) = default.map_or((false, Span::ZERO), |one| (one.enabled, one.when));
    let set = settings.of(name);
    (set.enabled.unwrap_or(on), set.when.unwrap_or(when))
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
    record::get(c, "schedule_run", "id", id.as_str())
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
    use bowerbird_settings::testing::started;
    use bowerbird_wants::testing;

    use super::*;

    /// A `schedule_run` whose client hangs up while the run's row waits on the store.
    #[tokio::test]
    async fn a_begin_dropped_mid_write_leaves_the_schedule_free() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let nothing = work(|_| async { Ok(Outcome::nothing_if(true, "")) });
        let (_settings, saved, live) = started(&ScheduleSettings::default());
        let schedules = Schedules::new(
            store.clone(),
            EventBus::default(),
            live,
            Arc::new(saved),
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
    /// `schedule_run` right after is not refused.
    #[tokio::test]
    async fn a_run_read_as_ended_leaves_the_schedule_free() {
        use std::task::Poll;

        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let nothing = work(|_| async { Ok(Outcome::nothing_if(true, "")) });
        let (_settings, saved, live) = started(&ScheduleSettings::default());
        let schedules = Schedules::new(
            store.clone(),
            EventBus::default(),
            live,
            Arc::new(saved),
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
            idle: None,
            waits_until: None,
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

    /// Claimed, its run not yet written: not running yet.
    #[tokio::test]
    async fn a_schedule_shows_running_only_with_its_run() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::store(&dir);
        let nothing = work(|_| async { Ok(Outcome::nothing_if(true, "")) });
        let (_settings, saved, live) = started(&ScheduleSettings::default());
        let schedules = Schedules::new(
            store.clone(),
            EventBus::default(),
            live,
            Arc::new(saved),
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

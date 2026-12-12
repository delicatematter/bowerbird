use std::collections::HashMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bowerbird_core::id::{ScheduleId, ScheduleRunId};
use bowerbird_core::schedule::{ScheduleName, UtcOffset, When};
use bowerbird_core::{ErrorKind, Event, EventBus, Nudge, OperationError, date};
use bowerbird_store::{Store, StoreError, event_log};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::Serialize;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::built_in::{BUILT_IN, BuiltIn};
use crate::schedule_settings::ScheduleSettings;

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
}

/// What a run did, in a few words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub said: String,
    /// It changed nothing: the run keeps its `schedule_run` row but logs no `schedule_ran`.
    pub nothing: bool,
}

impl Outcome {
    pub fn did(said: impl Into<String>) -> Self {
        Self {
            said: said.into(),
            nothing: false,
        }
    }

    pub fn nothing(said: impl Into<String>) -> Self {
        Self {
            said: said.into(),
            nothing: true,
        }
    }

    pub fn nothing_if(nothing: bool, said: impl Into<String>) -> Self {
        Self {
            said: said.into(),
            nothing,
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

#[derive(Debug, thiserror::Error)]
pub enum SchedulesError {
    #[error("schedules.defaults.{0}.when: {1}")]
    BadDefault(ScheduleName, String),
}

/// A Schedule as the operations answer it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Schedule {
    pub id: ScheduleId,
    pub name: ScheduleName,
    pub description: String,
    pub on: bool,
    pub when: When,
    /// RFC 3339, UTC. Absent while off.
    pub next_run_at: Option<String>,
    /// RFC 3339, UTC: when the run going on now started. Absent when none is.
    pub running_since: Option<String>,
    /// The last few, newest first; the first may still be running.
    pub runs: Vec<ScheduleRun>,
    /// `schedules.utc_offset`, which `when`'s time of day is read in.
    pub utc_offset: UtcOffset,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ScheduleRun {
    pub id: ScheduleRunId,
    /// RFC 3339, UTC.
    pub started_at: String,
    /// RFC 3339, UTC; absent while it runs.
    pub finished_at: Option<String>,
    pub failed: bool,
    /// What it did, or why it failed, in a few words; absent while it runs.
    pub outcome: Option<String>,
    /// The Caller of `schedule_run`; absent when it ran on time.
    pub by: Option<String>,
}

struct Row {
    id: ScheduleId,
    name: ScheduleName,
    on: bool,
    when: When,
    next_run_at: Option<i64>,
}

struct Running {
    started_at: i64,
    _lock: File,
}

/// Every built-in Schedule, its work, and what runs now. Cheap to clone.
#[derive(Clone)]
pub struct Schedules {
    inner: Arc<Inner>,
}

struct Inner {
    store: Store,
    bus: EventBus,
    offset: UtcOffset,
    defaults: Vec<BuiltIn>,
    works: Mutex<HashMap<ScheduleName, Work>>,
    /// This process's runs, by name, each holding its Schedule's lock file, which keeps
    /// out any other run, in this process or another on the same store.
    running: Mutex<HashMap<ScheduleName, Running>>,
    /// The database's path: a Schedule's lock file sits beside it.
    database: PathBuf,
    wake: Notify,
}

impl Schedules {
    pub fn new(
        store: Store,
        bus: EventBus,
        settings: ScheduleSettings,
    ) -> Result<Self, SchedulesError> {
        let mut defaults = BUILT_IN.to_vec();
        for (name, given) in settings.defaults {
            let Some(default) = defaults.iter_mut().find(|d| d.name == name) else {
                continue;
            };
            if let Some(when) = given.when {
                when.check()
                    .map_err(|why| SchedulesError::BadDefault(name, why))?;
                default.when = when;
            }
            if let Some(on) = given.on {
                default.on = on;
            }
        }
        Ok(Self {
            inner: Arc::new(Inner {
                database: store.path().to_owned(),
                store,
                bus,
                offset: settings.utc_offset,
                defaults,
                works: Mutex::default(),
                running: Mutex::default(),
                wake: Notify::new(),
            }),
        })
    }

    pub fn attach(&self, name: ScheduleName, work: Work) {
        if let Ok(mut works) = self.inner.works.lock() {
            works.insert(name, work);
        }
    }

    /// Built-in Schedules no work was attached to.
    pub fn unattached(&self) -> Vec<ScheduleName> {
        let works = self.inner.works.lock();
        BUILT_IN
            .iter()
            .map(|built_in| built_in.name)
            .filter(|name| works.as_ref().is_ok_and(|works| !works.contains_key(name)))
            .collect()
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
                let wait = date::real_wait(Duration::from_secs(wait.unsigned_abs()));
                tokio::select! {
                    () = schedules.inner.wake.notified() => {}
                    () = tokio::time::sleep(wait) => {}
                }
            }
        });
    }

    /// Starts every Schedule that is on and due at `now` and waits for those runs: for
    /// tests on the test clock.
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
        let rows = self.rows().await?;
        let mut started = Vec::new();
        let mut next = None::<i64>;
        for row in rows {
            let Some(at) = row.next_run_at.filter(|_| row.on) else {
                continue;
            };
            if self.is_running(row.name) {
                continue;
            }
            if at > now {
                next = Some(next.map_or(at, |next| next.min(at)));
                continue;
            }
            match self.begin(&row, now, None).await {
                Ok(handle) => started.push(handle),
                // Running already, here or elsewhere; looked at again within `LOOK_AGAIN`.
                Err(error) if error.kind == ErrorKind::Conflict => {
                    tracing::debug!(schedule = %row.name, %error, "due, running already");
                }
                Err(error) => tracing::error!(schedule = %row.name, %error, "starting a run"),
            }
        }
        Ok((started, next))
    }

    fn is_running(&self, name: ScheduleName) -> bool {
        self.inner
            .running
            .lock()
            .map_or(true, |running| running.contains_key(&name))
    }

    /// Records the run, moves the next one on when it ran on time, and runs the work in a
    /// task of its own, so a panic in it still ends the run.
    async fn begin(
        &self,
        row: &Row,
        now: i64,
        by: Option<String>,
    ) -> Result<JoinHandle<ScheduleRun>, OperationError> {
        let work = self
            .inner
            .works
            .lock()
            .ok()
            .and_then(|works| works.get(&row.name).cloned())
            .ok_or_else(|| {
                OperationError::new(ErrorKind::Internal, format!("{}: no work", row.name))
            })?;
        let run_id = ScheduleRunId::generate();
        // The lock alone keeps runs apart, in this process too: each take opens the file anew.
        let Some(lock) = self.take_lock(row.name).await? else {
            let since = self.unfinished_since(row.id.clone()).await;
            return Err(overlap(row.name, since));
        };
        let asked = by.is_some();
        let next = (!asked && row.on).then(|| row.when.next_after(now, self.inner.offset));
        let timing = serde_json::to_string(&row.when)
            .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?;
        let (schedule_id, id, recorded_by) = (row.id.clone(), run_id.clone(), by.clone());
        let recorded = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                // Holding the lock, an unfinished run is one whose process died.
                end_unfinished(&transaction, &schedule_id, now)?;
                transaction.execute(
                    "INSERT INTO schedule_run (id, schedule_id, started_at, by) VALUES (?1, ?2, ?3, ?4)",
                    params![id.as_str(), schedule_id.as_str(), now, recorded_by],
                )?;
                // Guarded: a `schedule_set` since `rows()` read the row keeps its own timing.
                if let Some(next) = next {
                    transaction.execute(
                        "UPDATE schedule SET next_run_at = ?2 \
                         WHERE id = ?1 AND enabled = 1 AND timing = ?3",
                        params![schedule_id.as_str(), next, timing],
                    )?;
                }
                transaction.commit()?;
                Ok(())
            })
            .await;
        recorded?;
        if let Ok(mut running) = self.inner.running.lock() {
            running.insert(
                row.name,
                Running {
                    started_at: now,
                    _lock: lock,
                },
            );
        }
        self.inner.bus.nudge(Nudge::Schedule {
            schedule_id: row.id.clone(),
            running: true,
        });
        let schedules = self.clone();
        let (schedule_id, name) = (row.id.clone(), row.name);
        Ok(tokio::spawn(async move {
            let job = tokio::spawn(work(Run {
                started_at: now,
                asked,
            }));
            let result = match job.await {
                Ok(result) => result,
                Err(error) => Err(format!("the run panicked: {error}")),
            };
            schedules
                .finish(schedule_id, name, run_id, now, by, result)
                .await
        }))
    }

    async fn finish(
        &self,
        schedule_id: ScheduleId,
        name: ScheduleName,
        run_id: ScheduleRunId,
        started_at: i64,
        by: Option<String>,
        result: Result<Outcome, String>,
    ) -> ScheduleRun {
        let finished_at = date::now_seconds();
        let (failed, outcome, nothing) = match result {
            Ok(Outcome { said, nothing }) => (false, said, nothing),
            Err(why) => (true, why, false),
        };
        if failed {
            tracing::warn!(schedule = %name, %outcome, "a Schedule's run failed");
        } else {
            tracing::info!(schedule = %name, %outcome, "a Schedule ran");
        }
        let run = ScheduleRun {
            id: run_id.clone(),
            started_at: date::timestamp(started_at),
            finished_at: Some(date::timestamp(finished_at)),
            failed,
            outcome: Some(outcome.clone()),
            by: by.clone(),
        };
        let event = (!nothing).then(|| Event::ScheduleRan {
            schedule_id: schedule_id.clone(),
            schedule: name,
            run_id: run_id.clone(),
            by,
            started_at: run.started_at.clone(),
            failed,
            outcome: outcome.clone(),
        });
        let nudge = Nudge::Schedule {
            schedule_id: schedule_id.clone(),
            running: false,
        };
        let logged = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                transaction.execute(
                    "UPDATE schedule_run SET finished_at = ?2, failed = ?3, outcome = ?4 WHERE id = ?1",
                    params![run_id.as_str(), finished_at, failed, outcome],
                )?;
                transaction.execute(
                    "DELETE FROM schedule_run WHERE schedule_id = ?1 AND id NOT IN \
                     (SELECT id FROM schedule_run WHERE schedule_id = ?1 \
                      ORDER BY started_at DESC, id DESC LIMIT ?2)",
                    params![schedule_id.as_str(), KEEP_RUNS],
                )?;
                let logged = event
                    .map(|event| event_log::append(&transaction, &event))
                    .transpose()?;
                transaction.commit()?;
                Ok(logged)
            })
            .await;
        self.forget_running(name);
        match logged {
            Ok(Some(logged)) => self.inner.bus.publish(logged),
            Ok(None) => self.inner.bus.nudge(nudge),
            Err(error) => tracing::error!(schedule = %name, %error, "recording a run"),
        }
        self.inner.wake.notify_one();
        run
    }

    fn forget_running(&self, name: ScheduleName) {
        if let Ok(mut running) = self.inner.running.lock() {
            running.remove(&name);
        }
    }

    /// Runs a process stopped in the middle of: ended as failed, so none shows running.
    /// One whose lock another process holds is still going and stays.
    async fn end_interrupted(&self) -> Result<(), OperationError> {
        for row in self.rows().await? {
            let Some(lock) = self.take_lock(row.name).await? else {
                continue;
            };
            let now = date::now_seconds();
            self.inner
                .store
                .call(move |c| end_unfinished(c, &row.id, now))
                .await?;
            drop(lock);
        }
        Ok(())
    }

    /// The Schedule's lock file, taken without waiting: `None` while another holds it. The
    /// OS lets go when the holder exits, however it exits.
    async fn take_lock(&self, name: ScheduleName) -> Result<Option<File>, OperationError> {
        let mut path = self.inner.database.clone().into_os_string();
        path.push(format!("-{name}.lock"));
        let taken = tokio::task::spawn_blocking(move || {
            let file = OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&path)?;
            match file.try_lock() {
                Ok(()) => Ok(Some(file)),
                Err(TryLockError::WouldBlock) => Ok(None),
                Err(TryLockError::Error(error)) => Err(error),
            }
        })
        .await;
        let internal = |error: String| {
            OperationError::new(ErrorKind::Internal, format!("{name} lock: {error}"))
        };
        taken
            .map_err(|error| internal(error.to_string()))?
            .map_err(|error| internal(error.to_string()))
    }

    /// When the Schedule's unfinished run started, if it has one.
    async fn unfinished_since(&self, id: ScheduleId) -> Option<i64> {
        self.inner
            .store
            .call(move |c| {
                Ok(c.query_row(
                    "SELECT max(started_at) FROM schedule_run \
                     WHERE schedule_id = ?1 AND finished_at IS NULL",
                    [id.as_str()],
                    |r| r.get::<_, Option<i64>>(0),
                )?)
            })
            .await
            .ok()
            .flatten()
    }

    /// When a run of it started that another process is running now.
    async fn running_elsewhere(&self, name: ScheduleName, runs: &[ScheduleRun]) -> Option<i64> {
        let unfinished = runs.first().filter(|run| run.finished_at.is_none())?;
        match self.take_lock(name).await {
            Ok(None) => date::seconds(&unfinished.started_at),
            _ => None,
        }
    }

    /// Every built-in Schedule, seeded on first sight, in [`BUILT_IN`]'s order.
    pub async fn list(&self) -> Result<Vec<Schedule>, StoreError> {
        let rows = self.rows().await?;
        let mut schedules = Vec::new();
        for row in rows {
            schedules.push(self.schedule(row).await?);
        }
        Ok(schedules)
    }

    pub async fn get(&self, id: &ScheduleId) -> Result<Schedule, StoreError> {
        let row = self.row(id).await?;
        self.schedule(row).await
    }

    /// Switches a Schedule on or off, retimes it, or moves its next run. Turned on or
    /// retimed without `next_run_at`, it next runs at the first slot after now.
    pub async fn set(
        &self,
        id: &ScheduleId,
        on: Option<bool>,
        when: Option<When>,
        next_run_at: Option<i64>,
        by: String,
    ) -> Result<Schedule, OperationError> {
        let mut row = self.row(id).await?;
        let now = date::now_seconds();
        let turned_on = on == Some(true) && !row.on;
        if let Some(on) = on {
            row.on = on;
        }
        if let Some(when) = when {
            when.check()
                .map_err(|why| OperationError::new(ErrorKind::InvalidInput, why))?;
            row.when = when;
        }
        row.next_run_at = match (row.on, next_run_at) {
            (false, Some(_)) => {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    "next_run_at: an off Schedule has no next run",
                )
                .with_hint("pass on: true with it"));
            }
            (false, None) => None,
            (true, Some(at)) => Some(at),
            (true, None) if turned_on || when.is_some() || row.next_run_at.is_none() => {
                Some(row.when.next_after(now, self.inner.offset))
            }
            (true, None) => row.next_run_at,
        };
        let event = Event::ScheduleChanged {
            schedule_id: row.id.clone(),
            schedule: row.name,
            by,
            on: row.on,
            when: row.when,
            next_run_at: row.next_run_at.map(date::timestamp),
        };
        let timing = serde_json::to_string(&row.when)
            .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?;
        let (id, on, next) = (row.id.clone(), row.on, row.next_run_at);
        let logged = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                transaction.execute(
                    "UPDATE schedule SET enabled = ?2, timing = ?3, next_run_at = ?4 WHERE id = ?1",
                    params![id.as_str(), on, timing, next],
                )?;
                let logged = event_log::append(&transaction, &event)?;
                transaction.commit()?;
                Ok(logged)
            })
            .await?;
        self.inner.bus.publish(logged);
        self.inner.wake.notify_one();
        Ok(self.schedule(row).await?)
    }

    /// Runs a Schedule now and answers once it ends, whether on or off; it keeps going if
    /// the caller hangs up. Refused while it runs: two runs never overlap.
    pub async fn run(&self, id: &ScheduleId, by: String) -> Result<ScheduleRun, OperationError> {
        let row = self.row(id).await?;
        let handle = self.begin(&row, date::now_seconds(), Some(by)).await?;
        handle
            .await
            .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))
    }

    async fn schedule(&self, row: Row) -> Result<Schedule, StoreError> {
        let id = row.id.clone();
        let runs = self.inner.store.call(move |c| runs(c, &id)).await?;
        let here = self
            .inner
            .running
            .lock()
            .ok()
            .and_then(|running| running.get(&row.name).map(|going| going.started_at));
        let since = match here {
            Some(since) => Some(since),
            None => self.running_elsewhere(row.name, &runs).await,
        };
        let running_since = since.map(date::timestamp);
        let description = self
            .inner
            .defaults
            .iter()
            .find(|d| d.name == row.name)
            .map_or("", |d| d.description);
        Ok(Schedule {
            id: row.id,
            description: description.to_owned(),
            name: row.name,
            on: row.on,
            when: row.when,
            next_run_at: row.next_run_at.filter(|_| row.on).map(date::timestamp),
            running_since,
            runs,
            utc_offset: self.inner.offset,
        })
    }

    async fn row(&self, id: &ScheduleId) -> Result<Row, StoreError> {
        let rows = self.rows().await?;
        rows.into_iter()
            .find(|row| row.id == *id)
            .ok_or_else(|| StoreError::NotFound(format!("Schedule {id}")))
    }

    /// Seeds any built-in Schedule the store has not seen, then reads them all.
    async fn rows(&self) -> Result<Vec<Row>, StoreError> {
        let defaults = self.inner.defaults.clone();
        let offset = self.inner.offset;
        let now = date::now_seconds();
        self.inner
            .store
            .call(move |c| {
                for default in &defaults {
                    seed(c, default, now, offset)?;
                }
                let mut rows = Vec::new();
                for default in &defaults {
                    let row = c.query_row(
                        "SELECT id, enabled, timing, next_run_at FROM schedule WHERE name = ?1",
                        [default.name.as_str()],
                        |r| {
                            Ok((
                                r.get::<_, ScheduleId>(0)?,
                                r.get::<_, bool>(1)?,
                                r.get::<_, String>(2)?,
                                r.get::<_, Option<i64>>(3)?,
                            ))
                        },
                    )?;
                    let (id, on, timing, next_run_at) = row;
                    rows.push(Row {
                        id,
                        name: default.name,
                        on,
                        when: serde_json::from_str(&timing)?,
                        next_run_at,
                    });
                }
                Ok(rows)
            })
            .await
    }
}

/// A new Schedule repeating every so often runs at once, as its loop did before it was a
/// Schedule; one at a time of day waits for it.
fn seed(c: &Connection, default: &BuiltIn, now: i64, offset: UtcOffset) -> Result<(), StoreError> {
    let known = c
        .query_row(
            "SELECT 1 FROM schedule WHERE name = ?1",
            [default.name.as_str()],
            |_| Ok(()),
        )
        .optional()?;
    if known.is_some() {
        return Ok(());
    }
    let next = match default.when {
        When::Every { .. } => now,
        when => when.next_after(now, offset),
    };
    c.execute(
        "INSERT INTO schedule (id, name, enabled, timing, next_run_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            ScheduleId::generate().as_str(),
            default.name.as_str(),
            default.on,
            serde_json::to_string(&default.when)?,
            default.on.then_some(next),
        ],
    )?;
    Ok(())
}

/// Call only holding the Schedule's lock: then no unfinished run is still going.
fn end_unfinished(c: &Connection, id: &ScheduleId, now: i64) -> Result<(), StoreError> {
    c.execute(
        "UPDATE schedule_run SET finished_at = ?2, failed = 1, \
         outcome = 'interrupted: Bowerbird stopped' \
         WHERE schedule_id = ?1 AND finished_at IS NULL",
        params![id.as_str(), now],
    )?;
    Ok(())
}

fn overlap(name: ScheduleName, since: Option<i64>) -> OperationError {
    let since = since.map_or_else(|| "now".to_owned(), date::timestamp);
    OperationError::new(
        ErrorKind::Conflict,
        format!("{name} is running since {since}; two runs never overlap"),
    )
    .with_hint("schedule_get says when it ends")
}

fn runs(c: &Connection, id: &ScheduleId) -> Result<Vec<ScheduleRun>, StoreError> {
    let mut statement = c.prepare(
        "SELECT id, started_at, finished_at, failed, outcome, by FROM schedule_run \
         WHERE schedule_id = ?1 ORDER BY started_at DESC, id DESC LIMIT ?2",
    )?;
    let runs = statement
        .query_map(params![id.as_str(), KEEP_RUNS], |r| {
            Ok(ScheduleRun {
                id: r.get(0)?,
                started_at: date::timestamp(r.get(1)?),
                finished_at: r.get::<_, Option<i64>>(2)?.map(date::timestamp),
                failed: r.get(3)?,
                outcome: r.get(4)?,
                by: r.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(runs)
}

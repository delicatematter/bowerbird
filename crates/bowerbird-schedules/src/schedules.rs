use std::collections::HashMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bowerbird_core::id::{ScheduleId, ScheduleRunId};
use bowerbird_core::schedule::{ScheduleName, When};
use bowerbird_core::{ErrorKind, Event, EventBus, Nudge, OperationError, date};
use bowerbird_store::{Store, StoreError, event_log, record};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::built_in::{BUILT_IN, BuiltIn};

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
}

/// A Schedule as stored; [`Schedule`] adds its description and runs.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ScheduleRecord {
    id: ScheduleId,
    name: ScheduleName,
    on: bool,
    when: When,
    /// Unix seconds.
    #[serde(with = "date::stored_option")]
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
    defaults: Vec<(BuiltIn, Work)>,
    /// This process's runs, by name, each holding its Schedule's lock file, which keeps
    /// out any other run, in this process or another on the same store.
    running: Mutex<HashMap<ScheduleName, Running>>,
    /// The database's path: a Schedule's lock file sits beside it.
    database: PathBuf,
    wake: Notify,
}

impl Schedules {
    /// `works` gives each built-in Schedule its work.
    pub fn new(store: Store, bus: EventBus, works: impl Fn(ScheduleName) -> Work) -> Self {
        let defaults = BUILT_IN
            .iter()
            .copied()
            .map(|default| (default, works(default.name)))
            .collect();
        Self {
            inner: Arc::new(Inner {
                database: store.path().to_owned(),
                store,
                bus,
                defaults,
                running: Mutex::default(),
                wake: Notify::new(),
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
        let mut started = Vec::new();
        let mut next = None::<i64>;
        for (record, (_, work)) in rows {
            let Some(at) = record.next_run_at.filter(|_| record.on) else {
                continue;
            };
            if self.is_running(record.name) {
                continue;
            }
            if at > now {
                next = Some(next.map_or(at, |next| next.min(at)));
                continue;
            }
            match self.begin(&record, work, now, None).await {
                Ok(handle) => started.push(handle),
                // Running already, here or elsewhere; looked at again within `LOOK_AGAIN`.
                Err(error) if error.kind == ErrorKind::Conflict => {
                    tracing::debug!(schedule = %record.name, %error, "due, running already");
                }
                Err(error) => tracing::error!(schedule = %record.name, %error, "starting a run"),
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
        schedule: &ScheduleRecord,
        work: &Work,
        now: i64,
        by: Option<String>,
    ) -> Result<JoinHandle<ScheduleRun>, OperationError> {
        let work = Arc::clone(work);
        let run_id = ScheduleRunId::generate();
        // The lock alone keeps runs apart, in this process too: each take opens the file anew.
        let Some(lock) = self.take_lock(schedule.name).await? else {
            let since = self.unfinished_since(schedule.id.clone()).await;
            return Err(overlap(schedule.name, since));
        };
        let asked = by.is_some();
        let next = (!asked && schedule.on).then(|| schedule.when.next_after(now));
        let run = ScheduleRun {
            id: run_id.clone(),
            schedule_id: schedule.id.clone(),
            started_at: date::timestamp(now),
            finished_at: None,
            failed: false,
            outcome: None,
            by: by.clone(),
        };
        let (schedule_id, when) = (schedule.id.clone(), schedule.when);
        let recorded = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                // Holding the lock, an unfinished run is one whose process died.
                end_unfinished(&transaction, &schedule_id, now)?;
                write_run(&transaction, &run)?;
                // Guarded: a `schedule_set` since `records()` read it keeps its own timing.
                if let Some(next) = next
                    && let Some(mut stored) = read_schedule(&transaction, &schedule_id)?
                    && stored.on
                    && stored.when == when
                {
                    stored.next_run_at = Some(next);
                    write_schedule(&transaction, &stored)?;
                }
                transaction.commit()?;
                Ok(())
            })
            .await;
        recorded?;
        if let Ok(mut running) = self.inner.running.lock() {
            running.insert(
                schedule.name,
                Running {
                    started_at: now,
                    _lock: lock,
                },
            );
        }
        self.inner.bus.nudge(Nudge::Schedule {
            schedule_id: schedule.id.clone(),
            running: true,
        });
        let schedules = self.clone();
        let (schedule_id, name) = (schedule.id.clone(), schedule.name);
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
            schedule_id: schedule_id.clone(),
            started_at: date::timestamp(started_at),
            finished_at: Some(date::timestamp(finished_at)),
            failed,
            outcome: Some(outcome.clone()),
            by: by.clone(),
        };
        let event = (!nothing).then(|| Event::ScheduleRan {
            schedule_id: schedule_id.clone(),
            schedule: name,
            run_id,
            by,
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
        for (schedule, _) in self.records(date::now_seconds()).await? {
            let Some(lock) = self.take_lock(schedule.name).await? else {
                continue;
            };
            let now = date::now_seconds();
            self.inner
                .store
                .call(move |c| end_unfinished(c, &schedule.id, now))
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
        let unfinished = self
            .inner
            .store
            .call(move |c| unfinished(c, &id))
            .await
            .ok()?;
        unfinished
            .iter()
            .filter_map(|run| date::seconds(&run.started_at))
            .max()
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
        let rows = self.records(date::now_seconds()).await?;
        let mut schedules = Vec::new();
        for (schedule, (default, _)) in rows {
            schedules.push(self.schedule(schedule, default.description).await?);
        }
        Ok(schedules)
    }

    /// Switches a Schedule on or off, retimes it, or moves its next run. Turned on or
    /// retimed without `next_run_at`, it next runs one `when` from now.
    pub async fn set(
        &self,
        id: &ScheduleId,
        on: Option<bool>,
        when: Option<When>,
        next_run_at: Option<i64>,
        by: String,
    ) -> Result<Schedule, OperationError> {
        let (mut schedule, (default, _)) = self.record(id).await?;
        let now = date::now_seconds();
        let turned_on = on == Some(true) && !schedule.on;
        if let Some(on) = on {
            schedule.on = on;
        }
        if let Some(when) = when {
            when.check()
                .map_err(|why| OperationError::new(ErrorKind::InvalidInput, why))?;
            schedule.when = when;
        }
        schedule.next_run_at = match (schedule.on, next_run_at) {
            (false, Some(_)) => {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    "next_run_at: an off Schedule has no next run",
                )
                .with_hint("pass on: true with it"));
            }
            (false, None) => None,
            (true, Some(at)) => Some(at),
            (true, None) if turned_on || when.is_some() || schedule.next_run_at.is_none() => {
                Some(schedule.when.next_after(now))
            }
            (true, None) => schedule.next_run_at,
        };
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
        Ok(self.schedule(schedule, default.description).await?)
    }

    /// Runs a Schedule now and answers once it ends, whether on or off; it keeps going if
    /// the caller hangs up. Refused while it runs: two runs never overlap.
    pub async fn run(&self, id: &ScheduleId, by: String) -> Result<ScheduleRun, OperationError> {
        let (schedule, (_, work)) = self.record(id).await?;
        let handle = self
            .begin(&schedule, work, date::now_seconds(), Some(by))
            .await?;
        handle
            .await
            .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))
    }

    async fn schedule(
        &self,
        schedule: ScheduleRecord,
        description: &str,
    ) -> Result<Schedule, StoreError> {
        let id = schedule.id.clone();
        let runs = self.inner.store.call(move |c| runs(c, &id)).await?;
        let here = self
            .inner
            .running
            .lock()
            .ok()
            .and_then(|running| running.get(&schedule.name).map(|going| going.started_at));
        let since = match here {
            Some(since) => Some(since),
            None => self.running_elsewhere(schedule.name, &runs).await,
        };
        let running_since = since.map(date::timestamp);
        Ok(Schedule {
            id: schedule.id,
            description: description.to_owned(),
            name: schedule.name,
            on: schedule.on,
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
        id: &ScheduleId,
    ) -> Result<(ScheduleRecord, &(BuiltIn, Work)), StoreError> {
        let rows = self.records(date::now_seconds()).await?;
        rows.into_iter()
            .find(|(schedule, _)| schedule.id == *id)
            .ok_or_else(|| StoreError::NotFound(format!("Schedule {id}")))
    }

    /// Seeds any built-in Schedule the store has not seen, due at `now`, then reads them
    /// all, each beside its built-in and work. A run's `now` seeds, so what it seeds is
    /// due in that same run.
    async fn records(
        &self,
        now: i64,
    ) -> Result<Vec<(ScheduleRecord, &(BuiltIn, Work))>, StoreError> {
        let defaults: Vec<BuiltIn> = self.inner.defaults.iter().map(|(d, _)| *d).collect();
        let stored = self
            .inner
            .store
            .call(move |c| {
                let mut stored = Vec::new();
                for default in &defaults {
                    let schedule = match read_schedule_named(c, default.name)? {
                        Some(schedule) => schedule,
                        None => seed(c, default, now)?,
                    };
                    stored.push(schedule);
                }
                Ok(stored)
            })
            .await?;
        Ok(stored.into_iter().zip(&self.inner.defaults).collect())
    }
}

/// A new Schedule runs at once.
fn seed(c: &Connection, default: &BuiltIn, now: i64) -> Result<ScheduleRecord, StoreError> {
    let schedule = ScheduleRecord {
        id: ScheduleId::generate(),
        name: default.name,
        on: default.on,
        when: default.when,
        next_run_at: default.on.then_some(now),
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

fn read_schedule_named(
    c: &Connection,
    name: ScheduleName,
) -> Result<Option<ScheduleRecord>, StoreError> {
    c.query_row(
        "SELECT id, body FROM schedule WHERE name = ?1",
        [name.as_str()],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    )
    .optional()?
    .map(|(id, body)| record::decode("schedule", &id, &body))
    .transpose()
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

/// Call only holding the Schedule's lock: then no unfinished run is still going.
fn end_unfinished(c: &Connection, id: &ScheduleId, now: i64) -> Result<(), StoreError> {
    for mut run in unfinished(c, id)? {
        run.finished_at = Some(date::timestamp(now));
        run.failed = true;
        run.outcome = Some("interrupted: Bowerbird stopped".to_owned());
        write_run(c, &run)?;
    }
    Ok(())
}

fn overlap(name: ScheduleName, since: Option<i64>) -> OperationError {
    let since = since.map_or_else(|| "now".to_owned(), date::timestamp);
    OperationError::new(
        ErrorKind::Conflict,
        format!("{name} is running since {since}; two runs never overlap"),
    )
    .with_hint("schedule_list shows its running_since until it ends")
}

#[cfg(test)]
mod tests {
    use bowerbird_store::testing;

    use super::*;

    /// store.md, "Every kind's older rows are read in their own area".
    #[tokio::test]
    async fn reads_every_schedules_row() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::kept_state_all(&dir).await.unwrap();
        let (runs, rows) = store
            .call(|c| {
                let runs = testing::read_each(c, "schedule", "id", |id| {
                    let id: ScheduleId = id.parse().unwrap();
                    read_schedule(c, &id)?;
                    read_runs(c, &id)
                })?;
                let rows: u32 =
                    c.query_row("SELECT count(*) FROM schedule_run", [], |row| row.get(0))?;
                Ok((runs.concat().len(), rows as usize))
            })
            .await
            .unwrap();
        assert_eq!(runs, rows, "every run is read");
        let nothing = work(|_| async { Ok(Outcome::nothing_if(true, "")) });
        Schedules::new(store, EventBus::default(), move |_| nothing.clone())
            .list()
            .await
            .unwrap();
    }
}

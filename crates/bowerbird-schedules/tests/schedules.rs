//! Schedules through their public surface, on the test clock: `run_due_at` takes the time.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bowerbird_core::id::ScheduleId;
use bowerbird_core::schedule::{ScheduleName, TimeUnit, When};
use bowerbird_core::{ErrorKind, EventBus, OperationError, date};
use bowerbird_schedules::{BUILT_IN, Outcome, Run, Schedule, ScheduleRun, Schedules, work};
use bowerbird_store::Store;
use tempfile::TempDir;
use tokio::sync::Semaphore;

struct Harness {
    dir: Arc<TempDir>,
    store: Store,
    schedules: Schedules,
    /// Runs of each built-in Schedule, by its place in `BUILT_IN`.
    runs: Arc<Vec<AtomicU32>>,
    /// The library scan waits for a permit while this is closed, so a run can be held open.
    gate: Arc<Semaphore>,
}

fn harness() -> Harness {
    harness_in(Arc::new(TempDir::new().unwrap()))
}

/// Another process's view: its own store connection and Schedules on `dir`'s database.
fn harness_in(dir: Arc<TempDir>) -> Harness {
    let store = Store::new(
        dir.path().join("bowerbird.db"),
        &[bowerbird_schedules::TABLES],
    );
    let runs: Arc<Vec<AtomicU32>> = Arc::new(BUILT_IN.iter().map(|_| AtomicU32::new(0)).collect());
    let gate = Arc::new(Semaphore::new(1000));
    let (all, held) = (Arc::clone(&runs), Arc::clone(&gate));
    let works = move |name: ScheduleName| {
        let index = BUILT_IN.iter().position(|b| b.name == name).unwrap();
        let (runs, gate) = (Arc::clone(&all), Arc::clone(&held));
        let gated = name == ScheduleName::LibraryScan;
        let nothing = name == ScheduleName::Retention;
        work(move |_: Run| {
            let (runs, gate) = (Arc::clone(&runs), Arc::clone(&gate));
            async move {
                if gated {
                    let _permit = gate.acquire().await.map_err(|e| e.to_string())?;
                }
                runs[index].fetch_add(1, Ordering::SeqCst);
                let said = if nothing { "0 pruned" } else { "done" };
                Ok(Outcome::nothing_if(nothing, said))
            }
        })
    };
    let schedules = Schedules::new(store.clone(), EventBus::default(), works);
    Harness {
        dir,
        store,
        schedules,
        runs,
        gate,
    }
}

impl Harness {
    async fn schedule(&self, name: ScheduleName) -> Schedule {
        let all = self.schedules.list().await.unwrap();
        all.into_iter().find(|s| s.name == name).unwrap()
    }

    fn runs_of(&self, name: ScheduleName) -> u32 {
        let index = BUILT_IN.iter().position(|b| b.name == name).unwrap();
        self.runs[index].load(Ordering::SeqCst)
    }

    async fn set(&self, id: &ScheduleId, on: Option<bool>, when: Option<When>) -> Schedule {
        self.schedules
            .set(id, on, when, None, "test".into())
            .await
            .unwrap()
    }

    async fn schedule_rans(&self) -> i64 {
        self.store
            .call(|c| {
                Ok(c.query_row(
                    "SELECT count(*) FROM event WHERE name = 'schedule_ran'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap()
    }

    /// Starts a held library scan and answers once it shows running.
    async fn hold_a_scan(&self) -> tokio::task::JoinHandle<Result<ScheduleRun, OperationError>> {
        let scan = self.schedule(ScheduleName::LibraryScan).await;
        let first = {
            let (schedules, id) = (self.schedules.clone(), scan.id.clone());
            tokio::spawn(async move { schedules.run(&id, "test".into()).await })
        };
        while self
            .schedule(ScheduleName::LibraryScan)
            .await
            .running_since
            .is_none()
        {
            tokio::task::yield_now().await;
        }
        first
    }

    async fn next_run(&self, name: ScheduleName) -> Option<i64> {
        let schedule = self.schedule(name).await;
        schedule.next_run_at.as_deref().and_then(date::seconds)
    }
}

#[tokio::test]
async fn a_new_schedule_every_so_often_runs_at_once_and_then_at_its_interval() {
    let h = harness();
    let now = date::now_seconds();
    h.schedules.run_due_at(now).await.unwrap();
    assert!(
        BUILT_IN.iter().all(|b| h.runs_of(b.name) == 1),
        "every built-in runs at first start"
    );
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    assert_eq!(scan.runs.len(), 1);
    assert_eq!(scan.runs[0].outcome.as_deref(), Some("done"));
    let next = h.next_run(ScheduleName::LibraryScan).await.unwrap();
    assert_eq!(next, now + 6 * 3600);
    h.schedules.run_due_at(next - 1).await.unwrap();
    assert_eq!(h.runs_of(ScheduleName::LibraryScan), 1);
    h.schedules.run_due_at(next).await.unwrap();
    assert_eq!(h.runs_of(ScheduleName::LibraryScan), 2);
}

#[tokio::test]
async fn an_off_schedule_never_runs_but_run_now_still_does() {
    let h = harness();
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    let off = h.set(&scan.id, Some(false), None).await;
    assert!(!off.on);
    assert_eq!(off.next_run_at, None);
    let now = date::now_seconds();
    for day in 0..10 {
        h.schedules.run_due_at(now + day * 86_400).await.unwrap();
    }
    assert_eq!(h.runs_of(ScheduleName::LibraryScan), 0);
    let run = h.schedules.run(&scan.id, "test".into()).await.unwrap();
    assert_eq!(
        (run.outcome.as_deref(), run.by.as_deref()),
        (Some("done"), Some("test"))
    );
    assert_eq!(h.runs_of(ScheduleName::LibraryScan), 1);
    assert!(
        !h.schedule(ScheduleName::LibraryScan).await.on,
        "run now leaves it off"
    );

    let on = h.set(&scan.id, Some(true), None).await;
    let next = date::seconds(on.next_run_at.as_deref().unwrap()).unwrap();
    h.schedules.run_due_at(next).await.unwrap();
    assert_eq!(h.runs_of(ScheduleName::LibraryScan), 2, "on again, it runs");
}

#[tokio::test]
async fn retiming_moves_the_next_run_and_it_runs_at_its_new_time() {
    let h = harness();
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    h.schedules.run_due_at(date::now_seconds()).await.unwrap();
    let half_hour = When::new(30, TimeUnit::Minutes);
    let before = date::now_seconds();
    h.set(&scan.id, None, Some(half_hour)).await;
    let after = date::now_seconds();
    let next = h.next_run(ScheduleName::LibraryScan).await.unwrap();
    assert!(
        (before + 1800..=after + 1800).contains(&next),
        "one cadence from the change"
    );
    h.schedules.run_due_at(next - 1).await.unwrap();
    assert_eq!(h.runs_of(ScheduleName::LibraryScan), 1);
    h.schedules.run_due_at(next).await.unwrap();
    assert_eq!(h.runs_of(ScheduleName::LibraryScan), 2);
    assert_eq!(
        h.next_run(ScheduleName::LibraryScan).await,
        Some(next + 1800),
        "then from that run's start"
    );

    let two_days = When::new(2, TimeUnit::Days);
    let before = date::now_seconds();
    let retimed = h.set(&scan.id, None, Some(two_days)).await;
    let after = date::now_seconds();
    assert_eq!(retimed.when, two_days);
    let next = h.next_run(ScheduleName::LibraryScan).await.unwrap();
    assert!((before + 2 * 86_400..=after + 2 * 86_400).contains(&next));
}

#[tokio::test]
async fn a_schedule_due_while_down_runs_once_not_once_per_missed_slot() {
    let h = harness();
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    let now = date::now_seconds();
    let hourly = When::new(1, TimeUnit::Hours);
    let week_ago = now - 7 * 86_400;
    h.schedules
        .set(&scan.id, None, Some(hourly), Some(week_ago), "test".into())
        .await
        .unwrap();
    h.schedules.run_due_at(now).await.unwrap();
    h.schedules.run_due_at(now).await.unwrap();
    assert_eq!(h.runs_of(ScheduleName::LibraryScan), 1);
    assert_eq!(
        h.next_run(ScheduleName::LibraryScan).await,
        Some(now + 3600)
    );
}

#[tokio::test]
async fn two_runs_of_one_schedule_never_overlap() {
    let h = harness();
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    let held = h.gate.acquire_many(1000).await.unwrap();
    let first = {
        let (schedules, id) = (h.schedules.clone(), scan.id.clone());
        tokio::spawn(async move { schedules.run(&id, "test".into()).await })
    };
    let running = loop {
        let scan = h.schedule(ScheduleName::LibraryScan).await;
        if scan.running_since.is_some() {
            break scan;
        }
        tokio::task::yield_now().await;
    };
    assert!(
        running.runs[0].finished_at.is_none(),
        "listed while it runs"
    );
    let refused = h.schedules.run(&scan.id, "test".into()).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "{refused:?}");
    let due = h
        .schedules
        .run_due_at(date::now_seconds() + 30 * 86_400)
        .await;
    let started: Vec<_> = due
        .unwrap()
        .into_iter()
        .filter(|run| run.id != running.runs[0].id)
        .collect();
    assert!(
        started.iter().all(|run| run.outcome.is_some()),
        "others ran: {started:?}"
    );
    drop(held);
    first.await.unwrap().unwrap();
    assert_eq!(
        h.runs_of(ScheduleName::LibraryScan),
        1,
        "the due run was not started beside it"
    );
    assert!(
        h.schedule(ScheduleName::LibraryScan)
            .await
            .running_since
            .is_none()
    );
}

#[tokio::test]
async fn two_processes_on_one_store_never_overlap_a_run() {
    let serve = harness();
    let cli = harness_in(Arc::clone(&serve.dir));
    let held = serve.gate.acquire_many(1000).await.unwrap();
    let first = serve.hold_a_scan().await;
    let scan = cli.schedule(ScheduleName::LibraryScan).await;
    assert!(scan.running_since.is_some(), "seen running from the other");

    let refused = cli
        .schedules
        .run(&scan.id, "test".into())
        .await
        .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "{refused:?}");
    cli.schedules
        .run_due_at(date::now_seconds() + 30 * 86_400)
        .await
        .unwrap();
    assert_eq!(
        cli.runs_of(ScheduleName::LibraryScan),
        0,
        "the due run waits"
    );
    // Off, so cli's own loop cannot take the lock before the asked run below.
    cli.set(&scan.id, Some(false), None).await;
    cli.schedules.start().await;
    let going = serve.schedule(ScheduleName::LibraryScan).await;
    assert!(
        going.runs[0].finished_at.is_none(),
        "a start-up does not end the other's run: {:?}",
        going.runs[0]
    );

    drop(held);
    let run = first.await.unwrap().unwrap();
    assert_eq!((run.failed, run.outcome.as_deref()), (false, Some("done")));
    let run = cli.schedules.run(&scan.id, "test".into()).await.unwrap();
    assert_eq!(run.outcome.as_deref(), Some("done"), "free once it ended");
    assert_eq!(
        (
            serve.runs_of(ScheduleName::LibraryScan),
            cli.runs_of(ScheduleName::LibraryScan)
        ),
        (1, 1)
    );
}

#[tokio::test]
async fn a_run_whose_process_died_ends_interrupted_at_the_next_run() {
    let h = harness();
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    let id = scan.id.clone();
    let dead = bowerbird_core::id::ScheduleRunId::generate();
    let run = ScheduleRun {
        id: dead.clone(),
        schedule_id: id.clone(),
        started_at: date::timestamp(date::now_seconds() - 60),
        finished_at: None,
        failed: false,
        outcome: None,
        by: None,
    };
    h.store
        .call(move |c| {
            c.execute(
                "INSERT INTO schedule_run (id, schedule_id, body) VALUES (?1, ?2, ?3)",
                (
                    run.id.as_str(),
                    id.as_str(),
                    bowerbird_store::record::encode(&run)?,
                ),
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    assert_eq!(scan.running_since, None, "nobody holds its lock");

    h.schedules.run(&scan.id, "test".into()).await.unwrap();
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    let ended = scan.runs.iter().find(|run| run.id == dead).unwrap();
    assert_eq!(
        (ended.failed, ended.outcome.as_deref()),
        (true, Some("interrupted: Bowerbird stopped"))
    );
}

#[tokio::test]
async fn a_run_that_did_nothing_updates_its_last_run_and_logs_no_event() {
    let h = harness();
    let retention = h.schedule(ScheduleName::Retention).await;
    let run = h.schedules.run(&retention.id, "test".into()).await.unwrap();
    assert_eq!(run.outcome.as_deref(), Some("0 pruned"));
    let retention = h.schedule(ScheduleName::Retention).await;
    assert_eq!(
        retention.runs[0].id, run.id,
        "the last run is the one that did nothing"
    );
    assert!(retention.runs[0].finished_at.is_some());
    assert_eq!(h.schedule_rans().await, 0);

    let scan = h.schedule(ScheduleName::LibraryScan).await;
    h.schedules.run(&scan.id, "test".into()).await.unwrap();
    assert_eq!(
        h.schedule_rans().await,
        1,
        "a run that did something logs one"
    );
}

#[tokio::test]
async fn a_bad_time_or_an_off_next_run_is_refused() {
    let h = harness();
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    let zero = When::new(0, TimeUnit::Minutes);
    let refused = h
        .schedules
        .set(&scan.id, None, Some(zero), None, "test".into())
        .await
        .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::InvalidInput);
    let refused = h
        .schedules
        .set(&scan.id, Some(false), None, Some(0), "test".into())
        .await
        .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::InvalidInput);
}

#[tokio::test]
async fn an_unknown_key_in_a_stored_schedule_is_ignored_and_gone_after_its_next_write() {
    let h = harness();
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    let id = scan.id.clone();
    let retired = move |c: &rusqlite::Connection| -> Result<bool, rusqlite::Error> {
        c.query_row(
            "SELECT json_type(body, '$.retired') IS NOT NULL FROM schedule WHERE id = ?1",
            [id.as_str()],
            |r| r.get(0),
        )
    };
    let id = scan.id.clone();
    h.store
        .call(move |c| {
            c.execute(
                "UPDATE schedule SET body = json_set(body, '$.retired', 'gone') WHERE id = ?1",
                [id.as_str()],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(
        h.schedule(ScheduleName::LibraryScan).await.on,
        "read past it"
    );

    h.set(&scan.id, Some(false), None).await;
    let kept = h.store.call(move |c| Ok(retired(c)?)).await.unwrap();
    assert!(!kept, "the write left it out");
}

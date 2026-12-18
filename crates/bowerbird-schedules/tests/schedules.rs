//! Schedules through their public surface, on the test clock: `run_due_at` takes the time.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use bowerbird_core::Span;
use bowerbird_core::id::ScheduleId;
use bowerbird_core::schedule::ScheduleName;
use bowerbird_core::{ErrorKind, EventBus, date};
use bowerbird_schedules::{
    BUILT_IN, Outcome, Run, Schedule, ScheduleRef, ScheduleRun, Schedules, work,
};
use bowerbird_store::Store;
use tempfile::TempDir;
use tokio::sync::{Notify, Semaphore};

struct Harness {
    _dir: TempDir,
    store: Store,
    schedules: Schedules,
    /// Runs of each built-in Schedule, by its place in `BUILT_IN`.
    runs: Arc<Vec<AtomicU32>>,
    /// The library scan waits for a permit while this is closed, so a run can be held open.
    gate: Arc<Semaphore>,
    /// Told as the library scan's work starts, by when its run is recorded.
    started: Arc<Notify>,
}

fn harness() -> Harness {
    let dir = TempDir::new().unwrap();
    let store = Store::open(
        dir.path().join("bowerbird.db"),
        &[bowerbird_schedules::TABLES],
    )
    .unwrap();
    let runs: Arc<Vec<AtomicU32>> = Arc::new(BUILT_IN.iter().map(|_| AtomicU32::new(0)).collect());
    let gate = Arc::new(Semaphore::new(1000));
    let started = Arc::new(Notify::new());
    let (all, held, told) = (Arc::clone(&runs), Arc::clone(&gate), Arc::clone(&started));
    let works = move |name: ScheduleName| {
        let index = BUILT_IN.iter().position(|b| b.name == name).unwrap();
        let (runs, gate, started) = (Arc::clone(&all), Arc::clone(&held), Arc::clone(&told));
        let gated = name == ScheduleName::LibraryScan;
        let nothing = name == ScheduleName::Retention;
        work(move |_: Run| {
            let (runs, gate, started) =
                (Arc::clone(&runs), Arc::clone(&gate), Arc::clone(&started));
            async move {
                if gated {
                    started.notify_one();
                    let _permit = gate.acquire().await.map_err(|e| e.to_string())?;
                }
                runs[index].fetch_add(1, Ordering::SeqCst);
                let said = if nothing { "0 pruned" } else { "done" };
                Ok(Outcome::nothing_if(nothing, said))
            }
        })
    };
    let schedules = Schedules::new(
        store.clone(),
        EventBus::default(),
        works,
        Arc::new(std::collections::BTreeMap::new),
    );
    Harness {
        _dir: dir,
        store,
        schedules,
        runs,
        gate,
        started,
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

    async fn set(&self, id: &ScheduleId, on: Option<bool>, when: Option<Span>) -> Schedule {
        self.schedules
            .set(&ScheduleRef::Id(id.clone()), on, when, "test".into())
            .await
            .unwrap()
            .0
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

    /// `schedule_run`, then the run once it ends.
    async fn run_to_end(&self, id: &ScheduleId) -> ScheduleRun {
        let started = self
            .schedules
            .run(&ScheduleRef::Id(id.clone()), "test".into())
            .await
            .unwrap();
        self.schedules.ended(&started.id).await.unwrap()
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
    let run = h.run_to_end(&scan.id).await;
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
    let half_hour = Span::minutes(30);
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

    let two_days = Span::days(2);
    let before = date::now_seconds();
    let retimed = h.set(&scan.id, None, Some(two_days)).await;
    let after = date::now_seconds();
    assert_eq!(retimed.when, two_days);
    let next = h.next_run(ScheduleName::LibraryScan).await.unwrap();
    assert!((before + 2 * 86_400..=after + 2 * 86_400).contains(&next));
}

/// #2635: Run now left the next run where it was, so the page read "now" a moment after.
#[tokio::test]
async fn run_now_counts_the_next_run_from_that_run() {
    let h = harness();
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    let seeded = h.next_run(ScheduleName::LibraryScan).await.unwrap();
    let before = date::now_seconds();
    h.run_to_end(&scan.id).await;
    let next = h.next_run(ScheduleName::LibraryScan).await.unwrap();
    assert!(seeded <= before + 1, "a new Schedule is due at once");
    assert!(
        next >= before + scan.when.as_i64(),
        "one cadence from the run"
    );
}

/// #865: the time it has already, set again, keeps the next run and logs nothing.
#[tokio::test]
async fn setting_what_a_schedule_has_changes_nothing() {
    let h = harness();
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    let half_hour = Span::minutes(30);
    h.set(&scan.id, Some(true), Some(half_hour)).await;
    let next = h.next_run(ScheduleName::LibraryScan).await;
    let changes = || {
        h.store.call(|c| {
            Ok(c.query_row(
                "SELECT count(*) FROM event WHERE name = 'schedule_changed'",
                [],
                |r| r.get::<_, i64>(0),
            )?)
        })
    };
    let logged = changes().await.unwrap();
    let (again, change) = h
        .schedules
        .set(
            &ScheduleRef::Id(scan.id.clone()),
            Some(true),
            Some(half_hour),
            "test".into(),
        )
        .await
        .unwrap();
    assert_eq!(change, None);
    assert_eq!(again.next_run_at.as_deref().and_then(date::seconds), next);
    assert_eq!(changes().await.unwrap(), logged, "no Event");

    let (_, change) = h
        .schedules
        .set(
            &ScheduleRef::Id(scan.id.clone()),
            Some(false),
            Some(Span::days(1)),
            "test".into(),
        )
        .await
        .unwrap();
    assert_eq!(change.as_deref(), Some("off · every 1d"));
}

#[tokio::test]
async fn a_schedule_due_while_down_runs_once_not_once_per_missed_slot() {
    let h = harness();
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    h.set(&scan.id, None, Some(Span::hours(1))).await;
    let week_later = date::now_seconds() + 7 * 86_400;
    h.schedules.run_due_at(week_later).await.unwrap();
    h.schedules.run_due_at(week_later).await.unwrap();
    assert_eq!(h.runs_of(ScheduleName::LibraryScan), 1);
    assert_eq!(
        h.next_run(ScheduleName::LibraryScan).await,
        Some(week_later + 3600)
    );
}

#[tokio::test]
async fn two_runs_of_one_schedule_never_overlap() {
    let h = harness();
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    let held = h.gate.acquire_many(1000).await.unwrap();
    let first = h
        .schedules
        .run(&ScheduleRef::Id(scan.id.clone()), "test".into())
        .await
        .unwrap();
    // Not a poll of `running_since`: it shows from the claim, before the run is recorded
    // (#831).
    h.started.notified().await;
    let running = h.schedule(ScheduleName::LibraryScan).await;
    assert!(running.running_since.is_some(), "running");
    assert!(
        running.runs[0].finished_at.is_none(),
        "listed while it runs"
    );
    let refused = h
        .schedules
        .run(&ScheduleRef::Id(scan.id.clone()), "test".into())
        .await
        .unwrap_err();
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
    h.schedules.ended(&first.id).await.unwrap();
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
async fn a_run_unfinished_at_start_ends_interrupted() {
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
        cause: None,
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
    assert_eq!(scan.running_since, None, "not running in this process");

    h.schedules.start().await;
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
    let run = h.run_to_end(&retention.id).await;
    assert_eq!(run.outcome.as_deref(), Some("0 pruned"));
    let retention = h.schedule(ScheduleName::Retention).await;
    assert_eq!(
        retention.runs[0].id, run.id,
        "the last run is the one that did nothing"
    );
    assert!(retention.runs[0].finished_at.is_some());
    assert_eq!(h.schedule_rans().await, 0);

    let scan = h.schedule(ScheduleName::LibraryScan).await;
    h.run_to_end(&scan.id).await;
    assert_eq!(
        h.schedule_rans().await,
        1,
        "a run that did something logs one"
    );
}

#[tokio::test]
async fn a_bad_time_is_refused() {
    let h = harness();
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    let zero = Span::ZERO;
    let refused = h
        .schedules
        .set(
            &ScheduleRef::Id(scan.id.clone()),
            None,
            Some(zero),
            "test".into(),
        )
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

/// #1524: a long run answers at once, as started; a second call while it runs is refused
/// and starts nothing; its end is read from `schedule_list` and its `schedule_ran`.
#[tokio::test(start_paused = true)]
async fn run_now_answers_at_once_and_its_end_is_read_later() {
    let h = harness();
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    let held = h.gate.acquire_many(1000).await.unwrap();
    let scan_ref = ScheduleRef::Id(scan.id.clone());
    let call = h.schedules.run(&scan_ref, "test".into());
    let started = tokio::time::timeout(Duration::from_secs(1), call)
        .await
        .expect("answers within a second, the run still going")
        .unwrap();
    assert_eq!(
        (started.finished_at.as_deref(), started.outcome.as_deref()),
        (None, None)
    );
    assert_eq!(started.by.as_deref(), Some("test"));

    h.started.notified().await;
    let refused = h
        .schedules
        .run(&ScheduleRef::Id(scan.id.clone()), "test".into())
        .await
        .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "{refused:?}");
    let running = h.schedule(ScheduleName::LibraryScan).await;
    assert!(running.running_since.is_some());
    assert_eq!(running.runs.len(), 1, "the refused call started nothing");
    assert_eq!(running.runs[0].id, started.id);

    drop(held);
    let ended = h.schedules.ended(&started.id).await.unwrap();
    assert_eq!(ended.outcome.as_deref(), Some("done"));
    let listed = h.schedule(ScheduleName::LibraryScan).await;
    assert_eq!(listed.running_since, None);
    assert_eq!(listed.runs[0].outcome.as_deref(), Some("done"));
    assert_eq!(h.schedule_rans().await, 1);
    assert_eq!(h.runs_of(ScheduleName::LibraryScan), 1);
}

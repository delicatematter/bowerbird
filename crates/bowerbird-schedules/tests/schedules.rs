//! Schedules through their public surface, on the test clock: `run_due_at` takes the time.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bowerbird_core::id::ScheduleId;
use bowerbird_core::schedule::{ScheduleName, TimeOfDay, UtcOffset, Weekday, When};
use bowerbird_core::{ErrorKind, EventBus, date};
use bowerbird_schedules::{BUILT_IN, Run, Schedule, ScheduleSettings, Schedules, work};
use bowerbird_store::{Store, StoreSettings};
use tempfile::TempDir;
use tokio::sync::Semaphore;

struct Harness {
    _dir: TempDir,
    schedules: Schedules,
    /// Runs of each built-in Schedule, by its place in `BUILT_IN`.
    runs: Arc<Vec<AtomicU32>>,
    /// The library scan waits for a permit while this is closed, so a run can be held open.
    gate: Arc<Semaphore>,
}

fn harness(offset: &str) -> Harness {
    let dir = TempDir::new().unwrap();
    let store = Store::new(
        StoreSettings {
            path: dir.path().join("bowerbird.db"),
        },
        &[bowerbird_schedules::MIGRATIONS],
    );
    let settings = ScheduleSettings {
        utc_offset: offset.parse().unwrap(),
        ..ScheduleSettings::default()
    };
    let schedules = Schedules::new(store, EventBus::default(), settings).unwrap();
    let runs: Arc<Vec<AtomicU32>> = Arc::new(BUILT_IN.iter().map(|_| AtomicU32::new(0)).collect());
    let gate = Arc::new(Semaphore::new(1000));
    for (index, built_in) in BUILT_IN.iter().enumerate() {
        let (runs, gate) = (Arc::clone(&runs), Arc::clone(&gate));
        let gated = built_in.name == ScheduleName::LibraryScan;
        schedules.attach(
            built_in.name,
            work(move |_: Run| {
                let (runs, gate) = (Arc::clone(&runs), Arc::clone(&gate));
                async move {
                    if gated {
                        let _permit = gate.acquire().await.map_err(|e| e.to_string())?;
                    }
                    runs[index].fetch_add(1, Ordering::SeqCst);
                    Ok("done".to_owned())
                }
            }),
        );
    }
    assert!(schedules.unattached().is_empty(), "every Schedule has work");
    Harness {
        _dir: dir,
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

    async fn next_run(&self, name: ScheduleName) -> Option<i64> {
        let schedule = self.schedule(name).await;
        schedule.next_run_at.as_deref().and_then(date::seconds)
    }
}

fn at(text: &str) -> TimeOfDay {
    text.parse().unwrap()
}

#[tokio::test]
async fn a_new_schedule_every_so_often_runs_at_once_and_then_at_its_interval() {
    let h = harness("+00:00");
    let now = date::now_seconds();
    h.schedules.run_due_at(now).await.unwrap();
    assert_eq!(h.runs_of(ScheduleName::LibraryScan), 1);
    assert_eq!(
        h.runs_of(ScheduleName::Backup),
        0,
        "a time of day waits for it"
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
    let h = harness("+00:00");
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
    let h = harness("+02:00");
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    let now = date::now_seconds();
    h.schedules.run_due_at(now).await.unwrap();
    let daily = When::Daily { at: at("03:30") };
    h.set(&scan.id, None, Some(daily)).await;
    let next = h.next_run(ScheduleName::LibraryScan).await.unwrap();
    let offset: UtcOffset = "+02:00".parse().unwrap();
    assert_eq!(next, daily.next_after(now, offset));
    // 03:30 at +02:00 is 01:30 UTC.
    assert!(
        date::timestamp(next).ends_with("T01:30:00Z"),
        "{}",
        date::timestamp(next)
    );
    h.schedules.run_due_at(next - 1).await.unwrap();
    assert_eq!(h.runs_of(ScheduleName::LibraryScan), 1);
    h.schedules.run_due_at(next).await.unwrap();
    assert_eq!(h.runs_of(ScheduleName::LibraryScan), 2);
    let after = h.next_run(ScheduleName::LibraryScan).await.unwrap();
    assert_eq!(after, next + 86_400, "then the same time tomorrow");

    let weekly = When::Weekly {
        day: Weekday::Sunday,
        at: at("04:00"),
    };
    h.set(&scan.id, None, Some(weekly)).await;
    let next = h.next_run(ScheduleName::LibraryScan).await.unwrap();
    let local = next + offset.seconds();
    // 1970-01-01, day 0, was a Thursday: Sunday is day 3 of the week counted from it.
    assert_eq!(local.div_euclid(86_400).rem_euclid(7), 3, "a Sunday");
    assert_eq!(local.rem_euclid(86_400), 4 * 3600, "at 04:00 there");
    assert!(next > now && next <= now + 7 * 86_400);
}

#[tokio::test]
async fn a_schedule_due_while_down_runs_once_not_once_per_missed_slot() {
    let h = harness("+00:00");
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    let now = date::now_seconds();
    let hourly = When::Every { minutes: 60.0 };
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
    let h = harness("+00:00");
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
async fn a_bad_time_or_an_off_next_run_is_refused() {
    let h = harness("+00:00");
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    let zero = When::Every { minutes: 0.0 };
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

#[test]
fn an_unknown_default_is_refused_naming_the_known_ones() {
    let Err(error) = serde_json::from_str::<ScheduleSettings>(
        r#"{"defaults": {"library_scna": {"on": false}}}"#,
    ) else {
        panic!("an unknown default loaded");
    };
    assert!(error.to_string().contains("library_scan"), "{error}");
}

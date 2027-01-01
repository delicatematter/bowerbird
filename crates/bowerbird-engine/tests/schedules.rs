//! Schedules through their public surface, on the test clock: `run_due_at` takes the time.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bowerbird_core::Span;
use bowerbird_core::id::ScheduleId;
use bowerbird_core::schedule::ScheduleName;
use bowerbird_core::store::Store;
use bowerbird_core::{ErrorKind, EventBus, date};
use bowerbird_engine::ScheduleSettings;
use bowerbird_engine::schedules::{
    Outcome, Run, SCHEDULE_DEFAULTS, Schedule, ScheduleRef, ScheduleRun, Schedules, work,
};
use bowerbird_settings::testing::started;
use bowerbird_settings::{Live, SavedSettings};
use tempfile::TempDir;
use tokio::sync::{Notify, Semaphore};

struct Harness {
    dirs: (TempDir, TempDir),
    store: Store,
    saved: Arc<SavedSettings>,
    settings: Live<ScheduleSettings>,
    schedules: Schedules,
    /// Runs of each Schedule, by its place in `SCHEDULE_DEFAULTS`.
    runs: Arc<Vec<AtomicU32>>,
    /// The library scan waits for a permit while this is closed, so a run can be held open.
    gate: Arc<Semaphore>,
    /// Told as the library scan's work starts, by when its run is recorded.
    started: Arc<Notify>,
    /// The Schedules whose feature is set up now.
    features: Arc<Mutex<BTreeSet<ScheduleName>>>,
}

fn harness() -> Harness {
    let dir = TempDir::new().unwrap();
    let store = Store::open(
        dir.path().join("bowerbird.db"),
        &[bowerbird_engine::schedules::TABLES],
    )
    .unwrap();
    let (settings_dir, saved, settings) = started(&ScheduleSettings::default());
    harness_over((dir, settings_dir), store, (Arc::new(saved), settings))
}

fn harness_over(
    dirs: (TempDir, TempDir),
    store: Store,
    (saved, settings): (Arc<SavedSettings>, Live<ScheduleSettings>),
) -> Harness {
    let runs: Arc<Vec<AtomicU32>> = Arc::new(
        SCHEDULE_DEFAULTS
            .iter()
            .map(|_| AtomicU32::new(0))
            .collect(),
    );
    let gate = Arc::new(Semaphore::new(1000));
    let started = Arc::new(Notify::new());
    let (all, held, told) = (Arc::clone(&runs), Arc::clone(&gate), Arc::clone(&started));
    let works = move |name: ScheduleName| {
        let index = SCHEDULE_DEFAULTS
            .iter()
            .position(|b| b.name == name)
            .unwrap();
        let (runs, gate, started) = (Arc::clone(&all), Arc::clone(&held), Arc::clone(&told));
        let gated = name == ScheduleName::LibraryScan;
        let nothing = name == ScheduleName::Pruning;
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
    let features = Arc::new(Mutex::new(BTreeSet::new()));
    let feature_on = Arc::clone(&features);
    let schedules = Schedules::new(
        store.clone(),
        EventBus::default(),
        settings.clone(),
        Arc::clone(&saved),
        works,
        Arc::new(std::collections::BTreeMap::new),
        Arc::new(move |name| {
            matches!(
                name,
                ScheduleName::WatchSync | ScheduleName::ProwlarrSync | ScheduleName::ListSync
            )
            .then(|| feature_on.lock().unwrap().contains(&name))
        }),
    );
    Harness {
        dirs,
        store,
        saved,
        settings,
        schedules,
        runs,
        gate,
        started,
        features,
    }
}

impl Harness {
    /// Bowerbird anew over the same store, not yet launched; it counts its own runs.
    fn restarted(self) -> Self {
        harness_over(self.dirs, self.store, (self.saved, self.settings))
    }

    async fn schedule(&self, name: ScheduleName) -> Schedule {
        let all = self.schedules.list().await.unwrap();
        all.into_iter().find(|s| s.name == name).unwrap()
    }

    fn runs_of(&self, name: ScheduleName) -> u32 {
        let index = SCHEDULE_DEFAULTS
            .iter()
            .position(|b| b.name == name)
            .unwrap();
        self.runs[index].load(Ordering::SeqCst)
    }

    async fn set(&self, id: &ScheduleId, on: Option<bool>, when: Option<Span>) -> Schedule {
        self.schedules
            .set(&ScheduleRef::Id(id.clone()), on, when, "test".into())
            .await
            .unwrap()
            .0
    }

    async fn events(&self, name: &'static str) -> i64 {
        self.store
            .call(move |c| {
                Ok(
                    c.query_row("SELECT count(*) FROM event WHERE name = ?1", [name], |r| {
                        r.get(0)
                    })?,
                )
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

    fn feature(&self, name: ScheduleName, on: bool) {
        let mut features = self.features.lock().unwrap();
        if on {
            features.insert(name);
        } else {
            features.remove(&name);
        }
    }

    async fn next_run(&self, name: ScheduleName) -> Option<i64> {
        let schedule = self.schedule(name).await;
        schedule.next_run_at.as_deref().and_then(date::seconds)
    }
}

/// A new Schedule is due at once. Due many times over while Bowerbird was down, it runs once,
/// not once per missed slot.
#[tokio::test]
async fn a_new_schedule_every_so_often_runs_at_once_and_then_at_its_interval() {
    let h = harness();
    let now = date::now_seconds();
    h.schedules.run_due_at(now).await.unwrap();
    assert!(
        SCHEDULE_DEFAULTS
            .iter()
            .filter(|b| b.follows.is_none())
            .all(|b| h.runs_of(b.name) == 1),
        "every schedule runs at first start"
    );
    let watch_sync = h.runs_of(ScheduleName::WatchSync);
    assert_eq!(watch_sync, 0, "its feature is off");
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    assert_eq!(scan.runs.len(), 1, "first start");
    assert_eq!(scan.runs[0].outcome.as_deref(), Some("done"), "first start");
    let next = h.next_run(ScheduleName::LibraryScan).await.unwrap();
    assert_eq!(next, now + 6 * 3600, "first start");
    h.schedules.run_due_at(next - 1).await.unwrap();
    assert_eq!(h.runs_of(ScheduleName::LibraryScan), 1, "a second early");
    h.schedules.run_due_at(next).await.unwrap();
    assert_eq!(h.runs_of(ScheduleName::LibraryScan), 2, "at its interval");

    let week_later = next + 7 * 86_400;
    h.schedules.run_due_at(week_later).await.unwrap();
    h.schedules.run_due_at(week_later).await.unwrap();
    assert_eq!(h.runs_of(ScheduleName::LibraryScan), 3, "a week down");
    let next = h.next_run(ScheduleName::LibraryScan).await;
    assert_eq!(next, Some(week_later + 6 * 3600), "a week down");
}

/// Run now on a Schedule that may do nothing yet leaves its run at the time it says, not a
/// `when` from the press. Off, it runs that once. A save of its row or a restart in between
/// keeps that run; a new `when` counts from it.
#[tokio::test]
async fn a_run_that_waits_until_a_time_runs_then() {
    let week = Span::days(7);
    for (case, on, save, restart) in [
        ("on", true, None, false),
        ("off", false, None, false),
        ("turned on", false, Some((true, None)), false),
        ("turned off", true, Some((false, None)), false),
        ("retimed", true, Some((true, Some(week))), false),
        ("turned on, retimed", false, Some((true, Some(week))), false),
        ("restarted", true, None, true),
    ] {
        let (dir, now) = (TempDir::new().unwrap(), date::now_seconds());
        let store = Store::open(
            dir.path().join("bowerbird.db"),
            &[bowerbird_engine::schedules::TABLES],
        )
        .unwrap();
        let until = now + 1800;
        let (_settings, saved, settings) = started(&ScheduleSettings::default());
        let saved = Arc::new(saved);
        let over_the_store = || {
            Schedules::new(
                store.clone(),
                EventBus::default(),
                settings.clone(),
                Arc::clone(&saved),
                move |_| {
                    work(move |run: Run| async move {
                        let waits = (run.started_at < until).then_some(until);
                        Ok(match run.waits_until.or(waits) {
                            Some(until) => Outcome::waiting(until),
                            None => Outcome::nothing_if(false, "done"),
                        })
                    })
                },
                Arc::new(std::collections::BTreeMap::new),
                Arc::new(|_| None),
            )
        };
        let mut schedules = over_the_store();
        let name = ScheduleRef::Name(ScheduleName::SearchAgain);
        let read = async |schedules: &Schedules| {
            let all = schedules.list().await.unwrap();
            let one = all
                .into_iter()
                .find(|s| s.name == ScheduleName::SearchAgain);
            let one = one.unwrap();
            let next = one.next_run_at.as_deref().and_then(date::seconds);
            (next, one.runs[0].outcome.clone().unwrap())
        };
        let waiting = |until| {
            let said = format!("waiting until {}", date::timestamp(until));
            (Some(until), said)
        };
        if !on {
            let off = schedules.set(&name, Some(false), None, "test".into());
            off.await.unwrap();
        }
        let started = schedules.run(&name, "test".into()).await.unwrap();
        schedules.ended(&started.id).await.unwrap();
        assert_eq!(read(&schedules).await, waiting(until), "{case}");

        if let Some((on, when)) = save {
            let saved = schedules.set(&name, Some(on), when, "test".into());
            saved.await.unwrap();
        }
        if restart {
            schedules = over_the_store();
            schedules.start().await;
        }
        assert_eq!(read(&schedules).await, waiting(until), "{case}, since");
        schedules.run_due_at(until - 1).await.unwrap();
        assert_eq!(read(&schedules).await, waiting(until), "{case}, early");
        schedules.run_due_at(until).await.unwrap();
        let mut ran = until;
        if restart {
            // The hour since the launch is not over: it says so, and runs then.
            let (next, said) = read(&schedules).await;
            ran = next.unwrap();
            assert!(ran >= now + 3600, "{case}");
            assert_eq!((next, said), waiting(ran), "{case}, then");
            schedules.run_due_at(ran).await.unwrap();
        }
        let (on, when) = save.unwrap_or((on, None));
        let next = on.then_some(ran + when.unwrap_or(Span::days(1)).as_i64());
        assert_eq!(
            read(&schedules).await,
            (next, "done".into()),
            "{case}, then"
        );
    }
}

/// The hour is counted from the launch, whatever the Schedule's own length and however long
/// Bowerbird was down. A run due later than that keeps its time.
#[tokio::test]
async fn a_schedule_that_waits_at_launch_starts_an_hour_after_it_at_the_soonest() {
    let waits = SCHEDULE_DEFAULTS.iter().filter(|s| s.waits_at_launch);
    let waits: Vec<_> = waits.map(|s| (s.name, s.when.as_i64())).collect();
    let names: Vec<_> = waits.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        [ScheduleName::SearchAgain, ScheduleName::StuckDownloads]
    );

    for (name, length) in waits {
        // How long ago it last ran, then the length it was given.
        for (case, ran_ago, when) in [
            ("new", None, None),
            ("a week down", Some(7 * 86_400), None),
            ("due in 50 minutes", Some(length - 3000), None),
            ("a short length", None, Some(Span::minutes(15))),
        ] {
            let case = format!("{name:?}, {case}");
            let h = harness();
            if let Some(ago) = ran_ago {
                let ran = date::now_seconds() - ago;
                h.schedules.run_due_at(ran).await.unwrap();
                assert_eq!(h.runs_of(name), 1, "{case}");
            }
            if when.is_some() {
                let id = h.schedule(name).await.id;
                h.set(&id, None, when).await;
            }
            let h = h.restarted();
            let launched = date::now_seconds();
            h.schedules.start().await;
            let next = h.next_run(name).await.unwrap();
            let after = next - launched - 3600;
            assert!((0..60).contains(&after), "{case}: {after}");
            h.schedules.run_due_at(next - 1).await.unwrap();
            assert_eq!(h.runs_of(name), 0, "{case}: a second early");
            h.schedules.run_due_at(next).await.unwrap();
            assert_eq!(h.runs_of(name), 1, "{case}");
        }

        let h = harness();
        let ran = date::now_seconds() - 50;
        h.schedules.run_due_at(ran).await.unwrap();
        let id = h.schedule(name).await.id;
        h.set(&id, None, Some(Span::days(2))).await;
        let h = h.restarted();
        h.schedules.start().await;
        let next = h.next_run(name).await;
        assert_eq!(next, Some(ran + 2 * 86_400), "{name:?}, later");
    }
}

/// Any other Schedule that came due while Bowerbird was down runs at the launch; one not due
/// still counts from its last run.
#[tokio::test(start_paused = true)]
async fn a_schedule_that_does_not_wait_runs_at_a_launch_only_when_due() {
    let name = ScheduleName::LibraryScan;
    let h = harness();
    let ran = date::now_seconds() - 5 * 3600;
    h.schedules.run_due_at(ran).await.unwrap();
    let h = h.restarted();
    h.schedules.start().await;
    h.schedules.run_due_at(date::now_seconds()).await.unwrap();
    assert_eq!(h.runs_of(name), 0, "not due");
    assert_eq!(h.next_run(name).await, Some(ran + 6 * 3600), "not due");

    let h = harness();
    let ran = date::now_seconds() - 7 * 3600;
    h.schedules.run_due_at(ran).await.unwrap();
    let h = h.restarted();
    h.schedules.start().await;
    let ran_now = tokio::time::timeout(Duration::from_secs(10), h.started.notified()).await;
    assert!(ran_now.is_ok(), "due, so it runs at the launch");
    let next = h.next_run(name).await.unwrap();
    assert!(next > ran + 12 * 3600, "due: the next counts from this run");
}

#[tokio::test]
async fn an_off_schedule_never_runs_but_run_now_still_does() {
    let h = harness();
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    let off = h.set(&scan.id, Some(false), None).await;
    assert!(!off.enabled);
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
        !h.schedule(ScheduleName::LibraryScan).await.enabled,
        "run now leaves it off"
    );

    let on = h.set(&scan.id, Some(true), None).await;
    let next = date::seconds(on.next_run_at.as_deref().unwrap()).unwrap();
    h.schedules.run_due_at(next).await.unwrap();
    assert_eq!(h.runs_of(ScheduleName::LibraryScan), 2, "on again, it runs");
}

/// The time it has already, set again, keeps the next run and logs nothing.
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

    let logged = h.events("schedule.changed").await;
    let changed = (h.store)
        .call(|c| {
            let sql = "SELECT payload ->> '$.values' FROM event WHERE name = 'schedule.changed'";
            Ok(c.query_row(sql, [], |row| row.get::<_, String>(0))?)
        })
        .await
        .unwrap();
    let value = r#"[{"from":"6h","key":"schedules.library_scan.when","to":"30m"}]"#;
    assert_eq!(changed, value);
    let at = ScheduleRef::Id(scan.id.clone());
    let set = |on, when| h.schedules.set(&at, on, Some(when), "test".into());
    let (again, change) = set(Some(true), half_hour).await.unwrap();
    assert_eq!(change, None, "set again");
    let kept = again.next_run_at.as_deref().and_then(date::seconds);
    assert_eq!(kept, Some(next), "set again");
    assert_eq!(h.events("schedule.changed").await, logged, "set again");
    let refused = set(None, Span::ZERO).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::InvalidInput, "a bad time");

    h.schedules.run_due_at(next - 1).await.unwrap();
    assert_eq!(h.runs_of(ScheduleName::LibraryScan), 1, "a second early");
    h.schedules.run_due_at(next).await.unwrap();
    assert_eq!(h.runs_of(ScheduleName::LibraryScan), 2, "at its new time");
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
    let moved = before + 2 * 86_400..=after + 2 * 86_400;
    assert!(moved.contains(&next), "every two days");

    let (_, change) = set(Some(false), Span::days(1)).await.unwrap();
    assert_eq!(change.as_deref(), Some("off · every 1d"));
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
        quota_resets_at: None,
    };
    h.store
        .call(move |c| {
            c.execute(
                "INSERT INTO schedule_run (id, schedule_id, body) VALUES (?1, ?2, ?3)",
                (
                    run.id.as_str(),
                    id.as_str(),
                    bowerbird_core::store::record::encode(&run)?,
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
    let retention = h.schedule(ScheduleName::Pruning).await;
    let run = h.run_to_end(&retention.id).await;
    assert_eq!(run.outcome.as_deref(), Some("0 pruned"));
    let retention = h.schedule(ScheduleName::Pruning).await;
    assert_eq!(
        retention.runs[0].id, run.id,
        "the last run is the one that did nothing"
    );
    assert!(retention.runs[0].finished_at.is_some());
    assert_eq!(h.events("schedule.ran").await, 0);

    let scan = h.schedule(ScheduleName::LibraryScan).await;
    h.run_to_end(&scan.id).await;
    assert_eq!(
        h.events("schedule.ran").await,
        1,
        "a run that did something logs one"
    );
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
        h.schedule(ScheduleName::LibraryScan).await.enabled,
        "read past it"
    );

    h.set(&scan.id, Some(false), None).await;
    let kept = h.store.call(move |c| Ok(retired(c)?)).await.unwrap();
    assert!(!kept, "the write left it out");
}

/// A long run answers at once, as started. While it runs, a second call is refused and a
/// due run is not started beside it. Its end is read from `schedule_list` and its
/// `schedule.ran`, and the next run counts from it.
#[tokio::test(start_paused = true)]
async fn run_now_answers_at_once_and_its_end_is_read_later() {
    let h = harness();
    let scan = h.schedule(ScheduleName::LibraryScan).await;
    let seeded = h.next_run(ScheduleName::LibraryScan).await.unwrap();
    let before = date::now_seconds();
    assert!(seeded <= before + 1, "a new schedule is due at once");
    let held = h.gate.acquire_many(1000).await.unwrap();
    let scan_ref = ScheduleRef::Id(scan.id.clone());
    let call = h.schedules.run(&scan_ref, "test".into());
    let started = tokio::time::timeout(Duration::from_secs(1), call)
        .await
        .expect("answers within a second, the run still going")
        .unwrap();
    let after = date::now_seconds();
    assert_eq!(
        (started.finished_at.as_deref(), started.outcome.as_deref()),
        (None, None)
    );
    assert_eq!(started.by.as_deref(), Some("test"));

    // Not a poll of `running_since`: it shows from the claim, before the run is recorded.
    h.started.notified().await;
    let refused = h.schedules.run(&scan_ref, "test".into()).await;
    let refused = refused.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "{refused:?}");
    let running = h.schedule(ScheduleName::LibraryScan).await;
    assert!(running.running_since.is_some(), "running");
    assert_eq!(running.runs.len(), 1, "the refused call started nothing");
    assert_eq!(running.runs[0].id, started.id);
    assert_eq!(running.runs[0].finished_at, None, "listed while it runs");

    let month_later = date::now_seconds() + 30 * 86_400;
    let due = h.schedules.run_due_at(month_later).await.unwrap();
    let mut others = due.iter().filter(|run| run.id != started.id);
    assert!(
        others.all(|run| run.outcome.is_some()),
        "others ran: {due:?}"
    );
    let logged = h.events("schedule.ran").await;

    drop(held);
    let ended = h.schedules.ended(&started.id).await.unwrap();
    assert_eq!(ended.outcome.as_deref(), Some("done"));
    let listed = h.schedule(ScheduleName::LibraryScan).await;
    assert_eq!(listed.running_since, None, "ended");
    assert_eq!(listed.runs[0].outcome.as_deref(), Some("done"), "ended");
    assert_eq!(h.events("schedule.ran").await, logged + 1, "ended");
    let runs = h.runs_of(ScheduleName::LibraryScan);
    assert_eq!(runs, 1, "the due run was not started beside it");
    let next = h.next_run(ScheduleName::LibraryScan).await.unwrap();
    let cadence = scan.when.as_i64();
    assert!(
        (before + cadence..=after + cadence).contains(&next),
        "one cadence from the run"
    );
}

/// A Schedule that follows a feature is on exactly while it is set up, whatever the
/// store holds, and it runs at its interval.
#[tokio::test]
async fn a_schedule_that_follows_a_feature_is_on_exactly_while_it_is() {
    let h = harness();
    for name in [
        ScheduleName::WatchSync,
        ScheduleName::ProwlarrSync,
        ScheduleName::ListSync,
    ] {
        let off = h.schedule(name).await;
        assert!(
            !off.enabled && off.next_run_at.is_none(),
            "{name} without it"
        );
        h.feature(name, true);
        let on = h.schedule(name).await;
        assert!(on.enabled, "{name} with it");
        assert!(on.next_run_at.is_some());
        // A stored switch an older build wrote decides nothing.
        let id = on.id.clone();
        h.store
            .call(move |c| {
                c.execute(
                    "UPDATE schedule SET body = json_set(body, '$.enabled', json('false')) WHERE id = ?1",
                    [id.as_str()],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        assert!(
            h.schedule(name).await.enabled,
            "{name} read past a stored off"
        );
        h.feature(name, false);
        assert!(!h.schedule(name).await.enabled, "{name} off again");
    }
    h.feature(ScheduleName::ListSync, true);
    let next = h.next_run(ScheduleName::ListSync).await.unwrap();
    h.schedules.run_due_at(next - 1).await.unwrap();
    assert_eq!(h.runs_of(ScheduleName::ListSync), 0);
    h.schedules.run_due_at(next).await.unwrap();
    assert_eq!(h.runs_of(ScheduleName::ListSync), 1);
}

#[tokio::test]
async fn schedule_set_refuses_to_switch_a_followed_schedule_either_way() {
    let h = harness();
    for name in [
        ScheduleName::WatchSync,
        ScheduleName::ProwlarrSync,
        ScheduleName::ListSync,
    ] {
        for feature in [false, true] {
            h.feature(name, feature);
            let id = ScheduleRef::Name(name);
            let refused = h
                .schedules
                .set(&id, Some(!feature), None, "test".into())
                .await
                .unwrap_err();
            assert_eq!(refused.kind, ErrorKind::InvalidInput);
            assert!(
                refused.message.starts_with("enabled: "),
                "{}",
                refused.message
            );
            assert_eq!(h.schedule(name).await.enabled, feature);
            // Its cadence stays editable, and the state it has is no change.
            let (set, _) = h
                .schedules
                .set(&id, Some(feature), Some(Span::hours(2)), "test".into())
                .await
                .unwrap();
            assert_eq!((set.enabled, set.when), (feature, Span::hours(2)));
        }
    }
}

/// The Schedule was `retention`; a row an older build stored under that name is not
/// read, and `pruning` starts and runs at its default.
#[tokio::test]
async fn a_stored_retention_row_is_left_alone_and_pruning_runs_at_its_default() {
    let h = harness();
    let old = ScheduleId::generate();
    let id = old.clone();
    h.store
        .call(move |c| {
            c.execute(
                "INSERT INTO schedule (id, name, body) VALUES (?1, 'retention', ?2)",
                rusqlite::params![
                    id.as_str(),
                    format!(
                        r#"{{"id":"{id}","name":"retention","on":false,"when":"90d","next_run_at":null}}"#
                    )
                ],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    h.schedules.start().await;
    let pruning = h.schedule(ScheduleName::Pruning).await;
    assert!(pruning.enabled);
    assert_eq!(pruning.when, Span::days(1));
    assert!(
        h.schedules
            .list()
            .await
            .unwrap()
            .iter()
            .all(|s| s.id != old)
    );
    h.schedules.run_due_at(date::now_seconds()).await.unwrap();
    assert_eq!(h.runs_of(ScheduleName::Pruning), 1);
}

/// A Schedule stored as `needs_upgrading` is `search_again`: its id is kept.
#[tokio::test]
async fn a_stored_needs_upgrading_row_is_search_again() {
    let h = harness();
    let id = ScheduleId::generate();
    let body = format!(
        r#"{{"id":"{id}","name":"needs_upgrading","on":false,"when":"3d","next_run_at":null}}"#
    );
    let stored = id.clone();
    h.store
        .call(move |c| {
            c.execute(
                "INSERT INTO schedule (id, name, body) VALUES (?1, 'needs_upgrading', ?2)",
                rusqlite::params![stored.as_str(), body],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    h.schedules.start().await;
    let search = h.schedule(ScheduleName::SearchAgain).await;
    assert_eq!(search.id, id);
}

/// `metadata_refresh` is fixed: `schedule_set` refuses a change, and what it has is no change. It
/// runs every hour.
#[tokio::test]
async fn a_fixed_schedule_takes_no_change() {
    let h = harness();
    let name = ScheduleName::MetadataRefresh;
    let id = ScheduleRef::Name(name);
    let set = |on, when| h.schedules.set(&id, on, when, "test".into());
    for (on, when, field) in [
        (Some(false), None, "enabled: "),
        (None, Some(Span::hours(2)), "when: "),
        (Some(true), Some(Span::days(1)), "when: "),
    ] {
        let refused = set(on, when).await.unwrap_err();
        assert_eq!(refused.kind, ErrorKind::InvalidInput);
        assert!(refused.message.starts_with(field), "{}", refused.message);
    }
    let (_, change) = set(Some(true), Some(Span::hours(1))).await.unwrap();
    assert_eq!(change, None);

    let read = h.schedule(name).await;
    assert_eq!((read.enabled, read.when), (true, Span::hours(1)));
    assert!(read.fixed);
    let next = h.next_run(name).await.unwrap();
    h.schedules.run_due_at(next).await.unwrap();
    assert_eq!(h.next_run(name).await, Some(next + 3600));
}

/// What a person set is in settings.yaml alone, and an edit of the file while Bowerbird is down
/// counts the next run from the last one.
#[tokio::test]
async fn a_schedule_edited_while_down_counts_from_its_last_run() {
    let name = ScheduleName::LibraryScan;
    let scan = ScheduleRef::Name(name);
    let h = harness();
    let ran = date::now_seconds() - 1800;
    h.schedules.run_due_at(ran).await.unwrap();
    let set = h
        .schedules
        .set(&scan, None, Some(Span::hours(8)), "test".into());
    set.await.unwrap();
    let file = h.dirs.1.path().join(bowerbird_settings::SETTINGS_FILE);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("when: 8h"), "{text}");
    std::fs::write(&file, text.replace("when: 8h", "when: 2h")).unwrap();

    let (saved, settings) = bowerbird_settings::testing::restarted(h.dirs.1.path());
    let h = harness_over(h.dirs, h.store, (Arc::new(saved), settings));
    assert_eq!(h.next_run(name).await, Some(ran + 2 * 3600));
}

//! `bowerbird-schedules` at bfe6efea, in `schedules.rs`: two Schedules and two runs.

use std::path::PathBuf;

use bowerbird_core::schedule::{ScheduleName, TimeUnit, When};
use bowerbird_store::{Store, Tables};

use super::{ScheduleRecord, ScheduleRun, write_run, write_schedule};

macro_rules! area {
    ($area:literal) => {
        Tables {
            area: $area,
            sql: include_str!(concat!("../../bowerbird-", $area, "/tables.sql")),
        }
    };
}

const AREAS: &[Tables] = &[
    area!("events"),
    area!("auth"),
    area!("engine"),
    area!("library"),
    area!("schedules"),
    area!("onboarding"),
    area!("indexers"),
];

#[tokio::test]
#[ignore = "capture only: capture.sh"]
async fn capture_kept_state_all() {
    let path = PathBuf::from(std::env::var("KEPT_STATE_ALL").unwrap());
    Store::new(path, AREAS)
        .call(|c| {
            write_schedule(
                c,
                &ScheduleRecord {
                    id: "schedule_KeptStateAll00001".parse().unwrap(),
                    name: ScheduleName::LibraryScan,
                    on: true,
                    when: When::new(7, TimeUnit::Hours),
                    next_run_at: Some(1_797_138_000),
                },
            )?;
            write_schedule(
                c,
                &ScheduleRecord {
                    id: "schedule_KeptStateAll00002".parse().unwrap(),
                    name: ScheduleName::FeedPoll,
                    on: false,
                    when: When::new(15, TimeUnit::Minutes),
                    next_run_at: None,
                },
            )?;
            write_run(
                c,
                &ScheduleRun {
                    id: "schedule_run_KeptStateAll00001".parse().unwrap(),
                    schedule_id: "schedule_KeptStateAll00001".parse().unwrap(),
                    started_at: "2026-12-13T05:00:00Z".into(),
                    finished_at: Some("2026-12-13T05:01:00Z".into()),
                    failed: false,
                    outcome: Some("1 Root scanned".into()),
                    by: Some("kept-state@example.com".into()),
                },
            )?;
            write_run(
                c,
                &ScheduleRun {
                    id: "schedule_run_KeptStateAll00002".parse().unwrap(),
                    schedule_id: "schedule_KeptStateAll00001".parse().unwrap(),
                    started_at: "2026-12-13T05:02:00Z".into(),
                    finished_at: None,
                    failed: false,
                    outcome: None,
                    by: None,
                },
            )
        })
        .await
        .unwrap();
}

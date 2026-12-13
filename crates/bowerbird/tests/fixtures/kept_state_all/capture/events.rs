//! `bowerbird-events` at bfe6efea, in `sink_runner.rs`: two Sink cursors.

use std::path::PathBuf;

use bowerbird_core::id::ConfigItemId;
use bowerbird_store::{Store, Tables, event_log};

use super::write;
use crate::operations::SinkStatus;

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
        .call(|connection| {
            write(
                connection,
                &SinkStatus {
                    kind: "jellyfin_sink".into(),
                    id: ConfigItemId::try_new("kept-jellyfin").unwrap(),
                    cursor: event_log::last_id(connection)?,
                    failing: Some("connection refused".into()),
                    failed_at: Some("2026-12-13T05:00:00Z".into()),
                    sent_at: Some("2026-12-13T04:00:00Z".into()),
                    fallback: Some("too_many_folders".into()),
                },
            )?;
            write(
                connection,
                &SinkStatus {
                    kind: "webhook_sink".into(),
                    id: ConfigItemId::try_new("kept-sink").unwrap(),
                    cursor: None,
                    failing: None,
                    failed_at: None,
                    sent_at: None,
                    fallback: None,
                },
            )
        })
        .await
        .unwrap();
}

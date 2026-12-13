//! `bowerbird-onboarding` at bfe6efea: Onboarding skipped.

use std::path::PathBuf;

use bowerbird_store::{Store, Tables};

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
            // onboarding_skip's own statement: the operation needs a Config and Secrets.
            c.execute("INSERT OR IGNORE INTO onboarding_skipped (id) VALUES (1)", [])?;
            Ok(())
        })
        .await
        .unwrap();
}

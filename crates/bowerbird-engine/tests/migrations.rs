//! Engine migrations applied to a database an earlier version left.

use std::path::Path;

use bowerbird_core::id::JobId;
use bowerbird_store::{Migrations, Store, StoreSettings, placing};

/// The engine's migrations as #296 merged them, `placing.job_id` still a foreign key.
const ENGINE_AT_3: Migrations = Migrations {
    area: "engine",
    steps: &[
        include_str!("../migrations/0001_job.sql"),
        include_str!("../migrations/0002_match_attempt_by_title.sql"),
        include_str!("../migrations/0003_placing.sql"),
    ],
};

#[tokio::test]
async fn a_placing_file_without_a_job_records_after_migrating_from_version_3() {
    let dir = tempfile::tempdir().expect("temp dir");
    let settings = StoreSettings {
        path: dir.path().join("bowerbird.db"),
    };
    let job = JobId::generate();
    let unrecorded = job.clone();
    Store::new(settings.clone(), &[ENGINE_AT_3])
        .call(move |connection| placing::record(connection, &unrecorded, Path::new("/library/old")))
        .await
        .expect_err("version 3 has the foreign key");

    let store = Store::new(settings, &[bowerbird_engine::MIGRATIONS]);
    let rows = store
        .call(move |connection| {
            placing::record(connection, &job, Path::new("/library/new"))?;
            placing::all(connection)
        })
        .await
        .expect("no Job needed after 0004");
    assert_eq!(rows.len(), 1);
}

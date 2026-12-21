//! The scratch image has no temporary folder, so the store must never need one (#932).
//!
//! SQLite reads `SQLITE_TMPDIR` and `TMPDIR` once per process, then falls back to
//! `/var/tmp`, `/usr/tmp`, `/tmp` and `.`; on a machine that has those, a missing folder
//! proves nothing. So the test runs itself again with both pointing at a folder of its
//! own, and fails if anything was created there: a temporary file is unlinked at once,
//! but its folder's modified time still moves.
#![allow(clippy::unwrap_used, reason = "tests")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use bowerbird_core::store::{Store, Tables};

const CHILD: &str = "BOWERBIRD_TEMP_FILES_STATE";

const SPILL: Tables = Tables {
    area: "test",
    sql: "CREATE TABLE IF NOT EXISTS spill (id INTEGER PRIMARY KEY, body TEXT NOT NULL) STRICT;",
    at_open: None,
};

#[tokio::test]
async fn a_store_creates_no_temporary_file() {
    match std::env::var_os(CHILD) {
        Some(state) => spill(PathBuf::from(state)).await,
        None => run_as_child(),
    }
}

fn run_as_child() {
    let dir = tempfile::tempdir().unwrap();
    let temp = dir.path().join("temp");
    std::fs::create_dir(&temp).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "a_store_creates_no_temporary_file",
            "--exact",
            "--nocapture",
        ])
        .env(CHILD, dir.path().join("state"))
        .env("SQLITE_TMPDIR", &temp)
        .env("TMPDIR", &temp)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    // A renamed test would run nothing and still exit 0.
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn modified(path: &Path) -> SystemTime {
    std::fs::metadata(path).unwrap().modified().unwrap()
}

/// About 10 MB, five times SQLite's default page cache: a sort, a temporary table and a
/// statement journal each spill to a file unless temporary storage is in memory.
async fn spill(state: PathBuf) {
    let temp = PathBuf::from(std::env::var_os("SQLITE_TMPDIR").unwrap());
    let before = modified(&temp);
    let store = Store::open(state.join("bowerbird.db"), &[SPILL]).unwrap();
    store
        .call(|connection| {
            connection.execute_batch(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 20000)
                 INSERT INTO spill (id, body) SELECT i, hex(randomblob(256)) FROM n;
                 CREATE TEMP TABLE copied AS SELECT * FROM spill;
                 BEGIN;
                 UPDATE spill SET body = body || 'x';
                 COMMIT;",
            )?;
            let mut sorted = connection.prepare("SELECT id FROM spill ORDER BY body")?;
            sorted.query_map([], |_| Ok(()))?.for_each(drop);
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(modified(&temp), before, "SQLite wrote a temporary file");
}

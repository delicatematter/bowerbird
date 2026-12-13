//! A store with every area's tables, as the binary creates them, from their own SQL so
//! tests anywhere follow any change to it: the store reads other areas' tables.

use std::path::Path;

#[cfg(test)]
use bowerbird_core::id::{EventId, IndexerId};
#[cfg(test)]
use bowerbird_core::{Event, date};
use rusqlite::Connection;

use crate::{OpenError, Store, StoreError, Tables};

/// One area's tables, by crate.
macro_rules! area {
    ($area:literal) => {
        Tables {
            area: $area,
            sql: include_str!(concat!("../../bowerbird-", $area, "/tables.sql")),
        }
    };
}

/// `main.rs`'s `AREAS`, which a test there checks.
pub const OTHERS: &[Tables] = &[
    area!("events"),
    area!("auth"),
    area!("engine"),
    area!("library"),
    area!("schedules"),
    area!("onboarding"),
    area!("indexers"),
];

/// `bowerbird.db` in `dir`.
pub fn store(dir: impl AsRef<Path>) -> Store {
    Store::new(dir.as_ref().join("bowerbird.db"), OTHERS)
}

/// A store bfe6efea wrote with rows of every table it had: `kept_state_all/README.md`.
pub const KEPT_STATE_ALL: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../bowerbird/tests/fixtures/kept_state_all/bowerbird.db"
);

/// Tables made after bfe6efea, with the PR that added each: the fixture has none of them.
pub const AFTER_KEPT_STATE_ALL: &[(&str, &str)] = &[
    ("library_last_scan", "#670"),
    ("library_scan_refusal", "#682"),
    ("indexer_sign_in_hold", "#706"),
];

/// A copy of [`KEPT_STATE_ALL`] in `dir`, opened: the open-time check of its tables passed.
pub async fn kept_state_all(dir: impl AsRef<Path>) -> Result<Store, StoreError> {
    let path = dir.as_ref().join("bowerbird.db");
    std::fs::read(KEPT_STATE_ALL)
        .and_then(|bytes| std::fs::write(&path, bytes))
        .map_err(|source| StoreError::Open {
            path,
            source: OpenError::Io(source),
        })?;
    let store = store(dir);
    store.check().await?;
    Ok(store)
}

/// `read`, a kind's own read function, of every key of `table`: it names the table and key
/// of a body it cannot read.
pub fn read_each<T>(
    connection: &Connection,
    table: &str,
    key: &str,
    read: impl FnMut(String) -> Result<T, StoreError>,
) -> Result<Vec<T>, StoreError> {
    let keys = connection
        .prepare(&format!("SELECT {key} FROM {table} ORDER BY {key}"))?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    keys.into_iter().map(read).collect()
}

#[cfg(test)]
/// An Event logged at `at` (Unix seconds), `extra` added to its payload.
pub(crate) fn event_at(connection: &Connection, at: i64, extra: &[(&str, &str)]) -> EventId {
    let mut payload = serde_json::to_value(Event::FeedGap {
        indexer_id: IndexerId::new("tracker"),
        since: None,
        pages: 1,
    })
    .unwrap();
    for (key, value) in extra {
        payload[*key] = serde_json::json!(value);
    }
    let id = EventId::generate();
    connection
        .execute(
            "INSERT INTO event (id, seq, happened_at, name, payload)
             VALUES (?1, (SELECT coalesce(max(seq), 0) + 1 FROM event), ?2, 'feed_gap', ?3)",
            (&id, date::timestamp(at), payload.to_string()),
        )
        .unwrap();
    id
}

#[cfg(test)]
/// For Retention's tests, which name rows by short ids no Record would read and look only
/// at the columns: the body is not a whole `TitleRecord`.
pub(crate) fn title(connection: &Connection, id: &str) {
    connection
        .execute(
            "INSERT INTO title (id, body) VALUES (?1, json_object('id', ?1))",
            [id],
        )
        .unwrap();
}

#[cfg(test)]
/// A Job for `parts` (created as needed) ended at `at`. Its bodies copy the engine's
/// `JobRecord` and `StepRecord`, which this crate cannot see: keep them in step.
pub(crate) fn job(
    connection: &Connection,
    id: &str,
    title_id: &str,
    parts: &[&str],
    state: &str,
    at: i64,
) {
    connection
        .execute(
            "INSERT INTO job (id, title_id, body) VALUES (?1, ?2, json_object('id', ?1,
                 'title_id', ?2, 'want_id', NULL, 'stage', 'decide', 'state', ?3,
                 'release', NULL, 'offered', json_array(), 'take', NULL,
                 'client_download_id', NULL, 'seeding_since', NULL, 'searches', 1,
                 'started_at', ?4, 'updated_at', ?4, 'choose_at', NULL))",
            (id, title_id, state, date::timestamp(at)),
        )
        .unwrap();
    for part in parts {
        connection
            .execute(
                "INSERT OR IGNORE INTO part (id, title_id, body)
                 VALUES (?1, ?2, json_object('id', ?1, 'state', 'missing'))",
                (part, title_id),
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO job_part (job_id, part_id) VALUES (?1, ?2)",
                (id, part),
            )
            .unwrap();
    }
    connection
        .execute(
            "INSERT INTO step_result (id, job_id, body) VALUES (?1 || '_step', ?1,
                 json_object('id', ?1 || '_step', 'job_id', ?1, 'stage', 'decide', 'step', 'judge',
                     'outcome', 'accepted', 'reason', '', 'happened_at', ?2))",
            (id, date::timestamp(at)),
        )
        .unwrap();
}

#[cfg(test)]
pub(crate) fn ids(connection: &Connection, sql: &str) -> Vec<String> {
    let mut statement = connection.prepare(sql).unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

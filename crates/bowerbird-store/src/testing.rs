//! A store with every area's tables, as the binary migrates them, from their own SQL so
//! tests anywhere follow any change to it: the store reads other areas' tables.

use std::path::Path;

#[cfg(test)]
use bowerbird_core::id::{EventId, IndexerId};
#[cfg(test)]
use bowerbird_core::{Event, date};
#[cfg(test)]
use rusqlite::Connection;

use crate::{Migrations, Store};

/// One area's single migration, by crate.
macro_rules! area {
    ($area:literal, $file:literal) => {
        Migrations {
            area: $area,
            steps: &[include_str!(concat!(
                "../../bowerbird-",
                $area,
                "/migrations/",
                $file
            ))],
        }
    };
}

/// `main.rs`'s `AREAS`, which a test there checks.
pub const OTHERS: &[Migrations] = &[
    area!("events", "0001_sink_cursor.sql"),
    area!("auth", "0001_auth.sql"),
    Migrations {
        area: "engine",
        steps: &[
            include_str!("../../bowerbird-engine/migrations/0001_job.sql"),
            include_str!("../../bowerbird-engine/migrations/0002_match_attempt_by_title.sql"),
            include_str!("../../bowerbird-engine/migrations/0003_placing.sql"),
            include_str!("../../bowerbird-engine/migrations/0004_placing_without_job_fk.sql"),
            include_str!("../../bowerbird-engine/migrations/0005_collected_quality.sql"),
            include_str!("../../bowerbird-engine/migrations/0006_indexer_failing.sql"),
        ],
    },
    area!("library", "0001_media_file.sql"),
    area!("schedules", "0001_schedule.sql"),
    area!("onboarding", "0001_onboarding.sql"),
    area!("indexers", "0001_indexer_rate_limit.sql"),
];

/// `bowerbird.db` in `dir`.
pub fn store(dir: impl AsRef<Path>) -> Store {
    Store::new(dir.as_ref().join("bowerbird.db"), OTHERS)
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
pub(crate) fn title(connection: &Connection, id: &str) {
    connection
        .execute(
            "INSERT INTO title (id, kind, name) VALUES (?1, 'film', ?1)",
            [id],
        )
        .unwrap();
}

#[cfg(test)]
/// A Job for `parts` (created as needed) ended at `at`.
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
            "INSERT INTO job (id, title_id, stage, state, shadow, started_at, updated_at)
             VALUES (?1, ?2, 'decide', ?3, 1, ?4, ?4)",
            (id, title_id, state, date::timestamp(at)),
        )
        .unwrap();
    for part in parts {
        connection
            .execute(
                "INSERT OR IGNORE INTO part (id, title_id, state) VALUES (?1, ?2, 'missing')",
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
            "INSERT INTO step_result (id, job_id, stage, step, outcome, reason)
             VALUES (?1 || '_step', ?1, 'decide', 'judge', 'passed', '')",
            [id],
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

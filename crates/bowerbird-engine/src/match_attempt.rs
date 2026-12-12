//! Match attempt rows: why the worker left a Title unmatched, a pending Want's or one a
//! scan adopted, for an agent.

use std::collections::HashMap;

use bowerbird_core::id::{TitleId, WantId};
use bowerbird_core::plugin::TitleMetadata;
use bowerbird_store::StoreError;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

/// Enough for an agent to pick from; more is noise.
const MAX_CANDIDATES: usize = 5;

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct MatchAttempt {
    pub title_id: TitleId,
    /// The pending Want; absent for a Title a scan adopted, which has none.
    pub want_id: Option<WantId>,
    /// The Title as named.
    pub name: String,
    pub year: Option<u16>,
    /// Tries in a row; the wait before the next grows with it.
    pub attempts: u32,
    pub reason: String,
    /// Best first. Pass one's `tmdb_id` to want_match, or for a Title with no Want to
    /// title_refresh.
    pub candidates: Vec<TitleMetadata>,
    /// RFC 3339, UTC.
    pub attempted_at: String,
}

/// The last try, as the schedule reads it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Tried {
    pub attempts: u32,
    /// Unix seconds.
    pub attempted_at: i64,
}

pub(crate) fn record(
    connection: &Connection,
    title_id: &TitleId,
    reason: &str,
    candidates: &[TitleMetadata],
) -> Result<(), StoreError> {
    let candidates = &candidates[..candidates.len().min(MAX_CANDIDATES)];
    connection.execute(
        "INSERT INTO match_attempt (title_id, attempts, reason, candidates)
         VALUES (?1, 1, ?2, ?3)
         ON CONFLICT (title_id) DO UPDATE SET attempts = attempts + 1,
             reason = excluded.reason, candidates = excluded.candidates,
             attempted_at = excluded.attempted_at",
        (&title_id, reason, serde_json::to_string(candidates)?),
    )?;
    Ok(())
}

pub(crate) fn clear(connection: &Connection, title_id: &TitleId) -> Result<(), StoreError> {
    connection.execute("DELETE FROM match_attempt WHERE title_id = ?1", [&title_id])?;
    Ok(())
}

/// Forgets the tries of Titles that are gone, removed or matched since. A Want can hold a
/// Title matched long ago, so its own match decides. A Want added since the last try
/// starts afresh rather than inheriting the backoff of the adopted Title it took over.
pub(crate) fn sweep(connection: &Connection) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM match_attempt WHERE title_id NOT IN (SELECT title.id FROM title
             LEFT JOIN want ON want.title_id = title.id
             WHERE title.removed_at IS NULL AND (want.matched_at IS NULL AND want.id IS NOT NULL
                 OR want.id IS NULL AND title.metadata_at IS NULL))
         OR EXISTS (SELECT 1 FROM want WHERE want.title_id = match_attempt.title_id
             AND want.added_at >= match_attempt.attempted_at)",
        [],
    )?;
    Ok(())
}

pub(crate) fn tried(connection: &Connection) -> Result<HashMap<TitleId, Tried>, StoreError> {
    let mut statement = connection
        .prepare("SELECT title_id, attempts, unixepoch(attempted_at) FROM match_attempt")?;
    let rows = statement.query_map([], |row| {
        let tried = Tried {
            attempts: row.get(1)?,
            attempted_at: row.get(2)?,
        };
        Ok((row.get::<_, TitleId>(0)?, tried))
    })?;
    Ok(rows.collect::<Result<HashMap<TitleId, Tried>, rusqlite::Error>>()?)
}

/// For Titles still unmatched, oldest first: one matched since is no longer a question.
pub(crate) fn list(connection: &Connection) -> Result<Vec<MatchAttempt>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT title.id, want.id, title.name, title.year, attempts, reason, candidates,
             attempted_at
         FROM match_attempt JOIN title ON title.id = match_attempt.title_id
         LEFT JOIN want ON want.title_id = title.id
         WHERE title.removed_at IS NULL AND (want.matched_at IS NULL AND want.id IS NOT NULL
             OR want.id IS NULL AND title.metadata_at IS NULL)
         ORDER BY title.id",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            MatchAttempt {
                title_id: row.get(0)?,
                want_id: row.get(1)?,
                name: row.get(2)?,
                year: row.get(3)?,
                attempts: row.get(4)?,
                reason: row.get(5)?,
                candidates: Vec::new(),
                attempted_at: row.get(7)?,
            },
            row.get::<_, String>(6)?,
        ))
    })?;
    let mut attempts = Vec::new();
    for row in rows {
        let (mut attempt, candidates) = row?;
        attempt.candidates = serde_json::from_str(&candidates)?;
        attempts.push(attempt);
    }
    Ok(attempts)
}

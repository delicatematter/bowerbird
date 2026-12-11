//! Match attempt rows: why the worker left a pending Want for an agent.

use std::collections::HashMap;

use bowerbird_core::id::WantId;
use bowerbird_core::plugin::TitleMetadata;
use bowerbird_store::{StoreError, want};
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::Serialize;

/// Enough for an agent to pick from; more is noise.
const MAX_CANDIDATES: usize = 5;

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct MatchAttempt {
    pub want_id: WantId,
    /// The Want's Title as named.
    pub name: String,
    pub year: Option<u16>,
    /// Tries in a row; the wait before the next grows with it.
    pub attempts: u32,
    pub reason: String,
    /// Best first. Pass one's `tmdb_id` to want_match.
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
    want_id: &WantId,
    reason: &str,
    candidates: &[TitleMetadata],
) -> Result<(), StoreError> {
    let candidates = &candidates[..candidates.len().min(MAX_CANDIDATES)];
    connection.execute(
        "INSERT INTO match_attempt (want_id, attempts, reason, candidates)
         VALUES (?1, 1, ?2, ?3)
         ON CONFLICT (want_id) DO UPDATE SET attempts = attempts + 1,
             reason = excluded.reason, candidates = excluded.candidates,
             attempted_at = excluded.attempted_at",
        (&want_id, reason, serde_json::to_string(candidates)?),
    )?;
    Ok(())
}

pub(crate) fn clear(connection: &Connection, want_id: &WantId) -> Result<(), StoreError> {
    connection.execute("DELETE FROM match_attempt WHERE want_id = ?1", [&want_id])?;
    Ok(())
}

/// Forgets the tries of Wants that are gone.
pub(crate) fn sweep(connection: &Connection) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM match_attempt WHERE want_id NOT IN (SELECT id FROM want)",
        [],
    )?;
    Ok(())
}

pub(crate) fn tried(connection: &Connection) -> Result<HashMap<WantId, Tried>, StoreError> {
    let mut statement = connection
        .prepare("SELECT want_id, attempts, unixepoch(attempted_at) FROM match_attempt")?;
    let rows = statement.query_map([], |row| {
        let tried = Tried {
            attempts: row.get(1)?,
            attempted_at: row.get(2)?,
        };
        Ok((row.get::<_, WantId>(0)?, tried))
    })?;
    Ok(rows.collect::<Result<HashMap<WantId, Tried>, rusqlite::Error>>()?)
}

/// For Wants still unmatched, oldest first: one matched since is no longer a question.
pub(crate) fn list(connection: &Connection) -> Result<Vec<MatchAttempt>, StoreError> {
    let pending = want::unmatched(connection)?;
    let mut statement = connection.prepare(
        "SELECT attempts, reason, candidates, attempted_at FROM match_attempt WHERE want_id = ?1",
    )?;
    let mut attempts = Vec::new();
    for want in pending {
        let row = statement
            .query_row([&want.id], |row| {
                Ok((
                    row.get::<_, u32>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .optional()?;
        let Some((count, reason, candidates, attempted_at)) = row else {
            continue;
        };
        attempts.push(MatchAttempt {
            want_id: want.id,
            name: want.title.name,
            year: want.title.year,
            attempts: count,
            reason,
            candidates: serde_json::from_str(&candidates)?,
            attempted_at,
        });
    }
    Ok(attempts)
}

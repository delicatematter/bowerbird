//! Match attempt rows: why the worker left a Title unmatched, a pending Want's or one a
//! scan adopted, for an agent.

use std::collections::HashMap;

use bowerbird_core::Kind;
use bowerbird_core::id::{RootId, TitleId, WantId};
use bowerbird_core::plugin::TitleMetadata;
use bowerbird_library::LibraryPath;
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
    pub kind: Kind,
    /// The Title as named.
    pub name: String,
    pub year: Option<u16>,
    /// One of its files on disk, for a Title a scan adopted.
    pub file: Option<AttemptFile>,
    /// Tries in a row; the wait before the next grows with it.
    pub attempts: u32,
    pub reason: String,
    /// Best first. Pass one's `tmdb_id` to want_match, or for a Title with no Want to
    /// title_refresh.
    pub candidates: Vec<TitleMetadata>,
    /// RFC 3339, UTC.
    pub attempted_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct AttemptFile {
    pub root_id: RootId,
    pub path: LibraryPath,
}

/// Which rows [`list`] returns.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Filter {
    /// Only Titles a scan adopted that wait for a person's pick.
    pub needs_pick: bool,
    pub offset: u32,
    pub limit: u32,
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

/// For Titles still unmatched: one matched since is no longer a question. Ordered by
/// Title id so pages stay stable. Returns a page and the total across pages.
pub(crate) fn list(
    connection: &Connection,
    filter: Filter,
) -> Result<(Vec<MatchAttempt>, u32), StoreError> {
    let picks = if filter.needs_pick {
        "AND want.id IS NULL AND title.needs_pick = 1"
    } else {
        ""
    };
    let from = "FROM match_attempt JOIN title ON title.id = match_attempt.title_id
         LEFT JOIN want ON want.title_id = title.id";
    let filter_sql = format!(
        "WHERE title.removed_at IS NULL AND (want.matched_at IS NULL AND want.id IS NOT NULL
             OR want.id IS NULL AND title.metadata_at IS NULL) {picks}"
    );
    let total =
        connection.query_row(&format!("SELECT count(*) {from} {filter_sql}"), [], |row| {
            row.get(0)
        })?;
    // The first live file by path: for a show, any episode names the show's folder.
    let mut statement = connection.prepare(&format!(
        "SELECT title.id, want.id, title.kind, title.name, title.year, attempts, reason,
             candidates, attempted_at, file.root_id, file.path
         {from}
         LEFT JOIN media_file AS file ON file.id = (SELECT media_file.id FROM part
             JOIN media_file ON media_file.part_id = part.id
             WHERE part.title_id = title.id AND want.id IS NULL
                 AND media_file.replaced_by IS NULL AND media_file.gone_at IS NULL
             ORDER BY media_file.root_id, media_file.path LIMIT 1)
         {filter_sql}
         ORDER BY title.id LIMIT ?1 OFFSET ?2"
    ))?;
    let rows = statement.query_map((filter.limit, filter.offset), |row| {
        let kind: Kind = crate::job::parsed(row, 2)?;
        let file = match (
            row.get::<_, Option<String>>(9)?,
            row.get::<_, Option<String>>(10)?,
        ) {
            (Some(root), Some(path)) => Some(AttemptFile {
                root_id: RootId::new(root),
                path: LibraryPath::new(path),
            }),
            _ => None,
        };
        Ok((
            MatchAttempt {
                title_id: row.get(0)?,
                want_id: row.get(1)?,
                kind,
                name: row.get(3)?,
                year: row.get(4)?,
                file,
                attempts: row.get(5)?,
                reason: row.get(6)?,
                candidates: Vec::new(),
                attempted_at: row.get(8)?,
            },
            row.get::<_, String>(7)?,
        ))
    })?;
    let mut attempts = Vec::new();
    for row in rows {
        let (mut attempt, candidates) = row?;
        attempt.candidates = serde_json::from_str(&candidates)?;
        attempts.push(attempt);
    }
    Ok((attempts, total))
}

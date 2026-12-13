//! Match attempts: the last failed try to match a Title, by the worker or
//! `title_refresh`, a pending Want's or one a scan adopted, for an agent.

use std::collections::HashMap;

use bowerbird_core::Kind;
use bowerbird_core::id::{MediaPathId, TitleId, WantId};
use bowerbird_core::plugin::TitleMetadata;
use bowerbird_library::LibraryPath;
use bowerbird_metadata::MatchAttemptRecord;
use bowerbird_store::{StoreError, record, want};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

use crate::pacing::{self, Backoff};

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
    /// Tries in a row; the wait before the next grows with it. A try the Rate limit
    /// refused does not count.
    pub attempts: u32,
    pub reason: String,
    /// The metadata source answered and nothing fits its name and year; otherwise the
    /// call failed, and the worker tries again soon.
    pub not_found: bool,
    /// Best first. Pass one's `tmdb_id` to want_match, or for a Title with no Want to
    /// title_refresh.
    pub candidates: Vec<TitleMetadata>,
    /// RFC 3339, UTC.
    pub attempted_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct AttemptFile {
    pub media_path_id: MediaPathId,
    pub path: LibraryPath,
}

/// Which rows [`list`] returns.
#[derive(Debug, Clone)]
pub(crate) struct Filter {
    /// Only Titles a scan adopted that wait for a person's pick.
    pub needs_pick: bool,
    /// Only Titles a scan adopted that the metadata source found nothing for.
    pub not_found: bool,
    pub title_id: Option<TitleId>,
    pub offset: u32,
    pub limit: u32,
}

/// The last try, as pacing reads it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Tried {
    pub attempts: u32,
    /// Unix seconds.
    pub attempted_at: i64,
    /// Unix seconds; see `MatchAttemptRecord::refused_until`.
    pub refused_until: Option<i64>,
}

impl Tried {
    /// When the Title is due again: when the pause ends, else after the backoff.
    pub fn due_at(self, backoff: Backoff) -> i64 {
        self.refused_until
            .unwrap_or_else(|| pacing::match_due_at(self.attempted_at, self.attempts, backoff))
    }
}

pub(crate) fn clear(connection: &Connection, title_id: &TitleId) -> Result<(), StoreError> {
    connection.execute("DELETE FROM match_attempt WHERE title_id = ?1", [&title_id])?;
    Ok(())
}

/// A Title not removed and not matched: its Want's match decides, else its own metadata.
/// Reads `title` and `want` LEFT JOINed on the Title.
const UNMATCHED: &str = "json_extract(title.body, '$.removed_at') IS NULL
    AND (json_extract(want.body, '$.matched_at') IS NULL AND want.id IS NOT NULL
        OR want.id IS NULL AND json_extract(title.body, '$.metadata_at') IS NULL)";

/// A Want added since the try, which [`sweep`] forgets it for.
const WANT_SINCE: &str = "EXISTS (SELECT 1 FROM want WHERE want.title_id = match_attempt.title_id
    AND json_extract(want.body, '$.added_at') >= json_extract(match_attempt.body, '$.attempted_at'))";

/// Forgets the tries of Titles that are gone, removed or matched since. A Want can hold a
/// Title matched long ago, so its own match decides. A Want added since the last try
/// starts afresh rather than inheriting the backoff of the adopted Title it took over.
pub(crate) fn sweep(connection: &Connection) -> Result<(), StoreError> {
    connection.execute(
        &format!(
            "DELETE FROM match_attempt WHERE title_id NOT IN (SELECT title.id FROM title
                 LEFT JOIN want ON want.title_id = title.id WHERE {UNMATCHED})
             OR {WANT_SINCE}"
        ),
        [],
    )?;
    Ok(())
}

pub(crate) fn tried(connection: &Connection) -> Result<HashMap<TitleId, Tried>, StoreError> {
    tried_where(connection, "", [])
}

/// [`tried`] for these Titles, less what [`sweep`] would forget: `Engine::match_due`'s
/// read, which does not sweep.
pub(crate) fn tried_of(
    connection: &Connection,
    title_ids: &[&TitleId],
) -> Result<HashMap<TitleId, Tried>, StoreError> {
    tried_where(
        connection,
        &format!("WHERE title_id IN (SELECT value FROM json_each(?1)) AND NOT {WANT_SINCE}"),
        [serde_json::to_string(title_ids)?],
    )
}

/// When `title`'s match is due: at once if never tried.
pub(crate) fn due_of(tried: &HashMap<TitleId, Tried>, title: &TitleId, backoff: Backoff) -> i64 {
    tried.get(title).map_or(0, |tried| tried.due_at(backoff))
}

fn tried_where(
    connection: &Connection,
    filter: &str,
    params: impl rusqlite::Params,
) -> Result<HashMap<TitleId, Tried>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "SELECT title_id, json_extract(body, '$.attempts'),
            unixepoch(json_extract(body, '$.attempted_at')),
            unixepoch(json_extract(body, '$.refused_until')) FROM match_attempt {filter}"
    ))?;
    let rows = statement.query_map(params, |row| {
        let tried = Tried {
            attempts: row.get(1)?,
            attempted_at: row.get(2)?,
            refused_until: row.get(3)?,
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
    // An adopted Title whose files are all gone asks nobody what it is: its file_gone
    // Warning asks whether to want it again.
    let mut only = String::new();
    if filter.needs_pick {
        only.push_str(" AND want.id IS NULL AND json_extract(title.body, '$.needs_pick') = 1");
        only.push_str(" AND ");
        only.push_str(want::IN_LIBRARY);
    }
    if filter.not_found {
        only.push_str(
            " AND want.id IS NULL AND json_extract(title.body, '$.needs_pick') = 0
                AND json_extract(match_attempt.body, '$.not_found') = 1",
        );
        only.push_str(" AND ");
        only.push_str(want::IN_LIBRARY);
    }
    let from = "FROM match_attempt JOIN title ON title.id = match_attempt.title_id
         LEFT JOIN want ON want.title_id = title.id";
    let filter_sql = format!("WHERE {UNMATCHED} AND (?3 IS NULL OR title.id = ?3) {only}");
    // The count leaves `?1` and `?2` unused: SQLite numbers parameters up to the highest.
    let params = (filter.limit, filter.offset, filter.title_id.as_ref());
    let total = connection.query_row(
        &format!("SELECT count(*) {from} {filter_sql}"),
        params,
        |row| row.get(0),
    )?;
    // The first live file by path: for a show, any episode names the show's folder.
    let mut statement = connection.prepare(&format!(
        "SELECT title.id, want.id, json_extract(title.body, '$.kind'),
             json_extract(title.body, '$.name'), json_extract(title.body, '$.year'),
             match_attempt.body,
             file.media_path_id, file.path
         {from}
         LEFT JOIN media_file AS file ON file.id = (SELECT media_file.id FROM part
             CROSS JOIN media_file ON media_file.part_id = part.id
             WHERE part.title_id = title.id AND want.id IS NULL
                 AND json_extract(media_file.body, '$.replaced_by') IS NULL
                 AND json_extract(media_file.body, '$.gone_at') IS NULL
             ORDER BY media_file.media_path_id, media_file.path LIMIT 1)
         {filter_sql}
         ORDER BY title.id LIMIT ?1 OFFSET ?2"
    ))?;
    let rows = statement.query_map(params, |row| {
        let kind: Kind = crate::job::parsed(row, 2)?;
        let file = match (
            row.get::<_, Option<String>>(6)?,
            row.get::<_, Option<String>>(7)?,
        ) {
            (Some(media_path), Some(path)) => Some(AttemptFile {
                media_path_id: MediaPathId::new(media_path),
                path: LibraryPath::new(path),
            }),
            _ => None,
        };
        Ok((
            row.get::<_, TitleId>(0)?,
            row.get::<_, Option<WantId>>(1)?,
            kind,
            row.get::<_, String>(3)?,
            row.get::<_, Option<u16>>(4)?,
            row.get::<_, String>(5)?,
            file,
        ))
    })?;
    let mut attempts = Vec::new();
    for row in rows {
        let (title_id, want_id, kind, name, year, body, file) = row?;
        let attempt: MatchAttemptRecord =
            record::decode("match_attempt", title_id.as_str(), &body)?;
        attempts.push(MatchAttempt {
            title_id,
            want_id,
            kind,
            name,
            year,
            file,
            attempts: attempt.attempts,
            reason: attempt.reason,
            not_found: attempt.not_found,
            candidates: attempt.candidates,
            attempted_at: attempt.attempted_at,
        });
    }
    Ok((attempts, total))
}

//! Match attempts: the last failed try to match a Title, by the worker or
//! `title_refresh`, a pending Want's or one a scan adopted, for an agent.

use std::collections::HashMap;

use bowerbird_core::id::{MediaPathId, TitleId, WantId};
use bowerbird_core::plugin::TitleMetadata;
use bowerbird_core::store::{StoreError, record};
use bowerbird_core::{Kind, LibraryPath, date};
use bowerbird_metadata::MatchAttemptRecord;
use bowerbird_titles::want;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

use crate::pacing::{self, Backoff};

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct MatchAttempt {
    pub title_id: TitleId,
    /// The pending want; absent for a title a scan adopted, which has none.
    pub want_id: Option<WantId>,
    pub kind: Kind,
    /// The title as named.
    pub name: String,
    pub year: Option<u16>,
    /// One of its files on disk; absent when it holds none.
    pub file: Option<AttemptFile>,
    /// Tries in a row the metadata source answered; the wait before the next grows with it.
    pub attempts: u32,
    pub reason: String,
    /// The metadata source answered and nothing fits its name and year; otherwise the
    /// call failed, and the worker tries again soon.
    pub not_found: bool,
    /// Best first. Pass one's id to title_update as match_ids.
    pub candidates: Vec<TitleMetadata>,
    /// The ids looked up one by one, as `tmdb:693423`, when all found nothing.
    pub ids_tried: Vec<String>,
    /// RFC 3339, UTC.
    #[schemars(with = "bowerbird_core::Timestamp")]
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
    /// Only Titles with a file on disk that wait for a person's pick.
    pub needs_pick: bool,
    /// Only Titles with a file on disk that the metadata source found nothing for.
    pub not_found: bool,
    pub title_id: Option<TitleId>,
    pub offset: u32,
    pub limit: u32,
}

/// The last try, as pacing reads it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Tried {
    pub attempts: u32,
    /// See `MatchAttemptRecord::faults`.
    pub faults: u32,
    /// Unix seconds.
    pub attempted_at: i64,
    /// Unix seconds; see `MatchAttemptRecord::refused_until`.
    pub refused_until: Option<i64>,
    /// Unix seconds; see `MatchAttemptRecord::next_at`.
    pub next_at: Option<i64>,
}

impl Tried {
    fn of(attempt: &MatchAttemptRecord) -> Self {
        Self {
            attempts: attempt.attempts,
            faults: attempt.faults,
            attempted_at: date::seconds(&attempt.attempted_at).unwrap_or_default(),
            refused_until: attempt.refused_until,
            next_at: attempt.next_at,
        }
    }

    /// When the Title is due again: when the pause ends, else after the wait its last try set.
    pub fn due_at(self, backoff: Backoff) -> i64 {
        (self.refused_until.or(self.next_at)).unwrap_or_else(|| match self.faults {
            0 => pacing::match_due_at(self.attempted_at, self.attempts, backoff),
            faults => (self.attempted_at).saturating_add(pacing::fault_wait(faults)),
        })
    }

    pub fn answered(self) -> bool {
        self.faults == 0 && self.refused_until.is_none()
    }
}

const UNMATCHED: &str = want::UNMATCHED_TITLE;

/// Its Title was asked for since the try, which [`sweep`] forgets it for.
const ASKED_SINCE: &str = "EXISTS (SELECT 1 FROM want WHERE want.title_id = match_attempt.title_id
    AND json_extract(want.body, '$.look_up_asked') = 1)";

/// Forgets the tries of Titles that are gone, removed or matched since. A Want can hold a
/// Title matched long ago, so its own match decides. A Title asked for since its last try
/// starts afresh.
pub(crate) fn sweep(connection: &Connection) -> Result<(), StoreError> {
    connection.execute(
        &format!(
            "DELETE FROM match_attempt WHERE title_id NOT IN (SELECT title.id FROM title
                 LEFT JOIN want ON want.title_id = title.id WHERE {UNMATCHED})
             OR {ASKED_SINCE}"
        ),
        [],
    )?;
    Ok(())
}

pub(crate) fn tried(connection: &Connection) -> Result<HashMap<TitleId, Tried>, StoreError> {
    tried_where(connection, "", [])
}

/// [`tried`] for these Titles, less what [`sweep`] would forget, for a read that does not sweep.
pub(crate) fn tried_of(
    connection: &Connection,
    title_ids: &[&TitleId],
) -> Result<HashMap<TitleId, Tried>, StoreError> {
    tried_where(
        connection,
        &format!("WHERE title_id IN (SELECT value FROM json_each(?1)) AND NOT {ASKED_SINCE}"),
        [serde_json::to_string(title_ids)?],
    )
}

/// When `title`'s match is due: at once if never tried.
pub(crate) fn due_of(tried: &HashMap<TitleId, Tried>, title: &TitleId, backoff: Backoff) -> i64 {
    tried.get(title).map_or(0, |tried| tried.due_at(backoff))
}

/// The Title's last try and what it found.
pub(crate) fn last(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Option<(Tried, MatchAttemptRecord)>, StoreError> {
    let attempt: Option<MatchAttemptRecord> =
        record::get(connection, "match_attempt", "title_id", title_id.as_str())?;
    Ok(attempt.map(|attempt| (Tried::of(&attempt), attempt)))
}

/// A try started early that came to what the one `before` it did adds nothing to the wait: the
/// next is `due` as it was, Unix seconds.
pub(crate) fn keep_turn(
    connection: &Connection,
    before: &MatchAttemptRecord,
    due: i64,
) -> Result<(), StoreError> {
    let Some((tried, mut after)) = last(connection, &before.title_id)? else {
        return Ok(());
    };
    let was = Tried::of(before);
    if tried.refused_until.or(was.refused_until).is_some() || tried.answered() != was.answered() {
        return Ok(());
    }
    after.attempts = before.attempts;
    after.faults = before.faults;
    after.not_found_in_row = before.not_found_in_row;
    after.next_at = Some(due);
    record::put(
        connection,
        "match_attempt",
        "title_id",
        before.title_id.as_str(),
        &after,
    )
}

fn tried_where(
    connection: &Connection,
    filter: &str,
    params: impl rusqlite::Params,
) -> Result<HashMap<TitleId, Tried>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "SELECT title_id, json_extract(body, '$.attempts'),
            unixepoch(json_extract(body, '$.attempted_at')),
            unixepoch(json_extract(body, '$.refused_until')),
            coalesce(json_extract(body, '$.faults'), 0),
            unixepoch(json_extract(body, '$.next_at')) FROM match_attempt {filter}"
    ))?;
    let rows = statement.query_map(params, |row| {
        let tried = Tried {
            attempts: row.get(1)?,
            attempted_at: row.get(2)?,
            refused_until: row.get(3)?,
            faults: row.get(4)?,
            next_at: row.get(5)?,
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
    // A Title whose files are all gone asks nobody what it is: its file_gone Warning
    // asks whether to want it again.
    let mut only = String::new();
    if filter.needs_pick {
        only.push_str(" AND json_extract(title.body, '$.needs_pick') = 1");
        only.push_str(" AND ");
        only.push_str(want::IN_LIBRARY);
    }
    if filter.not_found {
        only.push_str(
            " AND json_extract(title.body, '$.needs_pick') = 0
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
             WHERE part.title_id = title.id
                 AND json_extract(media_file.body, '$.replaced_by') IS NULL
                 AND json_extract(media_file.body, '$.gone_at') IS NULL
             ORDER BY media_file.media_path_id, media_file.path LIMIT 1)
         {filter_sql}
         ORDER BY title.id LIMIT ?1 OFFSET ?2"
    ))?;
    let rows = statement.query_map(params, |row| {
        let kind: Kind = record::parsed(row, 2)?;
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
            ids_tried: attempt.ids_tried,
            attempted_at: attempt.attempted_at,
        });
    }
    Ok((attempts, total))
}

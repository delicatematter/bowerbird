//! An older store's Titles get their one Want: each Title body still holding the removed
//! `follow` key is handled once, then the key goes. Why: [wants.md](../../../docs/architecture/wants.md).

use std::collections::{HashMap, HashSet};

use bowerbird_core::id::{PartId, TitleId};
use bowerbird_core::{Event, Scope, date};
use rusqlite::Connection;

use crate::want::{
    Moves, WantRecord, apply_scope, fulfill, get, has_file, held_by, held_scope, let_go, parts,
    read_title, read_want, reads_done, write_want,
};
use bowerbird_core::store::StoreError;
use bowerbird_core::store::event_log;

/// What one start did; all zero on a store already handled. `pub` for the engine's flow test.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FirstStart {
    /// Titles whose `follow` went onto the Want they had.
    pub kept: usize,
    /// Wants made for Titles with a Profile and none.
    pub made: usize,
    /// Of `made`, those made canceled.
    pub canceled: usize,
}

impl FirstStart {
    pub fn any(&self) -> bool {
        *self != Self::default()
    }
}

/// The wants area runs it in the open transaction. It publishes nothing: nothing
/// listens yet.
pub fn first_start(connection: &Connection) -> Result<FirstStart, StoreError> {
    // A store opened without the library area leaves the pass to an open that has it.
    let has_files: bool = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'media_file')",
        [],
        |row| row.get(0),
    )?;
    if !has_files {
        return Ok(FirstStart::default());
    }
    let followed: Vec<(TitleId, Option<bool>)> = {
        let mut statement = connection.prepare(
            "SELECT id, json_extract(body, '$.follow') FROM title
             WHERE json_type(body, '$.follow') IS NOT NULL ORDER BY id",
        )?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    let last = if followed.is_empty() {
        HashMap::new()
    } else {
        last_want_event(connection)?
    };
    let mut done = FirstStart::default();
    for (title_id, follow) in followed {
        let title = read_title(connection, &title_id)?;
        let future = follow.unwrap_or(false) && title.kind.is_show();
        if let Some(id) = held_by(connection, &title_id, None)? {
            let mut want = read_want(connection, &id)?;
            // One written since `future` moved onto the Want already says.
            if want.future.is_none() {
                want.future = Some(future);
                write_want(connection, &want)?;
                fulfill(connection, &title_id)?;
            }
            done.kept += 1;
            continue;
        }
        if title.profile_id.is_none() || title.removed_at.is_some() {
            continue;
        }
        let scope = if matches!(
            last.get(&title_id).map(String::as_str),
            Some("want_canceled" | "want_cancelled")
        ) {
            Scope::nothing()
        } else {
            let held = held(connection, &title_id)?;
            // Nothing held is canceled, so nothing is fetched that nobody asked for since.
            if held.is_empty() && !future {
                Scope::nothing()
            } else {
                let listed = parts(connection, &title_id)?;
                held_scope(&title, &listed, future, |part| held.contains(&part.id))
            }
        };
        let canceled = scope == Scope::nothing();
        let mut want = WantRecord {
            held_scope: !canceled,
            ..WantRecord::new(title_id.clone(), &scope, title.metadata_at.clone())
        };
        write_want(connection, &want)?;
        if canceled {
            let_go(connection, &want.id, &title_id)?;
        } else {
            apply_scope(
                connection,
                &title_id,
                &scope,
                &date::today(),
                Moves::Both,
                &[],
            )?;
        }
        if reads_done(connection, &get(connection, &want.id)?)? {
            // No `title.completed`: nothing just came in.
            want.done_at = Some(date::timestamp(date::now_seconds()));
            write_want(connection, &want)?;
        }
        let event = Event::TitleRequested {
            by: None,
            want: get(connection, &want.id)?,
        };
        event_log::append(connection, &event)?;
        done.made += 1;
        done.canceled += usize::from(canceled);
    }
    connection.execute(
        "UPDATE title SET body = json_remove(body, '$.follow')
         WHERE json_type(body, '$.follow') IS NOT NULL",
        [],
    )?;
    connection.execute(
        "UPDATE want SET body = json_set(body, '$.future', json('false'))
         WHERE json_extract(body, '$.future') IS NULL",
        [],
    )?;
    Ok(done)
}

/// The Title's Parts with a live file.
fn held(connection: &Connection, title_id: &TitleId) -> Result<HashSet<PartId>, StoreError> {
    let mut held = HashSet::new();
    for part in parts(connection, title_id)? {
        if has_file(connection, &part.id)? {
            held.insert(part.id);
        }
    }
    Ok(held)
}

/// Each Title's last `want_*` Event name, as the older build stored it.
fn last_want_event(connection: &Connection) -> Result<HashMap<TitleId, String>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT json_extract(payload, '$.want.title.id'), name FROM event
         WHERE name LIKE 'want\\_%' ESCAPE '\\'
             AND json_extract(payload, '$.want.title.id') IS NOT NULL
         ORDER BY seq",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, TitleId>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut last = HashMap::new();
    for row in rows {
        let (title_id, name) = row?;
        last.insert(title_id, name);
    }
    Ok(last)
}

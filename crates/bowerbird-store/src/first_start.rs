//! An older store's Titles get their one Want: each Title body still holding the removed
//! `follow` key is handled once, then the key goes. Why: [store.md](../../../docs/architecture/store.md).

use std::collections::{BTreeSet, HashMap};

use bowerbird_core::id::TitleId;
use bowerbird_core::{Event, Part, PartNumber, Scope, Selection, WantState, date};
use rusqlite::Connection;

use crate::event_log;
use crate::store::StoreError;
use crate::want::{
    Moves, WantRecord, apply_scope, fulfil, get, has_file, held_by, let_go, parts, read_title,
    read_want, write_want,
};

/// What one start did; all zero on a store already handled. `pub` for the engine's flow test.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FirstStart {
    /// Titles whose `follow` went onto the Want they had.
    pub kept: usize,
    /// Wants made for Titles with a Profile and none.
    pub made: usize,
    /// Of `made`, those made cancelled.
    pub cancelled: usize,
}

impl FirstStart {
    pub fn any(&self) -> bool {
        *self != Self::default()
    }
}

/// [`crate::Store::open`] runs it in its transaction. It publishes nothing: nothing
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
                fulfil(connection, &title_id)?;
            }
            done.kept += 1;
            continue;
        }
        if title.profile_id.is_none() || title.removed_at.is_some() {
            continue;
        }
        let scope = if last.get(&title_id).map(String::as_str) == Some("want_cancelled") {
            Scope::nothing()
        } else {
            held_scope(title.kind.is_show(), &held(connection, &title_id)?, future)
        };
        let cancelled = scope == Scope::nothing();
        let mut want = WantRecord::new(title_id.clone(), &scope, title.metadata_at.clone());
        write_want(connection, &want)?;
        if cancelled {
            let_go(connection, &want.id, &title_id)?;
        } else {
            apply_scope(connection, &title_id, &scope, &date::today(), Moves::Both)?;
        }
        if get(connection, &want.id)?.state == WantState::Available {
            // No `want_fulfilled`: nothing just came in.
            want.done_at = Some(date::timestamp(date::now_seconds()));
            write_want(connection, &want)?;
        }
        let event = Event::WantAdded {
            by: None,
            want: get(connection, &want.id)?,
        };
        event_log::append(connection, &event)?;
        done.made += 1;
        done.cancelled += usize::from(cancelled);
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

/// Each Part of the Title, and whether it has a live file.
fn held(connection: &Connection, title_id: &TitleId) -> Result<Vec<(Part, bool)>, StoreError> {
    let mut held = Vec::new();
    for part in parts(connection, title_id)? {
        let has_file = has_file(connection, &part.id)?;
        held.push((part, has_file));
    }
    Ok(held)
}

/// A show's held episodes, or a held film whole. With nothing held and no `future` it is
/// empty: cancelled, so nothing is fetched that nobody asked for since.
fn held_scope(show: bool, held: &[(Part, bool)], future: bool) -> Scope {
    let held = held.iter().filter(|(_, has_file)| *has_file);
    let selection = if show {
        let parts: BTreeSet<PartNumber> = held
            .filter_map(|(part, _)| {
                Some(PartNumber {
                    season: part.season?,
                    number: part.number?,
                })
            })
            .collect();
        Selection::Chosen {
            seasons: BTreeSet::new(),
            parts,
        }
    } else if held.count() > 0 {
        Selection::All
    } else {
        return Scope::nothing();
    };
    Scope {
        selection,
        future,
        specials: false,
    }
}

/// Each Title's last `want_*` Event name.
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

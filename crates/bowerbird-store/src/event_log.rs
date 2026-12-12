//! The append-only `event` table; triggers reject updates and deletes. Append in the
//! same transaction as the change the Event describes, so the log never disagrees with
//! the state, and publish the returned [`LoggedEvent`] on the bus after commit.

use bowerbird_core::id::EventId;
use bowerbird_core::{Event, LoggedEvent};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params_from_iter};

use crate::store::StoreError;

pub fn append(connection: &Connection, event: &Event) -> Result<LoggedEvent, StoreError> {
    let payload = serde_json::to_string(event)?;
    let id = EventId::generate();
    let happened_at = connection.query_row(
        "INSERT INTO event (id, seq, name, payload)
         VALUES (?1, (SELECT coalesce(max(seq), 0) + 1 FROM event), ?2, ?3)
         RETURNING happened_at",
        (&id, event.name(), payload),
        |row| row.get(0),
    )?;
    Ok(LoggedEvent {
        id,
        happened_at,
        event: event.clone(),
    })
}

#[derive(Debug, Clone, Default)]
pub struct Recent {
    pub name: Option<String>,
    pub offset: u32,
    pub limit: u32,
}

/// Newest first, and how many match across every page.
pub fn recent(
    connection: &Connection,
    query: &Recent,
) -> Result<(Vec<LoggedEvent>, u32), StoreError> {
    let mut filter = String::from(" FROM event WHERE 1 = 1");
    let mut params: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(name) = &query.name {
        filter.push_str(" AND name = ?");
        params.push(name.clone().into());
    }
    let total = connection.query_row(
        &format!("SELECT count(*){filter}"),
        params_from_iter(&params),
        |row| row.get(0),
    )?;
    params.push(i64::from(query.limit).into());
    params.push(i64::from(query.offset).into());
    let mut statement = connection.prepare(&format!(
        "SELECT id, happened_at, payload{filter} ORDER BY seq DESC LIMIT ? OFFSET ?"
    ))?;
    let rows = statement.query_map(params_from_iter(params), read)?;
    Ok((rows.collect::<Result<_, _>>()?, total))
}

/// Oldest first: what a Sink reads to catch up. `None` reads from the start; an id the log
/// does not hold reads nothing.
pub fn after(
    connection: &Connection,
    after: Option<&EventId>,
    limit: u32,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, happened_at, payload FROM event
         WHERE seq > CASE WHEN ?1 IS NULL THEN 0 ELSE (SELECT seq FROM event WHERE id = ?1) END
         ORDER BY seq LIMIT ?2",
    )?;
    let rows = statement.query_map((after, limit), read)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn contains(connection: &Connection, id: &EventId) -> Result<bool, StoreError> {
    let found = connection
        .query_row("SELECT 1 FROM event WHERE id = ?1", [id], |_| Ok(()))
        .optional()?;
    Ok(found.is_some())
}

/// `None` while the log is empty.
pub fn last_id(connection: &Connection) -> Result<Option<EventId>, StoreError> {
    let id = connection
        .query_row(
            "SELECT id FROM event ORDER BY seq DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(id)
}

fn read(row: &Row<'_>) -> rusqlite::Result<LoggedEvent> {
    let payload: String = row.get(2)?;
    let event: Event = serde_json::from_str(&payload)
        .map_err(|error| rusqlite::Error::FromSqlConversionFailure(2, Type::Text, error.into()))?;
    Ok(LoggedEvent {
        id: row.get(0)?,
        happened_at: row.get(1)?,
        event,
    })
}

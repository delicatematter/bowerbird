//! The append-only `event` table; triggers reject updates and deletes. Append in the
//! same transaction as the change the Event describes, so the log never disagrees with
//! the state, and publish the returned [`LoggedEvent`] on the bus after commit.

use bowerbird_core::id::EventId;
use bowerbird_core::{Event, LoggedEvent};
use rusqlite::types::Type;
use rusqlite::{Connection, Row, params_from_iter};

use crate::store::StoreError;

pub fn append(connection: &Connection, event: &Event) -> Result<LoggedEvent, StoreError> {
    let payload = serde_json::to_string(event)?;
    let (id, happened_at) = connection.query_row(
        "INSERT INTO event (name, payload) VALUES (?1, ?2) RETURNING id, happened_at",
        (event.name(), payload),
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(LoggedEvent {
        id: EventId::new(id),
        happened_at,
        event: event.clone(),
    })
}

#[derive(Debug, Clone, Default)]
pub struct Recent {
    pub before: Option<EventId>,
    pub name: Option<String>,
    pub limit: u32,
}

/// Newest first.
pub fn recent(connection: &Connection, query: &Recent) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut sql = String::from("SELECT id, happened_at, payload FROM event WHERE 1 = 1");
    let mut params: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(before) = query.before {
        sql.push_str(" AND id < ?");
        params.push(before.get().into());
    }
    if let Some(name) = &query.name {
        sql.push_str(" AND name = ?");
        params.push(name.clone().into());
    }
    sql.push_str(" ORDER BY id DESC LIMIT ?");
    params.push(i64::from(query.limit).into());
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(params), read)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Oldest first: what a Sink reads to catch up.
pub fn after(
    connection: &Connection,
    after: EventId,
    limit: u32,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut statement = connection
        .prepare("SELECT id, happened_at, payload FROM event WHERE id > ?1 ORDER BY id LIMIT ?2")?;
    let rows = statement.query_map((after.get(), limit), read)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// `None` while the log is empty.
pub fn last_id(connection: &Connection) -> Result<Option<EventId>, StoreError> {
    let id: Option<i64> =
        connection.query_row("SELECT max(id) FROM event", [], |row| row.get(0))?;
    Ok(id.map(EventId::new))
}

fn read(row: &Row<'_>) -> rusqlite::Result<LoggedEvent> {
    let payload: String = row.get(2)?;
    let event: Event = serde_json::from_str(&payload)
        .map_err(|error| rusqlite::Error::FromSqlConversionFailure(2, Type::Text, error.into()))?;
    Ok(LoggedEvent {
        id: EventId::new(row.get(0)?),
        happened_at: row.get(1)?,
        event,
    })
}

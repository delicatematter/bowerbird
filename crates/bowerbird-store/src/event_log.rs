//! The append-only `event` table; triggers reject updates and deletes. Append in the
//! same transaction as the change the Event describes, so the log never disagrees with
//! the state, and publish the returned [`LoggedEvent`] on the bus after commit.

use std::collections::BTreeSet;
use std::sync::Mutex;

use bowerbird_core::id::EventId;
use bowerbird_core::{Event, LoggedEvent};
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
        "SELECT id, happened_at, payload, name{filter} ORDER BY seq DESC LIMIT ? OFFSET ?"
    ))?;
    let rows = statement.query_map(params_from_iter(params), read)?;
    Ok((rows.collect::<Result<_, _>>()?, total))
}

/// When the oldest Event kept was logged; `None` while the log is empty.
pub fn oldest_at(connection: &Connection) -> Result<Option<String>, StoreError> {
    let oldest =
        connection.query_row("SELECT min(happened_at) FROM event", [], |row| row.get(0))?;
    Ok(oldest)
}

/// Oldest first: what a Sink reads to catch up. `None` reads from the start; an id the log
/// does not hold reads nothing.
pub fn after(
    connection: &Connection,
    after: Option<&EventId>,
    limit: u32,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, happened_at, payload, name FROM event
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

/// Reads `id, happened_at, payload, name`. A payload this build cannot decode reads as
/// [`Event::Unreadable`], logged once per process, so one row breaks only itself.
fn read(row: &Row<'_>) -> rusqlite::Result<LoggedEvent> {
    let id: EventId = row.get(0)?;
    let payload: String = row.get(2)?;
    let event = match serde_json::from_str(&payload) {
        Ok(event) => event,
        Err(error) => unreadable(&id, row.get(3)?, &error),
    };
    Ok(LoggedEvent {
        id,
        happened_at: row.get(1)?,
        event,
    })
}

// Process-wide, not per connection: events.md logs a bad row once per process. Bounded by the
// number of bad rows.
static UNREADABLE_LOGGED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn unreadable(id: &EventId, stored_name: String, error: &serde_json::Error) -> Event {
    let error = error.to_string();
    let first = UNREADABLE_LOGGED
        .lock()
        .map_or(true, |mut logged| logged.insert(id.to_string()));
    if first {
        tracing::error!(event_id = %id, name = %stored_name, %error, "a logged Event does not decode");
    }
    Event::Unreadable { stored_name, error }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skipped(by: &str) -> Event {
        Event::OnboardingSkipped { by: by.into() }
    }

    #[test]
    fn a_row_that_does_not_decode_reads_as_unreadable_and_the_rest_read() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(include_str!("../tables.sql"))
            .unwrap();
        let before = append(&connection, &skipped("user_a")).unwrap();
        let bad = EventId::generate();
        connection
            .execute(
                "INSERT INTO event (id, seq, name, payload)
                 VALUES (?1, 2, 'title_changed', ?2)",
                (&bad, r#"{"name":"title_changed","title":7}"#),
            )
            .unwrap();
        let later = append(&connection, &skipped("user_b")).unwrap();

        let query = Recent {
            limit: 10,
            ..Recent::default()
        };
        let (read, total) = recent(&connection, &query).unwrap();
        assert_eq!(total, 3);
        let ids: Vec<&str> = read.iter().map(|logged| logged.id.as_str()).collect();
        assert_eq!(ids, [later.id.as_str(), bad.as_str(), before.id.as_str()]);
        let Event::Unreadable { stored_name, error } = &read[1].event else {
            panic!("{:?}", read[1]);
        };
        assert_eq!(stored_name, "title_changed");
        assert!(!error.is_empty());
        let caught_up = after(&connection, None, 10).unwrap();
        assert_eq!(caught_up.len(), 3, "a Sink reads past it");
    }
}

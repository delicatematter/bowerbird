//! The append-only `event` table; triggers reject updates and deletes. Append in the
//! same transaction as the change the Event describes, so the log never disagrees with
//! the state.

use bowerbird_core::Event;
use bowerbird_core::id::EventId;
use rusqlite::Connection;

use crate::store::StoreError;

pub fn append(connection: &Connection, event: &Event) -> Result<EventId, StoreError> {
    let payload = serde_json::to_string(event)?;
    connection.execute(
        "INSERT INTO event (name, payload) VALUES (?1, ?2)",
        (event.name(), payload),
    )?;
    Ok(EventId::new(connection.last_insert_rowid()))
}

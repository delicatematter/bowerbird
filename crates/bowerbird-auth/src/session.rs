//! Session rows: one per UI sign-in, found by the hash of the cookie's value.

use bowerbird_core::id::UserId;
use bowerbird_store::StoreError;
use rusqlite::{Connection, OptionalExtension};

use crate::value::ValueHash;

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%SZ', 'now')";

/// Also drops every expired session, so the table never grows past the live ones.
pub fn start(
    connection: &Connection,
    value: &ValueHash,
    user_id: &UserId,
    days: u32,
) -> Result<(), StoreError> {
    connection.execute(
        &format!("DELETE FROM session WHERE expires_at <= {NOW}"),
        [],
    )?;
    connection.execute(
        "INSERT INTO session (value_hash, user_id, expires_at)
         VALUES (?1, ?2, strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?3))",
        (value.as_str(), &user_id, format!("+{days} days")),
    )?;
    Ok(())
}

/// The session's user, unless it is unknown or expired.
pub fn verify(connection: &Connection, value: &ValueHash) -> Result<Option<UserId>, StoreError> {
    Ok(connection
        .query_row(
            &format!("SELECT user_id FROM session WHERE value_hash = ?1 AND expires_at > {NOW}"),
            [value.as_str()],
            |row| row.get::<_, UserId>(0),
        )
        .optional()?)
}

pub fn end(connection: &Connection, value: &ValueHash) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM session WHERE value_hash = ?1",
        [value.as_str()],
    )?;
    Ok(())
}

//! Session rows: one per UI sign-in, found by the hash of the cookie's token.

use bowerbird_core::id::UserId;
use bowerbird_store::StoreError;
use rusqlite::{Connection, OptionalExtension};

use crate::token::TokenHash;

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%SZ', 'now')";

/// Also drops every expired session, so the table never grows past the live ones.
pub fn start(
    connection: &Connection,
    token: &TokenHash,
    user_id: UserId,
    days: u32,
) -> Result<(), StoreError> {
    connection.execute(
        &format!("DELETE FROM session WHERE expires_at <= {NOW}"),
        [],
    )?;
    connection.execute(
        "INSERT INTO session (token_hash, user_id, expires_at)
         VALUES (?1, ?2, strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?3))",
        (token.as_str(), user_id.get(), format!("+{days} days")),
    )?;
    Ok(())
}

/// The session's user, unless it is unknown or expired.
pub fn verify(connection: &Connection, token: &TokenHash) -> Result<Option<UserId>, StoreError> {
    Ok(connection
        .query_row(
            &format!("SELECT user_id FROM session WHERE token_hash = ?1 AND expires_at > {NOW}"),
            [token.as_str()],
            |row| Ok(UserId::new(row.get(0)?)),
        )
        .optional()?)
}

pub fn end(connection: &Connection, token: &TokenHash) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM session WHERE token_hash = ?1",
        [token.as_str()],
    )?;
    Ok(())
}

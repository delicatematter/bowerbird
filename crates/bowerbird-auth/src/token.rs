//! Token rows: bearer credentials for agents and the CLI, found by the hash of the value.

use bowerbird_core::id::{TokenId, UserId};
use bowerbird_store::StoreError;
use rusqlite::{Connection, OptionalExtension, Row};
use schemars::JsonSchema;
use serde::Serialize;

use crate::user::Email;
use crate::value::ValueHash;

/// A Token without its value, which only `token_add` ever shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Token {
    pub id: TokenId,
    /// The user it signs in as.
    pub user: Email,
    pub name: String,
    /// RFC 3339, UTC.
    pub added_at: String,
}

const SELECT: &str = "SELECT token.id, user.email, token.name, token.added_at
    FROM token JOIN user ON user.id = token.user_id";

fn read(row: &Row<'_>) -> rusqlite::Result<Token> {
    Ok(Token {
        id: row.get(0)?,
        user: Email::from_stored(row.get(1)?),
        name: row.get(2)?,
        added_at: row.get(3)?,
    })
}

pub fn add(
    connection: &Connection,
    user_id: &UserId,
    name: &str,
    value: &ValueHash,
) -> Result<Token, StoreError> {
    let id = TokenId::generate();
    connection.execute(
        "INSERT INTO token (id, user_id, name, value_hash) VALUES (?1, ?2, ?3, ?4)",
        (&id, user_id, name, value.as_str()),
    )?;
    Ok(connection.query_row(&format!("{SELECT} WHERE token.id = ?1"), [id], read)?)
}

/// Gives the user's Token named `name` this value, adding it if missing.
pub fn put(
    connection: &Connection,
    user_id: &UserId,
    name: &str,
    value: &ValueHash,
) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO token (id, user_id, name, value_hash) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (user_id, name) DO UPDATE SET value_hash = excluded.value_hash",
        (TokenId::generate(), user_id, name, value.as_str()),
    )?;
    Ok(())
}

/// Every user's Tokens when `user_id` is `None`.
pub fn list(connection: &Connection, user_id: Option<&UserId>) -> Result<Vec<Token>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "{SELECT} WHERE ?1 IS NULL OR token.user_id = ?1 ORDER BY token.id"
    ))?;
    let tokens = statement.query_map([user_id.map(UserId::as_str)], read)?;
    Ok(tokens.collect::<rusqlite::Result<Vec<Token>>>()?)
}

pub fn remove(connection: &Connection, id: &TokenId) -> Result<Token, StoreError> {
    let token = connection
        .query_row(&format!("{SELECT} WHERE token.id = ?1"), [&id], read)
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("token {id}")))?;
    connection.execute("DELETE FROM token WHERE id = ?1", [&id])?;
    Ok(token)
}

/// The User the Token signs in as, and the Token's id.
pub fn verify(
    connection: &Connection,
    value: &ValueHash,
) -> Result<Option<(UserId, TokenId)>, StoreError> {
    Ok(connection
        .query_row(
            "SELECT user_id, id FROM token WHERE value_hash = ?1",
            [value.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

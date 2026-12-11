//! API token rows: bearer credentials for agents, found by the hash of the token.

use bowerbird_core::id::{ApiTokenId, UserId};
use bowerbird_store::StoreError;
use rusqlite::{Connection, OptionalExtension, Row};
use schemars::JsonSchema;
use serde::Serialize;

use crate::token::TokenHash;

/// An API token without its secret, which only `api_token_add` ever shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ApiToken {
    pub id: ApiTokenId,
    /// The user it signs in as.
    pub user: String,
    pub name: String,
    /// RFC 3339, UTC.
    pub added_at: String,
}

const SELECT: &str = "SELECT api_token.id, user.name, api_token.name, api_token.added_at
    FROM api_token JOIN user ON user.id = api_token.user_id";

fn read(row: &Row<'_>) -> rusqlite::Result<ApiToken> {
    Ok(ApiToken {
        id: ApiTokenId::new(row.get(0)?),
        user: row.get(1)?,
        name: row.get(2)?,
        added_at: row.get(3)?,
    })
}

pub fn add(
    connection: &Connection,
    user_id: UserId,
    name: &str,
    token: &TokenHash,
) -> Result<ApiToken, StoreError> {
    connection.execute(
        "INSERT INTO api_token (user_id, name, token_hash) VALUES (?1, ?2, ?3)",
        (user_id.get(), name, token.as_str()),
    )?;
    let id = connection.last_insert_rowid();
    Ok(connection.query_row(&format!("{SELECT} WHERE api_token.id = ?1"), [id], read)?)
}

/// Every user's tokens when `user_id` is `None`.
pub fn list(connection: &Connection, user_id: Option<UserId>) -> Result<Vec<ApiToken>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "{SELECT} WHERE ?1 IS NULL OR api_token.user_id = ?1 ORDER BY api_token.id"
    ))?;
    let tokens = statement.query_map([user_id.map(UserId::get)], read)?;
    Ok(tokens.collect::<rusqlite::Result<Vec<ApiToken>>>()?)
}

pub fn remove(connection: &Connection, id: ApiTokenId) -> Result<ApiToken, StoreError> {
    let token = connection
        .query_row(
            &format!("{SELECT} WHERE api_token.id = ?1"),
            [id.get()],
            read,
        )
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("API token {id}")))?;
    connection.execute("DELETE FROM api_token WHERE id = ?1", [id.get()])?;
    Ok(token)
}

pub fn verify(connection: &Connection, token: &TokenHash) -> Result<Option<UserId>, StoreError> {
    Ok(connection
        .query_row(
            "SELECT user_id FROM api_token WHERE token_hash = ?1",
            [token.as_str()],
            |row| Ok(UserId::new(row.get(0)?)),
        )
        .optional()?)
}

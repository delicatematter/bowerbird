//! Tokens: JWTs an agent gets through MCP login, each a `credential` row with the agent's
//! name.

use bowerbird_core::id::{TokenId, UserId};
use bowerbird_core::store::{StoreError, event_log};
use bowerbird_core::{Caller, Event, LoggedEvent, date};
use rusqlite::{Connection, OptionalExtension, Row};
use schemars::JsonSchema;
use serde::Serialize;

use crate::credential::{self, Claims};
use crate::user::Email;

/// A Token as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Token {
    pub id: TokenId,
    /// The agent's name, from its client metadata.
    pub name: String,
    /// The user it signs in as, who allowed it.
    pub user: Email,
    /// RFC 3339, UTC.
    pub added_at: String,
    /// RFC 3339, UTC. MCP login runs again after it.
    pub expires_at: String,
}

/// Tokens not revoked, with their user's email.
const SELECT: &str = "SELECT credential.id, credential.name, user.email, credential.added_at,
        credential.expires_at
    FROM credential JOIN user ON user.id = credential.user_id
    WHERE credential.kind = 'token' AND NOT credential.revoked";

fn read(row: &Row<'_>) -> rusqlite::Result<Token> {
    Ok(Token {
        id: row.get(0)?,
        name: row.get(1)?,
        user: Email::from_stored(row.get(2)?),
        added_at: date::timestamp(row.get(3)?),
        expires_at: date::timestamp(row.get(4)?),
    })
}

/// The Token's name, and whether it is revoked or expired at `now`; `None` once retention
/// forgot it.
pub fn name(
    connection: &Connection,
    id: &TokenId,
    now: i64,
) -> Result<Option<(String, bool)>, StoreError> {
    Ok(connection
        .query_row(
            "SELECT name, revoked OR expires_at <= ?2 FROM credential
             WHERE id = ?1 AND kind = 'token'",
            (id, now),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

/// Records a Token for `user`, the User who allowed it, and logs `token_added`.
pub fn add(
    connection: &mut Connection,
    id: &TokenId,
    user: &UserId,
    name: &str,
    now: i64,
    expires_at: i64,
) -> Result<LoggedEvent, StoreError> {
    let transaction = connection.transaction()?;
    let claims = Claims::Mcp {
        sub: user.clone(),
        jti: id.clone(),
        exp: expires_at,
    };
    credential::add(&transaction, &claims, Some(name), now)?;
    let token = get(&transaction, id)?;
    let logged = event_log::append(
        &transaction,
        &Event::TokenAdded {
            by: Caller::User(user.clone()).to_string(),
            token_id: token.id,
            token: token.name,
            user: token.user.to_string(),
        },
    )?;
    transaction.commit()?;
    Ok(logged)
}

/// Every valid Token at `now`, newest first.
pub fn list(connection: &Connection, now: i64) -> Result<Vec<Token>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "{SELECT} AND credential.expires_at > ?1 ORDER BY credential.id DESC"
    ))?;
    Ok(statement
        .query_map([now], read)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

fn get(connection: &Connection, id: &TokenId) -> Result<Token, StoreError> {
    connection
        .query_row(&format!("{SELECT} AND credential.id = ?1"), [id], read)
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("token {id}")))
}

/// Marks the Token revoked, so it stops working, and logs `token_revoked`, naming `by`. The
/// row stays, so Activity still names the Token.
pub fn revoke(
    connection: &mut Connection,
    id: &TokenId,
    by: &Caller,
) -> Result<(Token, LoggedEvent), StoreError> {
    let transaction = connection.transaction()?;
    let token = get(&transaction, id)?;
    let logged = mark_revoked(&transaction, &token, &by.to_string())?;
    transaction.commit()?;
    Ok((token, logged))
}

/// Revokes every Token of `user` valid at `now`, as [`revoke`] does each. Call it inside a
/// transaction.
pub fn revoke_all(
    connection: &Connection,
    user: &UserId,
    by: &Caller,
    now: i64,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "{SELECT} AND credential.user_id = ?1 AND credential.expires_at > ?2"
    ))?;
    let tokens = statement
        .query_map((user, now), read)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    tokens
        .iter()
        .map(|token| mark_revoked(connection, token, &by.to_string()))
        .collect()
}

fn mark_revoked(
    connection: &Connection,
    token: &Token,
    by: &str,
) -> Result<LoggedEvent, StoreError> {
    connection.execute(
        "UPDATE credential SET revoked = 1 WHERE id = ?1 AND kind = 'token'",
        [&token.id],
    )?;
    event_log::append(
        connection,
        &Event::TokenRevoked {
            by: by.to_owned(),
            token_id: token.id.clone(),
            token: token.name.clone(),
            user: token.user.to_string(),
        },
    )
}

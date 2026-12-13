//! Tokens: JWTs an agent gets through MCP login. The store keeps a record of each, for the
//! list and Revoke; a Token is live while its record is.

use bowerbird_core::date;
use bowerbird_core::id::{TokenId, UserId};
use bowerbird_store::StoreError;
use rusqlite::{Connection, OptionalExtension, Row};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::session::Expires;
use crate::user::Email;

/// Unknown fields are refused, so a Session's claims never read as a Token's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenClaims {
    pub iss: String,
    /// The MCP endpoint it was issued for.
    pub aud: String,
    pub sub: UserId,
    pub jti: TokenId,
    /// Unix seconds.
    pub iat: i64,
    pub exp: i64,
}

impl Expires for TokenClaims {
    fn exp(&self) -> i64 {
        self.exp
    }
}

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

const SELECT: &str = "SELECT token.id, token.name, user.email, token.added_at, token.expires_at
    FROM token JOIN user ON user.id = token.user_id";

fn read(row: &Row<'_>) -> rusqlite::Result<Token> {
    Ok(Token {
        id: row.get(0)?,
        name: row.get(1)?,
        user: Email::from_stored(row.get(2)?),
        added_at: row.get(3)?,
        expires_at: row.get(4)?,
    })
}

/// Records the Token `claims` describe, and forgets those expired by `claims.iat`.
pub fn add(connection: &Connection, claims: &TokenClaims, name: &str) -> Result<(), StoreError> {
    let now = date::timestamp(claims.iat);
    connection.execute("DELETE FROM token WHERE expires_at <= ?1", [&now])?;
    connection.execute(
        "INSERT INTO token (id, user_id, name, added_at, expires_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            &claims.jti,
            &claims.sub,
            name,
            &now,
            date::timestamp(claims.exp),
        ),
    )?;
    Ok(())
}

/// Every live Token at `now`, newest first.
pub fn list(connection: &Connection, now: i64) -> Result<Vec<Token>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "{SELECT} WHERE token.expires_at > ?1 ORDER BY token.id DESC"
    ))?;
    let tokens = statement.query_map([date::timestamp(now)], read)?;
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

/// Whether the Token is still recorded for its user: not revoked, its user not removed.
pub fn live(connection: &Connection, claims: &TokenClaims) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM token WHERE id = ?1 AND user_id = ?2)",
        (&claims.jti, &claims.sub),
        |row| row.get(0),
    )?)
}

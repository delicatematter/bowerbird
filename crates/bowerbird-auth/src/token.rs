//! Tokens: JWTs an agent gets through MCP login. The store keeps a record of each, for the
//! list and Revoke; a Token is live while its record is.

use bowerbird_core::date;
use bowerbird_core::id::{TokenId, UserId};
use bowerbird_store::{StoreError, record};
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

/// A Token as the store keeps it, in `token.body`.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct TokenRecord {
    id: TokenId,
    user_id: UserId,
    name: String,
    /// RFC 3339, UTC.
    added_at: String,
    /// RFC 3339, UTC.
    expires_at: String,
}

/// The one write of a Token; `user_id` is copied from the body.
fn write(connection: &Connection, token: &TokenRecord) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO token (id, user_id, body) VALUES (?1, ?2, ?3)
         ON CONFLICT (id) DO UPDATE SET body = excluded.body",
        (&token.id, &token.user_id, record::encode(token)?),
    )?;
    Ok(())
}

/// The user's email comes from its UNIQUE column, so the list never decodes a password hash.
const SELECT: &str = "SELECT token.id, token.body, user.email
    FROM token JOIN user ON user.id = token.user_id";

fn read(row: &Row<'_>) -> rusqlite::Result<(String, String, String)> {
    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
}

fn decode((id, body, email): (String, String, String)) -> Result<Token, StoreError> {
    let token: TokenRecord = record::decode("token", &id, &body)?;
    Ok(Token {
        id: token.id,
        name: token.name,
        user: Email::from_stored(email),
        added_at: token.added_at,
        expires_at: token.expires_at,
    })
}

/// The Token's name; `None` once it is revoked.
pub fn name(connection: &Connection, id: &TokenId) -> Result<Option<String>, StoreError> {
    connection
        .query_row("SELECT body FROM token WHERE id = ?1", [id], |row| {
            row.get::<_, String>(0)
        })
        .optional()?
        .map(|body| {
            record::decode::<TokenRecord>("token", id.as_str(), &body).map(|token| token.name)
        })
        .transpose()
}

/// Records the Token `claims` describe, and forgets those expired by `claims.iat`.
pub fn add(connection: &Connection, claims: &TokenClaims, name: &str) -> Result<(), StoreError> {
    let now = date::timestamp(claims.iat);
    connection.execute(
        "DELETE FROM token WHERE json_extract(body, '$.expires_at') <= ?1",
        [&now],
    )?;
    write(
        connection,
        &TokenRecord {
            id: claims.jti.clone(),
            user_id: claims.sub.clone(),
            name: name.to_owned(),
            added_at: now,
            expires_at: date::timestamp(claims.exp),
        },
    )
}

/// Every live Token at `now`, newest first.
pub fn list(connection: &Connection, now: i64) -> Result<Vec<Token>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "{SELECT} WHERE json_extract(token.body, '$.expires_at') > ?1 ORDER BY token.id DESC"
    ))?;
    let rows = statement
        .query_map([date::timestamp(now)], read)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter().map(decode).collect()
}

pub fn remove(connection: &Connection, id: &TokenId) -> Result<Token, StoreError> {
    let row = connection
        .query_row(&format!("{SELECT} WHERE token.id = ?1"), [&id], read)
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("token {id}")))?;
    let token = decode(row)?;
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

//! Tokens: JWTs an agent gets through MCP login, or a person makes, each a `credential` row
//! with a name, and its scopes in `token_scope`.

use std::collections::BTreeSet;

use bowerbird_core::id::{TokenId, UserId};
use bowerbird_core::store::{StoreError, event_log};
use bowerbird_core::{Caller, Event, LoggedEvent, TokenScope, date};
use rusqlite::{Connection, OptionalExtension, Row};
use schemars::JsonSchema;
use serde::Serialize;

use crate::credential::{self, Claims, NEVER};
use crate::user::Email;

/// A token as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Token {
    pub id: TokenId,
    /// The agent's name, from its client metadata; as typed for one a person made.
    pub name: String,
    /// The user it signs in as, who allowed it.
    pub user: Email,
    /// RFC 3339, UTC.
    #[schemars(with = "bowerbird_core::Timestamp")]
    pub added_at: String,
    /// RFC 3339, UTC. MCP login runs again after it. None for one that lasts until it is
    /// removed.
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
    pub expires_at: Option<String>,
    /// What it may do.
    pub scopes: BTreeSet<TokenScope>,
}

/// Whether it only reads `/metrics`.
pub fn metrics_alone(scopes: &BTreeSet<TokenScope>) -> bool {
    scopes.iter().eq([&TokenScope::Metrics])
}

/// Tokens not revoked, with their user's email. One without a scope is not listed: it no
/// longer works.
const SELECT: &str = "SELECT credential.id, credential.name, user.email, credential.added_at,
        credential.expires_at,
        (SELECT json_group_array(scope) FROM token_scope WHERE token_scope.id = credential.id)
    FROM credential JOIN user ON user.id = credential.user_id
    WHERE credential.kind = 'token' AND NOT credential.revoked
        AND EXISTS (SELECT 1 FROM token_scope WHERE token_scope.id = credential.id)";

fn read_scopes(row: &Row<'_>, column: usize) -> rusqlite::Result<BTreeSet<TokenScope>> {
    let listed: String = row.get(column)?;
    serde_json::from_str(&listed).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

fn read(row: &Row<'_>) -> rusqlite::Result<Token> {
    let expires_at: i64 = row.get(4)?;
    Ok(Token {
        id: row.get(0)?,
        name: row.get(1)?,
        user: Email::from_stored(row.get(2)?),
        added_at: date::timestamp(row.get(3)?),
        expires_at: (expires_at != NEVER).then(|| date::timestamp(expires_at)),
        scopes: read_scopes(row, 5)?,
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

/// A Token to record.
#[derive(Debug, Clone)]
pub struct NewToken {
    pub id: TokenId,
    /// Who allowed or made it.
    pub user: UserId,
    pub name: String,
    pub scopes: BTreeSet<TokenScope>,
    /// `None` never ends.
    pub expires_at: Option<i64>,
}

impl NewToken {
    pub fn claims(&self) -> Claims {
        Claims::Token {
            sub: self.user.clone(),
            jti: self.id.clone(),
            exp: self.expires_at,
        }
    }
}

/// Records a Token and its scopes, and logs `token.added`.
pub fn add(
    connection: &mut Connection,
    new: &NewToken,
    now: i64,
) -> Result<(Token, LoggedEvent), StoreError> {
    let transaction = connection.transaction()?;
    credential::add(&transaction, &new.claims(), Some(&new.name), now)?;
    for scope in &new.scopes {
        add_scope(&transaction, &new.id, *scope)?;
    }
    let token = get(&transaction, &new.id)?;
    let logged = event_log::append(
        &transaction,
        &Event::TokenAdded {
            by: Caller::User(new.user.clone()).to_string(),
            token_id: token.id.clone(),
            token: token.name.clone(),
            user: token.user.to_string(),
            scopes: token.scopes.iter().copied().collect(),
        },
    )?;
    transaction.commit()?;
    Ok((token, logged))
}

fn add_scope(connection: &Connection, id: &TokenId, scope: TokenScope) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO token_scope (id, scope) VALUES (?1, ?2)",
        (id, scope.as_str()),
    )?;
    Ok(())
}

/// What the Token may do; empty for one without a scope.
pub fn scopes(connection: &Connection, id: &TokenId) -> Result<BTreeSet<TokenScope>, StoreError> {
    let listed = connection.query_row(
        "SELECT json_group_array(scope) FROM token_scope WHERE id = ?1",
        [id],
        |row| read_scopes(row, 0),
    )?;
    Ok(listed)
}

/// Gives the Token exactly `scopes` and logs `token.changed`; `None` when it had them. With
/// `was`, the scopes the edit began with, only what differs from it changes. One that never
/// ends keeps to `metrics`: with more, a leaked value would work for good.
pub fn set_scopes(
    connection: &mut Connection,
    id: &TokenId,
    scopes: &BTreeSet<TokenScope>,
    was: Option<&BTreeSet<TokenScope>>,
    by: &Caller,
    now: i64,
) -> Result<(Token, Option<LoggedEvent>), StoreError> {
    let transaction = connection.transaction()?;
    let before = valid(&transaction, id, now)?;
    let scopes = &match was {
        Some(was) => &(&before.scopes | &(scopes - was)) - &(was - scopes),
        None => scopes.clone(),
    };
    if scopes.is_empty() {
        return Err(StoreError::Conflict(
            "a token keeps at least one scope".to_owned(),
        ));
    }
    let added: Vec<_> = scopes.difference(&before.scopes).copied().collect();
    let removed: Vec<_> = before.scopes.difference(scopes).copied().collect();
    if added.is_empty() && removed.is_empty() {
        return Ok((before, None));
    }
    if before.expires_at.is_none() && !metrics_alone(scopes) {
        return Err(StoreError::Conflict(
            "a token that never ends takes only the scope metrics".to_owned(),
        ));
    }
    for scope in &added {
        add_scope(&transaction, id, *scope)?;
    }
    for scope in &removed {
        transaction.execute(
            "DELETE FROM token_scope WHERE id = ?1 AND scope = ?2",
            (id, scope.as_str()),
        )?;
    }
    let token = get(&transaction, id)?;
    let logged = event_log::append(
        &transaction,
        &Event::TokenChanged {
            by: by.to_string(),
            token_id: token.id.clone(),
            token: token.name.clone(),
            user: token.user.to_string(),
            added,
            removed,
        },
    )?;
    transaction.commit()?;
    Ok((token, Some(logged)))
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

/// The Token, refused by its name once it is revoked or expired at `now`.
fn valid(connection: &Connection, id: &TokenId, now: i64) -> Result<Token, StoreError> {
    match name(connection, id, now)? {
        Some((name, true)) => Err(StoreError::Conflict(format!("token {name} has ended"))),
        _ => get(connection, id),
    }
}

/// Marks the Token revoked, so it stops working, and logs `token.removed`, naming `by`. The
/// row stays, so Activity still names the Token.
pub fn revoke(
    connection: &mut Connection,
    id: &TokenId,
    by: &Caller,
    now: i64,
) -> Result<(Token, LoggedEvent), StoreError> {
    let transaction = connection.transaction()?;
    let token = valid(&transaction, id, now)?;
    let logged = mark_revoked(&transaction, &token, &by.to_string(), now)?;
    transaction.commit()?;
    Ok((token, logged))
}

/// Revokes every Token of `user` valid at `now`, as [`revoke`] does each. One that only reads
/// `/metrics` stays: it signs nobody in. Call it inside a transaction.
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
        .filter(|token| !metrics_alone(&token.scopes))
        .map(|token| mark_revoked(connection, token, &by.to_string(), now))
        .collect()
}

/// One that never ended ends at `now`, so retention forgets it in time.
fn mark_revoked(
    connection: &Connection,
    token: &Token,
    by: &str,
    now: i64,
) -> Result<LoggedEvent, StoreError> {
    connection.execute(
        "UPDATE credential
         SET revoked = 1, expires_at = CASE expires_at WHEN ?2 THEN ?3 ELSE expires_at END
         WHERE id = ?1 AND kind = 'token'",
        (&token.id, NEVER, now),
    )?;
    event_log::append(
        connection,
        &Event::TokenRemoved {
            by: by.to_owned(),
            token_id: token.id.clone(),
            token: token.name.clone(),
            user: token.user.to_string(),
        },
    )
}

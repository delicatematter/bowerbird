//! User rows.

use bowerbird_core::id::UserId;
use bowerbird_store::StoreError;
use rusqlite::{Connection, OptionalExtension, Row};
use schemars::JsonSchema;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct User {
    pub id: UserId,
    pub name: String,
    /// Whether the user can sign in with a password.
    pub password: bool,
    /// The OIDC `sub` claim that signs in as this user.
    pub oidc_subject: Option<String>,
    /// RFC 3339, UTC.
    pub added_at: String,
}

pub struct NewUser {
    pub name: String,
    pub password_hash: Option<String>,
    pub oidc_subject: Option<String>,
}

const SELECT: &str = "SELECT id, name, password_hash IS NOT NULL, oidc_subject, added_at FROM user";

fn read(row: &Row<'_>) -> rusqlite::Result<User> {
    Ok(User {
        id: UserId::new(row.get(0)?),
        name: row.get(1)?,
        password: row.get(2)?,
        oidc_subject: row.get(3)?,
        added_at: row.get(4)?,
    })
}

pub fn add(connection: &Connection, user: NewUser) -> Result<User, StoreError> {
    connection.execute(
        "INSERT INTO user (name, password_hash, oidc_subject) VALUES (?1, ?2, ?3)",
        (&user.name, &user.password_hash, &user.oidc_subject),
    )?;
    let id = connection.last_insert_rowid();
    Ok(connection.query_row(&format!("{SELECT} WHERE id = ?1"), [id], read)?)
}

pub fn list(connection: &Connection) -> Result<Vec<User>, StoreError> {
    let mut statement = connection.prepare(&format!("{SELECT} ORDER BY id"))?;
    let users = statement.query_map([], read)?;
    Ok(users.collect::<rusqlite::Result<Vec<User>>>()?)
}

pub fn get(connection: &Connection, name: &str) -> Result<User, StoreError> {
    connection
        .query_row(&format!("{SELECT} WHERE name = ?1"), [name], read)
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("user {name}")))
}

pub struct StoredPassword {
    pub user_id: UserId,
    /// `None`: the user signs in through OIDC only.
    pub hash: Option<String>,
}

/// `None` when no user has that name.
pub fn password(connection: &Connection, name: &str) -> Result<Option<StoredPassword>, StoreError> {
    Ok(connection
        .query_row(
            "SELECT id, password_hash FROM user WHERE name = ?1",
            [name],
            |row| {
                Ok(StoredPassword {
                    user_id: UserId::new(row.get(0)?),
                    hash: row.get(1)?,
                })
            },
        )
        .optional()?)
}

pub fn by_oidc_subject(
    connection: &Connection,
    subject: &str,
) -> Result<Option<UserId>, StoreError> {
    Ok(connection
        .query_row(
            "SELECT id FROM user WHERE oidc_subject = ?1",
            [subject],
            |row| Ok(UserId::new(row.get(0)?)),
        )
        .optional()?)
}

/// Its sessions and API tokens go with it.
pub fn remove(connection: &Connection, name: &str) -> Result<User, StoreError> {
    let user = get(connection, name)?;
    connection.execute("DELETE FROM user WHERE id = ?1", [user.id.get()])?;
    Ok(user)
}

pub fn any(connection: &Connection) -> Result<bool, StoreError> {
    Ok(connection.query_row("SELECT EXISTS (SELECT 1 FROM user)", [], |row| row.get(0))?)
}

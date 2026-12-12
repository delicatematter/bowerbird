//! User rows.

use std::fmt;
use std::str::FromStr;

use bowerbird_core::id::{SessionId, UserId};
use bowerbird_store::StoreError;
use rusqlite::{Connection, OptionalExtension, Row};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A user's email, trimmed and lowercased. Checked loosely: one `@` with something on
/// either side and no spaces. Nothing is ever sent to it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String")]
pub struct Email(String);

#[derive(Debug, thiserror::Error)]
#[error("{0:?} is not an email address")]
pub struct InvalidEmail(String);

impl FromStr for Email {
    type Err = InvalidEmail;

    fn from_str(text: &str) -> Result<Self, InvalidEmail> {
        let email = text.trim().to_lowercase();
        let valid = match email.split_once('@') {
            Some((local, domain)) => {
                !local.is_empty()
                    && !domain.is_empty()
                    && !domain.contains('@')
                    && !email.chars().any(char::is_whitespace)
            }
            None => false,
        };
        if valid {
            Ok(Self(email))
        } else {
            Err(InvalidEmail(text.to_owned()))
        }
    }
}

impl TryFrom<String> for Email {
    type Error = InvalidEmail;

    fn try_from(text: String) -> Result<Self, InvalidEmail> {
        text.parse()
    }
}

impl From<Email> for String {
    fn from(email: Email) -> Self {
        email.0
    }
}

impl fmt::Display for Email {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Email {
    /// Read back from the store, which only ever holds parsed emails.
    pub(crate) fn from_stored(email: String) -> Self {
        Self(email)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn local_part(&self) -> &str {
        self.0.rsplit_once('@').map_or("", |(local, _)| local)
    }

    pub fn domain(&self) -> &str {
        self.0.rsplit_once('@').map_or("", |(_, domain)| domain)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct User {
    pub id: UserId,
    pub email: Email,
    /// What the UI calls them. Unset until they choose one at their first sign-in.
    pub display_name: Option<String>,
    /// Whether the user can sign in with a password.
    pub password: bool,
    /// RFC 3339, UTC.
    pub added_at: String,
}

pub struct NewUser {
    pub email: Email,
    pub display_name: Option<String>,
    pub password_hash: Option<String>,
}

const SELECT: &str =
    "SELECT id, email, display_name, password_hash IS NOT NULL, added_at FROM user";

fn read(row: &Row<'_>) -> rusqlite::Result<User> {
    Ok(User {
        id: row.get(0)?,
        email: Email::from_stored(row.get(1)?),
        display_name: row.get(2)?,
        password: row.get(3)?,
        added_at: row.get(4)?,
    })
}

pub fn add(connection: &Connection, user: NewUser) -> Result<User, StoreError> {
    let id = UserId::generate();
    connection.execute(
        "INSERT INTO user (id, email, display_name, password_hash) VALUES (?1, ?2, ?3, ?4)",
        (
            &id,
            user.email.as_str(),
            &user.display_name,
            &user.password_hash,
        ),
    )?;
    by_id(connection, &id)
}

pub fn list(connection: &Connection) -> Result<Vec<User>, StoreError> {
    let mut statement = connection.prepare(&format!("{SELECT} ORDER BY id"))?;
    let users = statement.query_map([], read)?;
    Ok(users.collect::<rusqlite::Result<Vec<User>>>()?)
}

pub fn find(connection: &Connection, email: &Email) -> Result<Option<User>, StoreError> {
    Ok(connection
        .query_row(
            &format!("{SELECT} WHERE email = ?1"),
            [email.as_str()],
            read,
        )
        .optional()?)
}

pub fn get(connection: &Connection, email: &Email) -> Result<User, StoreError> {
    find(connection, email)?.ok_or_else(|| StoreError::NotFound(format!("user {email}")))
}

pub fn by_id(connection: &Connection, id: &UserId) -> Result<User, StoreError> {
    connection
        .query_row(&format!("{SELECT} WHERE id = ?1"), [id], read)
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("user {id}")))
}

pub struct StoredPassword {
    pub user_id: UserId,
    /// `None`: the user signs in through OIDC only.
    pub hash: Option<String>,
}

/// `None` when no user has that email.
pub fn password(
    connection: &Connection,
    email: &Email,
) -> Result<Option<StoredPassword>, StoreError> {
    Ok(connection
        .query_row(
            "SELECT id, password_hash FROM user WHERE email = ?1",
            [email.as_str()],
            |row| {
                Ok(StoredPassword {
                    user_id: row.get(0)?,
                    hash: row.get(1)?,
                })
            },
        )
        .optional()?)
}

pub fn set_display_name(
    connection: &Connection,
    id: &UserId,
    display_name: &str,
) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE user SET display_name = ?2 WHERE id = ?1",
        (id, display_name),
    )?;
    Ok(())
}

/// Also ends every Session the user has so far: a reset password signs everyone out. A
/// fresh id sorts after all of them, and before any signed in from now on.
pub fn set_password(connection: &Connection, id: &UserId, hash: &str) -> Result<(), StoreError> {
    keep_sessions_set_password(connection, id, hash)?;
    connection.execute(
        "UPDATE user SET sessions_ended_through = ?2 WHERE id = ?1",
        (id, SessionId::generate()),
    )?;
    Ok(())
}

/// For `auth.seed`, which sets the same password at every start and must not sign the
/// browser out each time.
pub fn keep_sessions_set_password(
    connection: &Connection,
    id: &UserId,
    hash: &str,
) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE user SET password_hash = ?2 WHERE id = ?1",
        (id, hash),
    )?;
    Ok(())
}

/// Its Tokens go with it, and its Sessions name a user no longer there.
pub fn remove(connection: &Connection, email: &Email) -> Result<User, StoreError> {
    let user = get(connection, email)?;
    connection.execute("DELETE FROM user WHERE id = ?1", [&user.id])?;
    Ok(user)
}

pub fn any(connection: &Connection) -> Result<bool, StoreError> {
    Ok(connection.query_row("SELECT EXISTS (SELECT 1 FROM user)", [], |row| row.get(0))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emails_are_trimmed_lowercased_and_checked_loosely() {
        let email: Email = " Ada@Example.COM ".parse().unwrap();
        assert_eq!(email.as_str(), "ada@example.com");
        assert_eq!(email.domain(), "example.com");
        for bad in [
            "",
            "ada",
            "@example.com",
            "ada@",
            "a@b@c",
            "a da@example.com",
        ] {
            assert!(bad.parse::<Email>().is_err(), "accepted {bad:?}");
        }
    }
}

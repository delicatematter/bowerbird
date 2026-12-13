//! Users: one document each, `UserRecord` in `user.body`.

use std::fmt;
use std::str::FromStr;

use bowerbird_core::date;
use bowerbird_core::id::{ProfileId, SessionId, UserId};
use bowerbird_store::want::{NewWantProfiles, UserNewWantProfile};
use bowerbird_store::{StoreError, record};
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

/// A user as the store keeps it, in `user.body`. Never served: [`User`] is.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct UserRecord {
    pub id: UserId,
    pub email: Email,
    /// Unset until they choose one at their first sign-in.
    pub display_name: Option<String>,
    /// `None`: the user signs in through OIDC only.
    pub password_hash: Option<String>,
    /// Every Session whose id sorts at or before this one is ended (a password reset). Ids
    /// sort by creation, finer than a JWT's whole-second iat.
    pub sessions_ended_through: Option<SessionId>,
    /// The Profile their last want_add named.
    pub new_want_profile_id: Option<ProfileId>,
    /// RFC 3339, UTC.
    pub added_at: String,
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

impl UserRecord {
    /// Their display name, else their email when it is unset or blank.
    pub(crate) fn name(&self) -> String {
        match self.display_name.as_deref().map(str::trim) {
            Some(name) if !name.is_empty() => name.to_owned(),
            _ => self.email.to_string(),
        }
    }
}

impl From<UserRecord> for User {
    fn from(record: UserRecord) -> Self {
        Self {
            id: record.id,
            email: record.email,
            display_name: record.display_name,
            password: record.password_hash.is_some(),
            added_at: record.added_at,
        }
    }
}

pub struct NewUser {
    pub email: Email,
    pub display_name: Option<String>,
    pub password_hash: Option<String>,
}

/// The one write of a user: `email` is copied from the body, and a second user with the
/// same email is refused by its UNIQUE.
fn write(connection: &Connection, user: &UserRecord) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO user (id, email, body) VALUES (?1, ?2, ?3)
         ON CONFLICT (id) DO UPDATE SET body = excluded.body",
        (&user.id, user.email.as_str(), record::encode(user)?),
    )?;
    Ok(())
}

fn id_and_body(row: &Row<'_>) -> rusqlite::Result<(String, String)> {
    Ok((row.get(0)?, row.get(1)?))
}

/// `sql` selects `id, body` of at most one user, keyed by `?1`.
fn read_where(
    connection: &Connection,
    sql: &'static str,
    key: &str,
) -> Result<Option<UserRecord>, StoreError> {
    connection
        .query_row(sql, [key], id_and_body)
        .optional()?
        .map(|(id, body)| record::decode("user", &id, &body))
        .transpose()
}

pub(crate) fn read(connection: &Connection, id: &UserId) -> Result<Option<UserRecord>, StoreError> {
    read_where(
        connection,
        "SELECT id, body FROM user WHERE id = ?1",
        id.as_str(),
    )
}

fn read_by_email(connection: &Connection, email: &Email) -> Result<Option<UserRecord>, StoreError> {
    read_where(
        connection,
        "SELECT id, body FROM user WHERE email = ?1",
        email.as_str(),
    )
}

/// Reads the user, lets `change` change it, and writes it whole.
fn update(
    connection: &Connection,
    id: &UserId,
    change: impl FnOnce(&mut UserRecord),
) -> Result<(), StoreError> {
    let mut user =
        read(connection, id)?.ok_or_else(|| StoreError::NotFound(format!("user {id}")))?;
    change(&mut user);
    write(connection, &user)
}

pub fn add(connection: &Connection, user: NewUser) -> Result<User, StoreError> {
    let user = UserRecord {
        id: UserId::generate(),
        email: user.email,
        display_name: user.display_name,
        password_hash: user.password_hash,
        sessions_ended_through: None,
        new_want_profile_id: None,
        added_at: date::timestamp(date::now_seconds()),
    };
    write(connection, &user)?;
    Ok(user.into())
}

pub fn list(connection: &Connection) -> Result<Vec<User>, StoreError> {
    Ok(records(connection)?.into_iter().map(User::from).collect())
}

fn records(connection: &Connection) -> Result<Vec<UserRecord>, StoreError> {
    let mut statement = connection.prepare("SELECT id, body FROM user ORDER BY id")?;
    let rows = statement
        .query_map([], id_and_body)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.iter()
        .map(|(id, body)| record::decode::<UserRecord>("user", id, body))
        .collect()
}

pub fn find(connection: &Connection, email: &Email) -> Result<Option<User>, StoreError> {
    Ok(read_by_email(connection, email)?.map(User::from))
}

pub fn get(connection: &Connection, email: &Email) -> Result<User, StoreError> {
    find(connection, email)?.ok_or_else(|| StoreError::NotFound(format!("user {email}")))
}

pub fn by_id(connection: &Connection, id: &UserId) -> Result<User, StoreError> {
    read(connection, id)?
        .map(User::from)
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
    Ok(
        read_by_email(connection, email)?.map(|user| StoredPassword {
            user_id: user.id,
            hash: user.password_hash,
        }),
    )
}

pub fn set_display_name(
    connection: &Connection,
    id: &UserId,
    display_name: &str,
) -> Result<(), StoreError> {
    update(connection, id, |user| {
        user.display_name = Some(display_name.to_owned());
    })
}

/// Also ends every Session the user has so far: a reset password signs everyone out. A
/// fresh id sorts after all of them, and before any signed in from now on.
pub fn set_password(connection: &Connection, id: &UserId, hash: &str) -> Result<(), StoreError> {
    update(connection, id, |user| {
        user.password_hash = Some(hash.to_owned());
        user.sessions_ended_through = Some(SessionId::generate());
    })
}

/// The Profile the user's last want_add named; `None` for a user no longer there.
pub fn new_want_profile(
    connection: &Connection,
    id: &UserId,
) -> Result<Option<ProfileId>, StoreError> {
    Ok(read(connection, id)?.and_then(|user| user.new_want_profile_id))
}

pub fn set_new_want_profile(
    connection: &Connection,
    id: &UserId,
    profile_id: &ProfileId,
) -> Result<(), StoreError> {
    update(connection, id, |user| {
        user.new_want_profile_id = Some(profile_id.clone());
    })
}

/// Every user by name, with the Profile their last want_add named.
pub fn new_want_profiles(connection: &Connection) -> Result<Vec<UserNewWantProfile>, StoreError> {
    Ok(records(connection)?
        .into_iter()
        .map(|user| UserNewWantProfile {
            user: user.name(),
            profile_id: user.new_want_profile_id,
        })
        .collect())
}

/// What the store crate's want_add and profile_list read and write a New Want Profile
/// through; it cannot name this crate.
pub const NEW_WANT_PROFILES: NewWantProfiles = NewWantProfiles {
    get: new_want_profile,
    set: set_new_want_profile,
    every: new_want_profiles,
};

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
    use bowerbird_store::testing;

    use super::*;
    use crate::token;

    /// store.md, "Every kind's older rows are read in their own area".
    #[tokio::test]
    async fn reads_every_auth_row() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::kept_state_all(&dir).await.unwrap();
        store
            .call(|c| {
                let users = testing::read_each(c, "user", "id", |id| {
                    let id: UserId = id.parse().unwrap();
                    read(c, &id)?;
                    by_id(c, &id)
                })?;
                assert_eq!(list(c)?.len(), users.len(), "user_list");
                new_want_profiles(c)?;
                let tokens = testing::read_each(c, "token", "id", |id| {
                    token::name(c, &id.parse().unwrap())
                })?;
                assert_eq!(token::list(c, 0)?.len(), tokens.len(), "token_list");
                Ok(())
            })
            .await
            .unwrap();
    }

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

    #[tokio::test]
    async fn the_database_refuses_a_second_user_with_the_same_email() {
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_store::Store::new(dir.path().join("test.db"), &[crate::TABLES]);
        store
            .call(|connection| {
                let ada = || NewUser {
                    email: "ada@example.com".parse().unwrap(),
                    display_name: None,
                    password_hash: None,
                };
                add(connection, ada()).unwrap();
                let error = add(connection, ada()).unwrap_err();
                assert!(
                    matches!(
                        &error,
                        StoreError::Sqlite(rusqlite::Error::SqliteFailure(failure, _))
                            if failure.code == rusqlite::ErrorCode::ConstraintViolation
                    ),
                    "{error}"
                );
                assert_eq!(list(connection).unwrap().len(), 1);
                Ok(())
            })
            .await
            .unwrap();
    }
}

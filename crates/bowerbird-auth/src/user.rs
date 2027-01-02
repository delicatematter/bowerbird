//! Users: one document each, `UserRecord` in `user.body`.

use std::fmt;
use std::str::FromStr;

use bowerbird_core::id::{ProfileId, UserId};
use bowerbird_core::store::{StoreError, event_log, record};
use bowerbird_core::{Caller, Event, LoggedEvent, date};
use rusqlite::{Connection, OptionalExtension, Row};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::credential;

/// Trimmed and lowercased. Nothing is ever sent to it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String")]
pub struct Email(String);

#[derive(Debug, thiserror::Error)]
#[error("not an email address")]
pub struct InvalidEmail;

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
            Err(InvalidEmail)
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

/// The longest display name, in characters.
pub const DISPLAY_NAME_MAX: usize = 64;

/// The shortest new password, in characters. A stored shorter one still signs in.
pub const PASSWORD_MIN: usize = 10;

/// A name nobody typed, from an email or the sign-in provider: cut, never refused.
pub(crate) fn display_name_cut(name: &str) -> String {
    name.trim().chars().take(DISPLAY_NAME_MAX).collect()
}

/// A user as the store keeps it, in `user.body`. Never served: [`User`] is.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct UserRecord {
    pub id: UserId,
    pub email: Email,
    /// Unset until they choose one at their first sign-in.
    pub display_name: Option<String>,
    /// `None`: the user signs in through the sign-in provider only.
    pub password_hash: Option<String>,
    /// The Profile their last new_want_profile_set named.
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
    #[schemars(with = "bowerbird_core::Timestamp")]
    pub added_at: String,
}

/// Their display name, else their email when it is unset or blank.
fn name(display_name: Option<&str>, email: &Email) -> String {
    match display_name.map(str::trim) {
        Some(name) if !name.is_empty() => name.to_owned(),
        _ => email.to_string(),
    }
}

impl UserRecord {
    pub(crate) fn name(&self) -> String {
        name(self.display_name.as_deref(), &self.email)
    }
}

impl User {
    pub(crate) fn name(&self) -> String {
        name(self.display_name.as_deref(), &self.email)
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
        new_want_profile_id: None,
        added_at: date::timestamp(date::now_seconds()),
    };
    write(connection, &user)?;
    connection.execute(
        "DELETE FROM removed_user WHERE email = ?1",
        [user.email.as_str()],
    )?;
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

/// Whether a person removed the user with this email and none added them again.
pub(crate) fn was_removed(connection: &Connection, email: &Email) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM removed_user WHERE email = ?1)",
        [email.as_str()],
        |row| row.get(0),
    )?)
}

pub fn get(connection: &Connection, email: &Email) -> Result<User, StoreError> {
    find(connection, email)?.ok_or_else(no_such_email)
}

/// Without the email: the refusal is logged.
fn no_such_email() -> StoreError {
    StoreError::NotFound("a user with this email".into())
}

pub fn by_id(connection: &Connection, id: &UserId) -> Result<User, StoreError> {
    read(connection, id)?
        .map(User::from)
        .ok_or_else(|| StoreError::NotFound(format!("user {id}")))
}

pub struct StoredPassword {
    pub user_id: UserId,
    /// `None`: the user signs in through the sign-in provider only.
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

/// `None`: the user signs in through OIDC only.
pub(crate) fn password_hash(
    connection: &Connection,
    id: &UserId,
) -> Result<Option<String>, StoreError> {
    Ok(read(connection, id)?.and_then(|user| user.password_hash))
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

/// Also ends every Session the user has; `user_set` revokes their Tokens. Call it inside a
/// transaction.
pub fn set_password(connection: &Connection, id: &UserId, hash: &str) -> Result<(), StoreError> {
    update(connection, id, |user| {
        user.password_hash = Some(hash.to_owned());
    })?;
    credential::end_sessions(connection, id)
}

/// The Profile the user last set or named in title_create; `None` for a user no longer there.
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

/// Whether any user's New Want Profile is `id`.
pub fn is_a_new_want_profile(connection: &Connection, id: &ProfileId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM user
                        WHERE json_extract(body, '$.new_want_profile_id') = ?1)",
        [id.as_str()],
        |row| row.get(0),
    )?)
}

/// Gives `id` to every user who never chose a New Want Profile.
pub fn set_new_want_profile_where_none(
    connection: &Connection,
    id: &ProfileId,
) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE user SET body = json_set(body, '$.new_want_profile_id', ?1)
         WHERE json_extract(body, '$.new_want_profile_id') IS NULL",
        [id.as_str()],
    )?;
    Ok(())
}

/// Every user whose New Want Profile is `from` has `to`.
pub fn rename_new_want_profile(
    connection: &Connection,
    from: &ProfileId,
    to: &ProfileId,
) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE user SET body = json_set(body, '$.new_want_profile_id', ?2)
         WHERE json_extract(body, '$.new_want_profile_id') = ?1",
        [from.as_str(), to.as_str()],
    )?;
    Ok(())
}

/// Its Sessions and Tokens go with it. Logs `user.removed`, naming `by`: once the row is
/// gone, that Event is where their name is kept. The last user stays: with none left, setup
/// lets anyone on the network take the instance. The email is kept, so the sign-in provider does not add
/// them again.
pub fn remove(
    connection: &mut Connection,
    email: &Email,
    by: &Caller,
) -> Result<(User, LoggedEvent), StoreError> {
    let transaction = connection.transaction()?;
    let user = read_by_email(&transaction, email)?.ok_or_else(no_such_email)?;
    let users: i64 = transaction.query_row("SELECT COUNT(*) FROM user", [], |row| row.get(0))?;
    if users == 1 {
        return Err(StoreError::Conflict(
            "the last user cannot be removed".into(),
        ));
    }
    transaction.execute("DELETE FROM user WHERE id = ?1", [&user.id])?;
    transaction.execute(
        "INSERT OR IGNORE INTO removed_user (email) VALUES (?1)",
        [user.email.as_str()],
    )?;
    let logged = event_log::append(
        &transaction,
        &Event::UserRemoved {
            by: by.to_string(),
            user_id: user.id.clone(),
            user_name: user.name(),
        },
    )?;
    transaction.commit()?;
    Ok((user.into(), logged))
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

    #[test]
    fn a_name_nobody_typed_is_cut_to_the_limit() {
        let long = format!("  {}  ", "é".repeat(DISPLAY_NAME_MAX + 1));
        assert_eq!(display_name_cut(&long), "é".repeat(DISPLAY_NAME_MAX));
        assert_eq!(display_name_cut(" Ada "), "Ada");
    }

    #[tokio::test]
    async fn the_database_refuses_a_second_user_with_the_same_email() {
        let dir = tempfile::tempdir().unwrap();
        let store =
            bowerbird_core::store::Store::open(dir.path().join("test.db"), &[crate::TABLES])
                .unwrap();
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

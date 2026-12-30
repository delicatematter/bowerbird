//! Names for the Callers Events record by id.

use std::collections::BTreeMap;

use bowerbird_core::id::{TokenId, UserId};
use bowerbird_core::store::StoreError;
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::Serialize;

use crate::{token, user};

/// A caller's name, and whether it is removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct CallerName {
    pub name: String,
    pub removed: bool,
}

impl CallerName {
    fn live(name: String) -> Self {
        Self {
            name,
            removed: false,
        }
    }

    fn removed(name: String) -> Self {
        Self {
            name,
            removed: true,
        }
    }
}

/// Each of `bys` that is a User or Token id, with its name: a User's display name, else
/// their email; a Token's name, `removed` once it is revoked or expired at `now`. A removed
/// User, and a Token that went with them, is named from its `user.removed` or
/// `token.added` Event. Unlisted: one whose Event retention pruned, or a User removed
/// before `user.removed` was logged. One read per distinct id, not per Event.
pub fn names<'a>(
    connection: &Connection,
    now: i64,
    bys: impl IntoIterator<Item = &'a str>,
) -> Result<BTreeMap<String, CallerName>, StoreError> {
    let mut names = BTreeMap::new();
    for by in bys {
        if names.contains_key(by) {
            continue;
        }
        let name = if let Ok(id) = by.parse::<UserId>() {
            match user::read(connection, &id)? {
                Some(user) => Some(CallerName::live(user.name())),
                None => logged(connection, "user.removed", "user_id", "user_name", by)?
                    .map(CallerName::removed),
            }
        } else if let Ok(id) = by.parse::<TokenId>() {
            match token::name(connection, &id, now)? {
                Some((name, removed)) => Some(CallerName { name, removed }),
                None => logged(connection, "token.added", "token_id", "token", by)?
                    .map(CallerName::removed),
            }
        } else {
            None
        };
        if let Some(name) = name {
            names.insert(by.to_owned(), name);
        }
    }
    Ok(names)
}

/// The `name_field` of the newest `event` whose `id_field` is `id`. Few such Events, found
/// through a name index.
fn logged(
    connection: &Connection,
    event: &str,
    id_field: &str,
    name_field: &str,
    id: &str,
) -> Result<Option<String>, StoreError> {
    Ok(connection
        .query_row(
            "SELECT json_extract(payload, '$.' || ?3) FROM event
             WHERE name = ?1 AND json_extract(payload, '$.' || ?2) = ?4
             ORDER BY seq DESC LIMIT 1",
            (event, id_field, name_field, id),
            |row| row.get(0),
        )
        .optional()?)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::store::Store;

    use bowerbird_core::Caller;

    use super::*;
    use crate::user::{self, NewUser};
    use crate::{TABLES, token};

    fn person(connection: &Connection, email: &str, display_name: Option<&str>) -> UserId {
        user::add(
            connection,
            NewUser {
                email: email.parse().unwrap(),
                display_name: display_name.map(str::to_owned),
                password_hash: None,
            },
        )
        .unwrap()
        .id
    }

    fn agents(id: &TokenId, user: &UserId, name: &str) -> token::NewToken {
        token::NewToken {
            id: id.clone(),
            user: user.clone(),
            name: name.to_owned(),
            scopes: [bowerbird_core::TokenScope::Read].into(),
            expires_at: Some(86_400),
        }
    }

    #[tokio::test]
    async fn a_user_by_display_name_or_email_and_a_token_by_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("test.db"), &[TABLES]).unwrap();
        store
            .call(|connection| {
                let ada = person(connection, "ada@example.com", Some("Ada"));
                let bob = person(connection, "bob@example.com", None);
                let blank = person(connection, "cy@example.com", Some("  "));
                let agent_id = TokenId::generate();
                token::add(connection, &agents(&agent_id, &ada, "claude"), 0).unwrap();
                let revoked_id = TokenId::generate();
                token::add(connection, &agents(&revoked_id, &ada, "old claude"), 0).unwrap();
                token::revoke(connection, &revoked_id, &Caller::User(ada.clone()), 0).unwrap();
                let bys = [
                    ada.as_str(),
                    bob.as_str(),
                    blank.as_str(),
                    agent_id.as_str(),
                    revoked_id.as_str(),
                    "user_00000000000000000",
                ];
                let listed = names(connection, 1, bys).unwrap();
                assert_eq!(
                    listed.get(ada.as_str()).map(|caller| caller.name.as_str()),
                    Some("Ada")
                );
                assert_eq!(
                    listed.get(bob.as_str()).map(|caller| caller.name.as_str()),
                    Some("bob@example.com")
                );
                assert_eq!(
                    listed
                        .get(blank.as_str())
                        .map(|caller| caller.name.as_str()),
                    Some("cy@example.com")
                );
                let named = |id: &TokenId, name: &str, removed| {
                    assert_eq!(
                        listed.get(id.as_str()),
                        Some(&CallerName {
                            name: name.to_owned(),
                            removed
                        })
                    );
                };
                named(&agent_id, "claude", false);
                named(&revoked_id, "old claude", true);
                let expired = names(connection, 86_400, [agent_id.as_str()]).unwrap();
                assert!(expired[agent_id.as_str()].removed, "expired");
                assert_eq!(listed.len(), 5, "removed ids: {listed:?}");
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_removed_user_and_their_token_keep_their_names() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("test.db"), &[TABLES]).unwrap();
        store
            .call(|connection| {
                let ada = person(connection, "ada@example.com", Some("Ada"));
                let bob = person(connection, "bob@example.com", None);
                let agent = TokenId::generate();
                token::add(connection, &agents(&agent, &bob, "claude"), 0).unwrap();
                let email = "bob@example.com".parse().unwrap();
                user::remove(connection, &email, &Caller::User(ada.clone())).unwrap();
                let listed = names(connection, 1, [bob.as_str(), agent.as_str()]).unwrap();
                let removed = |name: &str| CallerName {
                    name: name.to_owned(),
                    removed: true,
                };
                assert_eq!(listed[bob.as_str()], removed("bob@example.com"));
                assert_eq!(listed[agent.as_str()], removed("claude"));
                Ok(())
            })
            .await
            .unwrap();
    }
}

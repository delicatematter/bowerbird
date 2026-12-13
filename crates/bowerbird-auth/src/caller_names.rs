//! Names for the Callers Events record by id.

use std::collections::BTreeMap;

use bowerbird_core::id::{TokenId, UserId};
use bowerbird_store::StoreError;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

use crate::{token, user};

/// A Caller's name, and whether it is removed.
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
}

/// Each of `bys` that is a User or Token id, with its name: a User's display name, else
/// their email; a Token's name, `removed` once it is revoked or expired at `now`.
/// Unlisted: a removed User (#725), and a Token retention forgot. One read per distinct
/// id, not per Event.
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
            // #725: a removed User's name, from the Event its removal logs, goes here.
            user::read(connection, &id)?.map(|user| CallerName::live(user.name()))
        } else if let Ok(id) = by.parse::<TokenId>() {
            token::name(connection, &id, now)?.map(|(name, removed)| CallerName { name, removed })
        } else {
            None
        };
        if let Some(name) = name {
            names.insert(by.to_owned(), name);
        }
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use bowerbird_store::Store;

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
                token::add(connection, &agent_id, &ada, "claude", 0, 86_400).unwrap();
                let revoked_id = TokenId::generate();
                token::add(connection, &revoked_id, &ada, "old claude", 0, 86_400).unwrap();
                token::revoke(connection, &revoked_id, &Caller::User(ada.clone())).unwrap();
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
}

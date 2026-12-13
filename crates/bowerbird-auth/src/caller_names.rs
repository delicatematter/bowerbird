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

    fn removed(name: String) -> Self {
        Self {
            name,
            removed: true,
        }
    }
}

/// Each of `bys` that is a User or Token id, with its name: a User's display name, else
/// their email; a Token's name, which one whose record is gone keeps from its
/// `token_added` and `token_revoked` Events. A Webhook Caller (`webhook <name>`) already
/// reads as a name. Unlisted: a removed User (#725), and a Token revoked before #714
/// logged those Events. One read per distinct id, not per Event.
pub fn names<'a>(
    connection: &Connection,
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
            match token::name(connection, &id)? {
                Some(name) => Some(CallerName::live(name)),
                None => token::logged_name(connection, &id)?.map(CallerName::removed),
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

#[cfg(test)]
mod tests {
    use bowerbird_store::Store;

    use super::*;
    use crate::token::TokenClaims;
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
        let store = Store::new(dir.path().join("test.db"), &[TABLES]);
        store
            .call(|connection| {
                let ada = person(connection, "ada@example.com", Some("Ada"));
                let bob = person(connection, "bob@example.com", None);
                let blank = person(connection, "cy@example.com", Some("  "));
                let agent = TokenClaims {
                    iss: "https://bowerbird.example.com".into(),
                    aud: "https://bowerbird.example.com/mcp".into(),
                    sub: ada.clone(),
                    jti: TokenId::generate(),
                    iat: 0,
                    exp: 86_400,
                };
                token::add(connection, &agent, "claude").unwrap();
                let agent_id = agent.jti;
                let bys = [
                    ada.as_str(),
                    bob.as_str(),
                    blank.as_str(),
                    agent_id.as_str(),
                    "user_00000000000000000",
                    "webhook radarr",
                    "webhook sonarr",
                ];
                let names = names(connection, bys).unwrap();
                assert_eq!(
                    names.get(ada.as_str()).map(|caller| caller.name.as_str()),
                    Some("Ada")
                );
                assert_eq!(
                    names.get(bob.as_str()).map(|caller| caller.name.as_str()),
                    Some("bob@example.com")
                );
                assert_eq!(
                    names.get(blank.as_str()).map(|caller| caller.name.as_str()),
                    Some("cy@example.com")
                );
                assert_eq!(
                    names
                        .get(agent_id.as_str())
                        .map(|caller| caller.name.as_str()),
                    Some("claude")
                );
                assert_eq!(names.len(), 4, "removed ids and plain Callers: {names:?}");
                Ok(())
            })
            .await
            .unwrap();
    }
}

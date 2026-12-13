//! Names for the Callers Events record by id.

use std::collections::BTreeMap;

use bowerbird_core::id::{TokenId, UserId};
use bowerbird_store::StoreError;
use rusqlite::{Connection, OptionalExtension};

/// Each of `bys` that is a User or Token id, with its name: a User's display name, else
/// their email; a Token's name. Other Callers (`local`, `webhook <name>`) already
/// read as names, and a User or Token since removed has none, so neither is listed.
pub fn names<'a>(
    connection: &Connection,
    bys: impl IntoIterator<Item = &'a str>,
) -> Result<BTreeMap<String, String>, StoreError> {
    let mut names = BTreeMap::new();
    for by in bys {
        if names.contains_key(by) {
            continue;
        }
        let name = if by.starts_with(&format!("{}_", UserId::PREFIX)) {
            connection
                .query_row(
                    "SELECT coalesce(nullif(trim(display_name), ''), email) FROM user WHERE id = ?1",
                    [by],
                    |row| row.get::<_, String>(0),
                )
                .optional()?
        } else if by.starts_with(&format!("{}_", TokenId::PREFIX)) {
            connection
                .query_row("SELECT name FROM token WHERE id = ?1", [by], |row| {
                    row.get::<_, String>(0)
                })
                .optional()?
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
    use crate::{MIGRATIONS, token};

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
        let store = Store::new(dir.path().join("test.db"), &[MIGRATIONS]);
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
                    "local",
                    "webhook radarr",
                ];
                let names = names(connection, bys).unwrap();
                assert_eq!(names.get(ada.as_str()).map(String::as_str), Some("Ada"));
                assert_eq!(
                    names.get(bob.as_str()).map(String::as_str),
                    Some("bob@example.com")
                );
                assert_eq!(
                    names.get(blank.as_str()).map(String::as_str),
                    Some("cy@example.com")
                );
                assert_eq!(
                    names.get(agent_id.as_str()).map(String::as_str),
                    Some("claude")
                );
                assert_eq!(names.len(), 4, "removed ids and plain Callers: {names:?}");
                Ok(())
            })
            .await
            .unwrap();
    }
}

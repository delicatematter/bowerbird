//! Sessions and Tokens: one JWT shape, and one table row each that says whether it is
//! still valid.

use bowerbird_core::id::{SessionId, TokenId, UserId};
use bowerbird_core::store::StoreError;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

/// The claims of every Session and Token. `aud` says which: `ui` for a Session (stored as
/// `kind` `session`), `mcp` for an agent's Token and `metrics` for one that only reads
/// `/metrics` (both `kind` `token`). The ids check their
/// prefix, so a Session's `jti` never reads as a Token's. Unknown fields are refused.
/// A Session from before `by_oidc` reads as made with a password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "aud", rename_all = "snake_case", deny_unknown_fields)]
pub enum Claims {
    Ui {
        sub: UserId,
        jti: SessionId,
        /// Unix seconds after which it is refused.
        exp: i64,
        /// Made by OIDC, not a password.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        by_oidc: bool,
    },
    Mcp {
        sub: UserId,
        jti: TokenId,
        exp: i64,
    },
    Metrics {
        sub: UserId,
        jti: TokenId,
        /// None never ends: its row's is [`NEVER`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exp: Option<i64>,
    },
}

/// The `expires_at` of a Token that never ends, 9999-12-31T23:59:59Z: the column takes no NULL.
pub const NEVER: i64 = 253_402_300_799;

impl Claims {
    pub fn sub(&self) -> &UserId {
        match self {
            Self::Ui { sub, .. } | Self::Mcp { sub, .. } | Self::Metrics { sub, .. } => sub,
        }
    }

    fn jti(&self) -> &str {
        match self {
            Self::Ui { jti, .. } => jti.as_str(),
            Self::Mcp { jti, .. } | Self::Metrics { jti, .. } => jti.as_str(),
        }
    }

    pub fn exp(&self) -> i64 {
        match self {
            Self::Ui { exp, .. } | Self::Mcp { exp, .. } => *exp,
            Self::Metrics { exp, .. } => exp.unwrap_or(NEVER),
        }
    }

    /// The `credential.kind` it is stored as.
    fn kind(&self) -> &'static str {
        match self {
            Self::Ui { .. } => "session",
            Self::Mcp { .. } | Self::Metrics { .. } => "token",
        }
    }
}

/// Records a new credential, valid from `now` until its `exp`. `name` is a Token's.
pub fn add(
    connection: &Connection,
    claims: &Claims,
    name: Option<&str>,
    now: i64,
) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO credential (id, user_id, kind, name, added_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        (
            claims.jti(),
            claims.sub(),
            claims.kind(),
            name,
            now,
            claims.exp(),
        ),
    )?;
    Ok(())
}

/// Whether the row of the credential `claims` describe is there, for the same user and
/// kind, and not revoked. Expiry is the JWT's `exp`, which `SigningKey::read` checks.
pub fn valid(connection: &Connection, claims: &Claims) -> Result<bool, StoreError> {
    Ok(connection
        .query_row(
            "SELECT 1 FROM credential
             WHERE id = ?1 AND user_id = ?2 AND kind = ?3 AND NOT revoked",
            (claims.jti(), claims.sub(), claims.kind()),
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Sign-out.
pub fn end_session(connection: &Connection, id: &SessionId) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM credential WHERE id = ?1 AND kind = 'session'",
        [id],
    )?;
    Ok(())
}

/// Every Session of the user, at a password change.
pub fn end_sessions(connection: &Connection, user: &UserId) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM credential WHERE user_id = ?1 AND kind = 'session'",
        [user],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claims_refuse_a_mismatched_id_and_unknown_fields() {
        let claims = Claims::Ui {
            sub: UserId::generate(),
            jti: SessionId::generate(),
            exp: 1,
            by_oidc: false,
        };
        let mut json = serde_json::to_value(&claims).unwrap();
        assert_eq!(
            serde_json::from_value::<Claims>(json.clone()).unwrap(),
            claims
        );
        json["aud"] = "mcp".into();
        assert!(
            serde_json::from_value::<Claims>(json.clone()).is_err(),
            "a Session id as a Token"
        );
        json["aud"] = "ui".into();
        json["iss"] = "x".into();
        assert!(
            serde_json::from_value::<Claims>(json).is_err(),
            "an unknown field"
        );
    }

    /// A Session from before it said how it was made counts as made with a password.
    #[test]
    fn a_session_that_does_not_say_how_it_was_made_reads_as_password() {
        let sub = UserId::generate();
        let jti = SessionId::generate();
        let older = serde_json::json!({"aud": "ui", "sub": sub, "jti": jti, "exp": 1});
        let read: Claims = serde_json::from_value(older.clone()).unwrap();
        assert!(
            matches!(read, Claims::Ui { by_oidc: false, .. }),
            "{read:?}"
        );
        let mut oidc = older;
        oidc["by_oidc"] = true.into();
        let read: Claims = serde_json::from_value(oidc).unwrap();
        assert!(matches!(read, Claims::Ui { by_oidc: true, .. }), "{read:?}");
    }
}

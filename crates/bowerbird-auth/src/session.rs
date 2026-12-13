//! A Session is a JWT, HS256 under the signing key, which also signs Tokens; the store keeps
//! only what ends a Session early.

use std::fmt;

use bowerbird_core::id::{SessionId, UserId};
use bowerbird_secrets::{Plaintext, SecretName, Secrets, SecretsError};
use bowerbird_store::StoreError;
use hmac::{Hmac, KeyInit as _, Mac as _};
use rusqlite::Connection;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::user;
use crate::value::{base64url, from_base64url, random};

/// `{"alg":"HS256","typ":"JWT"}`, the only header minted or accepted: a token never chooses
/// how it is checked.
const HEADER: &str = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9";
const KEY_BYTES: usize = 32;

/// Signs and checks Sessions and Tokens. Never logged.
pub struct SigningKey(Zeroizing<[u8; KEY_BYTES]>);

impl fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SigningKey(..)")
    }
}

#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error("Secret {SESSION_KEY} is not base64url")]
    Encoding,
    #[error("Secret {SESSION_KEY}: expected {KEY_BYTES} bytes, found {0}")]
    Size(usize),
    #[error("generating it: {0}")]
    Random(#[from] getrandom::Error),
    #[error(transparent)]
    Secrets(#[from] SecretsError),
}

/// The Secret Sessions are signed under.
pub const SESSION_KEY: &str = "session-signing-key";

#[allow(
    clippy::expect_used,
    reason = "a constant, and session_key_is_a_secret_name checks it"
)]
pub fn session_key() -> SecretName {
    SecretName::try_new(SESSION_KEY).expect("a valid Secret name")
}

impl SigningKey {
    /// Reads the key from its Secret, or makes it there at the first start. Blocks on
    /// file I/O.
    pub fn load_or_create(secrets: &Secrets) -> Result<Self, KeyError> {
        let name = session_key();
        if let Some(value) = secrets.get(&name) {
            return Self::from_secret(&value);
        }
        let made = Plaintext::new(random(KEY_BYTES)?);
        secrets.set_blocking(&name, &made)?;
        Self::from_secret(&made)
    }

    fn from_secret(value: &Plaintext) -> Result<Self, KeyError> {
        let bytes = Zeroizing::new(from_base64url(value.expose()).map_err(|_| KeyError::Encoding)?);
        let key: [u8; KEY_BYTES] = bytes
            .as_slice()
            .try_into()
            .map_err(|_| KeyError::Size(bytes.len()))?;
        Ok(Self(Zeroizing::new(key)))
    }

    #[allow(
        clippy::expect_used,
        reason = "HMAC takes a key of any length; only fixed-key MACs reject one"
    )]
    fn mac(&self, signed: &str) -> Hmac<Sha256> {
        Hmac::<Sha256>::new_from_slice(self.0.as_slice())
            .expect("HMAC accepts any key length")
            .chain_update(signed.as_bytes())
    }

    pub fn mint(&self, claims: &impl Serialize) -> Result<String, serde_json::Error> {
        let signed = format!("{HEADER}.{}", base64url(&serde_json::to_vec(claims)?));
        let signature = base64url(&self.mac(&signed).finalize().into_bytes());
        Ok(format!("{signed}.{signature}"))
    }

    /// The claims of a JWT this key signed that has not expired at `now`, if they are a `C`.
    /// Says nothing of revocation.
    pub fn read<C: DeserializeOwned + Expires>(&self, jwt: &str, now: i64) -> Option<C> {
        let rest = jwt.strip_prefix(HEADER)?.strip_prefix('.')?;
        let (payload, signature) = rest.rsplit_once('.')?;
        let signature = from_base64url(signature).ok()?;
        self.mac(&format!("{HEADER}.{payload}"))
            .verify_slice(&signature)
            .ok()?;
        let claims: C = serde_json::from_slice(&from_base64url(payload).ok()?).ok()?;
        (now < claims.exp()).then_some(claims)
    }
}

/// Unix seconds after which a JWT is refused.
pub trait Expires {
    fn exp(&self) -> i64;
}

impl Expires for SessionClaims {
    fn exp(&self) -> i64 {
        self.exp
    }
}

/// Unknown fields are refused, so a Token's claims, which add `iss` and `aud`, never read as
/// a Session's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionClaims {
    pub sub: UserId,
    pub jti: SessionId,
    /// Unix seconds.
    pub iat: i64,
    pub exp: i64,
}

impl SessionClaims {
    pub fn new(user_id: UserId, now: i64, days: u32) -> Self {
        Self {
            sub: user_id,
            jti: SessionId::generate(),
            iat: now,
            exp: now + i64::from(days) * 86_400,
        }
    }
}

/// Whether the Session was ended early: signed out, its user's password reset, or its user
/// removed.
pub fn ended(connection: &Connection, claims: &SessionClaims) -> Result<bool, StoreError> {
    let user_live = user::read(connection, &claims.sub)?.is_some_and(|user| {
        user.sessions_ended_through
            .is_none_or(|through| through.as_str() < claims.jti.as_str())
    });
    let revoked: bool = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM revoked_session WHERE id = ?1)",
        [&claims.jti],
        |row| row.get(0),
    )?;
    Ok(!user_live || revoked)
}

pub fn revoke(connection: &Connection, claims: &SessionClaims) -> Result<(), StoreError> {
    connection.execute(
        "INSERT OR IGNORE INTO revoked_session (id, expires_at) VALUES (?1, ?2)",
        (&claims.jti, claims.exp),
    )?;
    Ok(())
}

/// A revoked Session that has expired is refused by its expiry alone.
pub fn forget_expired(connection: &Connection, now: i64) -> Result<(), StoreError> {
    connection.execute("DELETE FROM revoked_session WHERE expires_at <= ?1", [now])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_is_hs256() {
        assert_eq!(
            base64url(br#"{"alg":"HS256","typ":"JWT"}"#),
            HEADER,
            "the one header"
        );
    }
}

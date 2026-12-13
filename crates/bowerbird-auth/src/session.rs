//! A Session is a JWT, HS256 under the signing key, which also signs Tokens; the store keeps
//! only what ends a Session early.

use std::fmt;
use std::io::{ErrorKind, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use bowerbird_core::confined;
use bowerbird_core::id::{SessionId, UserId};
use bowerbird_store::StoreError;
use hmac::{Hmac, KeyInit as _, Mac as _};
use rusqlite::Connection;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use crate::value::{base64url, from_base64url, random};

/// `{"alg":"HS256","typ":"JWT"}`, the only header minted or accepted: a token never chooses
/// how it is checked.
const HEADER: &str = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9";
const KEY_BYTES: usize = 32;

/// Signs and checks Sessions and Tokens. Never logged.
pub struct SigningKey([u8; KEY_BYTES]);

impl fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SigningKey(..)")
    }
}

#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error("{0}: {1}")]
    Io(String, std::io::Error),
    #[error("{0}: expected {KEY_BYTES} bytes, found {1}")]
    Size(String, usize),
    #[error("generating it: {0}")]
    Random(#[from] getrandom::Error),
}

impl SigningKey {
    /// Reads the key at `path`, or makes it there, mode 600. Written whole under a
    /// temporary name and linked into place only if `path` is free: a crash leaves no short
    /// file, and of two processes starting at once both read the one key that won.
    pub fn load_or_create(path: &Path) -> Result<Self, KeyError> {
        let named = |error| KeyError::Io(path.display().to_string(), error);
        match Self::from_file(path) {
            Err(KeyError::Io(_, error)) if error.kind() == ErrorKind::NotFound => {}
            read => return read,
        }
        let folder = match path.parent() {
            Some(folder) if !folder.as_os_str().is_empty() => folder,
            _ => Path::new("."),
        };
        let mut temporary = path.as_os_str().to_owned();
        temporary.push(format!(".{}.tmp", random(8)?));
        let temporary = PathBuf::from(temporary);
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)
            .map_err(named)?;
        let mut key = [0; KEY_BYTES];
        getrandom::fill(&mut key)?;
        let written = file
            .write_all(&key)
            .and_then(|()| file.sync_all())
            .and_then(|()| confined::link_new(folder, &temporary, path));
        // A failed remove leaves a file nothing reads.
        let _ = confined::remove_file(folder, &temporary);
        match written {
            Ok(()) => Ok(Self(key)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => Self::from_file(path),
            Err(error) => Err(named(error)),
        }
    }

    fn from_file(path: &Path) -> Result<Self, KeyError> {
        let bytes =
            std::fs::read(path).map_err(|error| KeyError::Io(path.display().to_string(), error))?;
        let found = bytes.len();
        let key = bytes
            .try_into()
            .map_err(|_| KeyError::Size(path.display().to_string(), found))?;
        Ok(Self(key))
    }

    #[allow(
        clippy::expect_used,
        reason = "HMAC takes a key of any length; only fixed-key MACs reject one"
    )]
    fn mac(&self, signed: &str) -> Hmac<Sha256> {
        Hmac::<Sha256>::new_from_slice(&self.0)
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
    let live: bool = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM user WHERE id = ?1
             AND (sessions_ended_through IS NULL OR sessions_ended_through < ?2))
         AND NOT EXISTS (SELECT 1 FROM revoked_session WHERE id = ?2)",
        (&claims.sub, &claims.jti),
        |row| row.get(0),
    )?;
    Ok(!live)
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

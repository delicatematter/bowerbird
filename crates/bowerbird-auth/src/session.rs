//! The signing key: HS256 over every Session's and Token's JWT.

use std::fmt;

use bowerbird_secrets::{Plaintext, SecretName, SecretUse, Secrets, SecretsError};
use hmac::{Hmac, KeyInit as _, Mac as _};
use serde::Serialize;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::credential::Claims;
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
pub const SESSION_KEY: &str = "auth.session_signing_key";

/// What the Secrets page names its use by.
pub const SESSION_USE: &str = "session";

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
        let read = || secrets.get(&name, SecretUse::part(SESSION_USE));
        if let Some(value) = read() {
            return Self::from_secret(&value);
        }
        secrets.set_blocking(&name, &Plaintext::new(random(KEY_BYTES)?))?;
        // Read back, so a made key shows its use as a read one does.
        let made = read().ok_or_else(|| SecretsError::NotFound(name.clone()))?;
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

    /// The claims of a JWT this key signed that has not expired at `now`. Says nothing of
    /// its row.
    pub fn read(&self, jwt: &str, now: i64) -> Option<Claims> {
        let rest = jwt.strip_prefix(HEADER)?.strip_prefix('.')?;
        let (payload, signature) = rest.rsplit_once('.')?;
        let signature = from_base64url(signature).ok()?;
        self.mac(&format!("{HEADER}.{payload}"))
            .verify_slice(&signature)
            .ok()?;
        let claims: Claims = serde_json::from_slice(&from_base64url(payload).ok()?).ok()?;
        (now < claims.exp()).then_some(claims)
    }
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

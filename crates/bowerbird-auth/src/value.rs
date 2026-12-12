use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest as _, Sha256};

/// Marks a Token's value, so a leaked one is recognisable in logs and secret scanners.
pub const TOKEN_PREFIX: &str = "bbt_";

/// The random secret behind a Session or a Token. Never logged.
#[derive(Clone, PartialEq, Eq)]
pub struct TokenValue(String);

/// What the store keeps of a [`TokenValue`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueHash(String);

impl TokenValue {
    pub fn session() -> Result<Self, getrandom::Error> {
        Ok(Self(random(32)?))
    }

    pub fn token() -> Result<Self, getrandom::Error> {
        Ok(Self(format!("{TOKEN_PREFIX}{}", random(32)?)))
    }

    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn is_token(&self) -> bool {
        self.0.starts_with(TOKEN_PREFIX)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn into_exposed(self) -> String {
        self.0
    }

    pub fn hash(&self) -> ValueHash {
        ValueHash(base64url(&Sha256::digest(self.0.as_bytes())))
    }
}

impl fmt::Debug for TokenValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TokenValue(..)")
    }
}

impl ValueHash {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// `bytes` random bytes, base64url without padding.
pub fn random(bytes: usize) -> Result<String, getrandom::Error> {
    let mut buffer = vec![0; bytes];
    getrandom::fill(&mut buffer)?;
    Ok(base64url(&buffer))
}

pub fn base64url(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Accepts padding too, which some encoders add.
pub fn from_base64url(text: &str) -> Result<Vec<u8>, base64::DecodeError> {
    URL_SAFE_NO_PAD.decode(text.trim_end_matches('='))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_distinct_and_hash_stably() {
        let a = TokenValue::token().unwrap();
        let b = TokenValue::token().unwrap();
        assert_ne!(a, b, "two values collided");
        assert!(a.is_token(), "Token values carry the prefix");
        assert!(
            !TokenValue::session().unwrap().is_token(),
            "Session values lack it"
        );
        assert_eq!(a.hash(), TokenValue::new(a.expose()).hash());
        assert_ne!(a.hash(), b.hash());
        assert_eq!(format!("{a:?}"), "TokenValue(..)");
    }
}

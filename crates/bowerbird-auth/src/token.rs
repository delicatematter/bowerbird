use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest as _, Sha256};

/// Marks an API token, so a leaked one is recognisable in logs and secret scanners.
const API_TOKEN_PREFIX: &str = "bbt_";

/// A bearer secret: a session cookie value or an API token. Never logged.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

/// What the store keeps of a [`Token`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenHash(String);

impl Token {
    pub fn session() -> Result<Self, getrandom::Error> {
        Ok(Self(random(32)?))
    }

    pub fn api_token() -> Result<Self, getrandom::Error> {
        Ok(Self(format!("{API_TOKEN_PREFIX}{}", random(32)?)))
    }

    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn is_api_token(&self) -> bool {
        self.0.starts_with(API_TOKEN_PREFIX)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn into_exposed(self) -> String {
        self.0
    }

    pub fn hash(&self) -> TokenHash {
        TokenHash(base64url(&Sha256::digest(self.0.as_bytes())))
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(..)")
    }
}

impl TokenHash {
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
    fn tokens_are_distinct_and_hash_stably() {
        let a = Token::api_token().unwrap();
        let b = Token::api_token().unwrap();
        assert_ne!(a, b, "two tokens collided");
        assert!(a.is_api_token(), "api tokens carry the prefix");
        assert!(
            !Token::session().unwrap().is_api_token(),
            "session tokens lack it"
        );
        assert_eq!(a.hash(), Token::new(a.expose()).hash());
        assert_ne!(a.hash(), b.hash());
        assert_eq!(format!("{a:?}"), "Token(..)");
    }
}

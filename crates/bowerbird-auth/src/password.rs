//! A User's password, hashed by `bowerbird_secrets::hashed`. Both calls cost tens of
//! milliseconds of CPU: run them on the blocking pool.

use std::borrow::Cow;
use std::sync::OnceLock;

use bowerbird_secrets::{Plaintext, hashed};
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer};

/// A User's password as they typed it.
#[derive(Debug, Clone)]
pub struct Password(Plaintext);

impl From<&str> for Password {
    fn from(typed: &str) -> Self {
        Self(Plaintext::exact(typed.to_owned()))
    }
}

impl<'de> Deserialize<'de> for Password {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // serde's own error would quote a password sent as a number.
        String::deserialize(deserializer)
            .map(|typed| Self(Plaintext::exact(typed)))
            .map_err(|_| D::Error::custom("a password is a string"))
    }
}

impl JsonSchema for Password {
    fn schema_name() -> Cow<'static, str> {
        "Password".into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        Plaintext::json_schema(generator)
    }
}

impl Password {
    pub(crate) fn characters(&self) -> usize {
        self.0.expose().chars().count()
    }

    pub(crate) fn hash(&self) -> Result<String, hashed::Error> {
        hashed::hash(self.0.expose())
    }

    /// `None` is an unknown user or one without a password. It still costs one hash, so a
    /// wrong name takes as long as a wrong password and names cannot be probed by timing.
    pub(crate) fn verify(&self, stored: Option<&str>) -> bool {
        static DECOY: OnceLock<String> = OnceLock::new();
        let (stored, known) = match stored {
            Some(stored) => (stored, true),
            None => (
                DECOY
                    .get_or_init(|| hashed::hash("decoy").unwrap_or_default())
                    .as_str(),
                false,
            ),
        };
        let matches = hashed::verify(self.0.expose(), stored);
        known && matches
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_only_the_right_password() {
        let stored = Password::from("correct horse ").hash().unwrap();
        let verifies = |typed: &str| Password::from(typed).verify(Some(&stored));
        assert!(verifies("correct horse "), "right password");
        assert!(!verifies("correct horse"), "its last space is part of it");
        assert!(!verifies("wrong horse"), "wrong password");
        assert!(
            !Password::from("decoy").verify(None),
            "no stored hash never verifies"
        );
    }

    #[test]
    fn a_password_of_the_wrong_type_is_not_quoted() {
        let error = serde_json::from_str::<Password>("8675309123").unwrap_err();
        assert!(!error.to_string().contains("8675309"), "{error}");
    }
}

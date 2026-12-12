use std::borrow::Cow;
use std::fmt;
use std::fs;
use std::path::PathBuf;

use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Why a secret given as its value, or in any shape but a reference, is refused. The
/// value itself is never quoted back.
pub const SECRET_VALUE_REFUSED: &str = "a secret is never given as its value: put it in an environment variable or a file on the host, then name it here as {env: NAME} or {file: PATH}";

/// Where a secret lives. Settings hold only this, never the value itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SecretRef {
    /// Name of an environment variable holding the value.
    Env(String),
    /// Path of a file holding the value; trailing newlines are dropped.
    File(PathBuf),
}

impl SecretRef {
    /// Whether `value` is a reference, `{env: NAME}` or `{file: PATH}`.
    pub fn is_reference(value: &serde_json::Value) -> bool {
        Self::deserialize(value).is_ok()
    }
}

/// A secret resolved as it deserializes, in a settings section or a Config item, so a
/// missing one fails at load and names its key. Serializes as its reference and
/// debug-prints without the value.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret {
    reference: SecretRef,
    value: String,
}

impl Secret {
    pub fn expose(&self) -> &str {
        &self.value
    }

    pub fn reference(&self) -> &SecretRef {
        &self.reference
    }

    /// Blocks on file I/O.
    fn resolve(reference: SecretRef) -> Result<Self, String> {
        let value = match &reference {
            SecretRef::Env(name) => std::env::var(name)
                .map_err(|error| format!("secret environment variable {name}: {error}"))?,
            SecretRef::File(path) => fs::read_to_string(path)
                .map_err(|error| format!("secret file {}: {error}", path.display()))?
                .trim_end_matches(['\n', '\r'])
                .to_owned(),
        };
        Ok(Self { reference, value })
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Secret")
            .field("reference", &self.reference)
            .finish_non_exhaustive()
    }
}

impl Serialize for Secret {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.reference.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // serde's error would quote the input, and a mistaken plain string is the secret itself.
        let reference = SecretRef::deserialize(deserializer)
            .map_err(|_| D::Error::custom(SECRET_VALUE_REFUSED))?;
        Self::resolve(reference).map_err(D::Error::custom)
    }
}

impl JsonSchema for Secret {
    fn schema_name() -> Cow<'static, str> {
        SecretRef::schema_name()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        SecretRef::json_schema(generator)
    }
}

#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "tests set up and remove their own files"
)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn never_shows_the_value() {
        let path = std::env::temp_dir().join(format!("bowerbird-secret-{}", std::process::id()));
        fs::write(&path, "hunter2\n").unwrap();
        let secret: Secret = serde_json::from_value(json!({"file": path})).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(secret.expose(), "hunter2");
        assert_eq!(
            serde_json::to_value(&secret).unwrap(),
            json!({"file": path})
        );
        assert!(!format!("{secret:?}").contains("hunter2"), "{secret:?}");
    }

    #[test]
    fn plain_value_is_not_quoted_in_the_error() {
        let error = serde_json::from_value::<Secret>(json!("hunter2")).unwrap_err();
        assert!(!error.to_string().contains("hunter2"), "{error}");
    }

    #[test]
    fn missing_secret_fails() {
        let result: Result<Secret, _> =
            serde_json::from_value(json!({"env": "BOWERBIRD_TEST_NO_SUCH_SECRET"}));
        assert!(result.is_err(), "unset variable must not resolve");
    }
}

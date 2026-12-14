use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

/// What Config, settings and operations call a Secret by; its file is `<name>.sealed`. A
/// Config item's id charset, so a field's own key is a valid name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct SecretName(String);

impl SecretName {
    pub const MAX_LENGTH: usize = 128;
    const PATTERN: &str = "^[a-z0-9][a-z0-9._-]{0,127}$";

    pub fn try_new(raw: impl Into<String>) -> Result<Self, String> {
        let raw = raw.into();
        if bowerbird_core::id::is_file_stem(&raw, Self::MAX_LENGTH) {
            Ok(Self(raw))
        } else {
            Err(format!(
                "a Secret's name is 1 to {} lowercase letters, digits, '.', '_' or '-', starting with a letter or digit",
                Self::MAX_LENGTH
            ))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SecretName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for SecretName {
    type Err = String;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Self::try_new(raw)
    }
}

impl<'de> Deserialize<'de> for SecretName {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::try_new(raw).map_err(D::Error::custom)
    }
}

/// Config and settings find their Secret fields by this schema's name.
impl JsonSchema for SecretName {
    fn schema_name() -> Cow<'static, str> {
        "SecretName".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "pattern": Self::PATTERN,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_a_safe_file_stem() {
        for good in [
            "tracker.one.access.api_key",
            "qbittorrent.password",
            "a",
            "0-x",
        ] {
            assert!(SecretName::try_new(good).is_ok(), "{good}");
        }
        let long = "a".repeat(SecretName::MAX_LENGTH + 1);
        for bad in [
            "",
            ".hidden",
            "../x",
            "a/b",
            "Upper",
            "sp ace",
            "-x",
            long.as_str(),
        ] {
            assert!(SecretName::try_new(bad).is_err(), "{bad}");
        }
    }
}

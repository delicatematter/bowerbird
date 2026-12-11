//! Typed ids. Rows in SQLite get an `i64` id; things defined in config files are named
//! by a string the config author chose.

use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

macro_rules! row_id {
    ($($(#[$meta:meta])* $name:ident),+ $(,)?) => {$(
        $(#[$meta])*
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
            JsonSchema,
        )]
        #[serde(transparent)]
        pub struct $name(i64);

        impl $name {
            pub const fn new(raw: i64) -> Self {
                Self(raw)
            }

            pub const fn get(self) -> i64 {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0, f)
            }
        }
    )+};
}

macro_rules! config_id {
    ($($(#[$meta:meta])* $name:ident),+ $(,)?) => {$(
        $(#[$meta])*
        #[derive(
            Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
        )]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new(raw: impl Into<String>) -> Self {
                Self(raw.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<ConfigItemId> for $name {
            fn from(id: ConfigItemId) -> Self {
                Self(id.0)
            }
        }
    )+};
}

/// A Config item's id, whatever its kind: the file name without `.yaml`. Lowercase letters,
/// digits, `.`, `_`, `-`, starting with a letter or digit.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, JsonSchema)]
#[serde(transparent)]
pub struct ConfigItemId(String);

impl ConfigItemId {
    pub const MAX_LENGTH: usize = 100;

    /// Uppercase is refused so ids cannot collide on a case-insensitive filesystem.
    pub fn try_new(raw: impl Into<String>) -> Result<Self, String> {
        let raw = raw.into();
        let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
        let mut chars = raw.chars();
        let first_ok = chars.next().is_some_and(allowed);
        let rest_ok = chars.all(|c| allowed(c) || matches!(c, '.' | '_' | '-'));
        if first_ok && rest_ok && raw.len() <= Self::MAX_LENGTH {
            Ok(Self(raw))
        } else {
            Err(format!(
                "id must be 1 to {} lowercase letters, digits, '.', '_' or '-', starting with a letter or digit",
                Self::MAX_LENGTH
            ))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ConfigItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ConfigItemId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::try_new(String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

row_id! {
    WantId,
    TitleId,
    PartId,
    MediaFileId,
    ReleaseId,
    DownloadId,
    JobId,
    RefusalId,
    EventId,
    UserId,
    ApiTokenId,
}

config_id! {
    IndexerId,
    ProfileId,
    LibraryId,
    WebhookId,
    WebhookSinkId,
}

#[cfg(test)]
mod tests {
    use super::ConfigItemId;

    #[test]
    fn config_item_id_rules() {
        for good in ["films", "4k", "a.b_c-d"] {
            assert!(ConfigItemId::try_new(good).is_ok(), "{good}");
        }
        let long = "a".repeat(ConfigItemId::MAX_LENGTH + 1);
        for bad in ["", "../x", ".hidden", "-a", "Films", "a/b", long.as_str()] {
            assert!(ConfigItemId::try_new(bad).is_err(), "{bad}");
        }
        assert!(serde_json::from_str::<ConfigItemId>("\"../x\"").is_err());
    }
}

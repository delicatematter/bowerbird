use std::fmt;

use bowerbird_core::date;
use bowerbird_core::id::ConfigItemId;
use schemars::JsonSchema;
use serde::Serialize;

/// What names a secret, or what read it to use it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct SecretUse {
    /// A config kind (`tracker`, `jellyfin_sink`) or a part of Bowerbird (`session`, `tmdb`,
    /// `tvdb`, `qbittorrent`, `transmission`, `deluge`, `rtorrent`, `oidc`, `sonarr`,
    /// `radarr`). `settings` appears in `used_by` alone; no read records it as a last use.
    pub by: String,
    /// The config item.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<ConfigItemId>,
    /// The item's dotted field, or the setting's key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

impl SecretUse {
    /// A part of Bowerbird, such as `session`.
    pub fn part(by: &str) -> Self {
        Self {
            by: by.to_owned(),
            id: None,
            field: None,
        }
    }

    /// A Config item of kind `kind`.
    pub fn item(kind: &str, id: impl Into<ConfigItemId>) -> Self {
        Self {
            by: kind.to_owned(),
            id: Some(id.into()),
            field: None,
        }
    }
}

impl fmt::Display for SecretUse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.by)?;
        for part in [
            self.id.as_ref().map(ConfigItemId::as_str),
            self.field.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            write!(f, " {part}")?;
        }
        Ok(())
    }
}

/// A secret's last read for use since start: in memory alone (secrets.md).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct LastUse {
    #[serde(with = "date::stored")]
    #[schemars(with = "bowerbird_core::Timestamp")]
    pub at: i64,
    #[serde(flatten)]
    pub by: SecretUse,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_use_reads_as_what_and_where() {
        let item = SecretUse {
            by: "tracker".to_owned(),
            id: Some(ConfigItemId::try_new("alpha").unwrap()),
            field: Some("access.api_key".to_owned()),
        };
        assert_eq!(item.to_string(), "tracker alpha access.api_key");
        assert_eq!(SecretUse::part("session").to_string(), "session");
    }
}

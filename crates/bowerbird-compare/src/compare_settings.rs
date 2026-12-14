use bowerbird_core::{ValidationError, url_field};
use bowerbird_import::ImportSource;
use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The stored Sonarr and Radarr. Unlike the Import's, the key is kept, as a Secret: Shadow
/// reads them again every few minutes.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct CompareSettings {
    /// The Sonarr whose shows Shadow compares.
    pub sonarr: Connection,
    /// The Radarr whose films Shadow compares.
    pub radarr: Connection,
}

/// Both set or both empty.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Connection {
    /// Its web address, with its port.
    pub url: Option<String>,
    /// Its API key, from its Settings > General.
    pub api_key: Option<SecretName>,
}

impl Connection {
    /// Its address and key, when both are set.
    pub(crate) fn given(&self) -> Option<(&str, &SecretName)> {
        Some((self.url()?, self.api_key.as_ref()?))
    }

    fn url(&self) -> Option<&str> {
        self.url.as_deref().filter(|url| !url.trim().is_empty())
    }
}

impl CompareSettings {
    pub(crate) fn of(&self, source: ImportSource) -> &Connection {
        match source {
            ImportSource::Sonarr => &self.sonarr,
            ImportSource::Radarr => &self.radarr,
        }
    }
}

impl SettingsSection for CompareSettings {
    const KEY: &'static str = "compare";
    const RESTART: &'static [(&'static str, &'static str)] = &[
        ("sonarr.url", "Read once at start (#1305)"),
        ("sonarr.api_key", "Read once at start (#1305)"),
        ("radarr.url", "Read once at start (#1305)"),
        ("radarr.api_key", "Read once at start (#1305)"),
    ];

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        for source in [ImportSource::Sonarr, ImportSource::Radarr] {
            let connection = self.of(source);
            let url_key = format!("{}.{}.url", Self::KEY, source.as_str());
            let key_key = format!("{}.{}.api_key", Self::KEY, source.as_str());
            match (connection.url(), &connection.api_key) {
                (Some(url), Some(_)) => {
                    errors.extend(url_field::check(&url_key, url, Some(&key_key)))
                }
                (Some(_), None) => {
                    errors.push(ValidationError::new(key_key, "empty: give its API key too"))
                }
                (None, Some(_)) => {
                    errors.push(ValidationError::new(url_key, "empty: give its address too"))
                }
                (None, None) => {}
            }
        }
        errors
    }
}

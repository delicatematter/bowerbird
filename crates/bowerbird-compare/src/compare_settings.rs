use crate::import::{ApiKey, ArrAccess, ImportSource};
use bowerbird_core::{ValidationError, url_field};
use bowerbird_secrets::{SecretName, SecretUse, Secrets};
use bowerbird_settings::{Need, SettingsSection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The stored Sonarr and Radarr. Unlike the Import's, the key is kept, as a Secret: Shadow
/// reads them again every few minutes.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["sonarr", "radarr"]))]
pub struct CompareSettings {
    /// The Sonarr to compare Shadow's show picks with.
    pub sonarr: Connection,
    /// The Radarr to compare Shadow's film picks with.
    pub radarr: Connection,
}

/// Both set or both empty.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["url", "api_key"]))]
pub struct Connection {
    /// Its web address, with its port.
    #[schemars(example = "http://127.0.0.1:8989")]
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

    /// A stored connection's address and key; none for one not stored, or whose key Secret
    /// only a hand edit left unset.
    pub(crate) fn access(&self, source: ImportSource, secrets: &Secrets) -> Option<ArrAccess> {
        let (url, name) = self.of(source).given()?;
        let key = secrets.get(name, SecretUse::part(source.as_str()))?;
        Some(ArrAccess {
            url: url.to_owned(),
            api_key: ApiKey::new(key.expose().to_owned()),
        })
    }
}

const SOURCES: [ImportSource; 2] = [ImportSource::Sonarr, ImportSource::Radarr];

/// The keys of `source`'s address and API key.
fn keys(source: ImportSource) -> (String, String) {
    let at = format!("{}.{}", CompareSettings::KEY, source.as_str());
    (format!("{at}.url"), format!("{at}.api_key"))
}

impl SettingsSection for CompareSettings {
    const KEY: &'static str = "compare";

    fn validate(&self) -> Vec<ValidationError> {
        (SOURCES.into_iter())
            .filter_map(|source| {
                let (url_key, key_key) = keys(source);
                url_field::check(&url_key, self.of(source).url()?, Some(&key_key))
            })
            .collect()
    }

    fn needs(&self) -> Vec<Need> {
        (SOURCES.into_iter())
            .filter_map(|source| {
                let connection = self.of(source);
                let (url_key, key_key) = keys(source);
                match (connection.url(), &connection.api_key) {
                    (Some(_), None) => {
                        Some(Need::new(key_key, "Enter the API key for this address."))
                    }
                    (None, Some(_)) => {
                        Some(Need::new(url_key, "Enter the address for this API key."))
                    }
                    _ => None,
                }
            })
            .collect()
    }
}

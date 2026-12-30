use bowerbird_core::{ValidationError, url_field};
use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::client_paths::{self, PathMapping};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["url", "password", "category", "path_mappings"]))]
pub struct DelugeSettings {
    /// Deluge's web address, like `http://deluge:8112`.
    ///
    /// If empty, there is no download client and nothing downloads.
    #[schemars(example = "http://deluge:8112")]
    pub url: Option<String>,
    /// Deluge's Web UI password.
    pub password: Option<SecretName>,
    /// The Deluge label its downloads get.
    ///
    /// Only torrents with this label are seen or removed, so your other torrents are left alone.
    #[schemars(example = "bowerbird".to_owned())]
    pub category: String,
    /// Deluge tells Bowerbird where each download was saved. If Deluge runs in its own
    /// container, that folder can have another path there than in Bowerbird, and Bowerbird then
    /// cannot find the files. Each entry says: this path in Deluge is this path in Bowerbird.
    /// Leave it empty when both see the same paths.
    ///
    /// The first entry that matches turns Deluge's path into Bowerbird's. A path no entry
    /// matches is used as Deluge gives it.
    pub path_mappings: Vec<PathMapping>,
}

impl Default for DelugeSettings {
    fn default() -> Self {
        Self {
            url: None,
            password: None,
            category: "bowerbird".to_owned(),
            path_mappings: Vec::new(),
        }
    }
}

// No `resolve_paths`: these are Deluge's paths, not under Bowerbird's state folder.
impl SettingsSection for DelugeSettings {
    const KEY: &'static str = "deluge";

    fn validate(&self) -> Vec<ValidationError> {
        let url = (self.url.as_deref())
            .and_then(|url| url_field::check("deluge.url", url, Some("deluge.password")));
        // Deluge takes no other label.
        let taken = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-.".contains(c);
        let label = self.category.is_empty() || !self.category.chars().all(taken);
        let category = label.then(|| {
            let message = "a label of lower-case letters, digits, `.`, `_` and `-`";
            ValidationError::new("deluge.category", message)
        });
        (url.into_iter().chain(category))
            .chain(client_paths::refused("deluge", &self.path_mappings))
            .collect()
    }
}

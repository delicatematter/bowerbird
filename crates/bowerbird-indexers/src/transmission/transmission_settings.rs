use bowerbird_core::{ValidationError, url_field};
use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::client_paths::{self, PathMapping};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["url", "username", "password", "category", "path_mappings"]))]
pub struct TransmissionSettings {
    /// Transmission's web address, like `http://transmission:9091`.
    ///
    /// If empty, there is no download client and nothing downloads.
    #[schemars(example = "http://transmission:9091")]
    pub url: Option<String>,
    /// Transmission's user name.
    ///
    /// Leave it and `password` empty when Transmission asks for none.
    #[schemars(example = "admin".to_owned())]
    pub username: Option<String>,
    /// Transmission's password.
    pub password: Option<SecretName>,
    /// The Transmission label its downloads get.
    ///
    /// Only torrents with this label are seen or removed, so your other torrents are left alone.
    #[schemars(example = "bowerbird".to_owned())]
    pub category: String,
    /// Transmission tells Bowerbird where each download was saved. If Transmission runs in its
    /// own container, that folder can have another path there than in Bowerbird, and Bowerbird
    /// then cannot find the files. Each entry says: this path in Transmission is this path in
    /// Bowerbird. Leave it empty when both see the same paths.
    ///
    /// The first entry that matches turns Transmission's path into Bowerbird's. A path no entry
    /// matches is used as Transmission gives it.
    pub path_mappings: Vec<PathMapping>,
}

impl Default for TransmissionSettings {
    fn default() -> Self {
        Self {
            url: None,
            username: None,
            password: None,
            category: "bowerbird".to_owned(),
            path_mappings: Vec::new(),
        }
    }
}

// No `resolve_paths`: these are Transmission's paths, not under Bowerbird's state folder.
impl SettingsSection for TransmissionSettings {
    const KEY: &'static str = "transmission";

    fn validate(&self) -> Vec<ValidationError> {
        let url = (self.url.as_deref()).and_then(|url| {
            url_field::check("transmission.url", url, Some("transmission.password"))
        });
        // Transmission takes no other label.
        let label = self.category.trim().is_empty() || self.category.contains(',');
        let category = label
            .then(|| ValidationError::new("transmission.category", "a label with no comma in it"));
        (url.into_iter().chain(category))
            .chain(client_paths::refused("transmission", &self.path_mappings))
            .collect()
    }
}

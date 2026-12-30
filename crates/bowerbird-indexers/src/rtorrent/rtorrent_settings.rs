use bowerbird_core::{ValidationError, url_field};
use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::client_paths::{self, PathMapping};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["url", "username", "password", "category", "path_mappings"]))]
pub struct RTorrentSettings {
    /// rTorrent's web address, like `http://rtorrent:8000/RPC2`.
    ///
    /// If empty, there is no download client and nothing downloads.
    #[schemars(example = "http://rtorrent:8000/RPC2")]
    pub url: Option<String>,
    /// The user name of rTorrent's web server.
    ///
    /// Leave it and `password` empty when it asks for none.
    #[schemars(example = "admin".to_owned())]
    pub username: Option<String>,
    /// The password of rTorrent's web server.
    pub password: Option<SecretName>,
    /// The rTorrent label its downloads get.
    ///
    /// Only torrents with this label are seen or removed, so your other torrents are left alone.
    #[schemars(example = "bowerbird".to_owned())]
    pub category: String,
    /// rTorrent tells Bowerbird where each download was saved. If rTorrent runs in its own
    /// container, that folder can have another path there than in Bowerbird, and Bowerbird then
    /// cannot find the files. Each entry says: this path in rTorrent is this path in Bowerbird.
    /// Leave it empty when both see the same paths.
    ///
    /// The first entry that matches turns rTorrent's path into Bowerbird's. A path no entry
    /// matches is used as rTorrent gives it.
    pub path_mappings: Vec<PathMapping>,
}

impl Default for RTorrentSettings {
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

// No `resolve_paths`: these are rTorrent's paths, not under Bowerbird's state folder.
impl SettingsSection for RTorrentSettings {
    const KEY: &'static str = "rtorrent";

    fn validate(&self) -> Vec<ValidationError> {
        let url = (self.url.as_deref())
            .and_then(|url| url_field::check("rtorrent.url", url, Some("rtorrent.password")));
        // A torrent with no label has an empty one: with that for ours, every such torrent of
        // another owner would be.
        let category = (self.category.trim().is_empty())
            .then(|| ValidationError::new("rtorrent.category", "a label"));
        (url.into_iter().chain(category))
            .chain(client_paths::refused("rtorrent", &self.path_mappings))
            .collect()
    }
}

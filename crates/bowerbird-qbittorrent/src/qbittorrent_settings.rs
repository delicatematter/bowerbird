use std::path::{Path, PathBuf};

use bowerbird_core::{ValidationError, path_mapping, url_field};
use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct QbittorrentSettings {
    /// The address of qBittorrent's Web UI, e.g. `http://qbittorrent:8080`. If empty, Bowerbird
    /// has no download client and downloads nothing.
    pub url: Option<String>,
    /// The user name and password of qBittorrent's Web UI. Leave it empty when qBittorrent lets
    /// Bowerbird's address in without them.
    pub login: Option<QbittorrentLogin>,
    /// The qBittorrent category Bowerbird puts its downloads in. Bowerbird only sees and removes
    /// torrents in this category, so your other torrents are left alone.
    pub category: String,
    /// The folder qBittorrent saves Bowerbird's downloads in, as qBittorrent sees it. If empty,
    /// qBittorrent uses the save folder of `category`.
    pub save_path: Option<PathBuf>,
    /// Needed when qBittorrent and Bowerbird see the same folder at different paths, as when each
    /// runs in its own container. The first entry that matches turns qBittorrent's path into
    /// Bowerbird's; a path no entry matches is used as qBittorrent gives it.
    pub path_mappings: Vec<PathMapping>,
}

impl Default for QbittorrentSettings {
    fn default() -> Self {
        Self {
            url: None,
            login: None,
            category: "bowerbird".to_owned(),
            save_path: None,
            path_mappings: Vec::new(),
        }
    }
}

// No `resolve_paths`: these are qBittorrent's paths, not under Bowerbird's state folder.
impl SettingsSection for QbittorrentSettings {
    const KEY: &'static str = "qbittorrent";

    fn validate(&self) -> Vec<ValidationError> {
        (self.url.as_deref())
            .and_then(|url| {
                url_field::check("qbittorrent.url", url, Some("qbittorrent.login.password"))
            })
            .into_iter()
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QbittorrentLogin {
    /// The user name of qBittorrent's Web UI.
    pub username: String,
    /// The password of qBittorrent's Web UI.
    pub password: SecretName,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PathMapping {
    /// A path as qBittorrent reports it, e.g. `/downloads`.
    pub client: PathBuf,
    /// The same place as Bowerbird sees it, e.g. `/data/torrents`.
    pub local: PathBuf,
}

/// Unchanged when no mapping matches; the first match wins.
pub(crate) fn map_path(mappings: &[PathMapping], path: &Path) -> PathBuf {
    mappings
        .iter()
        .find_map(|mapping| path_mapping::map_prefix(&mapping.client, &mapping.local, path))
        .unwrap_or_else(|| path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_by_whole_components_and_first_match_wins() {
        let mappings = [
            PathMapping {
                client: "/downloads/films".into(),
                local: "/media/films".into(),
            },
            PathMapping {
                client: "/downloads".into(),
                local: "/data/torrents".into(),
            },
        ];
        let map = |p: &str| map_path(&mappings, Path::new(p));
        assert_eq!(
            map("/downloads/films/a.mkv"),
            Path::new("/media/films/a.mkv")
        );
        assert_eq!(
            map("/downloads/b/b.mkv"),
            Path::new("/data/torrents/b/b.mkv")
        );
        assert_eq!(map("/downloadsX/c.mkv"), Path::new("/downloadsX/c.mkv"));
    }
}

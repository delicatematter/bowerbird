use std::path::{Path, PathBuf};

use bowerbird_core::path_mapping;
use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct QbittorrentSettings {
    /// qBittorrent's Web UI address, e.g. `http://qbittorrent:8080`. Unset: no download client, so
    /// nothing is downloaded.
    pub url: Option<String>,
    /// The Web UI user name and password. Unset when qBittorrent skips authentication for
    /// Bowerbird's address.
    pub login: Option<QbittorrentLogin>,
    /// The qBittorrent category Bowerbird adds every Download under. It lists and removes only
    /// Downloads in this category.
    pub category: String,
    /// Where qBittorrent saves Bowerbird's Downloads, as qBittorrent sees the path. Unset: the
    /// category's save path.
    pub save_path: Option<PathBuf>,
    /// How qBittorrent's paths become Bowerbird's where the two see one folder at different paths;
    /// the first that matches wins. A path under none is read as qBittorrent gives it.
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
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QbittorrentLogin {
    /// The Web UI user name.
    pub username: String,
    /// The Secret holding the Web UI password.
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

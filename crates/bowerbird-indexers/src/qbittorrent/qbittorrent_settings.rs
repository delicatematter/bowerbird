use std::path::{Path, PathBuf};

use bowerbird_core::{ValidationError, path_mapping, url_field};
use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["url", "username", "password", "api_key", "category", "path_mappings"]))]
pub struct QbittorrentSettings {
    /// qBittorrent's Web UI address, like `http://qbittorrent:8080`.
    ///
    /// If empty, there is no download client and nothing downloads.
    #[schemars(example = "http://qbittorrent:8080")]
    pub url: Option<String>,
    /// qBittorrent's Web UI user name.
    ///
    /// Leave it, `password` and `api_key` empty when qBittorrent lets Bowerbird's address in without them.
    #[schemars(example = "admin".to_owned())]
    pub username: Option<String>,
    /// qBittorrent's Web UI password.
    pub password: Option<SecretName>,
    /// An API key from qBittorrent's Web UI settings.
    ///
    /// If set, `username` and `password` are not used. It needs qBittorrent 5.2 or later.
    pub api_key: Option<SecretName>,
    /// The qBittorrent category its downloads go in.
    ///
    /// Only torrents in this category are seen or removed, so your other torrents are left alone.
    #[schemars(example = "bowerbird".to_owned())]
    pub category: String,
    /// qBittorrent tells Bowerbird where each download was saved. If qBittorrent runs in its
    /// own container, that folder can have another path there than in Bowerbird, and Bowerbird
    /// then cannot find the files. Each entry says: this path in qBittorrent is this path in
    /// Bowerbird. Leave it empty when both see the same paths.
    ///
    /// The first entry that matches turns qBittorrent's path into Bowerbird's. A path no entry
    /// matches is used as qBittorrent gives it.
    pub path_mappings: Vec<PathMapping>,
}

impl Default for QbittorrentSettings {
    fn default() -> Self {
        Self {
            url: None,
            username: None,
            password: None,
            api_key: None,
            category: "bowerbird".to_owned(),
            path_mappings: Vec::new(),
        }
    }
}

/// How Bowerbird signs in, with the Secret it takes.
#[derive(Clone, Copy)]
pub(crate) enum SignInWith<'a> {
    Password {
        username: &'a str,
        password: Option<&'a SecretName>,
    },
    ApiKey(&'a SecretName),
}

impl QbittorrentSettings {
    /// The API key when there is one, else what there is of a user name and password, else nothing.
    pub(crate) fn sign_in_with(&self) -> Option<SignInWith<'_>> {
        if let Some(key) = &self.api_key {
            return Some(SignInWith::ApiKey(key));
        }
        let (username, password) = (self.username(), self.password.as_ref());
        (username.is_some() || password.is_some()).then(|| SignInWith::Password {
            username: username.unwrap_or_default(),
            password,
        })
    }

    /// The Secret it signs in with.
    pub fn sign_in_secret(&self) -> Option<&SecretName> {
        match self.sign_in_with()? {
            SignInWith::Password { password, .. } => password,
            SignInWith::ApiKey(key) => Some(key),
        }
    }

    fn username(&self) -> Option<&str> {
        self.username
            .as_deref()
            .filter(|name| !name.trim().is_empty())
    }

    /// `folder`, as Bowerbird sees it, as qBittorrent does; `None` when no path of qBittorrent's
    /// is that folder here, and when relative.
    pub fn theirs(&self, folder: &Path) -> Option<PathBuf> {
        folder.is_absolute().then_some(())?;
        unmap_path(&self.path_mappings, folder)
    }
}

// No `resolve_paths`: these are qBittorrent's paths, not under Bowerbird's state folder.
impl SettingsSection for QbittorrentSettings {
    const KEY: &'static str = "qbittorrent";

    fn validate(&self) -> Vec<ValidationError> {
        (self.url.as_deref())
            .and_then(|url| url_field::check("qbittorrent.url", url, Some("qbittorrent.password")))
            .into_iter()
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["client", "local"]))]
pub struct PathMapping {
    /// A path as qBittorrent shows it, like `/downloads`.
    #[schemars(example = "/downloads")]
    pub client: PathBuf,
    /// That path as Bowerbird sees it, like `/data/torrents`.
    #[schemars(example = "/data/downloads")]
    pub local: PathBuf,
}

/// Unchanged when no mapping matches; the first match wins.
pub(crate) fn map_path(mappings: &[PathMapping], path: &Path) -> PathBuf {
    mappings
        .iter()
        .find_map(|mapping| path_mapping::map_prefix(&mapping.client, &mapping.local, path))
        .unwrap_or_else(|| path.to_owned())
}

/// The path of qBittorrent's that [`map_path`] turns into `local`; `None` when none does.
fn unmap_path(mappings: &[PathMapping], local: &Path) -> Option<PathBuf> {
    (mappings.iter())
        .filter_map(|mapping| path_mapping::map_prefix(&mapping.local, &mapping.client, local))
        .chain([local.to_owned()])
        .find(|path| map_path(mappings, path) == local)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The address first, and the user name before the password.
    #[test]
    fn its_keys_read_in_the_order_they_are_filled_in() {
        let schema = schemars::schema_for!(QbittorrentSettings).to_value();
        let definitions = schema["$defs"].as_object().cloned().unwrap_or_default();
        let fields = bowerbird_settings::fields_of(&schema, &definitions, "", None);
        let keys = |fields: &[bowerbird_settings::Field]| -> Vec<String> {
            fields.iter().map(|field| field.key.clone()).collect()
        };
        assert_eq!(
            keys(&fields),
            [
                "url",
                "username",
                "password",
                "api_key",
                "category",
                "path_mappings"
            ]
        );
    }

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

    /// Only a path that reads back as the same folder here.
    #[test]
    fn a_folder_here_goes_to_qbittorrent_only_as_a_path_that_reads_back() {
        let mapping = |client: &str, local: &str| PathMapping {
            client: client.into(),
            local: local.into(),
        };
        let settings = QbittorrentSettings {
            path_mappings: vec![
                mapping("/downloads/films", "/media/films"),
                mapping("/downloads", "/data/torrents"),
            ],
            ..QbittorrentSettings::default()
        };
        for (here, theirs) in [
            ("/data/torrents/tv", Some("/downloads/tv")),
            ("/media/films", Some("/downloads/films")),
            ("/other", Some("/other")),
            ("/downloads/tv", None),
            ("films", None),
        ] {
            let found = settings.theirs(Path::new(here));
            assert_eq!(found.as_deref(), theirs.map(Path::new), "{here}");
        }
    }
}

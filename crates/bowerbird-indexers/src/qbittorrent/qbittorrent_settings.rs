use std::path::{Path, PathBuf};

use bowerbird_core::{ValidationError, path_mapping, url_field};
use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["url", "username", "password", "api_key", "category", "save_path", "path_mappings"]))]
pub struct QbittorrentSettings {
    /// qBittorrent's Web UI address, like `http://qbittorrent:8080`.
    ///
    /// If empty, there is no download client and nothing downloads.
    #[schemars(example = "http://qbittorrent:8080")]
    pub url: Option<String>,
    /// qBittorrent's Web UI user name.
    ///
    /// Leave it and the password empty when qBittorrent lets Bowerbird's address in without them.
    #[schemars(example = "admin".to_owned())]
    pub username: Option<String>,
    /// qBittorrent's Web UI password.
    pub password: Option<SecretName>,
    /// An API key from qBittorrent's Web UI settings.
    ///
    /// It takes the place of `username` and `password`, and needs qBittorrent 5.2 or later.
    pub api_key: Option<SecretName>,
    /// The qBittorrent category its downloads go in.
    ///
    /// Only torrents in this category are seen or removed, so your other torrents are left alone.
    #[schemars(example = "bowerbird".to_owned())]
    pub category: String,
    /// Where qBittorrent saves downloads, as qBittorrent sees it.
    ///
    /// If empty, qBittorrent uses the save folder of `category`.
    #[schemars(example = "/downloads")]
    pub save_path: Option<PathBuf>,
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
            save_path: None,
            path_mappings: Vec::new(),
        }
    }
}

/// How Bowerbird signs in, with the Secret it takes.
#[derive(Clone, Copy)]
pub(crate) enum SignInWith<'a> {
    Password {
        username: &'a str,
        password: &'a SecretName,
    },
    ApiKey(&'a SecretName),
}

impl QbittorrentSettings {
    /// `None` when qBittorrent asks for no sign-in.
    pub(crate) fn sign_in_with(&self) -> Option<SignInWith<'_>> {
        if let Some(key) = &self.api_key {
            return Some(SignInWith::ApiKey(key));
        }
        Some(SignInWith::Password {
            username: self.username()?,
            password: self.password.as_ref()?,
        })
    }

    /// The Secret it signs in with.
    pub fn sign_in_secret(&self) -> Option<&SecretName> {
        self.sign_in_with().map(|with| match with {
            SignInWith::Password { password, .. } => password,
            SignInWith::ApiKey(key) => key,
        })
    }

    fn username(&self) -> Option<&str> {
        self.username
            .as_deref()
            .filter(|name| !name.trim().is_empty())
    }

    /// Whether `save_path` is set; unset, qBittorrent picks the folder.
    pub fn names_save_path(&self) -> bool {
        (self.save_path.as_deref()).is_some_and(|path| !path.as_os_str().is_empty())
    }

    /// `save_path` as Bowerbird sees it; `None` when unset, and when relative, which would resolve against Bowerbird's
    /// working folder.
    pub fn local_save_path(&self) -> Option<PathBuf> {
        (self.save_path.as_deref())
            .filter(|path| !path.as_os_str().is_empty())
            .map(|path| map_path(&self.path_mappings, path))
            .filter(|path| path.is_absolute())
    }
}

// No `resolve_paths`: these are qBittorrent's paths, not under Bowerbird's state folder.
impl SettingsSection for QbittorrentSettings {
    const KEY: &'static str = "qbittorrent";

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors: Vec<ValidationError> = (self.url.as_deref())
            .and_then(|url| url_field::check("qbittorrent.url", url, Some("qbittorrent.password")))
            .into_iter()
            .collect();
        if self.api_key.is_some() && (self.username().is_some() || self.password.is_some()) {
            errors.push(ValidationError::new(
                "qbittorrent.api_key",
                "Enter an API key or a user name and password, not both.",
            ));
            return errors;
        }
        match (self.username(), &self.password) {
            (Some(_), None) => errors.push(ValidationError::new(
                "qbittorrent.password",
                "Enter the password for this user name.",
            )),
            (None, Some(_)) => errors.push(ValidationError::new(
                "qbittorrent.username",
                "Enter the user name for this password.",
            )),
            _ => {}
        }
        errors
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
                "save_path",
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

    /// An empty or relative save path is not one Bowerbird can compare (8.34).
    #[test]
    fn local_save_path_skips_empty_and_relative() {
        let local = |save_path: &str| {
            QbittorrentSettings {
                save_path: Some(save_path.into()),
                ..QbittorrentSettings::default()
            }
            .local_save_path()
        };
        assert_eq!(local(""), None);
        assert_eq!(local("downloads"), None);
        assert_eq!(local("/downloads"), Some(PathBuf::from("/downloads")));
    }
}

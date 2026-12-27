//! Announce to Jellyfin: the folders whose files were placed, replaced or deleted, so it
//! rescans those alone.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bowerbird_core::id::JellyfinSinkId;
use bowerbird_core::{ConfigKind, MediaPath, Reached, ValidationError, url_field};
use bowerbird_http::{HttpClient, refuses_the_key};
use bowerbird_secrets::{SecretName, Secrets};
use reqwest::Method;
use reqwest::header::AUTHORIZATION;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::events::media_server::{
    self, MAX_FOLDERS, MediaServer, SERVER_PATH_EXAMPLE, Update, map_path,
};
use crate::events::server_calls;
use crate::events::sink::{SinkError, SinkName, secret};

/// Tells a Jellyfin server what changed in the Library, defined in
/// `config/jellyfin_sinks/<id>.yaml`. A new id starts at the newest Event.
// Its keys are bare under the item until a prefix is decided.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["url", "api_key", "sync_watch_data", "path_mappings"]))]
pub struct JellyfinSink {
    /// Jellyfin's address, like `http://jellyfin:8096`.
    ///
    /// Jellyfin is told which folders changed whenever files are placed, replaced or deleted, so it
    /// rescans only those.
    #[schemars(example = "http://jellyfin:8096")]
    pub url: String,
    /// An API key from Jellyfin's Dashboard > API Keys.
    pub api_key: SecretName,
    /// Reads what was watched in Jellyfin.
    ///
    /// The `watch_sync` Schedule reads every Jellyfin user's plays; any one counts.
    #[serde(default)]
    pub sync_watch_data: bool,
    /// Bowerbird tells Jellyfin which folders changed, by Bowerbird's paths. If Jellyfin runs in
    /// its own container, it can know those folders by other paths. Each entry says: this path
    /// in Bowerbird is this path in Jellyfin. Leave it empty when both see the same paths.
    ///
    /// The first entry that matches turns Bowerbird's path into Jellyfin's. A path no entry
    /// matches is sent as Bowerbird sees it.
    #[serde(default)]
    pub path_mappings: Vec<PathMapping>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["path_in_bowerbird", "path_in_jellyfin"]))]
pub struct PathMapping {
    /// A path as Bowerbird sees it, like a Media path's.
    #[schemars(example = MediaPath::EXAMPLE)]
    pub path_in_bowerbird: PathBuf,
    /// That path as Jellyfin sees it.
    #[schemars(example = SERVER_PATH_EXAMPLE)]
    pub path_in_jellyfin: PathBuf,
}

impl JellyfinSink {
    fn mappings(&self) -> impl Iterator<Item = (&Path, &Path)> {
        (self.path_mappings.iter()).map(|one| {
            (
                one.path_in_bowerbird.as_path(),
                one.path_in_jellyfin.as_path(),
            )
        })
    }
}

impl ConfigKind for JellyfinSink {
    const KEY: &'static str = "jellyfin_sink";
    const FOLDER: &'static str = "jellyfin_sinks";
    type Id = JellyfinSinkId;

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        errors.extend(url_field::check("url", &self.url, Some("api_key")));
        errors.extend(media_server::check_mappings(
            self.mappings(),
            "path_in_jellyfin",
        ));
        errors
    }
}

pub(crate) struct Jellyfin {
    pub(crate) name: SinkName,
    sink: JellyfinSink,
    pub(crate) http: HttpClient,
    secrets: Secrets,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct MediaUpdated {
    updates: Vec<MediaUpdate>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct MediaUpdate {
    path: String,
    update_type: Update,
}

/// What `/System/Info` names itself; Emby, which shares the API, names itself otherwise.
const PRODUCT_NAME: &str = "Jellyfin Server";

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SystemInfo {
    product_name: String,
}

impl Jellyfin {
    pub(crate) fn new(
        name: SinkName,
        sink: JellyfinSink,
        http: HttpClient,
        secrets: Secrets,
    ) -> Self {
        Self {
            name,
            sink,
            http,
            secrets,
        }
    }

    /// One `GET /System/Info` with the key, for a Test; `None` while the key's Secret is unset.
    pub(crate) async fn reach(&self) -> Option<Reached> {
        // `request` fails only on an unset key.
        let request = self.request(Method::GET, "/System/Info").ok()?;
        let is_jellyfin = |info: SystemInfo| info.product_name == PRODUCT_NAME;
        Some(server_calls::reach(&self.http, request, is_jellyfin).await)
    }

    pub(crate) fn request(
        &self,
        method: Method,
        path: &str,
    ) -> Result<reqwest::RequestBuilder, SinkError> {
        let url = format!("{}{path}", self.sink.url.trim_end_matches('/'));
        let api_key = secret(&self.secrets, &self.name, &self.sink.api_key)?;
        Ok(self.http.request(method, &url).header(
            AUTHORIZATION,
            format!("MediaBrowser Token=\"{}\"", api_key.expose()),
        ))
    }

    async fn post(&self, path: &str, body: Option<Vec<u8>>) -> Result<(), SinkError> {
        let mut request = self.request(Method::POST, path)?;
        if let Some(body) = body {
            request = request
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(body);
        }
        let response = self.http.send(request).await?;
        let status = response.status();
        if refuses_the_key(status) {
            return Err(SinkError::Unauthorized);
        }
        if !status.is_success() {
            return Err(SinkError::Status(status));
        }
        Ok(())
    }
}

impl MediaServer for Jellyfin {
    /// `POST /Library/Media/Updated` with the folders, so Jellyfin rescans those alone;
    /// past `MAX_FOLDERS`, `POST /Library/Refresh`.
    async fn announce(&self, changes: &BTreeMap<PathBuf, Update>) -> Result<(), SinkError> {
        if changes.len() > MAX_FOLDERS {
            return self.post("/Library/Refresh", None).await;
        }
        let updates = changes
            .iter()
            .map(|(folder, update)| MediaUpdate {
                path: map_path(self.sink.mappings(), folder)
                    .to_string_lossy()
                    .into_owned(),
                update_type: *update,
            })
            .collect();
        let body = serde_json::to_vec(&MediaUpdated { updates })?;
        self.post("/Library/Media/Updated", Some(body)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A refused path names the example its empty field shows.
    #[test]
    fn a_refused_path_names_the_example_its_field_shows() {
        let schema = schemars::schema_for!(JellyfinSink).to_value();
        let definitions = schema["$defs"].as_object().cloned().unwrap_or_default();
        let fields = bowerbird_settings::fields_of(&schema, &definitions, "", None);
        let mapping = fields.iter().find(|f| f.key == "path_mappings").unwrap();
        let mapping = mapping.item.as_ref().unwrap();
        assert_eq!(mapping.fields.len(), 2);
        let sink: JellyfinSink = serde_json::from_value(serde_json::json!({
            "url": "http://jellyfin:8096",
            "api_key": "jellyfin",
            "path_mappings": [{"path_in_bowerbird": "films", "path_in_jellyfin": "films"}],
        }))
        .unwrap();
        let errors = sink.validate();
        for field in &mapping.fields {
            let example = field.example.as_deref().unwrap();
            let refusal = errors
                .iter()
                .find(|error| error.field == format!("path_mappings.0.{}", field.key))
                .unwrap();
            assert_eq!(refusal.message, format!("an absolute path, like {example}"));
        }
    }
}

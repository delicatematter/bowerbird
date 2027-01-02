//! Announce to Jellyfin: the folders whose files were placed, replaced or deleted, so it
//! rescans those alone.

use std::collections::BTreeMap;
use std::path::PathBuf;

use bowerbird_core::Reached;
use bowerbird_http::{HttpClient, refuses_the_key};
use bowerbird_secrets::Secrets;
use reqwest::Method;
use reqwest::header::AUTHORIZATION;
use serde::{Deserialize, Serialize};

use crate::events::jellyfin_sink_config::JellyfinSink;
use crate::events::media_server::{MAX_FOLDERS, MediaServer, Update, map_path};
use crate::events::server_calls;
use crate::events::sink::{SinkError, SinkName, secret};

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

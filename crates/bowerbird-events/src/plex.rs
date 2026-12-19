//! A Plex server: its Test and, for `watch_sync`, its watch history (#2769). Calls as in
//! Plex's server API documentation (developer.plex.tv/pms): the token in `X-Plex-Token`,
//! JSON by `Accept`; `GET /` for the Test; `GET /library/sections`, each film and show
//! section's items paged, and `GET /library/metadata/<ids>` for the shows of played
//! episodes.

use std::collections::BTreeMap;

use bowerbird_core::id::PlexServerId;
use bowerbird_core::title::imdb_id;
use bowerbird_core::{
    ConfigKind, ExternalIds, Reached, ValidationError, WatchHistory, WatchedEpisode, WatchedFilm,
    WatchedShow, url_field,
};
use bowerbird_http::{HttpClient, MAX_BODY_BYTES, read_body, refuses_the_key};
use bowerbird_secrets::{SecretName, SecretUse, Secrets};
use reqwest::header::ACCEPT;
use reqwest::{Method, RequestBuilder};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use url::form_urlencoded;

/// A Plex server Bowerbird reads, defined in `config/plex_servers/<id>.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["url", "token", "sync_watch_data"]))]
pub struct PlexServer {
    /// Plex's address, like `http://plex:32400`.
    #[schemars(example = "http://plex:32400")]
    pub url: String,
    /// An `X-Plex-Token` of the account whose plays are read.
    pub token: SecretName,
    /// Reads what was watched in Plex, for the Watched column.
    ///
    /// The `watch_sync` Schedule reads the plays of the token's account: Plex keeps watched
    /// state per account.
    #[serde(default)]
    pub sync_watch_data: bool,
}

impl ConfigKind for PlexServer {
    const KEY: &'static str = "plex_server";
    const FOLDER: &'static str = "plex_servers";
    type Id = PlexServerId;

    fn validate(&self) -> Vec<ValidationError> {
        url_field::check("url", &self.url, Some("token"))
            .into_iter()
            .collect()
    }
}

const PAGE: usize = 500;
/// The quit rule: 100,000 items is past any one section, so a server that keeps answering
/// full pages stops the pass rather than running it without end.
const MAX_PAGES: usize = 200;
/// Shows asked for in one call; keeps the address well under any server's limit.
const SHOWS_PER_CALL: usize = 100;

/// Every answer is one `MediaContainer`.
#[derive(Deserialize)]
struct Answer<T> {
    #[serde(rename = "MediaContainer")]
    container: T,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Root {
    machine_identifier: Option<String>,
}

#[derive(Deserialize)]
struct Sections {
    #[serde(rename = "Directory", default)]
    sections: Vec<Section>,
}

#[derive(Deserialize)]
struct Section {
    key: String,
    #[serde(rename = "type", default)]
    kind: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Items {
    #[serde(rename = "Metadata", default)]
    items: Vec<Item>,
    total_size: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    rating_key: String,
    #[serde(rename = "Guid", default)]
    guids: Vec<Guid>,
    grandparent_rating_key: Option<String>,
    parent_index: Option<u32>,
    index: Option<u32>,
    #[serde(default)]
    view_count: u64,
    last_viewed_at: Option<i64>,
}

#[derive(Deserialize)]
struct Guid {
    id: String,
}

impl Item {
    /// The ids its `Guid` entries carry, as `tmdb://603`; Plex's own `plex://` ones are not.
    fn ids(&self) -> ExternalIds {
        let mut ids = ExternalIds::default();
        for guid in &self.guids {
            match guid.id.split_once("://") {
                Some(("tmdb", id)) => ids.tmdb_id = id.parse().ok(),
                Some(("imdb", id)) => ids.imdb_id = imdb_id(id),
                Some(("tvdb", id)) => ids.tvdb_id = id.parse().ok(),
                _ => {}
            }
        }
        ids
    }

    /// `None` when not played; else when, if Plex knows.
    fn played(&self) -> Option<Option<i64>> {
        (self.view_count > 0).then_some(self.last_viewed_at)
    }
}

pub(crate) struct Plex {
    id: PlexServerId,
    server: PlexServer,
    http: HttpClient,
    secrets: Secrets,
}

impl Plex {
    pub(crate) fn new(
        id: PlexServerId,
        server: PlexServer,
        http: HttpClient,
        secrets: Secrets,
    ) -> Self {
        Self {
            id,
            server,
            http,
            secrets,
        }
    }

    /// `plex_server/<id>`, as an error names it.
    pub(crate) fn name(&self) -> String {
        format!("{}/{}", PlexServer::KEY, self.id)
    }

    /// One `GET /` with the token, for a Test; `None` while the token's Secret is unset.
    pub(crate) async fn reach(&self) -> Option<Reached> {
        let request = self.request("/").ok()?;
        let Ok(response) = self.http.send(request).await else {
            return Some(Reached::Down);
        };
        let status = response.status();
        if refuses_the_key(status) {
            return Some(Reached::Refused);
        }
        if !status.is_success() {
            return Some(Reached::Down);
        }
        let Ok(body) = read_body(response, MAX_BODY_BYTES).await else {
            return Some(Reached::Down);
        };
        let plex = serde_json::from_slice::<Answer<Root>>(&body).is_ok_and(|root| {
            root.container
                .machine_identifier
                .is_some_and(|id| !id.is_empty())
        });
        Some(if plex {
            Reached::Ready
        } else {
            Reached::WrongApp
        })
    }

    /// Adds the token account's played films and episodes, of every film and show section,
    /// to `into`. A failed call fails it whole.
    pub(crate) async fn watch_history(&self, into: &mut WatchHistory) -> Result<(), String> {
        let sections: Sections = self.get("/library/sections", &[]).await?;
        let mut shows: BTreeMap<String, Vec<WatchedEpisode>> = BTreeMap::new();
        for section in sections.sections {
            // Plex's item types: 1 a film, 4 an episode.
            let kind = match section.kind.as_str() {
                "movie" => "1",
                "show" => "4",
                _ => continue,
            };
            let path = format!("/library/sections/{}/all", section.key);
            let mut start = 0;
            for page in 0.. {
                if page == MAX_PAGES {
                    return Err(format!(
                        "more than {} items in section {}",
                        MAX_PAGES * PAGE,
                        section.key
                    ));
                }
                let query = [
                    ("type", kind.to_owned()),
                    ("includeGuids", "1".into()),
                    ("X-Plex-Container-Start", start.to_string()),
                    ("X-Plex-Container-Size", PAGE.to_string()),
                ];
                let items: Items = self.get(&path, &query).await?;
                let read = items.items.len();
                for item in items.items {
                    let Some(at) = item.played() else { continue };
                    match (kind, &item.grandparent_rating_key) {
                        ("1", _) => into.films.push(WatchedFilm {
                            ids: item.ids(),
                            at,
                        }),
                        (_, Some(show)) => {
                            shows.entry(show.clone()).or_default().push(WatchedEpisode {
                                tvdb_id: item.ids().tvdb_id,
                                season: item.parent_index,
                                number: item.index,
                                last_number: None,
                                at,
                            });
                        }
                        _ => {}
                    }
                }
                start += read;
                let done = (items.total_size).map_or(read < PAGE, |total| start >= total);
                if read == 0 || done {
                    break;
                }
            }
        }
        let keys: Vec<String> = shows.keys().cloned().collect();
        for keys in keys.chunks(SHOWS_PER_CALL) {
            let path = format!("/library/metadata/{}", keys.join(","));
            let found: Items = self.get(&path, &[("includeGuids", "1".into())]).await?;
            for show in found.items {
                if let Some(episodes) = shows.remove(&show.rating_key) {
                    into.shows.push(WatchedShow {
                        ids: show.ids(),
                        episodes,
                    });
                }
            }
        }
        Ok(())
    }

    /// A request with the token, asking for JSON; fails only on an unset token.
    fn request(&self, path_and_query: &str) -> Result<RequestBuilder, String> {
        let url = format!("{}{path_and_query}", self.server.url.trim_end_matches('/'));
        let use_ = SecretUse::item(PlexServer::KEY, self.id.clone());
        let token = (self.secrets.get(&self.server.token, use_))
            .ok_or_else(|| format!("Secret {} is not set", self.server.token))?;
        Ok((self.http.request(Method::GET, &url))
            .header("X-Plex-Token", token.expose())
            .header(ACCEPT, "application/json"))
    }

    async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T, String> {
        let pairs = form_urlencoded::Serializer::new(String::new())
            .extend_pairs(query)
            .finish();
        let address = match pairs {
            pairs if pairs.is_empty() => path.to_owned(),
            pairs => format!("{path}?{pairs}"),
        };
        let request = self.request(&address)?;
        let response = (self.http.send(request).await).map_err(|error| error.to_string())?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("{path} answered {status}"));
        }
        let body = (read_body(response, MAX_BODY_BYTES).await)
            .map_err(|error| format!("{path}: {error}"))?;
        let answer: Answer<T> =
            serde_json::from_slice(&body).map_err(|error| format!("{path}: {error}"))?;
        Ok(answer.container)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_items_ids_come_from_its_guids_and_plexs_own_is_skipped() {
        let item: Item = serde_json::from_value(serde_json::json!({
            "ratingKey": "1",
            "Guid": [{"id": "plex://movie/5d7768"}, {"id": "imdb://tt7100001"},
                     {"id": "tmdb://7101"}, {"id": "tvdb://8100"}],
        }))
        .unwrap();
        assert_eq!(
            item.ids(),
            ExternalIds {
                tmdb_id: Some(7101),
                imdb_id: imdb_id("tt7100001"),
                tvdb_id: Some(8100),
            }
        );
    }
}

//! A Plex server: the folders whose files changed announced to it, its Test and, for
//! `watch_sync`, its watch history. Calls as in Plex's server API documentation
//! (developer.plex.tv/pms): the token in `X-Plex-Token`, JSON by `Accept`; `GET /` for the
//! Test, and `GET /library/sections` when it has path mappings; that and `GET /library/sections/<key>/refresh?path=` to
//! announce; `GET /status/sessions/history/all` for what other accounts played, each film and
//! show section's items, both paged, and `GET /library/metadata/<ids>` for the shows of episodes.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use bowerbird_core::id::PlexServerId;
use bowerbird_core::path_mapping::map_prefix;
use bowerbird_core::title::{imdb_id, is_plain_id, number_id};
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{
    ConfigKind, ExternalIds, MediaPath, Reached, ValidationError, WatchHistory, WatchedEpisode,
    WatchedFilm, WatchedShow, url_field,
};
use bowerbird_http::HttpClient;
use bowerbird_secrets::{SecretName, Secrets};
use reqwest::header::ACCEPT;
use reqwest::{Method, RequestBuilder};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::events::media_server::{
    self, MAX_FOLDERS, MediaServer, SERVER_PATH_EXAMPLE, Update, map_path,
};
use crate::events::server_calls;
use crate::events::sink::{SinkError, SinkName, secret};
use crate::events::watch_history::{MAX_PAGES, PAGE, SHOWS_PER_CALL};

/// Tells a Plex server what changed in the library, defined in
/// `config/plex_servers/<id>.yaml`. A new id starts at the newest event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["url", "token", "sync_watch_data", "path_mappings"]))]
pub struct PlexServer {
    /// Plex's address, like `http://plex:32400`.
    ///
    /// Plex is told which folders changed whenever files are placed, replaced or deleted, so it
    /// rescans only those.
    #[schemars(example = "http://plex:32400")]
    pub url: String,
    /// The `X-Plex-Token` of the server's owner.
    ///
    /// With another account's token, `sync_watch_data` reads that account's plays alone.
    pub token: SecretName,
    /// Reads what was watched in Plex.
    ///
    /// The `watch_sync` schedule reads the plays of every account.
    #[serde(default)]
    pub sync_watch_data: bool,
    /// Bowerbird tells Plex which folders changed, by Bowerbird's paths. If Plex runs in its own
    /// container, it can know those folders by other paths. Each entry says: this path in
    /// Bowerbird is this path in Plex. Leave it empty when both see the same paths.
    ///
    /// The first entry that matches turns Bowerbird's path into Plex's. A path no entry matches
    /// is sent as Bowerbird sees it. A folder in none of Plex's libraries is not sent. While an
    /// entry's `path_in_plex` is in none of them, `plex_test` answers `wrong_path`, and a change
    /// under that entry waits until it is corrected.
    #[serde(default)]
    pub path_mappings: Vec<PlexPathMapping>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["path_in_bowerbird", "path_in_plex"]))]
pub struct PlexPathMapping {
    /// A path as Bowerbird sees it, like a media path's.
    #[schemars(example = MediaPath::EXAMPLE)]
    pub path_in_bowerbird: PathBuf,
    /// That path as Plex sees it.
    #[schemars(example = SERVER_PATH_EXAMPLE)]
    pub path_in_plex: PathBuf,
}

impl PlexPathMapping {
    /// No section is at, above or below its `path_in_plex`, so no folder it maps is ever held.
    fn misses(&self, sections: &[Section]) -> bool {
        !(sections.iter().flat_map(|section| &section.locations)).any(|at| {
            at.path.starts_with(&self.path_in_plex) || self.path_in_plex.starts_with(&at.path)
        })
    }
}

impl PlexServer {
    fn mappings(&self) -> impl Iterator<Item = (&Path, &Path)> {
        (self.path_mappings.iter())
            .map(|one| (one.path_in_bowerbird.as_path(), one.path_in_plex.as_path()))
    }

    /// The entry that turns `folder` into Plex's path: the first that matches, as `map_path`.
    fn mapping_of(&self, folder: &Path) -> Option<&PlexPathMapping> {
        (self.path_mappings.iter())
            .find(|one| map_prefix(&one.path_in_bowerbird, &one.path_in_plex, folder).is_some())
    }
}

impl ConfigKind for PlexServer {
    const KEY: &'static str = "plex_server";
    const FOLDER: &'static str = "plex_servers";
    type Id = PlexServerId;

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        errors.extend(url_field::check("url", &self.url, Some("token")));
        errors.extend(media_server::check_mappings(
            self.mappings(),
            "path_in_plex",
        ));
        errors
    }
}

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
    #[serde(rename = "Location", default)]
    locations: Vec<Location>,
    #[serde(rename = "contentChangedAt")]
    content_changed_at: Option<i64>,
}

#[derive(Deserialize)]
struct Location {
    path: PathBuf,
}

impl Section {
    fn holds(&self, folder: &Path) -> bool {
        (self.locations.iter()).any(|location| folder.starts_with(&location.path))
    }

    /// Plex answers 200 to a rescan of one folder here and scans nothing, until a scan of the
    /// whole section has found its first file.
    fn never_held(&self) -> bool {
        self.content_changed_at == Some(-1)
    }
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

/// The server's owner, by Plex's own number for that account.
const OWNER: u64 = 1;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Plays {
    #[serde(rename = "Metadata", default)]
    plays: Vec<Play>,
    total_size: Option<usize>,
}

/// One play in the server's history. `rating_key` is none once its item was deleted.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Play {
    rating_key: Option<String>,
    #[serde(rename = "accountID")]
    account_id: Option<u64>,
    viewed_at: Option<i64>,
}

/// The last play by an account other than the owner, by the item's `rating_key`.
type OthersPlays = HashMap<String, Option<i64>>;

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
                Some(("tmdb", id)) => ids.tmdb_id = id.parse().ok().and_then(number_id),
                Some(("imdb", id)) => ids.imdb_id = imdb_id(id),
                Some(("tvdb", id)) => ids.tvdb_id = id.parse().ok().and_then(number_id),
                _ => {}
            }
        }
        ids
    }

    /// Whether anyone played it, and when last, if Plex knows. Its own fields say it of the
    /// token's account.
    fn played(&self, others: &OthersPlays) -> (bool, Option<i64>) {
        let own = self.view_count > 0;
        let other = others.get(&self.rating_key);
        let at = self.last_viewed_at.filter(|_| own);
        (own || other.is_some(), at.max(other.copied().flatten()))
    }
}

pub(crate) struct Plex {
    pub(crate) name: SinkName,
    server: PlexServer,
    http: HttpClient,
    secrets: Secrets,
}

impl Plex {
    pub(crate) fn new(
        name: SinkName,
        server: PlexServer,
        http: HttpClient,
        secrets: Secrets,
    ) -> Self {
        Self {
            name,
            server,
            http,
            secrets,
        }
    }

    /// One `GET /` with the token, for a Test, then whether each path mapping points into a
    /// library; `None` while the token's Secret is unset.
    pub(crate) async fn reach(&self) -> Option<Reached> {
        let request = self.request("/").ok()?;
        let is_plex = |root: Answer<Root>| {
            (root.container.machine_identifier).is_some_and(|id| !id.is_empty())
        };
        let reached = server_calls::reach(&self.http, request, is_plex).await;
        if reached != Reached::Ready || self.server.path_mappings.is_empty() {
            return Some(reached);
        }
        Some(match self.sections().await {
            Ok(sections) if (self.server.path_mappings.iter()).any(|one| one.misses(&sections)) => {
                Reached::WrongPath
            }
            Ok(_) => Reached::Ready,
            Err(why) if why == UNAUTHORIZED => Reached::Refused,
            Err(_) => Reached::Down,
        })
    }

    /// The plays of every account but the owner's, whose items say themselves whether they are
    /// played: a play taken back stays in this history.
    async fn others_plays(&self) -> Result<OthersPlays, String> {
        let mut others = OthersPlays::new();
        let mut start = 0;
        for _ in 0..MAX_PAGES {
            let query = [
                ("sort", "viewedAt:desc".to_owned()),
                ("X-Plex-Container-Start", start.to_string()),
                ("X-Plex-Container-Size", PAGE.to_string()),
            ];
            let page: Plays = self.get("/status/sessions/history/all", &query).await?;
            let read = page.plays.len();
            for play in page.plays {
                let other = play.account_id != Some(OWNER);
                let Some(key) = (play.rating_key).filter(|key| other && is_plain_id(key)) else {
                    continue;
                };
                let last = others.entry(key).or_default();
                *last = (*last).max(play.viewed_at);
            }
            start += read;
            if read == 0 || (page.total_size).map_or(read < PAGE, |total| start >= total) {
                return Ok(others);
            }
        }
        Err(format!("more than {} plays", MAX_PAGES * PAGE))
    }

    /// Adds every film and episode of every film and show section to `into`, played when any
    /// account played it. A failed call fails it whole.
    pub(crate) async fn watch_history(&self, into: &mut WatchHistory) -> Result<(), String> {
        let others = self.others_plays().await?;
        let sections = self.sections().await?;
        let mut shows: BTreeMap<String, Vec<WatchedEpisode>> = BTreeMap::new();
        for section in sections {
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
                    let (played, at) = item.played(&others);
                    let show = item.grandparent_rating_key.as_ref();
                    match (kind, show.filter(|key| is_plain_id(key))) {
                        ("1", _) => into.films.push(WatchedFilm {
                            ids: item.ids(),
                            played,
                            at,
                        }),
                        (_, Some(show)) => {
                            shows.entry(show.clone()).or_default().push(WatchedEpisode {
                                tvdb_id: item.ids().tvdb_id,
                                season: item.parent_index,
                                number: item.index,
                                last_number: None,
                                played,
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
    fn request(&self, path_and_query: &str) -> Result<RequestBuilder, SinkError> {
        let url = format!("{}{path_and_query}", self.server.url.trim_end_matches('/'));
        let token = secret(&self.secrets, &self.name, &self.server.token)?;
        Ok((self.http.request(Method::GET, &url))
            .header("X-Plex-Token", token.expose())
            .header(ACCEPT, "application/json"))
    }

    async fn sections(&self) -> Result<Vec<Section>, String> {
        let answer: Sections = self.get("/library/sections", &[]).await?;
        let sections = answer.sections.into_iter();
        Ok(sections.filter(|one| is_plain_id(&one.key)).collect())
    }

    async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T, String> {
        let request = |address: &str| self.request(address);
        let answer: Answer<T> = server_calls::get(&self.http, path, query, request).await?;
        Ok(answer.container)
    }

    /// A `GET` whose answer says nothing but that it worked.
    async fn send(&self, path: &str, query: &[(&str, String)]) -> Result<(), String> {
        let request = |address: &str| self.request(address);
        server_calls::send(&self.http, path, query, request).await?;
        Ok(())
    }
}

impl MediaServer for Plex {
    /// A rescan of each folder, in every section it is in; past `MAX_FOLDERS`, of those
    /// sections whole. Tells nothing while a mapping of a changed folder points into no
    /// section, so the batch waits, and a save that corrects it sends from the kept cursor.
    async fn announce(&self, changes: &BTreeMap<PathBuf, Update>) -> Result<(), SinkError> {
        let folders: Vec<PathBuf> = (changes.keys())
            .map(|folder| map_path(self.server.mappings(), folder))
            .collect();
        let sections = self.sections().await.map_err(SinkError::Answer)?;
        if (changes.keys())
            .filter_map(|folder| self.server.mapping_of(folder))
            .any(|mapping| mapping.misses(&sections))
        {
            return Err(SinkError::WrongPath);
        }
        for section in sections {
            let held: Vec<&PathBuf> = (folders.iter())
                .filter(|folder| section.holds(folder))
                .collect();
            if held.is_empty() {
                continue;
            }
            let path = format!("/library/sections/{}/refresh", section.key);
            if changes.len() > MAX_FOLDERS || section.never_held() {
                (self.send(&path, &[]).await).map_err(SinkError::Answer)?;
                continue;
            }
            for folder in held {
                let query = [("path", folder.to_string_lossy().into_owned())];
                (self.send(&path, &query).await).map_err(SinkError::Answer)?;
            }
        }
        Ok(())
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

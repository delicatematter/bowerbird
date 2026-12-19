//! A Jellyfin's watch history for `watch_sync` (#2759): every user's played films and
//! episodes, paged, in one pass. Calls as in Jellyfin's API documentation
//! (api.jellyfin.org): `GET /Users`, then per user `GET /Items` played, then `GET /Items` by
//! `Ids` for the shows those episodes belong to.
// #2769: Plex's watch history is read beside this, once Plex has a connection.

use std::collections::{BTreeMap, HashMap};

use bowerbird_core::title::imdb_id;
use bowerbird_core::{ExternalIds, WatchHistory, WatchedEpisode, WatchedFilm, WatchedShow, date};
use bowerbird_http::{MAX_BODY_BYTES, read_body};
use reqwest::Method;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use url::form_urlencoded;

use crate::jellyfin_sink::Jellyfin;

const PAGE: usize = 500;
/// The quit rule: 100,000 played items is past any one person's Library, so a server that
/// keeps answering full pages stops the pass rather than running it without end.
const MAX_PAGES: usize = 200;
/// Shows asked for in one call; keeps the address well under any server's limit.
const SHOWS_PER_CALL: usize = 100;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct User {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Items {
    #[serde(default)]
    items: Vec<Item>,
    #[serde(default)]
    total_record_count: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Item {
    id: String,
    #[serde(rename = "Type", default)]
    kind: String,
    #[serde(default)]
    provider_ids: HashMap<String, Option<String>>,
    series_id: Option<String>,
    parent_index_number: Option<u32>,
    index_number: Option<u32>,
    index_number_end: Option<u32>,
    user_data: Option<UserData>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct UserData {
    #[serde(default)]
    played: bool,
    last_played_date: Option<String>,
}

impl Item {
    fn provider(&self, name: &str) -> Option<&str> {
        let (_, value) =
            (self.provider_ids.iter()).find(|(key, _)| key.eq_ignore_ascii_case(name))?;
        value
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
    }

    fn ids(&self) -> ExternalIds {
        ExternalIds {
            tmdb_id: self.provider("Tmdb").and_then(|id| id.parse().ok()),
            imdb_id: self.provider("Imdb").and_then(imdb_id),
            tvdb_id: self.provider("Tvdb").and_then(|id| id.parse().ok()),
        }
    }

    /// `None` when not played; else when, if Jellyfin knows.
    fn played(&self) -> Option<Option<i64>> {
        let data = self.user_data.as_ref().filter(|data| data.played)?;
        Some(data.last_played_date.as_deref().and_then(played_at))
    }
}

/// Jellyfin's `2024-03-01T20:31:12.1234567Z` as Unix seconds, the fraction dropped.
fn played_at(text: &str) -> Option<i64> {
    let whole = text.get(..19)?;
    text.ends_with('Z')
        .then(|| date::seconds(&format!("{whole}Z")))
        .flatten()
}

impl Jellyfin {
    /// Adds every user's played films and episodes to `into`. A failed call fails it whole.
    pub(crate) async fn watch_history(&self, into: &mut WatchHistory) -> Result<(), String> {
        let users: Vec<User> = self.get("/Users", &[]).await?;
        for user in users {
            let mut shows: BTreeMap<String, Vec<WatchedEpisode>> = BTreeMap::new();
            let mut start = 0;
            for page in 0.. {
                if page == MAX_PAGES {
                    return Err(format!(
                        "more than {} played items for one user",
                        MAX_PAGES * PAGE
                    ));
                }
                let query = [
                    ("userId", user.id.clone()),
                    ("Recursive", "true".into()),
                    ("IncludeItemTypes", "Movie,Episode".into()),
                    ("Filters", "IsPlayed".into()),
                    ("Fields", "ProviderIds".into()),
                    ("EnableImages", "false".into()),
                    ("EnableUserData", "true".into()),
                    ("StartIndex", start.to_string()),
                    ("Limit", PAGE.to_string()),
                ];
                let items: Items = self.get("/Items", &query).await?;
                let read = items.items.len();
                for item in items.items {
                    let Some(at) = item.played() else { continue };
                    match (item.kind.as_str(), &item.series_id) {
                        ("Movie", _) => into.films.push(WatchedFilm {
                            ids: item.ids(),
                            at,
                        }),
                        ("Episode", Some(series)) => {
                            shows
                                .entry(series.clone())
                                .or_default()
                                .push(WatchedEpisode {
                                    tvdb_id: item.ids().tvdb_id,
                                    season: item.parent_index_number,
                                    number: item.index_number,
                                    last_number: item.index_number_end,
                                    at,
                                });
                        }
                        _ => {}
                    }
                }
                start += read;
                if read == 0 || start >= items.total_record_count {
                    break;
                }
            }
            let series: Vec<String> = shows.keys().cloned().collect();
            for ids in series.chunks(SHOWS_PER_CALL) {
                let query = [
                    ("userId", user.id.clone()),
                    ("Ids", ids.join(",")),
                    ("Fields", "ProviderIds".into()),
                    ("EnableImages", "false".into()),
                ];
                let found: Items = self.get("/Items", &query).await?;
                for show in found.items {
                    if let Some(episodes) = shows.remove(&show.id) {
                        into.shows.push(WatchedShow {
                            ids: show.ids(),
                            episodes,
                        });
                    }
                }
            }
        }
        Ok(())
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
        let request = (self.request(Method::GET, &address)).map_err(|error| error.to_string())?;
        let response = (self.http.send(request).await).map_err(|error| error.to_string())?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("{path} answered {status}"));
        }
        let body = (read_body(response, MAX_BODY_BYTES).await)
            .map_err(|error| format!("{path}: {error}"))?;
        serde_json::from_slice(&body).map_err(|error| format!("{path}: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_play_date_reads_without_its_fraction() {
        assert_eq!(
            played_at("2024-03-01T20:31:12.1234567Z"),
            date::seconds("2024-03-01T20:31:12Z")
        );
        assert_eq!(played_at("2024-03-01"), None);
    }
}

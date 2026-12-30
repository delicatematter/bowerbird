//! A Jellyfin's watch history for `watch_sync`: every film and episode as each user has it,
//! played or not, paged, in one pass. Calls as in Jellyfin's API documentation
//! (api.jellyfin.org): `GET /Users`, then per user `GET /Items`, then `GET /Items` by
//! `Ids` for the shows those episodes belong to.

use std::collections::{BTreeMap, HashMap};

use bowerbird_core::title::is_plain_id;
use bowerbird_core::{ExternalIds, WatchHistory, WatchedEpisode, WatchedFilm, WatchedShow, date};
use reqwest::Method;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::events::jellyfin_sink::Jellyfin;
use crate::events::server_calls;

pub(crate) const PAGE: usize = 500;
/// The quit rule: 500,000 items is past any one user's library or any one section, so a
/// server that keeps answering full pages stops the pass rather than running it without end.
pub(crate) const MAX_PAGES: usize = 1000;
/// Shows asked for in one call; keeps the address well under any server's limit.
pub(crate) const SHOWS_PER_CALL: usize = 100;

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
    /// `Virtual` for an episode Jellyfin knows of and has no file of.
    location_type: Option<String>,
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
        let number = |name: &str| self.provider(name).and_then(|id| id.parse().ok());
        ExternalIds::read(number("Tmdb"), self.provider("Imdb"), number("Tvdb"))
    }

    /// Whether it was played, and when, if Jellyfin knows.
    fn played(&self) -> (bool, Option<i64>) {
        match self.user_data.as_ref().filter(|data| data.played) {
            Some(data) => (true, data.last_played_date.as_deref().and_then(played_at)),
            None => (false, None),
        }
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
    /// Adds every film and episode, as each user has it, to `into`. A failed call fails it whole.
    pub(crate) async fn watch_history(&self, into: &mut WatchHistory) -> Result<(), String> {
        let users: Vec<User> = self.get("/Users", &[]).await?;
        for user in users.into_iter().filter(|user| is_plain_id(&user.id)) {
            let mut shows: BTreeMap<String, Vec<WatchedEpisode>> = BTreeMap::new();
            let mut start = 0;
            for page in 0.. {
                if page == MAX_PAGES {
                    return Err(format!("more than {} items for one user", MAX_PAGES * PAGE));
                }
                let query = [
                    ("userId", user.id.clone()),
                    ("Recursive", "true".into()),
                    ("IncludeItemTypes", "Movie,Episode".into()),
                    ("Fields", "ProviderIds".into()),
                    ("EnableImages", "false".into()),
                    ("EnableUserData", "true".into()),
                    ("StartIndex", start.to_string()),
                    ("Limit", PAGE.to_string()),
                ];
                let items: Items = self.get("/Items", &query).await?;
                let read = items.items.len();
                for item in items.items {
                    if item.location_type.as_deref() == Some("Virtual") {
                        continue;
                    }
                    let (played, at) = item.played();
                    let series = item.series_id.as_ref().filter(|id| is_plain_id(id));
                    match (item.kind.as_str(), series) {
                        ("Movie", _) => into.films.push(WatchedFilm {
                            ids: item.ids(),
                            played,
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
                                    played,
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
        let request = |address: &str| self.request(Method::GET, address);
        server_calls::get(&self.http, path, query, request).await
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

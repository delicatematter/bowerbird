//! A Jellyfin's watch history for `watch_sync`: every user's played films and
//! episodes and what they began, and every film and show it holds, paged, in one pass. Calls as in Jellyfin's API documentation
//! (api.jellyfin.org): `GET /Users`, then per user `GET /Items` played, then `GET /Items` by
//! `Ids` for the shows those episodes belong to.

use std::collections::{BTreeMap, HashMap};

use bowerbird_core::title::imdb_id;
use bowerbird_core::{
    ExternalIds, Kind, StartedTitle, WatchHistory, WatchedEpisode, WatchedFilm, WatchedShow, date,
};
use reqwest::Method;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::events::jellyfin_sink::Jellyfin;
use crate::events::server_calls;

pub(crate) const PAGE: usize = 500;
/// The quit rule: 100,000 items is past any one user's plays or any one section, so a
/// server that keeps answering full pages stops the pass rather than running it without end.
pub(crate) const MAX_PAGES: usize = 200;
/// Shows asked for in one call; keeps the address well under any server's limit.
const SHOWS_PER_CALL: usize = 100;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct User {
    id: String,
    #[serde(default)]
    name: Option<String>,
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
        (self.user_data.as_ref()?.played).then(|| self.last_played())
    }

    fn last_played(&self) -> Option<i64> {
        (self.user_data.as_ref()?.last_played_date.as_deref()).and_then(played_at)
    }
}

/// Jellyfin's `2024-03-01T20:31:12.1234567Z` as Unix seconds, the fraction dropped.
fn played_at(text: &str) -> Option<i64> {
    let whole = text.get(..19)?;
    text.ends_with('Z')
        .then(|| date::seconds(&format!("{whole}Z")))
        .flatten()
}

/// One user's plays of a show: its played episodes, and the latest one begun and not finished.
#[derive(Default)]
struct ShowPlays {
    episodes: Vec<WatchedEpisode>,
    begun: bool,
    begun_at: Option<i64>,
}

impl Jellyfin {
    /// Adds every user's plays, and every film and show it holds, to `into`. A failed call fails
    /// it whole.
    pub(crate) async fn watch_history(&self, into: &mut WatchHistory) -> Result<(), String> {
        let users: Vec<User> = self.get("/Users", &[]).await?;
        for user in users {
            let mut shows: BTreeMap<String, ShowPlays> = BTreeMap::new();
            let plays = |filter: &str| {
                [
                    ("userId", user.id.clone()),
                    ("Recursive", "true".into()),
                    ("IncludeItemTypes", "Movie,Episode".into()),
                    ("Filters", filter.into()),
                    ("Fields", "ProviderIds".into()),
                    ("EnableImages", "false".into()),
                    ("EnableUserData", "true".into()),
                ]
            };
            for item in self.items(&plays("IsPlayed")).await? {
                let Some(at) = item.played() else { continue };
                match (item.kind.as_str(), &item.series_id) {
                    ("Movie", _) => into.films.push(WatchedFilm {
                        ids: item.ids(),
                        at,
                        user: user.name.clone(),
                    }),
                    ("Episode", Some(series)) => {
                        let show = shows.entry(series.clone()).or_default();
                        show.episodes.push(WatchedEpisode {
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
            for item in self.items(&plays("IsResumable")).await? {
                match (item.kind.as_str(), &item.series_id) {
                    ("Movie", _) => into.started.push(StartedTitle {
                        kind: Kind::Film,
                        ids: item.ids(),
                        at: item.last_played(),
                        user: user.name.clone(),
                    }),
                    ("Episode", Some(series)) => {
                        let show = shows.entry(series.clone()).or_default();
                        show.begun = true;
                        show.begun_at = show.begun_at.max(item.last_played());
                    }
                    _ => {}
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
                    let Some(plays) = shows.remove(&show.id) else {
                        continue;
                    };
                    if plays.begun {
                        into.started.push(StartedTitle {
                            kind: Kind::Show,
                            ids: show.ids(),
                            at: plays.begun_at,
                            user: user.name.clone(),
                        });
                    }
                    if !plays.episodes.is_empty() {
                        into.shows.push(WatchedShow {
                            ids: show.ids(),
                            episodes: plays.episodes,
                            user: user.name.clone(),
                        });
                    }
                }
            }
        }
        let held = [
            ("Recursive", "true".into()),
            ("IncludeItemTypes", "Movie,Series".into()),
            ("Fields", "ProviderIds".into()),
            ("EnableImages", "false".into()),
        ];
        for item in self.items(&held).await? {
            let kind = match item.kind.as_str() {
                "Movie" => Kind::Film,
                "Series" => Kind::Show,
                _ => continue,
            };
            into.present.push((kind, item.ids()));
        }
        Ok(())
    }

    /// Every item `query` finds, paged.
    async fn items(&self, query: &[(&str, String)]) -> Result<Vec<Item>, String> {
        let mut all = Vec::new();
        for _ in 0..MAX_PAGES {
            let mut query = query.to_vec();
            query.push(("StartIndex", all.len().to_string()));
            query.push(("Limit", PAGE.to_string()));
            let items: Items = self.get("/Items", &query).await?;
            let read = items.items.len();
            all.extend(items.items);
            if read == 0 || all.len() >= items.total_record_count {
                return Ok(all);
            }
        }
        Err(format!("more than {} items", MAX_PAGES * PAGE))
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

//! A tiny read-only client for Radarr's and Sonarr's v3 API: only the fields used, unknown
//! ones ignored, nothing ever written.

use std::collections::HashMap;

use bowerbird_cache::MemoryCache;
use bowerbird_core::{ErrorKind, ExternalIds, Kind, OperationError};
use bowerbird_http::{HttpClient, HttpError, RateLimitKey};
use bowerbird_settings::Secret;
use futures::StreamExt;
use reqwest::{Method, StatusCode, Url};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::monitored::{EpisodeMonitoring, Monitored, SeasonMonitoring, ShowMonitoring};
use crate::takeover_settings::TakeoverSourceSettings;
use crate::takeover_source::TakeoverSource;

/// Episode lists asked for at once: a real Sonarr answers each in tens of milliseconds.
const AT_ONCE: usize = 4;

/// One Radarr or Sonarr.
#[derive(Clone)]
pub struct Arr {
    source: TakeoverSource,
    http: HttpClient,
    url: String,
    api_key: Secret,
    /// Sonarr's episodes by series id.
    kept: MemoryCache<u64, KeptShow>,
}

/// A show's episodes, with its series as Sonarr sent it beside them.
#[derive(Clone)]
pub struct KeptShow {
    series: String,
    episodes: Vec<Episode>,
}

/// Each series' episodes, in order.
struct Episodes {
    lists: Vec<Vec<Episode>>,
    fetched: usize,
    kept: usize,
}

/// What one read of a source found, and what it cost.
pub struct Read {
    pub items: Vec<Monitored>,
    /// Calls made to the source.
    pub calls: u32,
    /// Shows whose episodes came from the last read instead of a call.
    pub kept: u32,
}

impl Arr {
    pub fn new(
        source: TakeoverSource,
        settings: TakeoverSourceSettings,
        http: HttpClient,
        kept: MemoryCache<u64, KeptShow>,
    ) -> Self {
        Self {
            source,
            http,
            url: settings.url.trim_end_matches('/').to_owned(),
            api_key: settings.api_key,
            kept,
        }
    }

    pub fn source(&self) -> TakeoverSource {
        self.source
    }

    /// Everything the source holds, monitored or not. A monitored show's episodes cost a
    /// call each, unless its series reads exactly as it did when they were kept.
    pub async fn monitored(&self) -> Result<Read, OperationError> {
        let profiles: Vec<QualityProfile> = self.get("/api/v3/qualityprofile", &[]).await?;
        let profiles: HashMap<u64, String> = profiles.into_iter().map(|p| (p.id, p.name)).collect();
        let profile = |id: u64| {
            profiles
                .get(&id)
                .cloned()
                .unwrap_or_else(|| format!("quality profile {id}"))
        };
        match self.source {
            TakeoverSource::Radarr => {
                let movies: Vec<Movie> = self.get("/api/v3/movie", &[]).await?;
                let items = movies
                    .into_iter()
                    .map(|movie| Monitored {
                        kind: Kind::Film,
                        name: movie.title,
                        year: year(movie.year),
                        ids: ExternalIds {
                            tmdb_id: movie.tmdb_id.filter(|id| *id > 0),
                            imdb_id: imdb(movie.imdb_id),
                            tvdb_id: None,
                        },
                        monitored: movie.monitored,
                        quality_profile: profile(movie.quality_profile_id),
                        show: None,
                    })
                    .collect();
                Ok(Read {
                    items,
                    calls: 2,
                    kept: 0,
                })
            }
            TakeoverSource::Sonarr => {
                let listed: Vec<Value> = self.get("/api/v3/series", &[]).await?;
                let mut series = Vec::with_capacity(listed.len());
                for value in listed {
                    let text = value.to_string();
                    let one: Series =
                        serde_json::from_value(value).map_err(|error| self.unreadable(&error))?;
                    series.push((one, text));
                }
                let episodes = self.episodes(&series).await?;
                let items = series
                    .into_iter()
                    .zip(episodes.lists)
                    .map(|((one, _), episodes)| {
                        let quality_profile = profile(one.quality_profile_id);
                        show(one, episodes, quality_profile)
                    })
                    .collect();
                Ok(Read {
                    items,
                    calls: count(2 + episodes.fetched),
                    kept: count(episodes.kept),
                })
            }
        }
    }

    /// Kept entries are not inserted again, so the cache's time counts from the first read.
    async fn episodes(&self, series: &[(Series, String)]) -> Result<Episodes, OperationError> {
        let mut found = from_cache(&self.kept, series);
        let to_fetch: Vec<usize> = (0..found.len()).filter(|&at| found[at].is_none()).collect();
        let kept = series.iter().filter(|(one, _)| one.monitored).count() - to_fetch.len();
        let ids: Vec<String> = to_fetch
            .iter()
            .map(|&at| series[at].0.id.to_string())
            .collect();
        let fetched: Vec<Result<Vec<Episode>, OperationError>> = futures::stream::iter(ids)
            .map(|id| async move { self.get("/api/v3/episode", &[("seriesId", id)]).await })
            .buffered(AT_ONCE)
            .collect()
            .await;
        for (&at, episodes) in to_fetch.iter().zip(fetched) {
            let (one, text) = &series[at];
            let episodes = episodes?;
            self.kept.insert(
                one.id,
                KeptShow {
                    series: text.clone(),
                    episodes: episodes.clone(),
                },
            );
            found[at] = Some(episodes);
        }
        Ok(Episodes {
            // Every entry is filled by now.
            lists: found.into_iter().map(Option::unwrap_or_default).collect(),
            fetched: to_fetch.len(),
            kept,
        })
    }

    fn unreadable(&self, error: &serde_json::Error) -> OperationError {
        OperationError::new(
            ErrorKind::Unavailable,
            format!(
                "{} sent an answer we cannot read: {error}",
                self.source.display_name()
            ),
        )
    }

    async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<T, OperationError> {
        let url =
            Url::parse_with_params(&format!("{}{path}", self.url), params).map_err(|error| {
                OperationError::new(
                    ErrorKind::InvalidInput,
                    format!("{} URL: {error}", self.source.display_name()),
                )
                .with_hint(format!("check takeover.{}.url", self.source.as_str()))
            })?;
        let request = self
            .http
            .request(Method::GET, url.as_str())
            .header("X-Api-Key", self.api_key.expose());
        let key = RateLimitKey::takeover(self.source.display_name());
        let response = self
            .http
            .send_limited(&key, request)
            .await
            .map_err(|error| self.error(error))?;
        let status = response.status();
        if !status.is_success() {
            return Err(self.error(HttpError::status(response.url(), status)));
        }
        let body = response.bytes().await.map_err(|error| {
            self.error(HttpError::Request {
                host: self.source.display_name().to_owned(),
                error: error.without_url(),
            })
        })?;
        serde_json::from_slice(&body).map_err(|error| self.unreadable(&error))
    }

    fn error(&self, error: HttpError) -> OperationError {
        let unauthorized = matches!(
            &error,
            HttpError::Status { status, .. }
                if *status == StatusCode::UNAUTHORIZED || *status == StatusCode::FORBIDDEN
        );
        let field = if unauthorized { "api_key" } else { "url" };
        OperationError::from(error)
            .with_hint(format!("check takeover.{}.{field}", self.source.as_str()))
    }
}

fn show(series: Series, episodes: Vec<Episode>, quality_profile: String) -> Monitored {
    let mut seasons: Vec<SeasonMonitoring> = series
        .seasons
        .iter()
        .map(|season| SeasonMonitoring {
            number: season.season_number,
            monitored: season.monitored,
            episodes: Vec::new(),
        })
        .collect();
    for episode in episodes {
        let at = match seasons
            .iter()
            .position(|s| s.number == episode.season_number)
        {
            Some(at) => at,
            None => {
                // An episode of a season the series does not list: count it, unmonitored.
                seasons.push(SeasonMonitoring {
                    number: episode.season_number,
                    monitored: false,
                    episodes: Vec::new(),
                });
                seasons.len() - 1
            }
        };
        seasons[at].episodes.push(EpisodeMonitoring {
            number: episode.episode_number,
            monitored: episode.monitored,
        });
    }
    let kind = match series.series_type.as_deref() {
        Some("anime") => Kind::Anime,
        Some("daily") => Kind::DailyShow,
        _ => Kind::Series,
    };
    // Sonarr v3 has no monitorNewItems; it monitors new seasons of a monitored show.
    let follow = series
        .monitor_new_items
        .as_deref()
        .is_none_or(|items| items == "all");
    Monitored {
        kind,
        name: series.title,
        year: year(series.year),
        ids: ExternalIds {
            tmdb_id: series.tmdb_id.filter(|id| *id > 0),
            imdb_id: imdb(series.imdb_id),
            tvdb_id: series.tvdb_id.filter(|id| *id > 0),
        },
        monitored: series.monitored,
        quality_profile,
        show: Some(ShowMonitoring { seasons, follow }),
    }
}

/// A show's episodes when the cache holds them under the same series text. Only a
/// monitored show's matter, so the rest read as empty; `None` is still to fetch.
fn from_cache(
    cache: &MemoryCache<u64, KeptShow>,
    series: &[(Series, String)],
) -> Vec<Option<Vec<Episode>>> {
    series
        .iter()
        .map(|(one, text)| {
            if !one.monitored {
                return Some(Vec::new());
            }
            cache
                .get(&one.id)
                .filter(|kept| kept.series == *text)
                .map(|kept| kept.episodes)
        })
        .collect()
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Radarr and Sonarr write 0 for an unknown year.
fn year(year: Option<u32>) -> Option<u16> {
    year.filter(|y| *y > 0).and_then(|y| u16::try_from(y).ok())
}

/// They send `""` for none.
fn imdb(id: Option<String>) -> Option<String> {
    id.filter(|id| id.starts_with("tt"))
}

#[derive(Deserialize)]
struct QualityProfile {
    id: u64,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Movie {
    title: String,
    year: Option<u32>,
    tmdb_id: Option<u64>,
    imdb_id: Option<String>,
    monitored: bool,
    quality_profile_id: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Series {
    id: u64,
    title: String,
    year: Option<u32>,
    tvdb_id: Option<u64>,
    /// Sonarr v4 only.
    tmdb_id: Option<u64>,
    imdb_id: Option<String>,
    monitored: bool,
    quality_profile_id: u64,
    series_type: Option<String>,
    monitor_new_items: Option<String>,
    #[serde(default)]
    seasons: Vec<SeriesSeason>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeriesSeason {
    season_number: u32,
    monitored: bool,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Episode {
    season_number: u32,
    episode_number: u32,
    monitored: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use bowerbird_cache::{CacheSettings, Caches};
    use std::time::Duration;

    fn series(id: u64, monitored: bool, title: &str) -> (Series, String) {
        let value = serde_json::json!({"id": id, "title": title, "monitored": monitored,
            "qualityProfileId": 1});
        (
            serde_json::from_value(value.clone()).unwrap(),
            value.to_string(),
        )
    }

    fn kept(series: &(Series, String)) -> KeptShow {
        KeptShow {
            series: series.1.clone(),
            episodes: vec![Episode {
                season_number: 1,
                episode_number: 1,
                monitored: true,
            }],
        }
    }

    #[test]
    fn kept_episodes_are_reused_only_while_the_series_reads_the_same() {
        let caches = Caches::new(CacheSettings::default());
        let cache = caches
            .memory_cache("test", Duration::from_secs(60), 10)
            .unwrap();
        let same = series(1, true, "Severance");
        cache.insert(1, kept(&same));
        cache.insert(2, kept(&series(2, true, "Andor")));
        cache.insert(3, kept(&series(3, false, "Silo")));
        let found = from_cache(
            &cache,
            &[same, series(2, true, "Andor S2"), series(3, false, "Silo")],
        );
        assert_eq!(found[0].as_ref().map(Vec::len), Some(1), "unchanged: kept");
        assert!(found[1].is_none(), "series text changed: fetch again");
        assert_eq!(
            found[2].as_ref().map(Vec::len),
            Some(0),
            "unmonitored: empty"
        );
    }

    #[test]
    fn kept_episodes_expire() {
        let caches = Caches::new(CacheSettings::default());
        let cache = caches
            .memory_cache("test", Duration::from_millis(1), 10)
            .unwrap();
        let one = series(1, true, "Severance");
        cache.insert(1, kept(&one));
        std::thread::sleep(Duration::from_millis(5));
        assert!(from_cache(&cache, &[one])[0].is_none());
    }

    #[test]
    fn a_sonarr_series_reads_with_unknown_fields_and_v3_gaps() {
        let series: Series = serde_json::from_str(
            r#"{"id": 7, "title": "Severance", "year": 2022, "tvdbId": 371980,
                "imdbId": "", "monitored": true, "qualityProfileId": 4,
                "seriesType": "standard", "path": "/tv/Severance", "added": "2024-01-01",
                "seasons": [{"seasonNumber": 0, "monitored": false},
                            {"seasonNumber": 1, "monitored": true, "statistics": {}}]}"#,
        )
        .unwrap();
        let episodes: Vec<Episode> = serde_json::from_str(
            r#"[{"seasonNumber": 1, "episodeNumber": 1, "monitored": true, "hasFile": true},
                {"seasonNumber": 1, "episodeNumber": 2, "monitored": false}]"#,
        )
        .unwrap();
        let show = show(series, episodes, "HD-1080p".into());
        assert_eq!(show.ids.tvdb_id, Some(371980));
        assert_eq!(show.ids.imdb_id, None, "an empty IMDb id is none");
        let monitoring = show.show.unwrap();
        assert!(
            monitoring.follow,
            "v3 follows a monitored show's new seasons"
        );
        assert_eq!(monitoring.seasons.len(), 2);
        assert_eq!(
            monitoring.seasons[1].episodes,
            [
                EpisodeMonitoring {
                    number: 1,
                    monitored: true
                },
                EpisodeMonitoring {
                    number: 2,
                    monitored: false
                }
            ]
        );
    }
}

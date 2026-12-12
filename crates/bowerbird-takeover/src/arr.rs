//! A tiny read-only client for Radarr's and Sonarr's v3 API: only the fields used, unknown
//! ones ignored, nothing ever written.

use std::collections::HashMap;

use bowerbird_core::{ErrorKind, ExternalIds, Kind, OperationError};
use bowerbird_http::{HttpClient, HttpError, RateLimitKey};
use bowerbird_settings::Secret;
use reqwest::{Method, StatusCode, Url};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::monitored::{EpisodeMonitoring, Monitored, SeasonMonitoring, ShowMonitoring};
use crate::takeover_settings::TakeoverSourceSettings;
use crate::takeover_source::TakeoverSource;

/// One Radarr or Sonarr.
#[derive(Clone)]
pub struct Arr {
    source: TakeoverSource,
    http: HttpClient,
    url: String,
    api_key: Secret,
}

impl Arr {
    pub fn new(source: TakeoverSource, settings: TakeoverSourceSettings, http: HttpClient) -> Self {
        Self {
            source,
            http,
            url: settings.url.trim_end_matches('/').to_owned(),
            api_key: settings.api_key,
        }
    }

    pub fn source(&self) -> TakeoverSource {
        self.source
    }

    /// Everything the source holds, monitored or not.
    pub async fn monitored(&self) -> Result<Vec<Monitored>, OperationError> {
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
                Ok(movies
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
                    .collect())
            }
            TakeoverSource::Sonarr => {
                let series: Vec<Series> = self.get("/api/v3/series", &[]).await?;
                let mut shows = Vec::with_capacity(series.len());
                for one in series {
                    // Only a monitored show's episodes matter; the rest are skipped anyway.
                    let episodes = if one.monitored {
                        self.get("/api/v3/episode", &[("seriesId", one.id.to_string())])
                            .await?
                    } else {
                        Vec::new()
                    };
                    let quality_profile = profile(one.quality_profile_id);
                    shows.push(show(one, episodes, quality_profile));
                }
                Ok(shows)
            }
        }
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
        serde_json::from_slice(&body).map_err(|error| {
            OperationError::new(
                ErrorKind::Unavailable,
                format!(
                    "{} sent an answer we cannot read: {error}",
                    self.source.display_name()
                ),
            )
        })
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Episode {
    season_number: u32,
    episode_number: u32,
    monitored: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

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

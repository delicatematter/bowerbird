//! A tiny read-only client for Radarr's and Sonarr's v3 API: only the fields used, unknown
//! ones ignored, nothing ever written.

use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::{ErrorKind, ExternalIds, Kind, OperationError, PartNumber};
use bowerbird_http::{HttpClient, HttpError, RateLimitKey};
use futures::{Stream, StreamExt};
use reqwest::{Method, StatusCode, Url};
use schemars::JsonSchema;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::import_source::ImportSource;
use crate::monitored::{
    EpisodeMonitoring, SeasonMonitoring, ShowMonitoring, SourceFile, SourceItem,
};

/// Shows read at once: a real Sonarr answers each call in tens of milliseconds.
const AT_ONCE: usize = 4;

/// Radarr's or Sonarr's API key. Held only for one call or one run: it never serializes,
/// and debug-prints without its value.
#[derive(Clone, Default, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ApiKey(String);

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(…)")
    }
}

/// Where a Radarr or Sonarr is and its key.
pub(crate) struct ArrAccess {
    pub url: String,
    pub api_key: ApiKey,
}

/// One Radarr or Sonarr.
pub struct Arr {
    source: ImportSource,
    http: HttpClient,
    url: Url,
    api_key: ApiKey,
}

/// A source's films or shows, read in two steps so a run can say how many before the
/// slow part.
pub struct Listed {
    films: Vec<Movie>,
    series: Vec<Series>,
    tags: HashMap<u64, String>,
}

impl Listed {
    pub fn len(&self) -> usize {
        self.films.len() + self.series.len()
    }
}

impl Arr {
    pub fn new(
        source: ImportSource,
        access: ArrAccess,
        http: HttpClient,
    ) -> Result<Self, OperationError> {
        let field = |why: String| {
            OperationError::new(
                ErrorKind::InvalidInput,
                format!("{}_url: {why}", source.as_str()),
            )
        };
        let url = Url::parse(access.url.trim().trim_end_matches('/'))
            .map_err(|error| field(error.to_string()))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(field("must start with http:// or https://".to_owned()));
        }
        if access.api_key.0.trim().is_empty() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("{}_api_key: empty", source.as_str()),
            ));
        }
        Ok(Self {
            source,
            http,
            url,
            api_key: access.api_key,
        })
    }

    pub fn source(&self) -> ImportSource {
        self.source
    }

    /// Every film or show, and the tag labels: three calls.
    pub async fn list(&self) -> Result<Listed, OperationError> {
        let tags: Vec<SourceTag> = self.get("/api/v3/tag", &[]).await?;
        let tags = tags.into_iter().map(|tag| (tag.id, tag.label)).collect();
        let (films, series) = match self.source {
            ImportSource::Radarr => (self.get("/api/v3/movie", &[]).await?, Vec::new()),
            ImportSource::Sonarr => (Vec::new(), self.get("/api/v3/series", &[]).await?),
        };
        Ok(Listed {
            films,
            series,
            tags,
        })
    }

    /// Each listed film or show with its files, in order: a film costs nothing more, a show
    /// two calls (its episodes and its episode files).
    pub fn items(
        &self,
        listed: Listed,
    ) -> impl Stream<Item = Result<SourceItem, OperationError>> + Send + '_ {
        let Listed {
            films,
            series,
            tags,
        } = listed;
        let tags = Arc::new(tags);
        let films: Vec<Result<SourceItem, OperationError>> = films
            .into_iter()
            .map(|movie| {
                let labels = labels(&tags, &movie.tags);
                Ok(film(movie, labels))
            })
            .collect();
        let shows = futures::stream::iter(series)
            .map(move |one| self.show(one, Arc::clone(&tags)))
            .buffered(AT_ONCE);
        futures::stream::iter(films).chain(shows)
    }

    async fn show(
        &self,
        one: Series,
        tags: Arc<HashMap<u64, String>>,
    ) -> Result<SourceItem, OperationError> {
        let labels = labels(&tags, &one.tags);
        if !one.monitored && one.statistics.episode_file_count == Some(0) {
            return Ok(show(one, Vec::new(), Vec::new(), labels));
        }
        let id = [("seriesId", one.id.to_string())];
        let episodes: Vec<Episode> = self.get("/api/v3/episode", &id).await?;
        let files: Vec<EpisodeFile> = self.get("/api/v3/episodefile", &id).await?;
        Ok(show(one, episodes, files, labels))
    }

    fn unreadable(&self, error: &serde_json::Error) -> OperationError {
        OperationError::new(
            ErrorKind::Unavailable,
            format!(
                "{}_url: {} sent an answer we cannot read: {error}",
                self.source.as_str(),
                self.source.display_name()
            ),
        )
    }

    async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<T, OperationError> {
        let mut url = self.url.clone();
        url.set_path(&format!("{}{path}", self.url.path().trim_end_matches('/')));
        url.query_pairs_mut().clear().extend_pairs(params);
        if params.is_empty() {
            url.set_query(None);
        }
        let request = self
            .http
            .request(Method::GET, url.as_str())
            .header("X-Api-Key", &self.api_key.0);
        let key = RateLimitKey::Import(self.source.display_name());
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

    /// Led by the input field to fix, as the setup page shows it beside that field.
    fn error(&self, error: HttpError) -> OperationError {
        let refused = matches!(
            &error,
            HttpError::Status { status, .. }
                if *status == StatusCode::UNAUTHORIZED || *status == StatusCode::FORBIDDEN
        );
        let field = if refused { "api_key" } else { "url" };
        let error = OperationError::from(error);
        OperationError {
            message: format!("{}_{field}: {}", self.source.as_str(), error.message),
            ..error
        }
    }
}

fn film(movie: Movie, tags: Vec<String>) -> SourceItem {
    let files = movie
        .movie_file
        .and_then(|file| file.path)
        .map(|path| SourceFile {
            path: PathBuf::from(path),
            episodes: Vec::new(),
        })
        .into_iter()
        .collect();
    SourceItem {
        kind: Kind::Film,
        name: movie.title,
        year: year(movie.year),
        ids: ExternalIds {
            tmdb_id: movie.tmdb_id.filter(|id| *id > 0),
            imdb_id: imdb(movie.imdb_id),
            tvdb_id: None,
        },
        monitored: movie.monitored,
        has_file: movie.has_file,
        show: None,
        files,
        tags,
        root_folder: root_folder(movie.root_folder_path),
    }
}

fn show(
    series: Series,
    episodes: Vec<Episode>,
    files: Vec<EpisodeFile>,
    tags: Vec<String>,
) -> SourceItem {
    let mut seasons: Vec<SeasonMonitoring> = series
        .seasons
        .iter()
        .map(|season| SeasonMonitoring {
            number: season.season_number,
            monitored: season.monitored,
            episodes: Vec::new(),
        })
        .collect();
    let mut in_file: HashMap<u64, Vec<PartNumber>> = HashMap::new();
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
            has_file: episode.has_file,
        });
        if let Some(file_id) = episode.episode_file_id.filter(|id| *id > 0) {
            in_file.entry(file_id).or_default().push(PartNumber {
                season: episode.season_number,
                number: episode.episode_number,
            });
        }
    }
    let files = files
        .into_iter()
        .filter_map(|file| {
            Some(SourceFile {
                path: PathBuf::from(file.path?),
                episodes: in_file.remove(&file.id)?,
            })
        })
        .collect();
    let kind = match series.series_type.as_deref() {
        Some("anime") => Kind::Anime,
        Some("daily") => Kind::DailyShow,
        _ => Kind::Show,
    };
    // Sonarr v3 has no monitorNewItems; it monitors new seasons of a monitored show.
    let follow = series
        .monitor_new_items
        .as_deref()
        .is_none_or(|items| items == "all");
    SourceItem {
        kind,
        name: series.title,
        year: year(series.year),
        ids: ExternalIds {
            tmdb_id: series.tmdb_id.filter(|id| *id > 0),
            imdb_id: imdb(series.imdb_id),
            tvdb_id: series.tvdb_id.filter(|id| *id > 0),
        },
        monitored: series.monitored,
        has_file: false,
        show: Some(ShowMonitoring { seasons, follow }),
        files,
        tags,
        root_folder: root_folder(series.root_folder_path),
    }
}

fn labels(tags: &HashMap<u64, String>, ids: &[u64]) -> Vec<String> {
    ids.iter().filter_map(|id| tags.get(id).cloned()).collect()
}

/// Radarr and Sonarr write 0 for an unknown year.
fn year(year: Option<u32>) -> Option<u16> {
    year.filter(|y| *y > 0).and_then(|y| u16::try_from(y).ok())
}

fn root_folder(path: Option<String>) -> Option<PathBuf> {
    path.filter(|path| !path.is_empty()).map(PathBuf::from)
}

/// They send `""` for none.
fn imdb(id: Option<String>) -> Option<String> {
    id.filter(|id| id.starts_with("tt"))
}

#[derive(Deserialize)]
struct SourceTag {
    id: u64,
    label: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Movie {
    title: String,
    year: Option<u32>,
    tmdb_id: Option<u64>,
    imdb_id: Option<String>,
    monitored: bool,
    #[serde(default)]
    has_file: bool,
    movie_file: Option<MovieFile>,
    root_folder_path: Option<String>,
    #[serde(default)]
    tags: Vec<u64>,
}

#[derive(Deserialize)]
struct MovieFile {
    path: Option<String>,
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
    series_type: Option<String>,
    monitor_new_items: Option<String>,
    root_folder_path: Option<String>,
    #[serde(default)]
    seasons: Vec<SeriesSeason>,
    #[serde(default)]
    tags: Vec<u64>,
    #[serde(default)]
    statistics: SeriesStatistics,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeriesStatistics {
    episode_file_count: Option<u64>,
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
    #[serde(default)]
    has_file: bool,
    episode_file_id: Option<u64>,
}

#[derive(Deserialize)]
struct EpisodeFile {
    id: u64,
    path: Option<String>,
}

/// Over hand-written Sonarr and Radarr answers.

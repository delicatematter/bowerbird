//! A tiny read-only client for Radarr's and Sonarr's v3 API: only the fields used, unknown
//! ones ignored, nothing ever written.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::id::ProfileId;
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{
    ErrorKind, ExternalIds, Kind, Numbering, OperationError, PartNumber, Reached, url_field,
};
use bowerbird_http::{
    HttpClient, HttpError, MAX_LIST_BYTES, RateLimitKey, read_body, refuses_the_key,
};
use futures::{Stream, StreamExt};
use reqwest::{Method, StatusCode, Url};
use schemars::JsonSchema;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::import::import_source::ImportSource;
use crate::import::monitored::{
    EpisodeMonitoring, Grabbed, SeasonMonitoring, ShowMonitoring, SourceFile, SourceItem, Told,
};
use crate::import::offered::Offered;
use crate::import::source_automation::{self, AutoTag, SourceAutomation};
use crate::import::source_list::TheirLists;
use crate::import::source_name::{self, Naming, SourceName};
use crate::import::source_profile::{ProfileMapped, SourceProfile};
use crate::import::source_quality::{self, FileQuality};

/// Shows read at once: a real Sonarr answers each call in tens of milliseconds.
const AT_ONCE: usize = 4;

/// History records asked for at once.
const HISTORY_PAGE: u64 = 1000;

/// Their event kinds, by the number a call names one by and the word an answer does.
const GRABBED: (u8, &str) = (1, "grabbed");
const IMPORTED: (u8, &str) = (3, "downloadFolderImported");

/// Never stored.
#[derive(Clone, Default, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ApiKey(String);

impl ApiKey {
    pub fn new(key: String) -> Self {
        Self(key)
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(…)")
    }
}

/// Where a Radarr or Sonarr is and its key.
#[derive(Clone)]
pub struct ArrAccess {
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
    profiles: Vec<SourceProfile>,
    auto_tags: Vec<AutoTag>,
    naming: Box<Naming>,
}

impl Listed {
    pub fn len(&self) -> usize {
        self.films.len() + self.series.len()
    }

    /// Each film or show with how many files the source has of it, as the list alone says: a show
    /// comes without its episodes and files.
    pub(crate) fn counted(self) -> Vec<(SourceItem, usize)> {
        let films = self.films.into_iter().map(|movie| {
            let item = film(movie, Vec::new(), &mut Grabs::new());
            let files = item.files.len();
            (item, files)
        });
        let shows = self.series.into_iter().map(|series| {
            let files = series.statistics.episode_file_count.unwrap_or_default();
            let files = usize::try_from(files).unwrap_or(usize::MAX);
            let show = show(series, Vec::new(), Vec::new(), Vec::new(), &Grabs::new());
            (show, files)
        });
        films.chain(shows).collect()
    }

    /// Only the films and shows added there at or after `since`, Unix seconds. One whose
    /// time does not read is left to the full run.
    pub fn added_since(self, since: i64) -> Self {
        let added = |at: &Option<String>| {
            (at.as_deref()).and_then(bowerbird_core::date::seconds) >= Some(since)
        };
        Self {
            films: self.films.into_iter().filter(|f| added(&f.added)).collect(),
            series: self
                .series
                .into_iter()
                .filter(|s| added(&s.added))
                .collect(),
            ..self
        }
    }

    /// The rules `source` gives its tags by.
    pub(crate) fn automations(&self, source: ImportSource) -> Vec<SourceAutomation> {
        source_automation::rules(source, self.auto_tags.clone(), &self.tags)
    }

    /// The names `source` gives folders and files.
    pub(crate) fn names(&self, source: ImportSource) -> Vec<SourceName> {
        source_name::names(source, &self.naming)
    }

    /// Each source profile by id with the Profile its items take; `titles` counts them.
    pub(crate) fn profiles(
        &self,
        maps: impl Fn(&SourceProfile) -> ProfileId,
    ) -> BTreeMap<u64, ProfileMapped> {
        let ids = (self.films.iter().map(|f| f.quality_profile_id))
            .chain(self.series.iter().map(|s| s.quality_profile_id));
        let mut titles: HashMap<u64, u32> = HashMap::new();
        for id in ids.flatten() {
            *titles.entry(id).or_default() += 1;
        }
        self.profiles
            .iter()
            .map(|profile| {
                let mapped = ProfileMapped {
                    name: profile.name.clone(),
                    titles: titles.get(&profile.id).copied().unwrap_or_default(),
                    profile_id: maps(profile),
                };
                (profile.id, mapped)
            })
            .collect()
    }
}

impl Arr {
    pub fn new(
        source: ImportSource,
        access: ArrAccess,
        http: HttpClient,
    ) -> Result<Self, OperationError> {
        let given = access.url.trim().trim_end_matches('/');
        let field = format!("{}_url", source.as_str());
        let refused = |message: String| {
            OperationError::new(ErrorKind::InvalidInput, format!("{field}: {message}"))
        };
        if let Some(error) = url_field::check(&field, given, None) {
            return Err(refused(error.message));
        }
        let url = Url::parse(given).map_err(|_| refused("not an address".to_owned()))?;
        if access.api_key.0.trim().is_empty() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("{}_api_key: required", source.as_str()),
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

    /// Every film or show, the tag labels, the quality profiles, the rules that give tags and the
    /// names of folders and files: five calls at once, so an address that never answers fails within one call's timeout.
    pub async fn list(&self) -> Result<Listed, OperationError> {
        let titles = async {
            Ok(match self.source {
                ImportSource::Radarr => (self.get("/api/v3/movie", &[]).await?, Vec::new()),
                ImportSource::Sonarr => (Vec::new(), self.get("/api/v3/series", &[]).await?),
            })
        };
        let (tags, profiles, auto_tags, naming, (films, series)) = tokio::try_join!(
            self.get::<Vec<SourceTag>>("/api/v3/tag", &[]),
            self.get("/api/v3/qualityprofile", &[]),
            self.newer("/api/v3/autotagging"),
            self.newer("/api/v3/config/naming"),
            titles
        )?;
        let tags = tags.into_iter().map(|tag| (tag.id, tag.label)).collect();
        Ok(Listed {
            films,
            series,
            tags,
            profiles,
            auto_tags,
            naming: Box::new(naming),
        })
    }

    /// Nothing from a version older than the list at `path`.
    async fn newer<T: DeserializeOwned + Default>(&self, path: &str) -> Result<T, OperationError> {
        match self.body(path, &[]).await {
            Ok(body) => serde_json::from_slice(&body).map_err(|error| self.unreadable(&error)),
            Err(HttpError::Status { status, .. }) if status == StatusCode::NOT_FOUND => {
                Ok(T::default())
            }
            Err(error) => Err(self.error(error)),
        }
    }

    /// The download client and Trackers it uses: two calls.
    pub(crate) async fn offered(&self) -> Result<Offered, OperationError> {
        let clients: Vec<_> = self.get("/api/v3/downloadclient", &[]).await?;
        let indexers: Vec<_> = self.get("/api/v3/indexer", &[]).await?;
        Ok(Offered::of(&clients, &indexers))
    }

    /// The lists it adds Titles from, those it keeps them from adding, and what they name: four
    /// calls. A version without them has none.
    pub(crate) async fn lists(&self) -> Result<TheirLists, OperationError> {
        let excluded = match self.source {
            ImportSource::Radarr => "/api/v3/exclusions",
            ImportSource::Sonarr => "/api/v3/importlistexclusion",
        };
        let (lists, excluded, tags, profiles) = tokio::try_join!(
            self.newer("/api/v3/importlist"),
            self.newer(excluded),
            self.get::<Vec<SourceTag>>("/api/v3/tag", &[]),
            self.get("/api/v3/qualityprofile", &[]),
        )?;
        Ok(TheirLists {
            lists,
            excluded,
            tags: tags.into_iter().map(|tag| (tag.id, tag.label)).collect(),
            profiles,
        })
    }

    /// Each listed film or show with its files, in order: a film costs nothing more, a show
    /// two calls (its episodes and its episode files).
    pub async fn items(
        &self,
        listed: Listed,
    ) -> impl Stream<Item = Result<SourceItem, OperationError>> + Send + '_ {
        let mut grabs = self.grabs(&listed).await;
        let Listed {
            films,
            series,
            tags,
            ..
        } = listed;
        let tags = Arc::new(tags);
        let films: Vec<Result<SourceItem, OperationError>> = films
            .into_iter()
            .map(|movie| {
                let labels = labels(&tags, &movie.tags);
                Ok(film(movie, labels, &mut grabs))
            })
            .collect();
        let grabs = Arc::new(grabs);
        let shows = futures::stream::iter(series)
            .map(move |one| self.show(one, Arc::clone(&tags), Arc::clone(&grabs)))
            .buffered(AT_ONCE);
        futures::stream::iter(films).chain(shows)
    }

    async fn show(
        &self,
        one: Series,
        tags: Arc<HashMap<u64, String>>,
        grabs: Arc<Grabs>,
    ) -> Result<SourceItem, OperationError> {
        let labels = labels(&tags, &one.tags);
        if !one.monitored && one.statistics.episode_file_count == Some(0) {
            return Ok(show(one, Vec::new(), Vec::new(), labels, &grabs));
        }
        let id = [("seriesId", one.id.to_string())];
        let episodes: Vec<Episode> = self.get("/api/v3/episode", &id).await?;
        let files: Vec<EpisodeFile> = self.get("/api/v3/episodefile", &id).await?;
        Ok(show(one, episodes, files, labels, &grabs))
    }

    /// The grab of each file they grabbed, by the file's id there. The import goes on without: the
    /// next one fills them.
    async fn grabs(&self, listed: &Listed) -> Grabs {
        let held = listed.films.iter().any(|film| film.movie_file.is_some())
            || (listed.series.iter()).any(|show| show.statistics.episode_file_count != Some(0));
        if !held {
            return Grabs::new();
        }
        let read = async {
            Ok::<_, OperationError>(grabs_of(
                self.history(GRABBED).await?,
                self.history(IMPORTED).await?,
            ))
        };
        read.await.unwrap_or_else(|error| {
            tracing::warn!(source = self.source.as_str(), %error, "reading what was grabbed failed");
            Grabs::new()
        })
    }

    /// Every record of one kind in its history, newest first, a page at a time. One of a shape not
    /// read is left out.
    async fn history(
        &self,
        (number, kind): (u8, &str),
    ) -> Result<Vec<HistoryRecord>, OperationError> {
        let mut records = Vec::new();
        for page in 1_u64.. {
            let params = [
                ("page", page.to_string()),
                ("pageSize", HISTORY_PAGE.to_string()),
                ("sortKey", "date".to_owned()),
                ("sortDirection", "descending".to_owned()),
                ("eventType", number.to_string()),
            ];
            let answer: HistoryPage = self.get("/api/v3/history", &params).await?;
            let last = answer.records.is_empty() || page * HISTORY_PAGE >= answer.total_records;
            let read = answer.records.into_iter();
            records.extend(
                read.filter_map(|record| serde_json::from_value::<HistoryRecord>(record).ok())
                    .filter(|record| record.event_type == kind),
            );
            if last {
                break;
            }
        }
        Ok(records)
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

    /// One call to `/api/v3/system/status`, for a Test of the connection.
    pub async fn reach(&self) -> Reached {
        match self
            .read::<SystemStatus>("/api/v3/system/status", &[])
            .await
        {
            Ok(status) if status.app_name == self.source.display_name() => Reached::Ready,
            Ok(_) => Reached::WrongApp,
            Err(failed) => failed,
        }
    }

    /// One GET whose error, in `Reached`'s words, names no address.
    pub async fn read<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<T, Reached> {
        let body = self.body(path, params).await.map_err(|error| match error {
            HttpError::Status { status, .. } if refuses_the_key(status) => Reached::Refused,
            _ => Reached::Down,
        })?;
        serde_json::from_slice(&body).map_err(|_| Reached::WrongApp)
    }

    async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<T, OperationError> {
        let body = self
            .body(path, params)
            .await
            .map_err(|error| self.error(error))?;
        serde_json::from_slice(&body).map_err(|error| self.unreadable(&error))
    }

    async fn body(&self, path: &str, params: &[(&str, String)]) -> Result<Vec<u8>, HttpError> {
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
        let response = self.http.send_limited(&key, request).await?;
        let status = response.status();
        if !status.is_success() {
            return Err(HttpError::answered(&response));
        }
        read_body(response, MAX_LIST_BYTES).await
    }

    /// Led by the input field to fix, as the setup page shows it beside that field.
    fn error(&self, error: HttpError) -> OperationError {
        let refused = matches!(
            &error,
            HttpError::Status { status, .. }
                if refuses_the_key(*status)
        );
        let source = self.source.as_str();
        if refused {
            return OperationError::new(
                ErrorKind::InvalidInput,
                format!("{source}_api_key: {UNAUTHORIZED}"),
            );
        }
        let error = OperationError::from(error);
        OperationError {
            message: format!("{source}_url: {}", error.message),
            ..error
        }
    }
}

/// A file's `dateAdded` in Unix seconds; none for the year 1 a source writes when it has no date.
fn imported_at(date_added: &str) -> Option<i64> {
    let to_the_second = date_added
        .split_once('.')
        .map(|(whole, _)| format!("{whole}Z"));
    bowerbird_core::date::seconds(to_the_second.as_deref().unwrap_or(date_added))
        .filter(|at| *at > 0)
}

fn film(movie: Movie, tags: Vec<String>, grabs: &mut Grabs) -> SourceItem {
    let files = movie
        .movie_file
        .and_then(|file| {
            Some(SourceFile {
                path: PathBuf::from(file.path?),
                bytes: file.size,
                episodes: Vec::new(),
                cutoff_met: file.quality_cutoff_not_met.map(|not_met| !not_met),
                imported_at: file.date_added.as_deref().and_then(imported_at),
                told: told(Kind::Film, &file.held, grabs.remove(&file.held.id)),
            })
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
        show: None,
        files,
        tags,
        root_folder: folder(movie.root_folder_path),
        folder: folder(movie.path),
        media_path_id: None,
        quality_profile: movie.quality_profile_id,
    }
}

fn show(
    series: Series,
    episodes: Vec<Episode>,
    files: Vec<EpisodeFile>,
    mut tags: Vec<String>,
    grabs: &Grabs,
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
                bytes: file.size,
                episodes: in_file.remove(&file.held.id)?,
                cutoff_met: file.quality_cutoff_not_met.map(|not_met| !not_met),
                imported_at: file.date_added.as_deref().and_then(imported_at),
                told: told(Kind::Show, &file.held, grabs.get(&file.held.id).cloned()),
            })
        })
        .collect();
    // Sonarr's series type becomes the Numbering Tag.
    let numbering = match series.series_type.as_deref() {
        Some("daily") => Numbering::AirDate.tag(),
        Some("anime") => Numbering::Absolute.tag(),
        _ => None,
    };
    if let Some(tag) = numbering.map(|tag| tag.as_str().to_owned())
        && !tags.contains(&tag)
    {
        tags.push(tag);
    }
    // Sonarr v3 has no monitorNewItems; it monitors new seasons of a monitored show.
    let follow = series
        .monitor_new_items
        .as_deref()
        .is_none_or(|items| items == "all");
    SourceItem {
        kind: Kind::Show,
        name: series.title,
        year: year(series.year),
        ids: ExternalIds {
            tmdb_id: series.tmdb_id.filter(|id| *id > 0),
            imdb_id: imdb(series.imdb_id),
            tvdb_id: series.tvdb_id.filter(|id| *id > 0),
        },
        monitored: series.monitored,
        show: Some(ShowMonitoring {
            seasons,
            follow,
            ended: series.status.as_deref() == Some("ended"),
        }),
        files,
        tags,
        root_folder: folder(series.root_folder_path),
        folder: folder(series.path),
        media_path_id: None,
        quality_profile: series.quality_profile_id,
    }
}

fn labels(tags: &HashMap<u64, String>, ids: &[u64]) -> Vec<String> {
    ids.iter().filter_map(|id| tags.get(id).cloned()).collect()
}

/// Radarr and Sonarr write 0 for an unknown year.
fn year(year: Option<u32>) -> Option<u16> {
    year.filter(|y| *y > 0).and_then(|y| u16::try_from(y).ok())
}

fn folder(path: Option<String>) -> Option<PathBuf> {
    path.filter(|path| !path.is_empty()).map(PathBuf::from)
}

/// They send `""` for none.
fn imdb(id: Option<String>) -> Option<String> {
    id.filter(|id| id.starts_with("tt"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SystemStatus {
    app_name: String,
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
    movie_file: Option<MovieFile>,
    path: Option<String>,
    root_folder_path: Option<String>,
    quality_profile_id: Option<u64>,
    #[serde(default)]
    tags: Vec<u64>,
    /// When it was added there, RFC 3339.
    added: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MovieFile {
    path: Option<String>,
    size: Option<u64>,
    quality_cutoff_not_met: Option<bool>,
    date_added: Option<String>,
    #[serde(flatten)]
    held: HeldFile,
}

/// What an [`EpisodeFile`] says as a [`MovieFile`] does.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HeldFile {
    /// 0 where none was sent: no grab has it.
    #[serde(default)]
    id: u64,
    quality: Option<FileQuality>,
    /// The Release it was first grabbed under.
    scene_name: Option<String>,
}

/// A page of `/api/v3/history`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryPage {
    total_records: u64,
    records: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryRecord {
    event_type: String,
    date: String,
    source_title: String,
    /// The same on a grab and on each file imported from it.
    download_id: Option<String>,
    #[serde(default)]
    data: HashMap<String, serde_json::Value>,
}

/// Each file's grab, by the file's id at the source.
type Grabs = HashMap<u64, Grabbed>;

/// Each imported file with the grab of its download; one imported from no grab of theirs has none.
fn grabs_of(grabbed: Vec<HistoryRecord>, imported: Vec<HistoryRecord>) -> Grabs {
    let mut by_download: HashMap<String, Grabbed> = HashMap::new();
    for record in grabbed {
        let id = record.download_id.filter(|id| !id.is_empty());
        let (Some(id), Some(at)) = (id, bowerbird_core::date::seconds(&record.date)) else {
            continue;
        };
        let indexer = record.data.get("indexer").and_then(|name| name.as_str());
        let grab = Grabbed {
            release_name: record.source_title,
            indexer: indexer.map(str::to_owned),
            at,
        };
        // The newest first: a pack has a record per episode.
        by_download.entry(id).or_insert(grab);
    }
    let file = |record: HistoryRecord| {
        let id = record.data.get("fileId")?.as_str()?.parse().ok()?;
        Some((id, by_download.get(&record.download_id?)?.clone()))
    };
    imported.into_iter().filter_map(file).collect()
}

fn told(kind: Kind, held: &HeldFile, grabbed: Option<Grabbed>) -> Told {
    let grabbed_as = grabbed
        .as_ref()
        .map(|grabbed| grabbed.release_name.as_str());
    let release_name = held.scene_name.as_deref().or(grabbed_as);
    Told {
        quality: source_quality::stated(kind, release_name, held.quality.as_ref()),
        grabbed,
    }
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
    /// `continuing`, `ended`, `upcoming` or `deleted`.
    status: Option<String>,
    path: Option<String>,
    root_folder_path: Option<String>,
    quality_profile_id: Option<u64>,
    #[serde(default)]
    seasons: Vec<SeriesSeason>,
    #[serde(default)]
    tags: Vec<u64>,
    #[serde(default)]
    statistics: SeriesStatistics,
    /// When it was added there, RFC 3339.
    added: Option<String>,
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
#[serde(rename_all = "camelCase")]
struct EpisodeFile {
    path: Option<String>,
    size: Option<u64>,
    quality_cutoff_not_met: Option<bool>,
    date_added: Option<String>,
    #[serde(flatten)]
    held: HeldFile,
}

/// Over hand-written Sonarr and Radarr answers (`tests/fixtures/import/hand-written/README.md`).
#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use bowerbird_core::plugin::TitleMetadata;
    use bowerbird_core::store::StoreError;
    use bowerbird_core::{EventBus, Library, Scope, Selection};
    use bowerbird_wants::want;

    use bowerbird_core::id::{MediaPathId, ProfileId};

    use super::*;
    use crate::import::import_item::{FoundFile, ImportCounts, MediaPaths};
    use crate::import::root_folder::RootFolders;
    use axum::response::IntoResponse as _;
    use bowerbird_http::testing::{Answer, Call, replay};

    /// `/<source>/api/v3/<endpoint>` is `<source>/<endpoint>.json`, and `?seriesId=N` and
    /// `?eventType=N` are `<source>/<endpoint>_N.json`.
    fn answer(call: &Call) -> Answer {
        let segments: Vec<&str> = call.path.split('/').collect();
        let ["", source, "api", "v3", endpoint] = segments.as_slice() else {
            return Answer::Made(StatusCode::NOT_FOUND.into_response());
        };
        let name = match call.query.get("seriesId").or(call.query.get("eventType")) {
            Some(id) => format!("{source}/{endpoint}_{id}.json"),
            None => format!("{source}/{endpoint}.json"),
        };
        Answer::Recorded(name, StatusCode::OK)
    }

    async fn arr(source: ImportSource) -> Arr {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/import/hand-written");
        let url = format!("{}/{}", replay(dir, answer).await.unwrap(), source.as_str());
        let http = HttpClient::new().unwrap();
        let key = RateLimitKey::Import(source.display_name());
        http.set_rate_limit(&key, Some(crate::import::operations::RATE_LIMIT));
        let api_key = ApiKey("hand-written".into());
        Arr::new(source, ArrAccess { url, api_key }, http).unwrap()
    }

    fn count<T>(items: &[T], f: impl Fn(&T) -> bool) -> usize {
        items.iter().filter(|item| f(item)).count()
    }

    /// `dateAdded` with and without a fraction; year 1 is a source with no date for the file.
    #[test]
    fn a_files_date_reads_to_the_second_and_year_one_is_none() {
        for (sent, read) in [
            ("2026-12-13T20:45:35Z", Some("2026-12-13T20:45:35Z")),
            ("2026-12-13T20:45:35.1234567Z", Some("2026-12-13T20:45:35Z")),
            ("0001-01-01T00:00:00Z", None),
        ] {
            let read = read.and_then(bowerbird_core::date::seconds);
            assert_eq!(imported_at(sent), read, "{sent}");
        }
    }

    #[tokio::test]
    async fn radarr_films_read_with_their_files_and_gaps() {
        let radarr = arr(ImportSource::Radarr).await;
        let listed = radarr.list().await.unwrap();
        assert_eq!(listed.len(), 16);
        let films: Vec<SourceItem> = radarr
            .items(listed)
            .await
            .map(Result::unwrap)
            .collect()
            .await;
        assert_eq!(
            count(&films, |f| f.monitored && f.files.is_empty()),
            3,
            "wanted"
        );
        assert_eq!(count(&films, |f| f.files.len() == 1), 11);
        assert_eq!(count(&films, |f| f.year.is_none()), 3, "year 0 is unknown");
        assert_eq!(
            count(&films, |f| f.ids.imdb_id.is_none()),
            2,
            "no imdbId, or \"\""
        );
        assert_eq!(count(&films, |f| f.ids.tmdb_id.is_none()), 0);
        assert_eq!(count(&films, |f| !f.tags.is_empty()), 0, "no tags in use");
        let files: Vec<&SourceFile> = films.iter().flat_map(|f| &f.files).collect();
        let under = |media_path: &str| count(&files, |f| f.path.starts_with(media_path));
        assert_eq!(
            [
                under("/movies"),
                under("/standup"),
                under("/animation"),
                under("/documentaries")
            ],
            [5, 3, 2, 1]
        );
    }

    /// The fixture has no `rootFolderPath`, which Radarr sends on every film; each film
    /// with a file gets back the folder its file lies in, and the rest none.
    #[tokio::test]
    async fn radarr_root_folders_are_counted_and_matched_to_media_paths() {
        let radarr = arr(ImportSource::Radarr).await;
        let mut listed = radarr.list().await.unwrap();
        for movie in &mut listed.films {
            let path = movie
                .movie_file
                .as_ref()
                .and_then(|file| file.path.as_ref());
            let folder = path.and_then(|path| path.split('/').nth(1));
            movie.root_folder_path = folder.map(|folder| format!("/{folder}/"));
        }
        let films: Vec<SourceItem> = radarr
            .items(listed)
            .await
            .map(Result::unwrap)
            .collect()
            .await;
        let library = crate::import::root_folder::tests::library();
        let mapped = crate::import::root_folder::tests::given(&[("/standup", "comedy")]);
        let folders = RootFolders::of(Some(&library), mapped, "radarr_root_folders").unwrap();
        let found = folders.found(films.iter().filter_map(|f| f.root_folder.as_deref()));
        let found: Vec<(&str, u32, Option<&str>)> = found
            .iter()
            .map(|f| {
                (
                    f.path.as_str(),
                    f.titles,
                    f.media_path_id.as_ref().map(MediaPathId::as_str),
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                ("/animation/", 2, None),
                ("/documentaries/", 1, None),
                ("/movies/", 5, Some("movies")),
                ("/standup/", 3, Some("comedy")),
            ],
            "the input's Media path over the one at /standup; no Media path at /animation or /documentaries"
        );
    }

    #[tokio::test]
    async fn every_sonarr_series_reads() {
        let sonarr = arr(ImportSource::Sonarr).await;
        let listed = sonarr.list().await.unwrap();
        assert_eq!(listed.len(), 8);
        let shows: Vec<SourceItem> = listed
            .series
            .into_iter()
            .map(|one| show(one, Vec::new(), Vec::new(), Vec::new(), &Grabs::new()))
            .collect();
        assert_eq!(count(&shows, |s| s.kind != Kind::Show), 0);
        let tagged: Vec<(&str, &[String])> = shows
            .iter()
            .filter(|s| !s.tags.is_empty())
            .map(|s| (s.name.as_str(), s.tags.as_slice()))
            .collect();
        assert_eq!(
            tagged,
            [
                ("The Nightly Example", &["daily".to_owned()][..]),
                ("Weekend Example", &["anime".to_owned()][..]),
            ],
            "by series type"
        );
        assert_eq!(count(&shows, |s| s.ids.tvdb_id.is_none()), 0);
        assert_eq!(count(&shows, |s| s.ids.tmdb_id.is_none()), 1, "tmdbId 0");
        assert_eq!(count(&shows, |s| s.ids.imdb_id.is_none()), 1, "no imdbId");
        assert_eq!(count(&shows, |s| s.monitored), 5);
        let cartoons = shows.iter().find(|s| s.name == "Example Cartoons").unwrap();
        assert!(
            !cartoons.show.as_ref().unwrap().follow,
            "monitorNewItems none"
        );
    }

    /// Sonarr's daily and anime series come in as shows with that Tag, which a match keeps.
    #[tokio::test]
    async fn a_daily_and_an_anime_series_import_as_shows_with_the_tag() {
        let sonarr = arr(ImportSource::Sonarr).await;
        let listed = sonarr.list().await.unwrap();
        let items: Vec<SourceItem> = listed
            .series
            .into_iter()
            .filter(|one| [189, 242].contains(&one.id))
            .map(|one| show(one, Vec::new(), Vec::new(), Vec::new(), &Grabs::new()))
            .collect();
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_wants::testing::store(&dir);
        let numbered = store
            .call(move |connection| {
                let mut numbered = Vec::new();
                for item in &items {
                    let transaction = connection.transaction()?;
                    let profile = ProfileId::new("hd");
                    crate::import::import_item::import_item(
                        &transaction,
                        item,
                        &[],
                        &[],
                        &profile,
                        Some("local"),
                    )?;
                    transaction.commit()?;
                    let title =
                        want::find(connection, Kind::Show, &item.name, item.year, &item.ids)?
                            .expect("imported");
                    let metadata = TitleMetadata {
                        ids: item.ids.clone(),
                        ..TitleMetadata::new(Kind::Show, item.name.clone(), item.year)
                    };
                    let bus = EventBus::default();
                    let day = "2026-12-13";
                    // Each is monitored, so its Want takes the first match.
                    let held = want::of_title(connection, &title.id)?.expect("its Want");
                    want::match_title(
                        connection,
                        &bus,
                        &held.id,
                        &metadata,
                        None,
                        day,
                        bowerbird_core::date::now_seconds(),
                        &want::adopts_nothing(),
                        None,
                    )?;
                    let title = want::title(connection, &title.id)?;
                    let tag = title.numbering().tag().map(|tag| tag.as_str().to_owned());
                    numbered.push((title.name, title.kind, tag));
                }
                Ok(numbered)
            })
            .await
            .unwrap();
        let tagged = |name: &str, tag: &str| (name.to_owned(), Kind::Show, Some(tag.to_owned()));
        assert_eq!(
            numbered,
            [
                tagged("The Nightly Example", "daily"),
                tagged("Weekend Example", "anime"),
            ]
        );
    }

    /// The five shows with their episodes and files.
    async fn shows_with_episodes() -> HashMap<u64, SourceItem> {
        let sonarr = arr(ImportSource::Sonarr).await;
        let listed = sonarr.list().await.unwrap();
        let grabs = Arc::new(sonarr.grabs(&listed).await);
        let tags = Arc::new(listed.tags);
        let mut shows = HashMap::new();
        for one in listed.series {
            if [30, 89, 189, 224, 238].contains(&one.id) {
                let id = one.id;
                shows.insert(
                    id,
                    sonarr
                        .show(one, Arc::clone(&tags), Arc::clone(&grabs))
                        .await
                        .unwrap(),
                );
            }
        }
        shows
    }

    fn chosen(seasons: &[u32]) -> Scope {
        Scope::seasons(seasons.iter().copied().collect(), true)
    }

    #[tokio::test]
    async fn shows_map_to_scopes_and_files() {
        let shows = shows_with_episodes().await;
        let monitoring = |id| shows[&id].show.clone().unwrap();

        // Paper Town: season 2 monitored with none of its episodes, season 3 whole.
        let paper_town = monitoring(30);
        assert_eq!(paper_town.scope(&BTreeSet::new()), chosen(&[3]));
        assert_eq!(shows[&30].files.len(), 10);

        // Quiet Office: season 2 monitored but none of its episodes, none held; season 3
        // not aired; an episode of a season 4 the series does not list.
        let quiet_office = monitoring(89);
        assert_eq!(quiet_office.scope(&BTreeSet::new()), chosen(&[3]));

        // The Nightly Example: 5 of season 2's 8 episodes, so not that season.
        assert_eq!(monitoring(189).scope(&BTreeSet::new()), chosen(&[]));

        // Example Panel Show: every season but the specials, four episodes missing.
        let lie = monitoring(238);
        let all = Scope {
            selection: Selection::All,
            future: true,
            specials: false,
        };
        assert_eq!(lie.scope(&BTreeSet::new()), all);
        assert_eq!(shows[&238].files.len(), 13);
        // Its files outside every Media path: no season is whole without them.
        let files = shows[&238].files.iter();
        let outside = files.flat_map(|f| f.episodes.iter().copied()).collect();
        assert_eq!(lie.scope(&outside), chosen(&[]));

        // Flatmates: not monitored; two files each hold two episodes.
        let flatmates = &shows[&224];
        assert!(!flatmates.monitored);
        assert!(
            monitoring(224).ended && !paper_town.ended,
            "Sonarr's status"
        );
        assert_eq!(flatmates.files.len(), 7);
        assert_eq!(count(&flatmates.files, |f| f.episodes.len() == 2), 2);
        // Their word on each file, the episodes it holds sharing it.
        let cutoffs: Vec<(Vec<u32>, bool)> = crate::import::FileCutoff::of(flatmates)
            .map(|c| (c.episodes.iter().map(|e| e.number).collect(), c.met))
            .collect();
        assert_eq!(
            cutoffs,
            [(vec![1], true), (vec![2, 3], false)],
            "none unsaid"
        );
    }

    /// Each source profile in use with its films or shows, by its name.
    async fn in_use(arr: &Arr) -> Vec<(String, u32)> {
        let listed = arr.list().await.unwrap();
        (listed.profiles(|_| ProfileId::new("any")).into_values())
            .filter(|p| p.titles > 0)
            .map(|p| (p.name, p.titles))
            .collect()
    }

    #[tokio::test]
    async fn each_quality_profile_counts_its_films_or_shows() {
        let named = |all: &[(&str, u32)]| -> Vec<(String, u32)> {
            all.iter()
                .map(|(name, n)| ((*name).to_owned(), *n))
                .collect()
        };
        let radarr = arr(ImportSource::Radarr).await;
        assert_eq!(
            in_use(&radarr).await,
            named(&[
                ("Example Anything", 3),
                ("Example Full HD", 4),
                ("Example Ultra Discs", 2),
                ("Example Ultra or Full", 6),
            ])
        );
        let listed = radarr.list().await.unwrap();
        let films: Vec<SourceItem> = radarr
            .items(listed)
            .await
            .map(Result::unwrap)
            .collect()
            .await;
        assert_eq!(count(&films, |f| f.quality_profile.is_none()), 1);

        let sonarr = arr(ImportSource::Sonarr).await;
        assert_eq!(
            in_use(&sonarr).await,
            named(&[
                ("Example Anything", 1),
                ("Example HD", 5),
                ("Example Ultra", 2)
            ])
        );
    }

    /// `find_files` without the disk: under `/movies` or `/tv`, and the rest.
    fn located(item: &SourceItem) -> (Vec<FoundFile>, Vec<SourceFile>) {
        let library: Library = serde_json::from_value(serde_json::json!({
            "media_paths": [{"id": "movies", "path": "/movies"}, {"id": "tv", "path": "/tv"}],
        }))
        .unwrap();
        let media_paths = MediaPaths::of(Some(&library));
        let (mut found, mut outside) = (Vec::new(), Vec::new());
        for file in &item.files {
            match media_paths.locate(&file.path) {
                Some((media_path_id, path)) => found.push(FoundFile {
                    media_path_id,
                    path,
                    bytes: 1000,
                    episodes: file.episodes.clone(),
                    read: Some(bowerbird_library::FileRead::unread()),
                    imported_at: None,
                    told: file.told.clone(),
                    tracker: None,
                }),
                None => outside.push(file.clone()),
            }
        }
        (found, outside)
    }

    fn import_all(
        connection: &mut rusqlite::Connection,
        items: &[SourceItem],
    ) -> Result<(ImportCounts, u32), StoreError> {
        let mut counts = ImportCounts::default();
        for item in items {
            let (found, outside) = located(item);
            let transaction = connection.transaction()?;
            let profile = ProfileId::new("hd");
            let brought = crate::import::import_item::import_item(
                &transaction,
                item,
                &found,
                &outside,
                &profile,
                Some("local"),
            )?;
            transaction.commit()?;
            counts.add(&brought.counts);
        }
        let events = connection.query_row("SELECT count(*) FROM event", [], |row| row.get(0))?;
        Ok((counts, events))
    }

    /// Every monitored film and show its one Want, whatever it holds; a second run changes
    /// nothing.
    #[tokio::test]
    async fn each_monitored_item_gets_its_one_want() {
        let radarr = arr(ImportSource::Radarr).await;
        let listed = radarr.list().await.unwrap();
        let mut items: Vec<SourceItem> = radarr
            .items(listed)
            .await
            .map(Result::unwrap)
            .collect()
            .await;
        items.extend(shows_with_episodes().await.into_values());
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_wants::testing::store(&dir);
        let (first, again, wants) = store
            .call(move |connection| {
                let (first, events) = import_all(connection, &items)?;
                let (again, events_again) = import_all(connection, &items)?;
                assert!(events > 0);
                assert_eq!(events, events_again, "a second run logs nothing");
                let mut wants = BTreeMap::new();
                for item in &items {
                    let title =
                        want::find(connection, item.kind, &item.name, item.year, &item.ids)?;
                    let held = match &title {
                        Some(title) => want::of_title(connection, &title.id)?,
                        None => None,
                    };
                    let year = item.year.map_or(String::new(), |year| format!(" ({year})"));
                    wants.insert(format!("{}{year}", item.name), held.map(|held| held.scope));
                }
                Ok((first, again, wants))
            })
            .await
            .unwrap();
        let film = Scope {
            selection: Selection::All,
            future: false,
            specials: false,
        };
        let wanted = |name: &str| wants[name].clone();
        assert_eq!(wanted("Paper Town (1997)"), Some(chosen(&[3])), "future on");
        assert_eq!(wanted("Metropolis (1927)"), Some(film.clone()), "held");
        assert_eq!(wanted("Charade (1963)"), Some(film), "missing");
        assert_eq!(wanted("Nosferatu (1922)"), None, "not monitored");
        assert_eq!(wanted("Flatmates (1994)"), None, "not monitored");
        assert_eq!(
            wanted("The Adventures of Prince Achmed (1926)"),
            None,
            "held outside every Media path"
        );
        assert_eq!((first.wants_added, first.locked), (10, 3), "{first:?}");
        assert_eq!(
            (again.titles_added, again.wants_added, again.locked),
            (0, 0, 0),
            "{again:?}"
        );
    }

    #[test]
    fn an_api_key_never_prints() {
        let key: ApiKey = serde_json::from_str(r#""s3cret""#).unwrap();
        assert!(!format!("{key:?}").contains("s3cret"));
    }
}

//! Radarr's and Sonarr's v3 API: the reads `bowerbird-import` makes, over the catalogue's
//! Radarr and Sonarr lists. With a folder for their files, they report the files
//! [`write_arr_files`] wrote there, as a person's Radarr and Sonarr would.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::{Value, json};

use crate::catalogue::{Catalogue, Film, Monitoring, Show};
use crate::not_found::not_found;

const QUALITY_PROFILES: &[(u64, &str)] = &[(1, "Any"), (4, "HD-1080p"), (5, "Ultra-HD")];

/// Both answer the same tag list; a label that is no Tag word shows the import tidies it.
const TAGS: &[(u64, &str)] = &[(1, "kids"), (2, "Drama Night")];

/// Films by TMDB id and their tag ids.
const RADARR_TAGS: &[(u64, &[u64])] = &[(862, &[1]), (14160, &[1]), (603, &[2])];

/// Films whose file is in Radarr's second root folder, which a Library may not span.
const RADARR_ELSEWHERE: &[u64] = &[550];

/// Shows by TMDB id, their tag ids, and the season whose first episodes Sonarr holds a file
/// of, through which episode.
const SONARR_HELD: &[(u64, &[u64], u32, u32)] = &[
    (1396, &[2], 1, 3),  // Breaking Bad
    (1399, &[], 1, 1),   // Game of Thrones
    (66732, &[1], 1, 1), // Stranger Things, unmonitored
];

/// The catalogue and where the files it reports lie.
#[derive(Clone)]
struct Arr {
    catalogue: Arc<Catalogue>,
    files: Option<PathBuf>,
}

pub fn radarr(catalogue: Arc<Catalogue>, files: Option<PathBuf>) -> Router {
    Router::new()
        .route("/api/v3/qualityprofile", get(quality_profiles))
        .route("/api/v3/tag", get(tags))
        .route("/api/v3/movie", get(movies))
        .fallback(not_found)
        .with_state(Arr { catalogue, files })
}

pub fn sonarr(catalogue: Arc<Catalogue>, files: Option<PathBuf>) -> Router {
    Router::new()
        .route("/api/v3/qualityprofile", get(quality_profiles))
        .route("/api/v3/tag", get(tags))
        .route("/api/v3/series", get(series))
        .route("/api/v3/episode", get(episodes))
        .route("/api/v3/episodefile", get(episode_files))
        .fallback(not_found)
        .with_state(Arr { catalogue, files })
}

/// Writes the files the Radarr and Sonarr Stubs report under `dir`: `movies/` and `tv/`,
/// as their root folders, and `elsewhere/`, Radarr's second. Tiny Matroska files.
pub fn write_arr_files(dir: &Path) -> io::Result<()> {
    let catalogue = Catalogue::new(crate::stubs::today());
    let mut files = Vec::new();
    for listed in catalogue.radarr.iter().filter(|listed| listed.has_file) {
        if let Some(film) = catalogue.film(listed.tmdb_id) {
            files.push(film_path(dir, film));
        }
    }
    for &(tmdb_id, _, season, through) in SONARR_HELD {
        if let Some(show) = catalogue.show(tmdb_id) {
            for number in 1..=through {
                files.push(episode_path(dir, show, season, number));
            }
        }
    }
    let video = crate::mkv::tiny(Duration::from_secs(50 * 60), 1920, 1080);
    for path in files {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, &video)?;
    }
    Ok(())
}

fn film_path(dir: &Path, film: &Film) -> PathBuf {
    let root = if RADARR_ELSEWHERE.contains(&film.tmdb_id) {
        "elsewhere"
    } else {
        "movies"
    };
    let folder = format!("{} ({})", film.title, film.year());
    dir.join(root)
        .join(&folder)
        .join(format!("{folder} [Bluray-1080p].mkv"))
}

fn episode_path(dir: &Path, show: &Show, season: u32, number: u32) -> PathBuf {
    dir.join("tv")
        .join(format!("{} ({})", show.name, show.year()))
        .join(format!("Season {season:02}"))
        .join(format!(
            "{} - S{season:02}E{number:02} [WEBDL-1080p].mkv",
            show.name
        ))
}

/// Whether Sonarr holds a file of the episode.
fn held(tmdb_id: u64, season: u32, number: u32) -> bool {
    SONARR_HELD
        .iter()
        .any(|&(id, _, held, through)| id == tmdb_id && held == season && number <= through)
}

fn tag_ids(listed: &[(u64, &'static [u64])], tmdb_id: u64) -> &'static [u64] {
    listed
        .iter()
        .find(|(id, _)| *id == tmdb_id)
        .map_or(&[], |(_, tags)| tags)
}

/// Any key passes; none is refused, as both refuse it.
fn authorized(headers: &HeaderMap) -> Result<(), Response> {
    let key = headers
        .get("x-api-key")
        .and_then(|value| value.to_str().ok());
    if key.is_some_and(|key| !key.is_empty()) {
        return Ok(());
    }
    Err((
        StatusCode::UNAUTHORIZED,
        Json(json!({"error": "Unauthorized"})),
    )
        .into_response())
}

async fn quality_profiles(headers: HeaderMap) -> Response {
    if let Err(refused) = authorized(&headers) {
        return refused;
    }
    let profiles: Vec<Value> = QUALITY_PROFILES
        .iter()
        .map(|&(id, name)| json!({"id": id, "name": name, "upgradeAllowed": true}))
        .collect();
    Json(profiles).into_response()
}

async fn tags(headers: HeaderMap) -> Response {
    if let Err(refused) = authorized(&headers) {
        return refused;
    }
    let tags: Vec<Value> = TAGS
        .iter()
        .map(|&(id, label)| json!({"id": id, "label": label}))
        .collect();
    Json(tags).into_response()
}

async fn movies(State(arr): State<Arr>, headers: HeaderMap) -> Response {
    if let Err(refused) = authorized(&headers) {
        return refused;
    }
    let catalogue = &arr.catalogue;
    let movies: Vec<Value> = (1..)
        .zip(&catalogue.radarr)
        .filter_map(|(id, listed)| {
            let film = catalogue.film(listed.tmdb_id)?;
            let mut movie = json!({
                "id": id,
                "title": film.title,
                "year": film.year(),
                "tmdbId": film.tmdb_id,
                "imdbId": film.imdb_id,
                "monitored": listed.monitored,
                "hasFile": listed.has_file,
                "qualityProfileId": listed.profile,
                "status": "released",
                "tags": tag_ids(RADARR_TAGS, film.tmdb_id),
            });
            if let Some(dir) = arr.files.as_deref().filter(|_| listed.has_file) {
                movie["movieFile"] = json!({
                    "id": id,
                    "movieId": id,
                    "path": film_path(dir, film),
                    "size": 1000,
                });
            }
            Some(movie)
        })
        .collect();
    Json(movies).into_response()
}

fn shows(catalogue: &Catalogue) -> impl Iterator<Item = (u64, &Show, Monitoring, u64)> {
    (1..).zip(&catalogue.sonarr).filter_map(|(id, listed)| {
        let show = catalogue.show(listed.tmdb_id)?;
        Some((id, show, listed.monitoring, listed.profile))
    })
}

async fn series(State(arr): State<Arr>, headers: HeaderMap) -> Response {
    if let Err(refused) = authorized(&headers) {
        return refused;
    }
    let sonarr_tags: Vec<(u64, &'static [u64])> = SONARR_HELD
        .iter()
        .map(|&(id, tags, _, _)| (id, tags))
        .collect();
    let series: Vec<Value> = shows(&arr.catalogue)
        .map(|(id, show, monitoring, profile)| {
            let seasons: Vec<Value> = show
                .seasons
                .iter()
                .map(|season| {
                    let monitored = match monitoring {
                        Monitoring::All | Monitoring::Future => true,
                        Monitoring::Season(number) => season.number == number,
                        Monitoring::None => false,
                    };
                    json!({"seasonNumber": season.number, "monitored": monitored})
                })
                .collect();
            let new_items = match monitoring {
                Monitoring::All | Monitoring::Future => "all",
                Monitoring::Season(_) | Monitoring::None => "none",
            };
            json!({
                "id": id,
                "title": show.name,
                "year": show.year(),
                "tvdbId": show.tvdb_id,
                "tmdbId": show.tmdb_id,
                "imdbId": show.imdb_id,
                "seriesType": if show.anime { "anime" } else { "standard" },
                "monitored": !matches!(monitoring, Monitoring::None),
                "monitorNewItems": new_items,
                "qualityProfileId": profile,
                "seasons": seasons,
                "tags": tag_ids(&sonarr_tags, show.tmdb_id),
            })
        })
        .collect();
    Json(series).into_response()
}

/// The series `seriesId` names.
fn series_of(arr: &Arr, params: &HashMap<String, String>) -> Option<(u64, Show, Monitoring)> {
    let wanted: Option<u64> = params.get("seriesId").and_then(|id| id.parse().ok());
    shows(&arr.catalogue)
        .find(|(id, ..)| Some(*id) == wanted)
        .map(|(id, show, monitoring, _)| (id, show.clone(), monitoring))
}

fn episode_id(series_id: u64, season: u32, number: u32) -> u64 {
    series_id * 10_000 + u64::from(season) * 100 + u64::from(number)
}

async fn episodes(
    State(arr): State<Arr>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if let Err(refused) = authorized(&headers) {
        return refused;
    }
    let Some((series_id, show, monitoring)) = series_of(&arr, &params) else {
        return (StatusCode::NOT_FOUND, "no such series").into_response();
    };
    let mut episodes = Vec::new();
    for season in &show.seasons {
        for episode in &season.episodes {
            let monitored = match monitoring {
                Monitoring::All => true,
                Monitoring::Season(number) => season.number == number,
                Monitoring::Future => episode.air > arr.catalogue.today,
                Monitoring::None => false,
            };
            let id = episode_id(series_id, season.number, episode.number);
            let with_file =
                arr.files.is_some() && held(show.tmdb_id, season.number, episode.number);
            episodes.push(json!({
                "id": id,
                "seriesId": series_id,
                "seasonNumber": season.number,
                "episodeNumber": episode.number,
                "title": episode.name,
                "airDate": episode.air.to_string(),
                "monitored": monitored,
                "hasFile": episode.on_disk || with_file,
                "episodeFileId": if with_file { id } else { 0 },
            }));
        }
    }
    Json(episodes).into_response()
}

async fn episode_files(
    State(arr): State<Arr>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if let Err(refused) = authorized(&headers) {
        return refused;
    }
    let Some((series_id, show, _)) = series_of(&arr, &params) else {
        return (StatusCode::NOT_FOUND, "no such series").into_response();
    };
    let Some(dir) = arr.files.as_deref() else {
        return Json(Vec::<Value>::new()).into_response();
    };
    let mut files = Vec::new();
    for season in &show.seasons {
        for episode in &season.episodes {
            if !held(show.tmdb_id, season.number, episode.number) {
                continue;
            }
            files.push(json!({
                "id": episode_id(series_id, season.number, episode.number),
                "seriesId": series_id,
                "seasonNumber": season.number,
                "path": episode_path(dir, &show, season.number, episode.number),
                "size": 1000,
            }));
        }
    }
    Json(files).into_response()
}

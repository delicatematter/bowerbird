//! Radarr's and Sonarr's v3 API: the reads `bowerbird-takeover` makes, over a fixed small
//! slice of the catalogue.

use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::{Value, json};

use crate::catalogue::{Catalogue, Show};
use crate::not_found::not_found;

/// Radarr's films: on disk, missing, and one left unmonitored. TMDB id, has a file,
/// monitored, quality profile id.
const FILMS: &[(u64, bool, bool, u64)] = &[
    (603, true, true, 4),    // The Matrix
    (550, true, true, 5),    // Fight Club
    (862, false, true, 4),   // Toy Story
    (14160, false, true, 4), // Up
    (13, false, false, 1),   // Forrest Gump
];

/// How Sonarr follows each show.
#[derive(Clone, Copy)]
enum Monitoring {
    /// Every season and new ones.
    All,
    /// One season, nothing new.
    Season(u32),
    /// Episodes not aired yet, and new seasons.
    Future,
    None,
}

/// Sonarr's shows, by TMDB id, with its quality profile id.
const SHOWS: &[(u64, Monitoring, u64)] = &[
    (1396, Monitoring::All, 4),       // Breaking Bad
    (1399, Monitoring::Season(1), 4), // Game of Thrones
    (95396, Monitoring::Future, 5),   // Severance, half its last season still to air
    (66732, Monitoring::None, 1),     // Stranger Things
];

const QUALITY_PROFILES: &[(u64, &str)] = &[(1, "Any"), (4, "HD-1080p"), (5, "Ultra-HD")];

pub fn radarr(catalogue: Arc<Catalogue>) -> Router {
    Router::new()
        .route("/api/v3/qualityprofile", get(quality_profiles))
        .route("/api/v3/movie", get(movies))
        .fallback(not_found)
        .with_state(catalogue)
}

pub fn sonarr(catalogue: Arc<Catalogue>) -> Router {
    Router::new()
        .route("/api/v3/qualityprofile", get(quality_profiles))
        .route("/api/v3/series", get(series))
        .route("/api/v3/episode", get(episodes))
        .fallback(not_found)
        .with_state(catalogue)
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

async fn movies(State(catalogue): State<Arc<Catalogue>>, headers: HeaderMap) -> Response {
    if let Err(refused) = authorized(&headers) {
        return refused;
    }
    let movies: Vec<Value> = (1..)
        .zip(FILMS)
        .filter_map(|(id, &(tmdb_id, has_file, monitored, profile))| {
            let film = catalogue.film(tmdb_id)?;
            Some(json!({
                "id": id,
                "title": film.title,
                "year": film.year(),
                "tmdbId": film.tmdb_id,
                "imdbId": film.imdb_id,
                "monitored": monitored,
                "hasFile": has_file,
                "qualityProfileId": profile,
                "status": "released",
            }))
        })
        .collect();
    Json(movies).into_response()
}

/// Sonarr's series id is its place in [`SHOWS`], from 1.
fn shows(catalogue: &Catalogue) -> impl Iterator<Item = (u64, &Show, Monitoring, u64)> {
    (1..)
        .zip(SHOWS)
        .filter_map(|(id, &(tmdb_id, monitoring, profile))| {
            Some((id, catalogue.show(tmdb_id)?, monitoring, profile))
        })
}

async fn series(State(catalogue): State<Arc<Catalogue>>, headers: HeaderMap) -> Response {
    if let Err(refused) = authorized(&headers) {
        return refused;
    }
    let series: Vec<Value> = shows(&catalogue)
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
            })
        })
        .collect();
    Json(series).into_response()
}

async fn episodes(
    State(catalogue): State<Arc<Catalogue>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if let Err(refused) = authorized(&headers) {
        return refused;
    }
    let wanted: Option<u64> = params.get("seriesId").and_then(|id| id.parse().ok());
    let Some((series_id, show, monitoring, _)) =
        shows(&catalogue).find(|(id, ..)| Some(*id) == wanted)
    else {
        return (StatusCode::NOT_FOUND, "no such series").into_response();
    };
    let mut episodes = Vec::new();
    for season in &show.seasons {
        for episode in &season.episodes {
            let monitored = match monitoring {
                Monitoring::All => true,
                Monitoring::Season(number) => season.number == number,
                Monitoring::Future => episode.air > catalogue.today,
                Monitoring::None => false,
            };
            episodes.push(json!({
                "id": series_id * 10_000 + u64::from(season.number) * 100
                    + u64::from(episode.number),
                "seriesId": series_id,
                "seasonNumber": season.number,
                "episodeNumber": episode.number,
                "title": episode.name,
                "airDate": episode.air.to_string(),
                "monitored": monitored,
                "hasFile": false,
            }));
        }
    }
    Json(episodes).into_response()
}

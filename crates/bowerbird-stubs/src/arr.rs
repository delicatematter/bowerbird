//! Radarr's and Sonarr's v3 API: the reads `bowerbird-takeover` makes, over the
//! catalogue's Radarr and Sonarr lists.

use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::{Value, json};

use crate::catalogue::{Catalogue, Monitoring, Show};
use crate::not_found::not_found;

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
        .zip(&catalogue.radarr)
        .filter_map(|(id, listed)| {
            let film = catalogue.film(listed.tmdb_id)?;
            Some(json!({
                "id": id,
                "title": film.title,
                "year": film.year(),
                "tmdbId": film.tmdb_id,
                "imdbId": film.imdb_id,
                "monitored": listed.monitored,
                "hasFile": listed.has_file,
                "qualityProfileId": listed.profile,
                "status": "released",
            }))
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
                "hasFile": episode.on_disk,
            }));
        }
    }
    Json(episodes).into_response()
}

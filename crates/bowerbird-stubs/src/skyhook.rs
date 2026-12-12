//! Sonarr's Skyhook under `/skyhook/v1/tvdb`: the calls `bowerbird-skyhook` makes, over the
//! catalogue's shows, then the answers recorded from the real service for any it lacks.

use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::{Value, json};

use crate::catalogue::{Catalogue, Show};
use crate::recorded_metadata::{self, Service};
use crate::tmdb_fixtures::slug;

/// Where `skyhook.url` points, under the TMDB Stub's address.
pub const PREFIX: &str = "/skyhook/v1/tvdb";

pub fn router(catalogue: Arc<Catalogue>) -> Router {
    Router::new()
        .route("/search/{language}/", get(search))
        .route("/shows/{language}/{id}", get(show))
        .fallback(crate::not_found::not_found)
        .with_state(catalogue)
}

async fn search(
    State(catalogue): State<Arc<Catalogue>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let term = params.get("term").map_or("", String::as_str).trim();
    let found: Vec<&Show> = match term.split_once(':') {
        Some(("tvdb", id)) => by(&catalogue, |show| show.tvdb_id.to_string() == id),
        Some(("tmdb", id)) => by(&catalogue, |show| show.tmdb_id.to_string() == id),
        Some(("imdb", id)) => by(&catalogue, |show| show.imdb_id == id),
        _ => catalogue.search_shows(term, None),
    };
    if !found.is_empty() {
        let host = host(&headers);
        let shows: Vec<Value> = found.iter().map(|show| summary(show, &host)).collect();
        return Json(json!(shows)).into_response();
    }
    let name = format!("search_{}.json", slug(term));
    recorded_metadata::get(Service::Skyhook, &name)
        .unwrap_or_else(|| Json(json!([])).into_response())
}

async fn show(
    State(catalogue): State<Arc<Catalogue>>,
    headers: HeaderMap,
    Path((_language, id)): Path<(String, String)>,
) -> Response {
    if let Some(show) = catalogue
        .shows
        .iter()
        .find(|show| show.tvdb_id.to_string() == id)
    {
        let mut body = summary(show, &host(&headers));
        if let Value::Object(fields) = &mut body {
            fields.insert("episodes".into(), episodes(show));
        }
        return Json(body).into_response();
    }
    let digits = !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
    let recorded = digits
        .then(|| recorded_metadata::get(Service::Skyhook, &format!("show_{id}.json")))
        .flatten();
    recorded.unwrap_or_else(|| {
        let body = json!({
            "message": "NotFound",
            "description": format!("thetvdb.com does not have a series with the tvdbid {id}"),
        });
        (StatusCode::NOT_FOUND, Json(body)).into_response()
    })
}

fn by(catalogue: &Catalogue, matches: impl Fn(&Show) -> bool) -> Vec<&Show> {
    catalogue
        .shows
        .iter()
        .filter(|show| matches(show))
        .collect()
}

/// The address the caller used, so a poster points back at this server.
fn host(headers: &HeaderMap) -> String {
    headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("localhost")
        .to_owned()
}

fn summary(show: &Show, host: &str) -> Value {
    let facts = show.facts;
    let status = if show.airing { "Continuing" } else { "Ended" };
    let aliases: Vec<Value> = show
        .aliases
        .iter()
        .map(|title| json!({"title": title}))
        .collect();
    json!({
        "tvdbId": show.tvdb_id,
        "title": show.name,
        "overview": format!("{} is a show in the Bowerbird stub catalogue.", show.name),
        "firstAired": show.first_air.to_string(),
        "tmdbId": show.tmdb_id,
        "imdbId": show.imdb_id,
        "status": status,
        "runtime": runtime(show),
        "network": facts.studio,
        "originalLanguage": three_letters(facts.language, LANGUAGES),
        "originalCountry": three_letters(facts.country, COUNTRIES),
        "genres": facts.genres,
        "alternativeTitles": aliases,
        "images": [{
            "coverType": "Poster",
            "url": format!("http://{host}/t/p/w342/bowerbird-stub-tv-{}.svg", show.tmdb_id),
        }],
        "seasons": show.seasons.iter().map(|s| json!({"seasonNumber": s.number})).collect::<Vec<_>>(),
    })
}

/// TheTVDB's lowercase three-letter codes for the catalogue's two-letter ones.
const LANGUAGES: &[(&str, &str)] = &[("en", "eng"), ("fr", "fra"), ("ja", "jpn"), ("ko", "kor")];
const COUNTRIES: &[(&str, &str)] = &[("US", "usa"), ("FR", "fra"), ("JP", "jpn"), ("KR", "kor")];

fn three_letters(code: &str, table: &[(&str, &'static str)]) -> Option<&'static str> {
    table
        .iter()
        .find(|(two, _)| *two == code)
        .map(|(_, three)| *three)
}

/// As the TMDB Stub's: an episode's Releases are a tenth of a film's size.
fn runtime(show: &Show) -> u32 {
    if show.anime { 24 } else { 12 }
}

fn episodes(show: &Show) -> Value {
    let mut absolute = 0;
    let episodes: Vec<Value> = show
        .seasons
        .iter()
        .flat_map(|season| &season.episodes)
        .map(|episode| {
            absolute += 1;
            json!({
                "seasonNumber": episode.season,
                "episodeNumber": episode.number,
                "absoluteEpisodeNumber": absolute,
                "title": episode.name,
                "airDate": episode.air.to_string(),
                "runtime": runtime(show),
            })
        })
        .collect();
    json!(episodes)
}

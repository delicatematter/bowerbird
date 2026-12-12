//! Radarr's metadata service under `/radarr/v1`: the calls `bowerbird-radarr-metadata`
//! makes, over the catalogue's films, then the answers recorded from the real service for
//! any it lacks.

use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::{Value, json};

use crate::catalogue::{Catalogue, Film};
use crate::recorded_metadata::{self, Service};
use crate::tmdb_fixtures::slug;

/// Where `radarr_metadata.url` points, under the TMDB Stub's address.
pub const PREFIX: &str = "/radarr/v1";

pub fn router(catalogue: Arc<Catalogue>) -> Router {
    Router::new()
        .route("/search", get(search))
        .route("/movie/{id}", get(movie))
        .route("/movie/imdb/{id}", get(by_imdb))
        .fallback(crate::not_found::not_found)
        .with_state(catalogue)
}

async fn search(
    State(catalogue): State<Arc<Catalogue>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let query = params.get("q").map_or("", String::as_str).trim();
    let year: Option<i16> = params.get("year").and_then(|year| year.parse().ok());
    let found = catalogue.search_films(query, year);
    if !found.is_empty() {
        let host = host(&headers);
        let films: Vec<Value> = found.iter().map(|film| body(film, &host)).collect();
        return Json(json!(films)).into_response();
    }
    let mut name = format!("search_{}", slug(query));
    if let Some(year) = year {
        name.push_str(&format!("_{year}"));
    }
    recorded_metadata::get(Service::Radarr, &format!("{name}.json"))
        .unwrap_or_else(|| Json(json!([])).into_response())
}

async fn movie(
    State(catalogue): State<Arc<Catalogue>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Some(film) = id.parse().ok().and_then(|id| catalogue.film(id)) {
        return Json(body(film, &host(&headers))).into_response();
    }
    let digits = !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
    digits
        .then(|| recorded_metadata::get(Service::Radarr, &format!("movie_{id}.json")))
        .flatten()
        .unwrap_or_else(|| StatusCode::NOT_FOUND.into_response())
}

async fn by_imdb(
    State(catalogue): State<Arc<Catalogue>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let host = host(&headers);
    let found: Vec<Value> = catalogue
        .films
        .iter()
        .filter(|film| film.imdb_id == id)
        .map(|film| body(film, &host))
        .collect();
    if !found.is_empty() {
        return Json(json!(found)).into_response();
    }
    recorded_metadata::get(Service::Radarr, &format!("movie_imdb_{}.json", slug(&id)))
        .unwrap_or_else(|| Json(json!([])).into_response())
}

fn host(headers: &HeaderMap) -> String {
    headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("localhost")
        .to_owned()
}

fn body(film: &Film, host: &str) -> Value {
    let facts = film.facts;
    let timestamp = |date: jiff::civil::Date| format!("{date}T00:00:00Z");
    json!({
        "TmdbId": film.tmdb_id,
        "ImdbId": film.imdb_id,
        "Title": film.title,
        "OriginalTitle": film.title,
        "Overview": format!("{} ({}) is a film in the Bowerbird stub catalogue.", film.title, film.year()),
        "Year": film.year(),
        "Runtime": 120,
        "InCinema": timestamp(film.cinema),
        "DigitalRelease": timestamp(film.digital()),
        "Genres": facts.genres,
        "Keywords": facts.keywords,
        "Studio": facts.studio,
        "OriginalLanguage": facts.language,
        "AlternativeTitles": [],
        "Images": [{
            "CoverType": "Poster",
            "Url": format!("http://{host}/t/p/w342/bowerbird-stub-movie-{}.svg", film.tmdb_id),
        }],
    })
}

//! TMDB's v3 API under `/3`: the calls `bowerbird-tmdb` makes, and the season route.

use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::{Map, Value, json};

use crate::catalogue::{Catalogue, Facts, Film, Season, Show};
use crate::not_found::not_found;

type Params = Query<HashMap<String, String>>;

pub fn router(catalogue: Arc<Catalogue>) -> Router {
    Router::new()
        .route("/3/search/movie", get(search_movie))
        .route("/3/search/tv", get(search_tv))
        .route("/3/movie/{id}", get(movie))
        .route("/3/tv/{id}", get(tv))
        .route("/3/tv/{id}/season/{season}", get(tv_season))
        .route("/3/find/{id}", get(find))
        .route("/t/p/{size}/{file}", get(poster))
        .fallback(not_found)
        .with_state(catalogue)
}

/// Any key in either form passes; none is refused as TMDB refuses it, so a missing
/// `tmdb.api_key` shows up against the stub too.
pub(crate) fn authorized(
    headers: &HeaderMap,
    params: &HashMap<String, String>,
) -> Result<(), Response> {
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("Bearer ") && value.len() > 7);
    let key = params.get("api_key").is_some_and(|key| !key.is_empty());
    if bearer || key {
        return Ok(());
    }
    Err(tmdb_error(
        StatusCode::UNAUTHORIZED,
        7,
        "Invalid API key: You must be granted a valid key.",
    ))
}

fn tmdb_error(status: StatusCode, code: u32, message: &str) -> Response {
    let body = json!({"success": false, "status_code": code, "status_message": message});
    (status, Json(body)).into_response()
}

/// Poster paths are `/bowerbird-stub-movie-<id>.svg` and `/bowerbird-stub-tv-<id>.svg`.
const POSTER_PREFIX: &str = "bowerbird-stub-";

/// TMDB's image host, `/t/p/<size>/<path>`: one drawn poster per catalogue entry, any
/// size. Unknown names are a 404, so the UI's fallback can be seen too.
async fn poster(
    State(catalogue): State<Arc<Catalogue>>,
    Path((_size, file)): Path<(String, String)>,
) -> Response {
    let entry = file
        .strip_prefix(POSTER_PREFIX)
        .and_then(|rest| rest.strip_suffix(".svg"))
        .and_then(|rest| rest.split_once('-'));
    let drawn = match entry {
        Some(("movie", id)) => id
            .parse()
            .ok()
            .and_then(|id| catalogue.film(id))
            .map(|film| crate::poster::svg(film.title, film.year())),
        Some(("tv", id)) => id
            .parse()
            .ok()
            .and_then(|id| catalogue.show(id))
            .map(|show| crate::poster::svg(show.name, show.year())),
        _ => None,
    };
    match drawn {
        Some(svg) => ([(header::CONTENT_TYPE, "image/svg+xml")], svg).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

pub(crate) fn missing() -> Response {
    tmdb_error(
        StatusCode::NOT_FOUND,
        34,
        "The resource you requested could not be found.",
    )
}

fn year(params: &HashMap<String, String>, keys: &[&str]) -> Option<i16> {
    keys.iter().find_map(|key| params.get(*key)?.parse().ok())
}

fn page(results: Vec<Value>) -> Json<Value> {
    let total = results.len();
    Json(json!({
        "page": 1,
        "results": results,
        "total_pages": 1,
        "total_results": total,
    }))
}

async fn search_movie(
    State(catalogue): State<Arc<Catalogue>>,
    headers: HeaderMap,
    Query(params): Params,
) -> Response {
    if let Err(refused) = authorized(&headers, &params) {
        return refused;
    }
    let query = params.get("query").map_or("", String::as_str);
    let year = year(&params, &["year", "primary_release_year"]);
    let found = catalogue.search_films(query, year);
    page(found.into_iter().map(film_result).collect()).into_response()
}

async fn search_tv(
    State(catalogue): State<Arc<Catalogue>>,
    headers: HeaderMap,
    Query(params): Params,
) -> Response {
    if let Err(refused) = authorized(&headers, &params) {
        return refused;
    }
    let query = params.get("query").map_or("", String::as_str);
    let year = year(&params, &["first_air_date_year", "year"]);
    let found = catalogue.search_shows(query, year);
    page(found.into_iter().map(show_result).collect()).into_response()
}

async fn movie(
    State(catalogue): State<Arc<Catalogue>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(params): Params,
) -> Response {
    if let Err(refused) = authorized(&headers, &params) {
        return refused;
    }
    let Some(film) = id.parse().ok().and_then(|id| catalogue.film(id)) else {
        return missing();
    };
    let mut fields = fields(film_result(film));
    fields.insert("imdb_id".into(), json!(film.imdb_id));
    fields.insert("runtime".into(), json!(120));
    let facts = film.facts;
    fields.insert("genres".into(), named(facts.genres));
    fields.insert("original_language".into(), json!(facts.language));
    fields.insert(
        "production_companies".into(),
        named(&non_empty(facts.studio)),
    );
    let countries: Vec<Value> = non_empty(facts.country)
        .iter()
        .map(|country| json!({"iso_3166_1": country}))
        .collect();
    fields.insert("production_countries".into(), json!(countries));
    for appended in appended(&params) {
        match appended {
            "external_ids" => {
                fields.insert("external_ids".into(), json!({"imdb_id": film.imdb_id}));
            }
            "release_dates" => {
                let release = |date: jiff::civil::Date, kind: u8| json!({"type": kind, "release_date": format!("{date}T00:00:00.000Z")});
                let dates = json!({"results": [{
                    "iso_3166_1": "US",
                    "release_dates": [release(film.cinema, 3), release(film.digital(), 4)],
                }]});
                fields.insert("release_dates".into(), dates);
            }
            "keywords" => {
                fields.insert(
                    "keywords".into(),
                    json!({"keywords": named(facts.keywords)}),
                );
            }
            _ => {}
        }
    }
    Json(Value::Object(fields)).into_response()
}

async fn tv(
    State(catalogue): State<Arc<Catalogue>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(params): Params,
) -> Response {
    if let Err(refused) = authorized(&headers, &params) {
        return refused;
    }
    let Some(show) = id.parse().ok().and_then(|id| catalogue.show(id)) else {
        return missing();
    };
    let mut fields = fields(show_result(show));
    let seasons: Vec<Value> = show
        .seasons
        .iter()
        .map(|season| {
            json!({
                "season_number": season.number,
                "name": format!("Season {}", season.number),
                "episode_count": season.episodes.len(),
                "air_date": season.episodes.first().map(|e| e.air.to_string()),
            })
        })
        .collect();
    fields.insert("number_of_seasons".into(), json!(show.seasons.len()));
    fields.insert("seasons".into(), json!(seasons));
    let status = if show.airing {
        "Returning Series"
    } else {
        "Ended"
    };
    fields.insert("status".into(), json!(status));
    fields.insert("in_production".into(), json!(show.airing));
    let facts: Facts = show.facts;
    fields.insert("genres".into(), named(facts.genres));
    fields.insert("original_language".into(), json!(facts.language));
    fields.insert("networks".into(), named(&non_empty(facts.studio)));
    fields.insert("origin_country".into(), json!(non_empty(facts.country)));
    for appended in appended(&params) {
        if appended == "external_ids" {
            fields.insert("external_ids".into(), external_ids(show));
        } else if appended == "keywords" {
            fields.insert("keywords".into(), json!({"results": named(facts.keywords)}));
        } else if appended == "alternative_titles" {
            let titles: Vec<Value> = show
                .aliases
                .iter()
                .map(|title| json!({"iso_3166_1": "JP", "title": title, "type": "Romaji"}))
                .collect();
            fields.insert("alternative_titles".into(), json!({"results": titles}));
        } else if let Some(season) = appended
            .strip_prefix("season/")
            .and_then(|number| number.parse().ok())
            .and_then(|number| show.season(number))
        {
            fields.insert(appended.to_owned(), season_body(show, season));
        }
    }
    Json(Value::Object(fields)).into_response()
}

async fn tv_season(
    State(catalogue): State<Arc<Catalogue>>,
    Path((id, season)): Path<(String, String)>,
    headers: HeaderMap,
    Query(params): Params,
) -> Response {
    if let Err(refused) = authorized(&headers, &params) {
        return refused;
    }
    let show = id.parse().ok().and_then(|id| catalogue.show(id));
    let season = season.parse().ok();
    match (show, season) {
        (Some(show), Some(number)) => match show.season(number) {
            Some(season) => Json(season_body(show, season)).into_response(),
            None => missing(),
        },
        _ => missing(),
    }
}

async fn find(
    State(catalogue): State<Arc<Catalogue>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(params): Params,
) -> Response {
    if let Err(refused) = authorized(&headers, &params) {
        return refused;
    }
    let source = params.get("external_source").map_or("", String::as_str);
    let (films, shows): (Vec<Value>, Vec<Value>) = match source {
        "imdb_id" => (
            catalogue
                .films
                .iter()
                .filter(|film| film.imdb_id == id)
                .map(film_result)
                .collect(),
            catalogue
                .shows
                .iter()
                .filter(|show| show.imdb_id == id)
                .map(show_result)
                .collect(),
        ),
        "tvdb_id" => (
            Vec::new(),
            catalogue
                .shows
                .iter()
                .filter(|show| show.tvdb_id.to_string() == id)
                .map(show_result)
                .collect(),
        ),
        _ => (Vec::new(), Vec::new()),
    };
    Json(json!({"movie_results": films, "tv_results": shows})).into_response()
}

fn appended(params: &HashMap<String, String>) -> Vec<&str> {
    params
        .get("append_to_response")
        .map(|list| list.split(',').map(str::trim).collect())
        .unwrap_or_default()
}

/// Only ever given a `json!` object literal.
fn fields(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

fn film_result(film: &Film) -> Value {
    json!({
        "id": film.tmdb_id,
        "title": film.title,
        "original_title": film.title,
        "release_date": film.cinema.to_string(),
        "overview": format!("{} ({}) is a film in the Bowerbird stub catalogue.", film.title, film.year()),
        "poster_path": format!("/{POSTER_PREFIX}movie-{}.svg", film.tmdb_id),
        "adult": false,
    })
}

fn show_result(show: &Show) -> Value {
    json!({
        "id": show.tmdb_id,
        "name": show.name,
        "original_name": show.name,
        "first_air_date": show.first_air.to_string(),
        "overview": format!("{} is a show in the Bowerbird stub catalogue.", show.name),
        "poster_path": format!("/{POSTER_PREFIX}tv-{}.svg", show.tmdb_id),
    })
}

/// TMDB's `[{"id", "name"}]` for genres, keywords, companies and networks.
fn named(names: &[&str]) -> Value {
    let list: Vec<Value> = names
        .iter()
        .zip(1..)
        .map(|(name, id)| json!({"id": id, "name": name}))
        .collect();
    json!(list)
}

fn non_empty(text: &'static str) -> Vec<&'static str> {
    if text.is_empty() {
        Vec::new()
    } else {
        vec![text]
    }
}

fn external_ids(show: &Show) -> Value {
    json!({"imdb_id": show.imdb_id, "tvdb_id": show.tvdb_id})
}

/// An episode's Releases are a tenth of a film's two hours in size, so a tenth in running
/// time measures them the same per hour; an anime one, a bit over a film's per hour.
fn season_body(show: &Show, season: &Season) -> Value {
    let runtime = if show.anime { 24 } else { 12 };
    let episodes: Vec<Value> = season
        .episodes
        .iter()
        .map(|episode| {
            json!({
                "season_number": episode.season,
                "episode_number": episode.number,
                "name": episode.name,
                "air_date": episode.air.to_string(),
                "runtime": runtime,
            })
        })
        .collect();
    json!({
        "season_number": season.number,
        "name": format!("Season {}", season.number),
        "air_date": season.episodes.first().map(|e| e.air.to_string()),
        "episodes": episodes,
    })
}

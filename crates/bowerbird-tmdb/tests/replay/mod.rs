//! Serves the answers `record.rs` recorded from the real TMDB, by the name
//! [`fixture_name`] gives each call.
#![allow(dead_code, reason = "each test file uses part of this module")]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use serde_json::json;

pub fn recorded() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/recorded")
}

/// A TMDB at `http://<addr>/3` answering from [`recorded`].
pub async fn serve() -> String {
    let app = Router::new().fallback(replay).with_state(recorded());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/3", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

async fn replay(
    State(dir): State<PathBuf>,
    uri: Uri,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.len() > "Bearer ".len() && value.starts_with("Bearer "));
    if !bearer && params.get("api_key").is_none_or(String::is_empty) {
        return tmdb_error(StatusCode::UNAUTHORIZED, 7, "Invalid API key");
    }
    let Some(name) = fixture_name(uri.path(), &params) else {
        return (StatusCode::NOT_FOUND, format!("not recorded: {uri}")).into_response();
    };
    match tokio::fs::read(dir.join(&name)).await {
        Ok(body) => ([(header::CONTENT_TYPE, "application/json")], body).into_response(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => tmdb_error(
            StatusCode::NOT_FOUND,
            34,
            "The resource you requested could not be found.",
        ),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response(),
    }
}

fn tmdb_error(status: StatusCode, code: u32, message: &str) -> Response {
    let body = json!({"success": false, "status_code": code, "status_message": message});
    (status, axum::Json(body)).into_response()
}

/// The file a TMDB call's answer is recorded in, from what Bowerbird's TMDB client asks;
/// `None` for a call it never makes. Only the parameters that change the answer count,
/// so a credential in the query never reaches a file name.
pub fn fixture_name(path: &str, params: &HashMap<String, String>) -> Option<String> {
    let path = path.strip_prefix("/3/")?;
    let segments: Vec<&str> = path.split('/').collect();
    let name = match segments.as_slice() {
        ["search", kind @ ("movie" | "tv")] => {
            let mut name = format!("search_{kind}_{}", slug(params.get("query")?));
            let year = params
                .get("year")
                .or_else(|| params.get("first_air_date_year"));
            if let Some(year) = year {
                name.push('_');
                name.push_str(&slug(year));
            }
            name
        }
        ["movie", id] => format!("movie_{}", digits(id)?),
        ["find", id] => format!("find_{}", slug(id)),
        ["tv", id] => {
            let id = digits(id)?;
            let seasons: Vec<&str> = params
                .get("append_to_response")
                .map(|list| {
                    list.split(',')
                        .filter_map(|item| item.trim().strip_prefix("season/"))
                        .collect()
                })
                .unwrap_or_default();
            // The client appends contiguous ranges, so the ends name the list.
            match (seasons.first(), seasons.last()) {
                (Some(first), Some(last)) => {
                    format!("tv_{id}_seasons_{}-{}", digits(first)?, digits(last)?)
                }
                _ => format!("tv_{id}"),
            }
        }
        _ => return None,
    };
    Some(format!("{name}.json"))
}

fn digits(text: &str) -> Option<&str> {
    (!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())).then_some(text)
}

/// Lowercase ASCII letters and digits, anything else one `_`.
fn slug(text: &str) -> String {
    let mut slug = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('_') {
            slug.push('_');
        }
    }
    while slug.ends_with('_') {
        slug.pop();
    }
    slug
}

#[test]
fn each_call_the_client_makes_has_one_name() {
    let params = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    };
    let cases = [
        (
            "/3/search/tv",
            params(&[("query", "The Office"), ("api_key", "k3y")]),
            Some("search_tv_the_office.json"),
        ),
        (
            "/3/search/movie",
            params(&[("query", "Fast & Furious"), ("year", "2009")]),
            Some("search_movie_fast_furious_2009.json"),
        ),
        (
            "/3/search/tv",
            params(&[("query", "Amélie"), ("first_air_date_year", "2001")]),
            Some("search_tv_am_lie_2001.json"),
        ),
        (
            "/3/tv/456",
            params(&[("append_to_response", "external_ids,alternative_titles")]),
            Some("tv_456.json"),
        ),
        (
            "/3/tv/456",
            params(&[("append_to_response", "season/20,season/21,season/37")]),
            Some("tv_456_seasons_20-37.json"),
        ),
        ("/3/movie/194", params(&[]), Some("movie_194.json")),
        (
            "/3/find/tt99021191",
            params(&[]),
            Some("find_tt0211915.json"),
        ),
        ("/3/movie/../../etc", params(&[]), None),
        ("/3/tv/1/season/1", params(&[]), None),
        ("/3/search/tv", params(&[]), None),
    ];
    for (path, params, expected) in cases {
        assert_eq!(fixture_name(path, &params).as_deref(), expected, "{path}");
    }
}

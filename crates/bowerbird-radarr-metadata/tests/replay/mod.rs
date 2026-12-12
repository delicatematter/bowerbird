//! Serves the answers recorded from Radarr's metadata service
//! (`tests/fixtures/recorded/README.md`).

use std::collections::HashMap;

use axum::Router;
use axum::extract::{Path, Query};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

fn read(name: &str) -> Option<Vec<u8>> {
    let path = format!(
        "{}/tests/fixtures/recorded/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(path).ok()
}

/// The recorded answer `name`, or the recorded `unknown` one with its status.
fn recorded(name: &str, unknown: &str, status: StatusCode) -> Response {
    let (status, body) = match read(name) {
        Some(body) => (StatusCode::OK, body),
        None => (status, read(unknown).unwrap()),
    };
    (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
}

/// Radarr's metadata service at the returned URL.
pub async fn serve() -> String {
    let app = Router::new()
        .route(
            "/search",
            get(|Query(params): Query<HashMap<String, String>>| async move {
                let query = params.get("q").map_or("", String::as_str);
                let mut name = format!("search_{}", query.to_lowercase().replace(' ', "_"));
                if let Some(year) = params.get("year") {
                    name.push_str(&format!("_{year}"));
                }
                recorded(
                    &format!("{name}.json"),
                    "search_unknown.json",
                    StatusCode::OK,
                )
            }),
        )
        .route(
            "/movie/{id}",
            get(|Path(id): Path<u64>| async move {
                recorded(
                    &format!("movie_{id}.json"),
                    "movie_unknown",
                    StatusCode::NOT_FOUND,
                )
            }),
        )
        .route(
            "/movie/imdb/{id}",
            get(|Path(id): Path<String>| async move {
                match read(&format!("movie_imdb_{id}.json")) {
                    Some(body) => {
                        ([(header::CONTENT_TYPE, "application/json")], body).into_response()
                    }
                    None => (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("not recorded: {id}"),
                    )
                        .into_response(),
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

//! Serves the answers recorded from the real Skyhook (`tests/fixtures/recorded/README.md`).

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

/// A Skyhook at the returned URL.
pub async fn serve() -> String {
    let app = Router::new()
        .route(
            "/search/{language}/",
            get(|Query(params): Query<HashMap<String, String>>| async move {
                let term = params.get("term").map_or("", String::as_str);
                let name = term.to_lowercase().replace([' ', ':'], "_");
                recorded(
                    &format!("search_{name}.json"),
                    "search_unknown.json",
                    StatusCode::OK,
                )
            }),
        )
        .route(
            "/shows/{language}/{id}",
            get(|Path((_, id)): Path<(String, u64)>| async move {
                recorded(
                    &format!("show_{id}.json"),
                    "show_unknown.json",
                    StatusCode::NOT_FOUND,
                )
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

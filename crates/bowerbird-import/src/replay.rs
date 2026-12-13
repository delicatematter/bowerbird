//! Serves recorded Sonarr and Radarr answers
//! (`tests/fixtures/recorded/README.md`): `/<source>/api/v3/<endpoint>` is
//! `<source>/<endpoint>.json`, and `?seriesId=N` is `<source>/<endpoint>_N.json`.
//! It lives in `src/` rather than `tests/replay/` because `Arr` is crate-private.

use std::collections::HashMap;

use axum::Router;
use axum::extract::{Path, Query};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::get;

fn read(source: &str, name: &str) -> Option<Vec<u8>> {
    let path = format!(
        "{}/tests/fixtures/recorded/{source}/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(path).ok()
}

/// A Sonarr at `<returned>/sonarr` and a Radarr at `<returned>/radarr`.
pub async fn serve() -> String {
    let app = Router::new().route(
        "/{source}/api/v3/{endpoint}",
        get(
            |Path((source, endpoint)): Path<(String, String)>,
             Query(params): Query<HashMap<String, String>>| async move {
                let name = match params.get("seriesId") {
                    Some(id) => format!("{endpoint}_{id}"),
                    None => endpoint,
                };
                match read(&source, &name) {
                    Some(body) => (
                        StatusCode::OK,
                        [(header::CONTENT_TYPE, "application/json")],
                        body,
                    )
                        .into_response(),
                    None => StatusCode::NOT_FOUND.into_response(),
                }
            },
        ),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

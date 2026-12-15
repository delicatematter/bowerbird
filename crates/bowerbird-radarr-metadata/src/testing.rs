//! Serves the answers recorded from Radarr's metadata service
//! (`tests/fixtures/recorded/README.md`), for this and other crates' tests.

use std::path::Path;

use axum::http::StatusCode;
use axum::response::IntoResponse as _;
use bowerbird_http::testing::{Answer, Call, replay};

/// Radarr's metadata service at the returned URL.
#[allow(
    clippy::expect_used,
    reason = "for tests: a replay that fails fails one"
)]
pub async fn serve() -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/recorded");
    replay(dir, answer).await.expect("replay")
}

/// The recorded answer to `call`, with the status the real service gives.
pub fn answer(call: &Call) -> Answer {
    let segments: Vec<&str> = call.path.split('/').collect();
    let (name, unknown, status) = match segments.as_slice() {
        ["", "search"] => {
            let query = call.query.get("q").map_or("", String::as_str);
            let mut name = format!("search_{}", query.to_lowercase().replace(' ', "_"));
            if let Some(year) = call.query.get("year") {
                name.push_str(&format!("_{year}"));
            }
            (
                format!("{name}.json"),
                "search_unknown.json",
                StatusCode::OK,
            )
        }
        ["", "movie", id] if id.parse::<u64>().is_ok() => (
            format!("movie_{id}.json"),
            // Recorded without an extension: the real 404 has an empty body.
            "movie_unknown",
            StatusCode::NOT_FOUND,
        ),
        ["", "movie", "imdb", id] => {
            let name = format!("movie_imdb_{id}.json");
            if call.is_recorded(&name) {
                return Answer::Recorded(name, StatusCode::OK);
            }
            let refusal = (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("not recorded: {id}"),
            );
            return Answer::Made(refusal.into_response());
        }
        _ => return Answer::Made(StatusCode::NOT_FOUND.into_response()),
    };
    if call.is_recorded(&name) {
        Answer::Recorded(name, StatusCode::OK)
    } else {
        Answer::Recorded(unknown.into(), status)
    }
}

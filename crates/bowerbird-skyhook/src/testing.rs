//! Serves the answers recorded from the real Skyhook (`tests/fixtures/recorded/README.md`),
//! for this and other crates' tests.

use std::path::Path;

use axum::http::StatusCode;
use axum::response::IntoResponse as _;
use bowerbird_http::testing::{Answer, Call, replay};

/// A Skyhook at the returned URL.
#[allow(
    clippy::expect_used,
    reason = "for tests: a replay that fails fails one"
)]
pub async fn serve() -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/recorded");
    replay(dir, answer).await.expect("replay")
}

/// The recorded answer to `call`, with the status the real Skyhook gives.
pub fn answer(call: &Call) -> Answer {
    let segments: Vec<&str> = call.path.split('/').collect();
    let (name, unknown, status) = match segments.as_slice() {
        ["", "search", _language, ""] => {
            let term = call.query.get("term").map_or("", String::as_str);
            let name = term.to_lowercase().replace([' ', ':'], "_");
            (
                format!("search_{name}.json"),
                "search_unknown.json",
                StatusCode::OK,
            )
        }
        ["", "shows", _language, id] if id.parse::<u64>().is_ok() => (
            format!("show_{id}.json"),
            "show_unknown.json",
            StatusCode::NOT_FOUND,
        ),
        _ => return Answer::Made(StatusCode::NOT_FOUND.into_response()),
    };
    if call.is_recorded(&name) {
        Answer::Recorded(name, StatusCode::OK)
    } else {
        Answer::Recorded(unknown.into(), status)
    }
}

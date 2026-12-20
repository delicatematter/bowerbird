//! A made-up TheTVDB serving `tests/fixtures/tvdb` (its README says what they are), for this
//! and other crates' tests.

use std::path::Path;

use axum::http::{StatusCode, header};
use bowerbird_http::testing::{Answer, Call, replay};

/// The key the made-up TheTVDB signs in.
pub const KEY: &str = "made-up-tvdb-key";
/// The token its sign-in answers, in `login.json`.
pub const TOKEN: &str = "made-up-tvdb-token";

/// A TheTVDB at the returned URL.
#[allow(
    clippy::expect_used,
    reason = "for tests: a replay that fails fails one"
)]
pub async fn serve() -> String {
    replay(fixtures(), answer).await.expect("replay")
}

pub fn fixtures() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tvdb")
}

/// The fixture answering `call`, with the status TheTVDB gives: a sign-in with any key
/// but [`KEY`] is refused, and so is any other call without [`TOKEN`].
pub fn answer(call: &Call) -> Answer {
    let recorded = |name: &str| Answer::Recorded(name.to_owned(), StatusCode::OK);
    let segments: Vec<&str> = call.path.split('/').collect();
    if segments.as_slice() == ["", "login"] {
        let body: serde_json::Value = serde_json::from_slice(&call.body).unwrap_or_default();
        return if body["apikey"] == KEY {
            recorded("login.json")
        } else {
            Answer::Recorded("login_refused.json".into(), StatusCode::UNAUTHORIZED)
        };
    }
    let bearer = call
        .headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok());
    if bearer != Some(&format!("Bearer {TOKEN}")) {
        return Answer::Recorded("unauthorized.json".into(), StatusCode::UNAUTHORIZED);
    }
    let known = |name: String, unknown: &str, status| {
        if call.is_recorded(&name) {
            Answer::Recorded(name, StatusCode::OK)
        } else {
            Answer::Recorded(unknown.to_owned(), status)
        }
    };
    let not_found = || Answer::Recorded("not_found.json".into(), StatusCode::NOT_FOUND);
    let page = call.query.get("page").map_or("0", String::as_str);
    match segments.as_slice() {
        ["", "search"] => {
            let query = call.query.get("query").map_or("", String::as_str);
            let name = query.to_lowercase().replace([' ', ':'], "_");
            known(
                format!("search_{name}.json"),
                "search_unknown.json",
                StatusCode::OK,
            )
        }
        ["", "search", "remoteid", id] => known(
            format!("remoteid_{id}.json"),
            "remoteid_unknown.json",
            StatusCode::OK,
        ),
        ["", "series", "slug", slug] => known(
            format!("series_slug_{slug}.json"),
            "not_found.json",
            StatusCode::NOT_FOUND,
        ),
        ["", "series", id, "extended"] => known(
            format!("series_{id}_extended.json"),
            "not_found.json",
            StatusCode::NOT_FOUND,
        ),
        ["", "series", id, "episodes", order, rest @ ..] => {
            let language = rest
                .first()
                .map(|lang| format!("_{lang}"))
                .unwrap_or_default();
            known(
                format!("series_{id}_episodes_{order}{language}_page_{page}.json"),
                "not_found.json",
                StatusCode::NOT_FOUND,
            )
        }
        _ => not_found(),
    }
}

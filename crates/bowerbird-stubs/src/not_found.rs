use axum::http::{Method, StatusCode, Uri};

/// Every stub's fallback: names the call, so an endpoint a client starts using shows
/// up as a missing stub rather than a puzzling empty answer.
pub async fn not_found(method: Method, uri: Uri) -> (StatusCode, String) {
    tracing::warn!(%method, path = uri.path(), "no stub for this call");
    (
        StatusCode::NOT_FOUND,
        format!("bowerbird-stubs: no stub for {method} {}\n", uri.path()),
    )
}

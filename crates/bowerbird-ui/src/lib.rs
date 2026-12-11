//! The UI's built assets, embedded at compile time and served as the HTTP fallback.

use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

struct Asset {
    path: &'static str,
    content_type: &'static str,
    body: &'static [u8],
}

static ASSETS: &[Asset] = include!(concat!(env!("OUT_DIR"), "/assets.rs"));

const INDEX: &str = "index.html";
/// First path segments the server owns; the app never claims them.
/// Keep in step with `bowerbird_rest::OPERATIONS_PATH`, the `/mcp` mount in `crates/bowerbird/src/serve.rs` `bowerbird_auth::router` and its `API_PREFIXES`.
const SERVER_PREFIXES: &[&str] = &["api", "mcp", "login", "logout"];

/// Serves an embedded file, or `index.html` for any path that could be a client-side route.
/// Mount as the router's fallback so the API routes win.
pub async fn serve(uri: Uri) -> Response {
    match resolve(uri.path()) {
        Some(asset) => {
            // Vite content-hashes everything under `assets/`, so it never changes.
            let cache = if asset.path.starts_with("assets/") {
                "public, max-age=31536000, immutable"
            } else {
                "no-cache"
            };
            (
                [
                    (
                        header::CONTENT_TYPE,
                        HeaderValue::from_static(asset.content_type),
                    ),
                    (header::CACHE_CONTROL, HeaderValue::from_static(cache)),
                    (
                        header::X_CONTENT_TYPE_OPTIONS,
                        HeaderValue::from_static("nosniff"),
                    ),
                ],
                asset.body,
            )
                .into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn resolve(path: &str) -> Option<&'static Asset> {
    let path = path.trim_start_matches('/');
    if let Some(asset) = find(path) {
        return Some(asset);
    }
    // An unknown API path or a missing file is a 404, never the app: a stale script tag or
    // API client would otherwise get HTML back and fail confusingly.
    let first = path.split('/').next().unwrap_or(path);
    let file_name = path.rsplit('/').next().unwrap_or(path);
    if SERVER_PREFIXES.contains(&first) || file_name.contains('.') {
        return None;
    }
    find(INDEX)
}

fn find(path: &str) -> Option<&'static Asset> {
    let path = if path.is_empty() { INDEX } else { path };
    ASSETS.iter().find(|asset| asset.path == path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolved(path: &str) -> Option<&'static str> {
        resolve(path).map(|asset| asset.path)
    }

    #[test]
    fn client_routes_get_the_app() {
        assert_eq!(resolved("/"), Some(INDEX), "root");
        assert_eq!(resolved("/wants/42"), Some(INDEX), "nested route");
        assert_eq!(resolved("/index.html"), Some(INDEX), "explicit index");
    }

    #[test]
    fn api_and_missing_files_are_not_found() {
        assert_eq!(resolved("/api"), None, "api root");
        assert_eq!(resolved("/api/v1/nope"), None, "unknown api route");
        assert_eq!(resolved("/mcp/x"), None, "mcp");
        assert_eq!(resolved("/assets/gone-1234.js"), None, "missing asset");
    }
}

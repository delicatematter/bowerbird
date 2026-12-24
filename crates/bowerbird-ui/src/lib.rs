//! The UI's built assets, embedded at compile time and served as the HTTP fallback.

use std::sync::LazyLock;

use axum::http::{HeaderName, HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

struct Asset {
    path: &'static str,
    content_type: &'static str,
    body: &'static [u8],
}

static ASSETS: &[Asset] = include!(concat!(env!("OUT_DIR"), "/assets.rs"));

const INDEX: &str = "index.html";
/// The Session sits in local storage, so only the app's own Adapters may run. Posters come
/// from the metadata sources' https image hosts; the stylesheet's icons are `data:` SVGs.
const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; img-src 'self' https: data:; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; form-action 'self'";
/// First path segments the server owns and does not answer whole; the app never claims
/// them. `/api` and `/mcp` answer every path under them, so none reaches here. Keep in
/// step with `bowerbird_auth::AUTH_PATH`; `.well-known` holds MCP login's metadata.
const SERVER_PREFIXES: &[&str] = &["auth", ".well-known"];
/// Names the UI this binary holds, so an open tab learns of a newer one (`ui/src/newer-ui.ts`).
const UI_HEADER: HeaderName = HeaderName::from_static("x-bowerbird-ui");
static ENTRY: LazyLock<Option<HeaderValue>> = LazyLock::new(|| {
    let html = std::str::from_utf8(find(INDEX)?.body).ok()?;
    HeaderValue::from_str(entry_script(html)?).ok()
});
/// Vite's output folder.
const ASSET_DIR: &str = "assets";

/// Serves an embedded file, or `index.html` for any path that could be a client-side route.
/// Mount as the router's fallback so the API routes win.
pub async fn serve(uri: Uri) -> Response {
    match resolve(uri.path()) {
        Some(asset) => {
            // Vite content-hashes everything under `assets/`, so it never changes.
            let cache = if first_segment(asset.path) == ASSET_DIR {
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
                    // No page is framed, so MCP login's Allow cannot be clickjacked.
                    (header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY")),
                    (
                        header::CONTENT_SECURITY_POLICY,
                        HeaderValue::from_static(CONTENT_SECURITY_POLICY),
                    ),
                    // A poster's request would otherwise name this instance to its host.
                    (
                        header::REFERRER_POLICY,
                        HeaderValue::from_static("no-referrer"),
                    ),
                ],
                asset.body,
            )
                .into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Adds [`UI_HEADER`] to an answer. Mount around every route.
pub async fn name_ui(mut response: Response) -> Response {
    if let Some(entry) = &*ENTRY {
        response.headers_mut().insert(UI_HEADER, entry.clone());
    }
    response
}

/// The address of the page's one script. Vite hashes the whole bundle into it, styles
/// included. The placeholder page has none.
fn entry_script(html: &str) -> Option<&str> {
    let (_, script) = html.split_once("<script ")?;
    let (_, address) = script.split_once("src=\"")?;
    address.split('"').next()
}

/// Whether [`serve`] answers `path` with a file or the app.
pub fn serves(path: &str) -> bool {
    resolve(path).is_some()
}

fn resolve(path: &str) -> Option<&'static Asset> {
    let path = path.trim_start_matches('/');
    if let Some(asset) = find(path) {
        return Some(asset);
    }
    // A missing asset or server path is a 404, never the app: a stale script tag or client
    // would otherwise get HTML back and fail confusingly.
    let first = first_segment(path);
    if first == ASSET_DIR || SERVER_PREFIXES.contains(&first) {
        return None;
    }
    find(INDEX)
}

fn first_segment(path: &str) -> &str {
    path.split('/').next().unwrap_or(path)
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

    /// Without the name no open tab would ever learn of a new UI.
    #[test]
    fn a_built_ui_is_named_by_a_script_it_serves() {
        let built = ASSETS.iter().any(|a| first_segment(a.path) == ASSET_DIR);
        let named = ENTRY.as_ref().map(|name| name.to_str().unwrap());
        assert_eq!(named.is_some(), built);
        if let Some(name) = named {
            assert_eq!(resolved(name), Some(name.trim_start_matches('/')));
        }
        let page = r#"<link href="/a.svg"><script type="module" crossorigin src="/assets/index-B1.js"></script>"#;
        assert_eq!(entry_script(page), Some("/assets/index-B1.js"));
    }

    #[test]
    fn auth_and_missing_assets_are_not_found() {
        assert_eq!(resolved("/auth/nope"), None, "unknown auth route");
        assert_eq!(
            resolved("/.well-known/oauth-protected-resource"),
            None,
            "metadata MCP login does not serve"
        );
        assert_eq!(resolved("/assets/gone-1234.js"), None, "missing asset");
    }
}

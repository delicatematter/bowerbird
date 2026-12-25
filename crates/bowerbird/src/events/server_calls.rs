//! The calls Plex and Jellyfin share: a Test's one request, and a request with a query.

use bowerbird_core::Reached;
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_http::{HttpClient, MAX_BODY_BYTES, read_body, refuses_the_key};
use reqwest::{RequestBuilder, Response};
use serde::de::DeserializeOwned;
use url::form_urlencoded;

/// Sends a Test's `request`; `is_it` tells by the answer whether the server is the app meant.
pub(crate) async fn reach<T: DeserializeOwned>(
    http: &HttpClient,
    request: RequestBuilder,
    is_it: impl FnOnce(T) -> bool,
) -> Reached {
    let Ok(response) = http.send(request).await else {
        return Reached::Down;
    };
    let status = response.status();
    if refuses_the_key(status) {
        return Reached::Refused;
    }
    if !status.is_success() {
        return Reached::Down;
    }
    let Ok(body) = read_body(response, MAX_BODY_BYTES).await else {
        return Reached::Down;
    };
    if serde_json::from_slice(&body).is_ok_and(is_it) {
        Reached::Ready
    } else {
        Reached::WrongApp
    }
}

/// The JSON at `path` with `query`, asked as [`send`] does.
pub(crate) async fn get<T: DeserializeOwned, E: ToString>(
    http: &HttpClient,
    path: &str,
    query: &[(&str, String)],
    request: impl FnOnce(&str) -> Result<RequestBuilder, E>,
) -> Result<T, String> {
    let response = send(http, path, query, request).await?;
    let body =
        (read_body(response, MAX_BODY_BYTES).await).map_err(|error| format!("{path}: {error}"))?;
    serde_json::from_slice(&body).map_err(|error| format!("{path}: {error}"))
}

/// The answer at `path` with `query`, when it is a success; `request` makes the request for
/// the two joined.
pub(crate) async fn send<E: ToString>(
    http: &HttpClient,
    path: &str,
    query: &[(&str, String)],
    request: impl FnOnce(&str) -> Result<RequestBuilder, E>,
) -> Result<Response, String> {
    let pairs = form_urlencoded::Serializer::new(String::new())
        .extend_pairs(query)
        .finish();
    let address = match pairs {
        pairs if pairs.is_empty() => path.to_owned(),
        pairs => format!("{path}?{pairs}"),
    };
    let request = request(&address).map_err(|error| error.to_string())?;
    let response = (http.send(request).await).map_err(|error| error.to_string())?;
    let status = response.status();
    if refuses_the_key(status) {
        return Err(UNAUTHORIZED.to_owned());
    }
    if !status.is_success() {
        return Err(format!("{path} answered {status}"));
    }
    Ok(response)
}

//! The router as `serve` builds it, and the calls a person and an agent make to it: setup,
//! a Session, a Token through MCP login, and an MCP tool call request.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::routing::get;
use bowerbird_core::Registry;
use serde_json::{Value, json};
use tower::ServiceExt as _;

/// The address MCP login names; the settings of a test that logs in must set it.
pub(crate) const PUBLIC_URL_SETTING: &str = "auth: {public_url: 'http://bowerbird.test'}\n";

/// `app`'s router, as `serve` builds it. `/metrics` is left out: the observability crate's
/// one route, which needs the global recorder.
pub(crate) fn router_of(app: crate::App) -> (Router, Arc<Registry>) {
    let crate::App {
        registry,
        auth,
        outlets,
        store,
        config_pointers,
        ..
    } = app;
    let registry = Arc::new(registry);
    let router = crate::serve::router(
        Arc::clone(&registry),
        &config_pointers,
        auth,
        &outlets,
        store,
        Router::new(),
    );
    (router, registry)
}

/// The status and body `router` answers `request` with.
pub(crate) async fn send(router: &Router, request: Request<Body>) -> (StatusCode, String) {
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, String::from_utf8_lossy(&body).into_owned())
}

/// The setup request that creates `email`'s account.
pub(crate) fn setup(email: &str) -> Request<Body> {
    let input = json!({"email": email, "password": "media_path"});
    Request::post(bowerbird_auth::SETUP_PATH)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(input.to_string()))
        .unwrap()
}

/// Sets up `email` and returns their Session.
pub(crate) async fn session_of(router: &Router, email: &str) -> String {
    let (status, body) = send(router, setup(email)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let session: Value = serde_json::from_str(&body).unwrap();
    session["session"].as_str().unwrap().to_owned()
}

/// The `client_name` of the agent [`token_of`] plays: its Token's name.
pub(crate) const AGENT: &str = "agent";

/// A Token through MCP login: the test plays the agent, serving its metadata document
/// on loopback, and the person, allowing it with `session`.
pub(crate) async fn token_of(router: &Router, session: &str) -> String {
    use base64::Engine as _;
    use sha2::Digest as _;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client_id = format!("http://{}/client.json", listener.local_addr().unwrap());
    let document = json!({
        "client_id": client_id,
        "client_name": AGENT,
        "redirect_uris": ["http://127.0.0.1/callback"],
    });
    let routes = Router::new().route(
        "/client.json",
        get(move || async move { axum::Json(document) }),
    );
    tokio::spawn(async move { axum::serve(listener, routes).await });
    let verifier = "a-verifier-of-forty-three-or-more-characters-long";
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(sha2::Sha256::digest(verifier.as_bytes()));
    let redirect = "http://127.0.0.1:4567/callback";
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("response_type", "code")
        .append_pair("client_id", &client_id)
        .append_pair("redirect_uri", redirect)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .finish();
    let consent = Request::post("/auth/consent")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {session}"))
        .body(Body::from(
            json!({"request": query, "allow": true}).to_string(),
        ))
        .unwrap();
    let (status, body) = send(router, consent).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let answer: Value = serde_json::from_str(&body).unwrap();
    let back = url::Url::parse(answer["redirect"].as_str().unwrap()).unwrap();
    let code = back
        .query_pairs()
        .find(|(name, _)| name == "code")
        .unwrap()
        .1;
    let form = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", "authorization_code")
        .append_pair("code", &code)
        .append_pair("client_id", &client_id)
        .append_pair("redirect_uri", redirect)
        .append_pair("code_verifier", verifier)
        .finish();
    let exchange = Request::post("/auth/token")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(form))
        .unwrap();
    let (status, body) = send(router, exchange).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let issued: Value = serde_json::from_str(&body).unwrap();
    issued["access_token"].as_str().unwrap().to_owned()
}

/// The MCP `tools/call` of `name` with `token`, at the served revision.
pub(crate) fn tool_call(token: &str, name: &str, arguments: Value) -> Request<Body> {
    let served = bowerbird_mcp::SERVED.to_string();
    let call = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": name, "arguments": arguments, "_meta": {
            "io.modelcontextprotocol/protocolVersion": served,
            "io.modelcontextprotocol/clientCapabilities": {},
        }},
    });
    Request::post("/mcp")
        .header(header::HOST, "localhost")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json, text/event-stream")
        .header("mcp-protocol-version", served.as_str())
        .header("mcp-method", "tools/call")
        .header("mcp-name", name)
        .body(Body::from(call.to_string()))
        .unwrap()
}

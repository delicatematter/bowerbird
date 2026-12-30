//! The router as `serve` builds it, and the calls a person and an agent make to it: setup,
//! a Session, a Token through MCP login, and MCP calls.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::routing::get;
use bowerbird_core::{Registry, TokenScope};
use serde_json::{Value, json};
use tower::ServiceExt as _;

/// The address MCP login names; the settings of a test that logs in must set it.
pub(crate) const PUBLIC_URL_SETTING: &str = "server: {public_url: 'http://localhost:7979'}\n";

/// `app`'s router, as `serve` builds it. `/metrics` is a stand-in: the observability
/// module's own needs the global recorder.
pub(crate) fn router_of(app: crate::App) -> (Router, Arc<Registry>) {
    let crate::App {
        registry,
        auth,
        outlets,
        store,
        config_pointers,
        feedback,
        ..
    } = app;
    let registry = Arc::new(registry);
    let router = crate::serve::router(
        Arc::clone(&registry),
        &config_pointers,
        feedback,
        auth,
        &outlets,
        store,
        Router::new().route("/metrics", get(|| async { "the metrics" })),
    );
    (router, registry)
}

/// A router with MCP login on loopback and the Metadata sources at
/// `sources`, such as recorded answers.
pub(crate) fn router_with(
    dir: &tempfile::TempDir,
    sources: crate::SourceConstants,
) -> (Router, Arc<Registry>) {
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(
        state.join(bowerbird_settings::SETTINGS_FILE),
        PUBLIC_URL_SETTING,
    )
    .unwrap();
    router_of(crate::app_with_sources(dir.path(), sources))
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

/// A Token with every scope, through MCP login.
pub(crate) async fn token_of(router: &Router, session: &str) -> String {
    token_with(router, session, TokenScope::ALL).await
}

/// A Token through MCP login: the test plays the agent, serving its metadata document
/// on loopback, and the person, allowing it `scopes` with `session`.
pub(crate) async fn token_with(router: &Router, session: &str, scopes: &[TokenScope]) -> String {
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
            json!({"request": query, "allow": true, "scopes": scopes}).to_string(),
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

/// A POST to `/mcp` with `token`, plus `headers`.
pub(crate) fn mcp(token: &str, body: Value, headers: &[(&str, &str)]) -> Request<Body> {
    let mut request = Request::post("/mcp")
        .header(header::HOST, "localhost")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json, text/event-stream");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request.body(Body::from(body.to_string())).unwrap()
}

/// A well-formed MCP request in the served revision, its JSON-RPC answer parsed.
pub(crate) async fn mcp_answer(
    router: &Router,
    token: &str,
    method: &str,
    name: Option<&str>,
    mut params: Value,
) -> (usize, Value) {
    let served = bowerbird::mcp::SERVED.to_string();
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": served,
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    let mut headers = vec![
        ("mcp-protocol-version", served.as_str()),
        ("mcp-method", method),
    ];
    headers.extend(name.map(|name| ("mcp-name", name)));
    let (status, body) = send(router, mcp(token, body, &headers)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    (body.len(), serde_json::from_str(&body).unwrap())
}

/// A tool over MCP, as an agent calls it: its answer, or the error's text.
pub(crate) async fn tool(
    router: &Router,
    token: &str,
    name: &str,
    arguments: Value,
) -> Result<Value, String> {
    let params = json!({"name": name, "arguments": arguments});
    let (_, answer) = mcp_answer(router, token, "tools/call", Some(name), params).await;
    let text = answer["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("{name}: {answer}"))
        .to_owned();
    if answer["result"]["isError"] == true {
        return Err(text);
    }
    Ok(serde_json::from_str(&text).expect("JSON"))
}

/// Polls `check` until it answers, failing after 30 seconds.
pub(crate) async fn until<T>(what: &str, mut check: impl AsyncFnMut() -> Option<T>) -> T {
    let mut every = tokio::time::interval(std::time::Duration::from_millis(50));
    let found = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        loop {
            every.tick().await;
            if let Some(done) = check().await {
                return done;
            }
        }
    });
    found.await.unwrap_or_else(|_| panic!("{what}"))
}

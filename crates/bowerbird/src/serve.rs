use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::Context as _;
use axum::Router;
use axum::extract::State;
use axum::http::{Method, StatusCode, Uri};
use axum::middleware;
use axum::response::Response;
use axum::routing::get;
use bowerbird_auth::Auth;
use bowerbird_core::{Mode, Nudge, Registry};
use bowerbird_engine::Engine;
use bowerbird_events::Outlets;
use bowerbird_indexers::Indexers;
use bowerbird_mcp::{ConfigPointers, McpServer};
use bowerbird_observability::{Observability, ScrapeRecorder, SetGauges, track_requests};
use bowerbird_schedules::Schedules;
use bowerbird_settings::{SavedSettings, SettingsSection};
use bowerbird_store::Store;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::signal::{self, unix::SignalKind};
use tokio::sync::watch;
use tokio::time::Instant;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ServeSettings {
    /// The address and port to serve pages, REST and MCP on.
    pub listen: SocketAddr,
    /// Shadow picks Releases, fetches nothing.
    pub mode: Mode,
}

impl Default for ServeSettings {
    fn default() -> Self {
        Self {
            listen: SocketAddr::from(([127, 0, 0, 1], 7979)),
            mode: Mode::default(),
        }
    }
}

impl SettingsSection for ServeSettings {
    const KEY: &'static str = "serve";
    const RESTART: &'static [(&'static str, &'static str)] =
        &[("mode", "Shadow is read once at start")];
    const LOCKED: &'static [(&'static str, &'static str)] = &[("listen", "could leave no way in")];
}

/// What runs in the background while `serve` does.
pub struct Workers {
    pub engine: Engine,
    pub schedules: Schedules,
}

#[allow(clippy::too_many_arguments, reason = "what `run` built, passed once")]
pub async fn serve(
    registry: Arc<Registry>,
    config_pointers: &ConfigPointers,
    auth: Auth,
    store: Store,
    outlets: &Outlets,
    indexers: Arc<Indexers>,
    workers: &Workers,
    settings: ServeSettings,
    saved: &SavedSettings,
    observability: &Observability,
) -> anyhow::Result<crate::Exit> {
    let listen = settings.listen;
    if !listen.ip().is_loopback() && auth.setup_needed().await.context("setup_needed")? {
        tracing::warn!(%listen, "no user yet: whoever reaches the UI first can set it up");
    }
    let metrics = observability.router(set_gauges(Gauged {
        store: store.clone(),
        engine: workers.engine.clone(),
        indexers,
        live_streams: Arc::new(outlets.live_streams()),
    }));
    let router = router(registry, config_pointers, auth, outlets, store, metrics);
    let listener = TcpListener::bind(listen)
        .await
        .with_context(|| format!("binding {listen}"))?;
    outlets.start_sinks().await?;
    workers.engine.start();
    workers.schedules.start().await;
    // The bound address, so `serve.listen` with port 0 says which port it got.
    let listen = listener.local_addr().unwrap_or(listen);
    tracing::info!(%listen, "serving");
    // Held until the last answer is sent: while one is, a save answers `restarting`.
    let holder = saved.restart();
    let restart = Arc::new(AtomicBool::new(false));
    axum::serve(listener, router)
        .with_graceful_shutdown({
            let until = until_shutdown(outlets, holder.clone());
            let restart = Arc::clone(&restart);
            async move { restart.store(until.await, Ordering::Relaxed) }
        })
        .await?;
    drop(holder);
    Ok(if restart.load(Ordering::Relaxed) {
        crate::Exit::Restart
    } else {
        crate::Exit::Done
    })
}

/// Ends every Live stream and resolves, true to restart: on SIGTERM or Ctrl-C at once, or
/// at the restart a save set, after [`count_down`].
fn until_shutdown(
    outlets: &Outlets,
    mut restart_at: watch::Receiver<Option<Instant>>,
) -> impl Future<Output = bool> + Send + 'static {
    let close_live = outlets.live_closer();
    let nudge = outlets.nudger();
    async move {
        let held = async {
            let Ok(Some(at)) = restart_at.wait_for(Option::is_some).await.map(|at| *at) else {
                // `saved` outlives `serve`: never reached.
                return std::future::pending().await;
            };
            tracing::info!("restarting to apply saved settings");
            count_down(nudge, at).await;
        };
        let restart = tokio::select! {
            () = shutdown_signal() => false,
            () = held => true,
        };
        close_live();
        restart
    }
}

/// One `restarting` Nudge a second until `at`, so a page shows the server's count and
/// does no clock arithmetic.
async fn count_down(nudge: impl Fn(Nudge), at: Instant) {
    loop {
        let seconds = bowerbird_settings::seconds_until(at);
        if seconds == 0 {
            return;
        }
        nudge(Nudge::Restarting { seconds });
        tokio::time::sleep_until(at - Duration::from_secs(u64::from(seconds - 1))).await;
    }
}

/// Every route `serve` answers. Outside sign-in only the probes, `metrics`, the sign-in
/// routes and the UI's files: a scraper and the kubelet have no credentials.
fn router(
    registry: Arc<Registry>,
    config_pointers: &ConfigPointers,
    auth: Auth,
    outlets: &Outlets,
    store: Store,
    metrics: Router,
) -> Router {
    surfaces(
        registry,
        config_pointers,
        auth.clone(),
        outlets.live_router(auth),
    )
    .merge(metrics)
    .merge(probes(store))
    .layer(middleware::from_fn(track_requests))
}

/// REST and the Live stream behind a Session or Token, MCP behind a Token, the sign-in
/// routes, and the UI. The UI's files are served to anyone: they hold no data, and the app
/// shows setup or sign-in until it may call.
fn surfaces(
    registry: Arc<Registry>,
    config_pointers: &ConfigPointers,
    auth: Auth,
    live: Router,
) -> Router {
    let mcp = Router::new()
        .nest_service(
            bowerbird_auth::MCP_PATH,
            McpServer::new(Arc::clone(&registry), config_pointers).http_service(),
        )
        .layer(middleware::from_fn_with_state(
            auth.clone(),
            bowerbird_auth::authenticate_agent,
        ));
    Router::new()
        .merge(bowerbird_rest::router(registry))
        .merge(live)
        .layer(middleware::from_fn_with_state(
            auth.clone(),
            bowerbird_auth::authenticate,
        ))
        .merge(mcp)
        .merge(bowerbird_auth::router(auth))
        .fallback(ui)
}

/// The UI's files and pages, which take GET only: a POST to `/setup` gets what an agent
/// calls instead, not the page with 200.
async fn ui(method: Method, uri: Uri) -> Response {
    if method != Method::GET && method != Method::HEAD && bowerbird_ui::serves(uri.path()) {
        return bowerbird_auth::page_takes_get(uri.path());
    }
    bowerbird_ui::serve(uri).await
}

/// What a scrape reads its gauges from.
#[derive(Clone)]
pub(crate) struct Gauged {
    pub store: Store,
    pub engine: Engine,
    pub indexers: Arc<Indexers>,
    pub live_streams: Arc<dyn Fn() -> usize + Send + Sync>,
}

/// Each area's gauges, read from the store and memory for a scrape.
pub(crate) fn set_gauges(gauged: Gauged) -> SetGauges {
    Arc::new(move |recorder: ScrapeRecorder| {
        let gauged = gauged.clone();
        Box::pin(async move {
            let into = Arc::clone(&recorder);
            let live_streams = (gauged.live_streams)();
            let areas = gauged
                .store
                .call(move |connection| {
                    let now = bowerbird_core::date::now_seconds();
                    metrics::with_local_recorder(&*into, || {
                        metrics::gauge!("bowerbird_live_streams").set(live_streams as f64);
                        bowerbird_wants::gauges::set(connection, now)?;
                        bowerbird_schedules::gauges::set(connection, now)?;
                        bowerbird_events::gauges::set(connection, now)
                    })
                })
                .await;
            gauged.indexers.set_gauges(Arc::clone(&recorder)).await;
            if let Err(error) = areas.and(gauged.engine.set_gauges(recorder).await) {
                tracing::warn!(%error, "reading gauges");
            }
        })
    })
}

/// Outside auth, like `/metrics`: the kubelet has no credentials. Plain routes rather than
/// operations, because a probe needs a status code and no Caller.
fn probes(store: Store) -> Router {
    Router::new()
        .route("/livez", get(livez))
        .route("/health", get(health))
        .with_state(store)
}

// A poisoned store never recovers, so only a restart helps.
async fn livez(State(store): State<Store>) -> (StatusCode, &'static str) {
    if store.poisoned() {
        return (StatusCode::SERVICE_UNAVAILABLE, "store poisoned");
    }
    (StatusCode::OK, "ok")
}

// A fixed body: the route is unauthenticated, and the error names paths.
async fn health(State(store): State<Store>) -> (StatusCode, &'static str) {
    match store.check().await {
        Ok(()) => (StatusCode::OK, "ok"),
        Err(error) => {
            tracing::warn!(%error, "store unavailable");
            (StatusCode::SERVICE_UNAVAILABLE, "store unavailable")
        }
    }
}

// SIGTERM matters: in a container the binary is PID 1.
async fn shutdown_signal() {
    let interrupt = signal::ctrl_c();
    let terminate = async {
        match signal::unix::signal(SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(error) => {
                tracing::warn!(%error, "cannot listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    tokio::select! {
        _ = interrupt => {},
        () = terminate => {},
    }
    tracing::info!("shutting down");
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Duration;

    use axum::body::Body;
    use axum::http::{Request, header};
    use serde_json::json;
    use tower::ServiceExt as _;

    use super::*;

    pub(crate) async fn send(router: &Router, request: Request<Body>) -> (StatusCode, String) {
        let response = router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    fn operation(name: &str, bearer: Option<&str>) -> Request<Body> {
        let mut request = Request::post(format!("{}/{name}", bowerbird_rest::OPERATIONS_PATH))
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(bearer) = bearer {
            request = request.header(header::AUTHORIZATION, format!("Bearer {bearer}"));
        }
        request.body(Body::from("{}")).unwrap()
    }

    fn mcp_call(name: &str, bearer: Option<&str>) -> Request<Body> {
        let call = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": {}},
        });
        let mut request = Request::post("/mcp")
            .header(header::HOST, "localhost")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream");
        if let Some(bearer) = bearer {
            request = request.header(header::AUTHORIZATION, format!("Bearer {bearer}"));
        }
        request.body(Body::from(call.to_string())).unwrap()
    }

    /// A POST to `/mcp` with `token`, plus `headers`.
    fn mcp(token: &str, body: serde_json::Value, headers: &[(&str, &str)]) -> Request<Body> {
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

    /// Sets up `email` and returns their Session.
    pub(crate) async fn session_of(router: &Router, email: &str) -> String {
        let (status, body) = send(router, setup(email)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let session: serde_json::Value = serde_json::from_str(&body).unwrap();
        session["session"].as_str().unwrap().to_owned()
    }

    /// A Token through MCP login: the test plays the agent, serving its metadata document
    /// on loopback, and the person, allowing it with `session`.
    pub(crate) async fn token_of(router: &Router, session: &str) -> String {
        use base64::Engine as _;
        use sha2::Digest as _;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client_id = format!("http://{}/client.json", listener.local_addr().unwrap());
        let document = json!({
            "client_id": client_id,
            "client_name": "agent",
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
        let answer: serde_json::Value = serde_json::from_str(&body).unwrap();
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
        let issued: serde_json::Value = serde_json::from_str(&body).unwrap();
        issued["access_token"].as_str().unwrap().to_owned()
    }

    /// A router as `serve` builds it, with MCP login at `http://bowerbird.test`. `/metrics`
    /// is left out: the observability crate's one route, which needs the global recorder.
    fn router(dir: &tempfile::TempDir) -> (Router, Arc<Registry>) {
        router_with(dir, crate::SourceConstants::default())
    }

    /// [`router`] with the Metadata sources at `sources`, such as recorded answers.
    pub(crate) fn router_with(
        dir: &tempfile::TempDir,
        sources: crate::SourceConstants,
    ) -> (Router, Arc<Registry>) {
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(
            state.join(bowerbird_settings::SETTINGS_FILE),
            "auth: {public_url: 'http://bowerbird.test'}\n",
        )
        .unwrap();
        let crate::App {
            registry,
            auth,
            outlets,
            store,
            config_pointers,
            ..
        } = crate::app_with_sources(dir.path(), sources);
        let registry = Arc::new(registry);
        let router = super::router(
            Arc::clone(&registry),
            &config_pointers,
            auth,
            &outlets,
            store,
            Router::new(),
        );
        (router, registry)
    }

    fn setup(email: &str) -> Request<Body> {
        let input = json!({"email": email, "password": "media_path"});
        Request::post(bowerbird_auth::SETUP_PATH)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(input.to_string()))
            .unwrap()
    }

    /// Setup is the one write anyone may make. A new route here is a decision for
    /// docs/architecture/auth.md, not a line to add.
    #[test]
    fn anonymous_paths_are_fixed() {
        assert_eq!(
            bowerbird_auth::ANONYMOUS_PATHS,
            [
                "/auth/session",
                bowerbird_auth::SETUP_PATH,
                "/auth/sign-in",
                "/auth/sign-out",
                "/auth/oidc",
                "/auth/oidc/callback",
                "/.well-known/oauth-protected-resource/mcp",
                "/.well-known/oauth-authorization-server",
                "/auth/authorize",
                "/auth/consent",
                "/auth/token",
            ]
        );
    }

    /// Every operation over REST and MCP refuses a caller without credentials, before setup
    /// and after; setup works once. REST takes a Session or a Token, MCP a Token only.
    #[tokio::test]
    async fn no_operation_is_reachable_without_signing_in() {
        let dir = tempfile::tempdir().unwrap();
        let (router, registry) = router(&dir);
        let names: Vec<&str> = registry.iter().map(|spec| spec.name).collect();
        assert!(names.len() > 20, "the registry is empty: {names:?}");
        let mut session = String::new();

        for (stage, expected) in [("before setup", "set up first"), ("after", "sign in first")] {
            let refused = |what: &str, (status, body): (StatusCode, String)| {
                assert_eq!(status, StatusCode::UNAUTHORIZED, "{stage}, {what}: {body}");
                assert!(body.contains(expected), "{stage}, {what}: {body}");
            };
            let list = Request::get(bowerbird_rest::OPERATIONS_PATH)
                .body(Body::empty())
                .unwrap();
            refused("the list", send(&router, list).await);
            let live = Request::get(bowerbird_events::LIVE_PATH)
                .body(Body::empty())
                .unwrap();
            refused("the live stream", send(&router, live).await);
            for name in &names {
                refused(name, send(&router, operation(name, None)).await);
                let (status, body) = send(&router, mcp_call(name, None)).await;
                assert_eq!(
                    status,
                    StatusCode::UNAUTHORIZED,
                    "{stage}, MCP {name}: {body}"
                );
            }
            if stage == "before setup" {
                session = session_of(&router, "ada@example.com").await;
            }
        }
        let (status, body) = send(&router, setup("eve@example.com")).await;
        assert_eq!(status, StatusCode::CONFLICT, "setup works once: {body}");

        let (status, body) = send(&router, operation("system_info", Some(&session))).await;
        assert_eq!(status, StatusCode::OK, "a Session calls REST: {body}");
        let (status, body) = send(&router, mcp_call("system_info", Some(&session))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "but not MCP: {body}");
        let token = token_of(&router, &session).await;
        let (status, body) = send(&router, operation("system_info", Some(&token))).await;
        assert_eq!(status, StatusCode::OK, "a Token calls REST: {body}");
        let page = Request::get("/").body(Body::empty()).unwrap();
        assert_eq!(
            send(&router, page).await.0,
            StatusCode::OK,
            "the UI's files need no sign-in"
        );
    }

    /// Invariant 3: nobody is anonymous. The probes and the UI answer without signing in;
    /// `/api` paths ask for sign-in.
    #[tokio::test]
    async fn api_paths_ask_for_sign_in() {
        let dir = tempfile::tempdir().unwrap();
        let (router, _) = router(&dir);
        session_of(&router, "ada@example.com").await;
        for path in ["/livez", "/health", "/"] {
            let request = Request::get(path).body(Body::empty()).unwrap();
            let (status, body) = send(&router, request).await;
            assert_eq!(status, StatusCode::OK, "{path}: {body}");
        }
        for path in ["/api/v1/operations/want_add", "/api/v2"] {
            let request = Request::post(path)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{}"))
                .unwrap();
            let (status, body) = send(&router, request).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}: {body}");
            assert!(body.contains("sign in first"), "{path}: {body}");
        }
    }

    async fn open_live(router: &Router, bearer: &str) -> axum::body::BodyDataStream {
        let request = Request::get(bowerbird_events::LIVE_PATH)
            .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
            .body(Body::empty())
            .unwrap();
        let response = router.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        response.into_body().into_data_stream()
    }

    /// Whether the stream ends within `wait`, the messages before then read and dropped.
    async fn ends_within(stream: &mut axum::body::BodyDataStream, wait: Duration) -> bool {
        use futures::StreamExt as _;
        tokio::time::timeout(wait, async {
            while let Some(chunk) = stream.next().await {
                chunk.unwrap();
            }
        })
        .await
        .is_ok()
    }

    fn post(path: &str, bearer: &str, input: serde_json::Value) -> Request<Body> {
        Request::post(path)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
            .body(Body::from(input.to_string()))
            .unwrap()
    }

    /// An open stream re-checks its credential every 10 s tick, as a request would (#497).
    #[tokio::test]
    async fn a_live_stream_ends_within_a_tick_of_its_credential() {
        // The 10 s tick, and a second for its check.
        let tick = Duration::from_secs(11);
        let dir = tempfile::tempdir().unwrap();
        let (router, _) = router(&dir);
        let kept = session_of(&router, "ada@example.com").await;
        let token = token_of(&router, &kept).await;
        let sign_in = json!({"email": "ada@example.com", "password": "media_path"});
        let request = Request::post("/auth/sign-in")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(sign_in.to_string()))
            .unwrap();
        let (status, body) = send(&router, request).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let signed_out: serde_json::Value = serde_json::from_str(&body).unwrap();
        let signed_out = signed_out["session"].as_str().unwrap();
        // After MCP login, which reads a real socket that paused time would time out. Paused
        // time does not auto-advance during Store::call's spawn_blocking; off it, the waits
        // below would race the store.
        tokio::time::pause();

        let mut kept_stream = open_live(&router, &kept).await;
        assert!(
            !ends_within(&mut kept_stream, tick * 3).await,
            "a valid Session's stream stays open across ticks"
        );

        let mut stream = open_live(&router, signed_out).await;
        let (status, body) = send(&router, post("/auth/sign-out", signed_out, json!({}))).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        assert!(ends_within(&mut stream, tick).await, "signed out");

        let mut stream = open_live(&router, &token).await;
        let (status, body) = send(&router, operation("token_list", Some(&kept))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let tokens: serde_json::Value = serde_json::from_str(&body).unwrap();
        let remove = post(
            &format!("{}/token_remove", bowerbird_rest::OPERATIONS_PATH),
            &kept,
            json!({"token_id": tokens["tokens"][0]["id"]}),
        );
        let (status, body) = send(&router, remove).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(ends_within(&mut stream, tick).await, "Token revoked");

        let password = post(
            &format!("{}/user_set", bowerbird_rest::OPERATIONS_PATH),
            &kept,
            json!({"password": "new", "current_password": "media_path"}),
        );
        let (status, body) = send(&router, password).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(
            ends_within(&mut kept_stream, tick).await,
            "a new password ends every Session"
        );
    }

    /// #867: a page posted to answers what to call instead, and MCP without a Token names
    /// MCP login and REST with a Session.
    #[tokio::test]
    async fn a_page_or_mcp_refusal_names_the_next_call() {
        let dir = tempfile::tempdir().unwrap();
        let (router, _) = router(&dir);
        let page = Request::post("/setup")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .unwrap();
        let (status, body) = send(&router, page).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{body}");
        assert!(body.contains("POST /auth/setup"), "{body}");
        let (status, body) = send(&router, mcp_call("system_info", None)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
        assert!(body.contains("POST /auth/setup"), "before setup: {body}");

        session_of(&router, "ada@example.com").await;
        let (_, body) = send(&router, mcp_call("system_info", None)).await;
        assert!(body.contains("MCP login"), "{body}");
        assert!(
            body.contains("POST /api/v1/operations/<name> takes a Session from POST /auth/sign-in"),
            "{body}"
        );
    }

    /// #863: a save that refused a value is an MCP error result, and a method other than
    /// POST or GET on an operation says operations take POST.
    #[tokio::test]
    async fn a_refused_save_is_an_mcp_error_and_another_method_says_post() {
        let dir = tempfile::tempdir().unwrap();
        let (router, _) = router(&dir);
        let session = session_of(&router, "ada@example.com").await;
        let token = token_of(&router, &session).await;
        let served = bowerbird_mcp::SERVED.to_string();
        let save = |values: serde_json::Value| {
            let call = json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": "settings_save", "arguments": {"values": values}, "_meta": {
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
                .header("mcp-name", "settings_save")
                .body(Body::from(call.to_string()))
                .unwrap()
        };
        let (status, body) = send(&router, save(json!({"library.media_paths": {}}))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["result"]["isError"], true, "{body}");
        let answer: serde_json::Value =
            serde_json::from_str(body["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(
            answer["errors"][0]["message"],
            "no such setting: library is a Config item, sent whole in config (config_schema \
             describes it)",
            "{body}"
        );
        let (_, body) = send(&router, save(json!({"retention.jobs": "4d"}))).await;
        assert!(body.contains(r#""isError":false"#), "{body}");

        let put = Request::put(format!("{}/title_list", bowerbird_rest::OPERATIONS_PATH))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let (status, body) = send(&router, put).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{body}");
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["error"]["message"], "operations take POST", "{body}");
    }

    #[tokio::test]
    async fn mcp_serves_one_revision_and_names_it_to_others() {
        let dir = tempfile::tempdir().unwrap();
        let (router, _) = router(&dir);
        let session = session_of(&router, "ada@example.com").await;
        let token = token_of(&router, &session).await;
        let served = bowerbird_mcp::SERVED.to_string();

        let call = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "system_info", "arguments": {}, "_meta": {
                "io.modelcontextprotocol/protocolVersion": served,
                "io.modelcontextprotocol/clientCapabilities": {},
            }},
        });
        let headers = [
            ("mcp-protocol-version", served.as_str()),
            ("mcp-method", "tools/call"),
            ("mcp-name", "system_info"),
        ];
        let (status, body) = send(&router, mcp(&token, call.clone(), &headers)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body.contains(r#""isError":false"#), "{body}");
        let (_, body) = send(&router, mcp(&token, call, &headers[1..])).await;
        assert!(
            body.contains("-32020"),
            "no revision header is refused: {body}"
        );

        let initialize = json!({
            "jsonrpc": "2.0", "id": 2, "method": "initialize",
            "params": {
                "protocolVersion": "2025-11-25", "capabilities": {},
                "clientInfo": {"name": "old", "version": "1"},
            },
        });
        let (_, body) = send(&router, mcp(&token, initialize.clone(), &[])).await;
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["error"]["code"], -32022, "{body}");
        assert_eq!(
            body["error"]["data"]["supported"],
            json!([served]),
            "{body}"
        );

        // The served revision has no `initialize`: the refusal says so rather than calling
        // the version unsupported (#859).
        let mut initialize = initialize;
        initialize["params"]["protocolVersion"] = json!(served);
        let (_, body) = send(&router, mcp(&token, initialize, &[])).await;
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        let message = body["error"]["message"].as_str().unwrap_or_default();
        assert!(
            message.contains("no initialize") && message.contains("server/discover"),
            "{body}"
        );
        let (_, discover) = mcp_answer(&router, &token, "server/discover", None, json!({})).await;
        assert!(discover["result"]["instructions"].is_string(), "{discover}");
    }

    /// A well-formed MCP request in the served revision, its JSON-RPC answer parsed.
    pub(crate) async fn mcp_answer(
        router: &Router,
        token: &str,
        method: &str,
        name: Option<&str>,
        mut params: serde_json::Value,
    ) -> (usize, serde_json::Value) {
        let served = bowerbird_mcp::SERVED.to_string();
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

    /// An agent loads `tools/list` before anything else, so it stays small: names,
    /// descriptions and input schemas, no output schemas (#859). An answer is its JSON
    /// once, as text, not again as `structuredContent`.
    #[tokio::test]
    async fn mcp_lists_tools_within_a_budget_and_answers_once() {
        const BUDGET: usize = 100_000;
        let dir = tempfile::tempdir().unwrap();
        let (router, _) = router(&dir);
        let session = session_of(&router, "ada@example.com").await;
        let token = token_of(&router, &session).await;

        let (bytes, list) = mcp_answer(&router, &token, "tools/list", None, json!({})).await;
        let tools = list["result"]["tools"].as_array().unwrap();
        assert!(tools.len() > 20, "{list}");
        assert!(
            tools.iter().all(|tool| tool.get("outputSchema").is_none()),
            "output schemas are left out"
        );
        assert!(bytes < BUDGET, "tools/list is {bytes} bytes, over {BUDGET}");
        // #1265: the list leaves out `additionalProperties: false`; a call still refuses
        // an unknown key by name.
        assert!(!list.to_string().contains("additionalProperties\":false"));
        // #1367: an embedded Config item points to config_schema.
        let indexer_test = tools
            .iter()
            .find(|tool| tool.get("name") == Some(&json!("indexer_test")));
        let input = indexer_test.map(|tool| tool["inputSchema"].to_string());
        assert!(
            input.is_some_and(|input| input.contains("config_schema describes kind `tracker`")),
            "{list}"
        );
        let served = list.to_string();
        for removed in [
            "narrowest",
            "default Media path",
            "default_media_path",
            "`holds`",
        ] {
            assert!(!served.contains(removed), "tools/list still says {removed}");
        }
        let arguments =
            json!({"name": "config_list", "arguments": {"kind": "tracker", "color": 1}});
        let (_, call) = mcp_answer(
            &router,
            &token,
            "tools/call",
            Some("config_list"),
            arguments,
        )
        .await;
        assert_eq!(call["result"]["isError"], true, "{call}");
        let refusal = call["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default();
        assert!(refusal.contains("color"), "{call}");

        let arguments = json!({"name": "settings_get", "arguments": {}});
        let (_, call) = mcp_answer(
            &router,
            &token,
            "tools/call",
            Some("settings_get"),
            arguments,
        )
        .await;
        let result = &call["result"];
        assert!(result.get("structuredContent").is_none(), "{call}");
        assert_eq!(
            result["content"].as_array().map(Vec::len),
            Some(1),
            "{call}"
        );
        let (status, rest) = send(&router, operation("settings_get", Some(&token))).await;
        assert_eq!(status, StatusCode::OK, "{rest}");
        let text: serde_json::Value =
            serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(
            text,
            serde_json::from_str::<serde_json::Value>(&rest).unwrap()
        );

        let get = |bearer: Option<&str>| {
            let path = format!("{}/settings_get", bowerbird_rest::OPERATIONS_PATH);
            let mut request = Request::get(path);
            if let Some(bearer) = bearer {
                request = request.header(header::AUTHORIZATION, format!("Bearer {bearer}"));
            }
            request.body(Body::empty()).unwrap()
        };
        let (status, body) = send(&router, get(Some(&token))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let described: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(
            described["output_schema"]["properties"].is_object(),
            "{body}"
        );
        let (status, body) = send(&router, get(None)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    }

    /// The `seconds` of each `restarting` Nudge the stream carries within `wait`, and when
    /// it came in tenths of a second: timers round up to the millisecond.
    async fn countdown_within(
        stream: &mut axum::body::BodyDataStream,
        wait: Duration,
    ) -> Vec<(u64, u128)> {
        use futures::StreamExt as _;
        let from = Instant::now();
        let mut seen = Vec::new();
        let _ = tokio::time::timeout(wait, async {
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.unwrap();
                for line in String::from_utf8_lossy(&chunk).lines() {
                    let Some(data) = line.strip_prefix("data: ") else {
                        continue;
                    };
                    let data: serde_json::Value = serde_json::from_str(data).unwrap();
                    if data["name"] == "restarting" {
                        seen.push((
                            data["seconds"].as_u64().unwrap(),
                            from.elapsed().as_millis() / 100,
                        ));
                    }
                }
            }
        })
        .await;
        seen
    }

    /// #1310: a save that needs a restart answers when it begins, every open page counts
    /// it down a second at a time, and a save during the hold does not move it.
    #[tokio::test]
    async fn a_restart_waits_three_seconds_counting_down_on_the_live_stream() {
        let dir = tempfile::tempdir().unwrap();
        let crate::App {
            registry,
            auth,
            outlets,
            store,
            saved,
            config_pointers,
            ..
        } = crate::app_in(dir.path());
        let router = super::router(
            Arc::new(registry),
            &config_pointers,
            auth,
            &outlets,
            store,
            Router::new(),
        );
        let session = session_of(&router, "ada@example.com").await;
        let save = |values: serde_json::Value| {
            let path = format!("{}/settings_save", bowerbird_rest::OPERATIONS_PATH);
            post(&path, &session, values)
        };
        // Paused time does not auto-advance during Store::call's spawn_blocking.
        tokio::time::pause();
        let mut until = tokio::spawn(until_shutdown(&outlets, saved.restart()));
        let mut stream = open_live(&router, &session).await;

        let (status, body) = send(&router, save(json!({"secrets": {"spare.key": "x"}}))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let answer: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(answer["restarting"], false, "{answer}");
        assert!(answer.get("restart_in").is_none(), "{answer}");
        let wait = Duration::from_secs(10);
        assert_eq!(countdown_within(&mut stream, wait).await, [], "no restart");
        assert!(!until.is_finished());

        let restart = json!({"values": {"serve.mode": "shadow"}});
        let (status, body) = send(&router, save(restart)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let answer: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(answer["restart_in"], 3, "{answer}");
        let saved_at = Instant::now();
        let second = Duration::from_secs(1);
        let early = countdown_within(&mut stream, second + second / 2).await;
        assert_eq!(early, [(3, 0), (2, 10)]);

        let again = json!({"values": {"serve.mode": "active"}});
        let (status, body) = send(&router, save(again)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let answer: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(answer["restart_in"], 2, "the seconds left: {answer}");
        let last = countdown_within(&mut stream, second).await;
        assert_eq!(last, [(1, 5)], "at 2 s, not moved by the save");
        let left = saved_at + 3 * second - Duration::from_millis(1);
        assert!(
            tokio::time::timeout_at(left, &mut until).await.is_err(),
            "not before the hold ends"
        );
        assert!(until.await.unwrap(), "restarts");
        assert_eq!(saved_at.elapsed().as_millis() / 100, 30, "nor after");
        assert!(
            ends_within(&mut stream, second).await,
            "the Live stream ends"
        );
    }
}

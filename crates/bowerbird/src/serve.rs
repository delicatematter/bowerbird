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
use bowerbird::events::Outlets;
use bowerbird::feedback::Feedback;
use bowerbird::mcp::{ConfigPointers, McpServer};
use bowerbird::observability::{Observability, ScrapeRecorder, SetGauges, track_requests};
use bowerbird_auth::Auth;
use bowerbird_core::store::Store;
use bowerbird_core::{Nudge, Registry};
use bowerbird_engine::Engine;
use bowerbird_engine::schedules::Schedules;
use bowerbird_indexers::Indexers;
use bowerbird_settings::SavedSettings;
use tokio::net::TcpListener;
use tokio::signal::{self, unix::SignalKind};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::http_server;

/// What runs in the background while `serve` does.
pub struct Workers {
    pub engine: Engine,
    pub schedules: Schedules,
    pub(crate) custom_certificate: crate::custom_certificate::CustomCertificate,
    pub(crate) webhooks: crate::webhooks::Webhooks,
}

impl Workers {
    pub async fn start(&self) {
        self.engine.start();
        self.schedules.start().await;
        tokio::spawn(self.custom_certificate.clone().run());
        tokio::spawn(self.webhooks.clone().run(self.engine.clone()));
    }
}

#[allow(clippy::too_many_arguments, reason = "what `run` built, passed once")]
pub async fn serve(
    registry: Arc<Registry>,
    config_pointers: &ConfigPointers,
    feedback: Feedback,
    auth: Auth,
    store: Store,
    outlets: &Outlets,
    indexers: Arc<Indexers>,
    workers: &Workers,
    listen: SocketAddr,
    saved: &SavedSettings,
    observability: &Observability,
) -> anyhow::Result<crate::Exit> {
    if !listen.ip().is_loopback() && auth.setup_needed().await.context("setup_needed")? {
        tracing::warn!(%listen, "no user yet: whoever reaches the UI first can set it up");
    }
    let metrics = observability.router(set_gauges(Gauged {
        store: store.clone(),
        engine: workers.engine.clone(),
        indexers: Arc::clone(&indexers),
        live_streams: Arc::new(outlets.live_streams()),
    }));
    let router = router(
        registry,
        config_pointers,
        feedback,
        auth,
        outlets,
        store,
        metrics,
    );
    let tcp = TcpListener::bind(listen)
        .await
        .with_context(|| format!("binding {listen}"))?;
    // The bound address, so `--listen` with port 0 says which port it got.
    let listen = tcp.local_addr().unwrap_or(listen);
    let certificates = workers.custom_certificate.certificates();
    let door = crate::https::door(Arc::clone(&certificates));
    let listener = crate::https::Listener::new(tcp, certificates)?;
    outlets.start_sinks().await?;
    workers.start().await;
    tracing::info!(%listen, "serving");
    // Held until the last answer is sent: while one is, a save answers `restarting`.
    let holder = saved.restart();
    let restart = Arc::new(AtomicBool::new(false));
    let stop = {
        let until = until_shutdown(outlets, holder.clone());
        let restart = Arc::clone(&restart);
        let stopping = Arc::clone(&indexers);
        async move {
            let restarting = until.await;
            stopping.stop();
            restart.store(restarting, Ordering::Relaxed);
        }
    };
    let (request, stopping) = (http_server::REQUEST_WAIT, http_server::STOP_WAIT);
    http_server::serve(listener, router, door, request, stopping, stop).await;
    drop(holder);
    indexers.http().settle_rate_limits().await;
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

/// Every route `serve` answers. Outside sign-in only the probes, the sign-in routes and the
/// UI's files: the kubelet has no credentials.
pub(crate) fn router(
    registry: Arc<Registry>,
    config_pointers: &ConfigPointers,
    feedback: Feedback,
    auth: Auth,
    outlets: &Outlets,
    store: Store,
    metrics: Router,
) -> Router {
    let metrics = metrics.layer(middleware::from_fn_with_state(
        auth.clone(),
        bowerbird_auth::authenticate_metrics,
    ));
    surfaces(
        registry,
        config_pointers,
        feedback,
        auth.clone(),
        outlets.live_router(auth),
    )
    .merge(metrics)
    .merge(probes(store))
    .layer(middleware::map_response(bowerbird_ui::name_ui))
    .layer(middleware::from_fn(track_requests))
}

/// REST and the Live stream behind a Session or Token, MCP behind a Token, the sign-in
/// routes, and the UI. The UI's files are served to anyone: they hold no data, and the app
/// shows setup or sign-in until it may call.
fn surfaces(
    registry: Arc<Registry>,
    config_pointers: &ConfigPointers,
    feedback: Feedback,
    auth: Auth,
    live: Router,
) -> Router {
    let mcp = Router::new()
        .nest_service(
            bowerbird_auth::MCP_PATH,
            McpServer::new(Arc::clone(&registry), config_pointers, feedback).http_service(),
        )
        .layer(middleware::from_fn_with_state(
            auth.clone(),
            bowerbird_auth::authenticate_agent,
        ));
    Router::new()
        .merge(bowerbird_http::rest::router(registry))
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
                        bowerbird_engine::schedules::gauges::set(connection, now)?;
                        bowerbird::events::gauges::set(connection, now)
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

/// Outside auth: the kubelet has no credentials. Plain routes rather than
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
    match store.check() {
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
    use bowerbird_core::{TokenScope, ToolClass};
    use serde_json::json;
    use tower::ServiceExt as _;

    use super::*;
    use crate::test_router::{
        mcp, mcp_answer, router_with, send, session_of, setup, token_of, token_with, tool,
    };

    fn operation(name: &str, bearer: Option<&str>) -> Request<Body> {
        let mut request =
            Request::post(format!("{}/{name}", bowerbird_http::rest::OPERATIONS_PATH))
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

    /// A router with MCP login on loopback.
    fn router(dir: &tempfile::TempDir) -> (Router, Arc<Registry>) {
        router_with(dir, crate::SourceConstants::default())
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

    fn get_with(path: &str, bearer: &str) -> Request<Body> {
        Request::get(path)
            .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
            .body(Body::empty())
            .unwrap()
    }

    /// A Token with `metrics` alone reads `/metrics` and nothing else, until a person removes
    /// it. Only a person makes one.
    #[tokio::test]
    async fn a_metrics_token_reads_the_metrics_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let (router, registry) = router(&dir);
        let session = session_of(&router, "ada@example.com").await;
        let agent = token_of(&router, &session).await;
        let call = |name: &str, bearer: &str, input: serde_json::Value| {
            let path = format!("{}/{name}", bowerbird_http::rest::OPERATIONS_PATH);
            send(&router, post(&path, bearer, input))
        };
        let scrape = |bearer: &str| send(&router, get_with("/metrics", bearer));

        let input = json!({"name": "Prometheus", "scopes": ["metrics"]});
        let (status, body) = call("token_add", &agent, input.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        for wrong in [
            json!({"name": " ", "scopes": ["metrics"]}),
            json!({"name": "Prometheus", "scopes": []}),
        ] {
            let (status, body) = call("token_add", &session, wrong).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        }
        let (status, body) = call("token_add", &session, input).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let made: serde_json::Value = serde_json::from_str(&body).unwrap();
        let metrics = made["value"].as_str().unwrap();
        assert_eq!(made["token"]["expires_at"], json!(null));
        assert_eq!(made["token"]["scopes"], json!(["metrics"]));

        assert_eq!(
            scrape(metrics).await,
            (StatusCode::OK, "the metrics".into())
        );
        // One of class Person reads its input first, then refuses every Token.
        let by_scope = registry
            .iter()
            .filter(|spec| spec.class != ToolClass::Person);
        for spec in by_scope {
            let (status, body) = send(&router, operation(spec.name, Some(metrics))).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{}: {body}", spec.name);
        }
        let refused = tool(&router, metrics, "system_info", json!({})).await;
        assert!(refused.unwrap_err().contains("forbidden"), "over MCP too");
        for path in [
            bowerbird_http::rest::OPERATIONS_PATH,
            &format!("{}/system_info", bowerbird_http::rest::OPERATIONS_PATH),
            bowerbird::events::LIVE_PATH,
        ] {
            let (status, body) = send(&router, get_with(path, metrics)).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {body}");
        }

        let (_, listed) = call("token_list", &session, json!({})).await;
        assert!(listed.contains("Prometheus"), "{listed}");
        assert!(!listed.contains(metrics), "its value is answered once");
        let id = json!({"token_id": made["token"]["id"]});
        let (status, body) = call("token_remove", &session, id).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(scrape(metrics).await.0, StatusCode::UNAUTHORIZED);
        let (_, listed) = call("token_list", &session, json!({})).await;
        assert!(!listed.contains("Prometheus"), "{listed}");
    }

    #[tokio::test]
    async fn the_metrics_take_a_session_or_a_token_with_the_scope() {
        let dir = tempfile::tempdir().unwrap();
        let (router, _) = router(&dir);
        let session = session_of(&router, "ada@example.com").await;
        let without: Vec<_> = (TokenScope::ALL.iter().copied())
            .filter(|scope| *scope != TokenScope::Metrics)
            .collect();
        let refused = token_with(&router, &session, &without).await;
        for (bearer, status) in [
            (token_of(&router, &session).await, StatusCode::OK),
            (refused, StatusCode::FORBIDDEN),
            (session, StatusCode::OK),
        ] {
            let scraped = send(&router, get_with("/metrics", &bearer)).await;
            assert_eq!(scraped.0, status);
        }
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
            let list = Request::get(bowerbird_http::rest::OPERATIONS_PATH)
                .body(Body::empty())
                .unwrap();
            refused("the list", send(&router, list).await);
            let live = Request::get(bowerbird::events::LIVE_PATH)
                .body(Body::empty())
                .unwrap();
            refused("the live stream", send(&router, live).await);
            let metrics = Request::get("/metrics").body(Body::empty()).unwrap();
            refused("the metrics", send(&router, metrics).await);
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
        assert_eq!(status, StatusCode::OK, "a session calls REST: {body}");
        let (status, body) = send(&router, mcp_call("system_info", Some(&session))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "but not MCP: {body}");
        let token = token_of(&router, &session).await;
        let (status, body) = send(&router, operation("system_info", Some(&token))).await;
        assert_eq!(status, StatusCode::OK, "a token calls REST: {body}");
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
        for path in ["/api/v1/operations/title_create", "/api/v2"] {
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
        let request = Request::get(bowerbird::events::LIVE_PATH)
            .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
            .body(Body::empty())
            .unwrap();
        let response = router.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let mut stream = response.into_body().into_data_stream();
        // The answer comes before the stream listens for Nudges; its first message, `reload`,
        // comes after.
        use futures::StreamExt as _;
        let first = stream.next().await.unwrap().unwrap();
        let first = String::from_utf8_lossy(&first);
        assert!(first.lines().any(|line| line == "event: reload"), "{first}");
        stream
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

    /// An open stream re-checks its credential every 10 s tick, as a request would.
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
            "a valid session's stream stays open across ticks"
        );

        let mut stream = open_live(&router, signed_out).await;
        let (status, body) = send(&router, post("/auth/sign-out", signed_out, json!({}))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(ends_within(&mut stream, tick).await, "signed out");

        let (status, body) = send(&router, operation("token_list", Some(&kept))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let tokens: serde_json::Value = serde_json::from_str(&body).unwrap();
        let set = |scopes: serde_json::Value| {
            let path = format!("{}/token_set", bowerbird_http::rest::OPERATIONS_PATH);
            let input = json!({"token_id": tokens["tokens"][0]["id"], "scopes": scopes});
            send(&router, post(&path, &kept, input))
        };
        let mut stream = open_live(&router, &token).await;
        assert_eq!(set(json!(["request"])).await.0, StatusCode::OK);
        assert!(ends_within(&mut stream, tick).await, "it reads no more");
        assert_eq!(set(json!(["read"])).await.0, StatusCode::OK);

        let mut stream = open_live(&router, &token).await;
        let remove = post(
            &format!("{}/token_remove", bowerbird_http::rest::OPERATIONS_PATH),
            &kept,
            json!({"token_id": tokens["tokens"][0]["id"]}),
        );
        let (status, body) = send(&router, remove).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(ends_within(&mut stream, tick).await, "Token revoked");

        let password = post(
            &format!("{}/user_set", bowerbird_http::rest::OPERATIONS_PATH),
            &kept,
            json!({"password": "new white horse", "current_password": "media_path"}),
        );
        let (status, body) = send(&router, password).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(
            ends_within(&mut kept_stream, tick).await,
            "a new password ends every session"
        );
    }

    /// A page posted to answers what to call instead, and MCP without a Token names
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
            body.contains("POST /api/v1/operations/<name> takes a session from POST /auth/sign-in"),
            "{body}"
        );
    }

    /// A page address loads the app whatever a name in it holds; only a missing
    /// file under `assets/` or a path the server owns answers 404.
    #[tokio::test]
    async fn a_page_address_loads_whatever_its_name_holds() {
        let dir = tempfile::tempdir().unwrap();
        let (router, _) = router(&dir);
        let get = |path: &str| Request::get(path).body(Body::empty()).unwrap();
        for page in [
            "/settings/trackers/small-tv-720p-..x",
            "/settings/trackers/a.b",
            "/index.html",
        ] {
            let (status, body) = send(&router, get(page)).await;
            assert_eq!(status, StatusCode::OK, "{page}");
            assert!(body.contains("<html"), "{page}: {body}");
        }
        for missing in ["/assets/missing.js", "/auth/nope"] {
            let (status, _) = send(&router, get(missing)).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{missing}");
        }
    }

    /// A page is asked for anew at each load, and an answer names the UI, so an open tab
    /// learns of a newer one.
    #[tokio::test]
    async fn a_page_is_never_kept_and_an_answer_names_the_ui() {
        let dir = tempfile::tempdir().unwrap();
        let (router, _) = router(&dir);
        let get = async |path: &str| {
            let request = Request::get(path).body(Body::empty()).unwrap();
            router.clone().oneshot(request).await.unwrap()
        };
        let mut page = String::new();
        for path in ["/", "/wants", "/index.html"] {
            let answer = get(path).await;
            assert_eq!(
                answer.headers()[header::CACHE_CONTROL],
                "no-cache",
                "{path}"
            );
            let body = axum::body::to_bytes(answer.into_body(), usize::MAX).await;
            page = String::from_utf8(body.unwrap().to_vec()).unwrap();
        }
        let answer = get("/auth/session").await;
        let named = answer.headers().get("x-bowerbird-ui");
        // A build without `ui/dist` serves a placeholder with no script.
        assert_eq!(named.is_some(), page.contains("/assets/"));
        if let Some(script) = named {
            let script = script.to_str().unwrap();
            assert!(page.contains(script), "{script}");
            assert_eq!(
                get(script).await.headers()[header::CACHE_CONTROL],
                "public, max-age=31536000, immutable"
            );
        }
    }

    /// A save that refused a value is an MCP error result, and a method other than
    /// POST or GET on an operation says operations take POST.
    #[tokio::test]
    async fn a_refused_save_is_an_mcp_error_and_another_method_says_post() {
        let dir = tempfile::tempdir().unwrap();
        let (router, _) = router(&dir);
        let session = session_of(&router, "ada@example.com").await;
        let token = token_of(&router, &session).await;
        let refused = tool(
            &router,
            &token,
            "settings_save",
            json!({"values": {"library.media_paths": {}}}),
        )
        .await
        .unwrap_err();
        let answer: serde_json::Value = serde_json::from_str(&refused).unwrap();
        assert_eq!(
            answer["errors"][0]["message"],
            "no such setting: library is a config item, sent whole in config (config_schema \
             describes it)",
            "{refused}"
        );
        let values = json!({"values": {"pruning.keep_jobs": "4d"}});
        tool(&router, &token, "settings_save", values)
            .await
            .unwrap();

        let put = Request::put(format!(
            "{}/title_list",
            bowerbird_http::rest::OPERATIONS_PATH
        ))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
        let (status, body) = send(&router, put).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{body}");
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["error"]["message"], "operations take POST", "{body}");
    }

    #[tokio::test]
    async fn mcp_serves_two_revisions_and_names_them_to_others() {
        let dir = tempfile::tempdir().unwrap();
        let (router, _) = router(&dir);
        let session = session_of(&router, "ada@example.com").await;
        let token = token_of(&router, &session).await;
        let served = bowerbird::mcp::SERVED.to_string();
        let older = bowerbird::mcp::OLDER.to_string();
        let ask = async |method: &str, params: serde_json::Value, headers: &[(&str, &str)]| {
            let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
            let (_, body) = send(&router, mcp(&token, body, headers)).await;
            serde_json::from_str::<serde_json::Value>(&body).unwrap()
        };
        let call = json!({"name": "system_info", "arguments": {}});

        // The older revision opens with a handshake, then names itself in the header alone.
        for asked in [older.as_str(), "2025-06-18", served.as_str()] {
            let params = json!({
                "protocolVersion": asked, "capabilities": {},
                "clientInfo": {"name": "old", "version": "1"},
            });
            let answer = ask("initialize", params, &[]).await;
            assert_eq!(
                answer["result"]["protocolVersion"],
                json!(older),
                "{asked}: {answer}"
            );
        }
        let header = [("mcp-protocol-version", older.as_str())];
        let old_list = ask("tools/list", json!({}), &header).await;
        let answer = ask("tools/call", call.clone(), &header).await;
        assert_eq!(answer["result"]["isError"], json!(false), "{answer}");

        // The current one has no handshake: every request names the revision in `_meta` too.
        let (_, list) = mcp_answer(&router, &token, "tools/list", None, json!({})).await;
        assert!(list["result"]["tools"].is_array(), "{list}");
        assert_eq!(
            old_list["result"]["tools"], list["result"]["tools"],
            "the same tools"
        );
        let name = Some("system_info");
        let (_, answer) = mcp_answer(&router, &token, "tools/call", name, call.clone()).await;
        assert_eq!(answer["result"]["isError"], json!(false), "{answer}");

        for other in ["2025-06-18", "2030-01-01"] {
            let mut params = call.clone();
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": other,
                "io.modelcontextprotocol/clientCapabilities": {},
            });
            let headers = [
                ("mcp-protocol-version", other),
                ("mcp-method", "tools/call"),
                ("mcp-name", "system_info"),
            ];
            let answer = ask("tools/call", params, &headers).await;
            assert_eq!(answer["error"]["code"], -32022, "{other}: {answer}");
            let supported = &answer["error"]["data"]["supported"];
            assert_eq!(supported, &json!([served, older]), "{other}: {answer}");
        }
    }

    #[tokio::test]
    async fn a_token_lists_only_the_tools_it_can_call() {
        let dir = tempfile::tempdir().unwrap();
        let (router, _) = router(&dir);
        let session = session_of(&router, "ada@example.com").await;
        let of = async |scopes: &[TokenScope]| -> Vec<bool> {
            let token = token_with(&router, &session, scopes).await;
            let (_, list) = mcp_answer(&router, &token, "tools/list", None, json!({})).await;
            let tools = list["result"]["tools"].as_array().unwrap();
            [
                "title_read",
                "title_create",
                "settings_save",
                "title_delete",
                "token_add",
            ]
            .iter()
            .map(|name| tools.iter().any(|tool| tool["name"] == *name))
            .collect()
        };
        use TokenScope::{Delete, Manage, Metrics, Read, Request};
        assert_eq!(of(&[Read]).await, [true, false, false, false, false]);
        assert_eq!(
            of(&[Read, Request]).await,
            [true, true, false, false, false]
        );
        assert_eq!(
            of(&[Manage, Delete]).await,
            [false, false, true, true, false]
        );
        assert_eq!(of(&[Metrics]).await, [false; 5]);
        assert_eq!(of(TokenScope::ALL).await, [true, true, true, true, false]);
    }

    /// An agent loads `tools/list` before anything else, so it stays small: names,
    /// descriptions and input schemas, no output schemas. An answer is its JSON
    /// once, as text, not again as `structuredContent`.
    #[tokio::test]
    async fn mcp_lists_tools_within_a_budget_and_answers_once() {
        const BUDGET: usize = 100_000;
        // A description says what the tool does and what tells it from its
        // neighbors; an answer's fields are described in its output schema.
        const DESCRIPTION_BUDGET: usize = 1_300;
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
        let long: Vec<_> = tools
            .iter()
            .filter(|tool| {
                tool["description"].as_str().unwrap_or_default().len() > DESCRIPTION_BUDGET
            })
            .map(|tool| &tool["name"])
            .collect();
        assert!(
            long.is_empty(),
            "descriptions over {DESCRIPTION_BUDGET} bytes: {long:?}"
        );
        // The list leaves out `additionalProperties: false`; a call still refuses
        // an unknown key by name.
        assert!(!list.to_string().contains("additionalProperties\":false"));
        // An embedded Config item points to config_schema.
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
            "default media path",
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
            let path = format!("{}/settings_get", bowerbird_http::rest::OPERATIONS_PATH);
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

    /// Whether the stream carries a Nudge named `name` within `wait`.
    async fn nudged_within(
        stream: &mut axum::body::BodyDataStream,
        name: &str,
        wait: Duration,
    ) -> bool {
        use futures::StreamExt as _;
        tokio::time::timeout(wait, async {
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.unwrap();
                for line in String::from_utf8_lossy(&chunk).lines() {
                    let Some(data) = line.strip_prefix("data: ") else {
                        continue;
                    };
                    let data: serde_json::Value = serde_json::from_str(data).unwrap();
                    if data["name"] == name {
                        return;
                    }
                }
            }
        })
        .await
        .is_ok()
    }

    /// Make default nudges every open page to read the new Default.
    #[tokio::test]
    async fn make_default_nudges_open_pages() {
        let dir = tempfile::tempdir().unwrap();
        let (router, _) = router(&dir);
        let session = session_of(&router, "ada@example.com").await;
        let mut stream = open_live(&router, &session).await;
        let set = post(
            &format!(
                "{}/new_want_profile_set",
                bowerbird_http::rest::OPERATIONS_PATH
            ),
            &session,
            json!({"profile_id": "1080p-compressed"}),
        );
        let (status, body) = send(&router, set).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(
            nudged_within(&mut stream, "new_want_profile", Duration::from_secs(10)).await,
            "no new_want_profile nudge"
        );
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

    /// A save that needs a restart answers when it begins, every open page counts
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
            feedback,
            ..
        } = crate::app_in(dir.path());
        let router = super::router(
            Arc::new(registry),
            &config_pointers,
            feedback,
            auth,
            &outlets,
            store,
            Router::new(),
        );
        let session = session_of(&router, "ada@example.com").await;
        let save = |values: serde_json::Value| {
            let path = format!("{}/settings_save", bowerbird_http::rest::OPERATIONS_PATH);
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

        let restart = json!({"values": {"server.mode": "shadow"}});
        let (status, body) = send(&router, save(restart)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let answer: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(answer["restart_in"], 3, "{answer}");
        let saved_at = Instant::now();
        let second = Duration::from_secs(1);
        let early = countdown_within(&mut stream, second + second / 2).await;
        assert_eq!(early, [(3, 0), (2, 10)]);

        let again = json!({"values": {"server.mode": "active"}});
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
            "the live stream ends"
        );
    }

    /// Every key `sent` holds, `listed` holds with the same value; a list holds as many.
    fn holds(listed: &serde_json::Value, sent: &serde_json::Value) -> bool {
        use serde_json::Value;
        match (listed, sent) {
            (Value::Object(listed), Value::Object(sent)) => sent
                .iter()
                .all(|(key, value)| listed.get(key).is_some_and(|got| holds(got, value))),
            (Value::Array(listed), Value::Array(sent)) => {
                listed.len() == sent.len() && listed.iter().zip(sent).all(|(a, b)| holds(a, b))
            }
            _ => listed == sent,
        }
    }

    /// One Config kind as an agent changes it: an item, its Secrets, a good edit, and the
    /// kind's commonest mistake, the field that names it and the value typed there.
    struct KindCase {
        item: serde_json::Value,
        secrets: serde_json::Value,
        edit: serde_json::Value,
        mistake: serde_json::Value,
        field: &'static str,
        typed: String,
    }

    /// Made up; fits a Secret's name and an id, as many real keys do.
    const TYPED: &str = "made-up-key-5f0c9a17e2";

    fn kind_cases(media: &std::path::Path) -> std::collections::BTreeMap<&'static str, KindCase> {
        let films = media.join("films");
        std::fs::create_dir_all(&films).unwrap();
        let missing = media.join(TYPED).display().to_string();
        let source = "fn feed_request(feed) { #{ url: url(feed.url, \"rss\") } }\n\
            fn parse(response) { #{ listings: [] } }\n";
        let adapter =
            json!({"name": "Made Up", "url": "https://tracker.example/", "source": source});
        let tracker = json!({"name": "Made Up", "adapter": "example-form", "url": "https://tracker.example/",
            "username": "tracker.made-up.username",
            "password": "tracker.made-up.password",
        });
        let jellyfin =
            json!({"url": "http://jellyfin.test:8096", "api_key": "jellyfin_sink.made-up.api_key"});
        let plex = json!({"url": "http://plex.test:32400", "token": "plex_server.made-up.token"});
        let list = json!({"kind": "address", "url": "http://127.0.0.1:9/ours/json", "profile": "1080p-compressed"});
        let with = |item: &serde_json::Value, key: &str, value: serde_json::Value| {
            let mut item = item.clone();
            item[key] = value;
            item
        };
        std::collections::BTreeMap::from([
            (
                "jellyfin_sink",
                KindCase {
                    edit: with(
                        &jellyfin,
                        "path_mappings",
                        json!([{"path_in_bowerbird": "/media", "path_in_jellyfin": "/data"}]),
                    ),
                    mistake: with(
                        &jellyfin,
                        "url",
                        json!(format!("http://jellyfin.test:8096/?api_key={TYPED}")),
                    ),
                    item: jellyfin,
                    secrets: json!({"jellyfin_sink.made-up.api_key": "x"}),
                    field: "url",
                    typed: TYPED.to_owned(),
                },
            ),
            (
                "plex_server",
                KindCase {
                    edit: with(&plex, "sync_watch_data", json!(true)),
                    // The token typed into the address.
                    mistake: with(
                        &plex,
                        "url",
                        json!(format!("http://plex.test:32400/?X-Plex-Token={TYPED}")),
                    ),
                    item: plex,
                    secrets: json!({"plex_server.made-up.token": "x"}),
                    field: "url",
                    typed: TYPED.to_owned(),
                },
            ),
            (
                "list",
                KindCase {
                    edit: with(&list, "enabled", json!(false)),
                    // A key typed into the address.
                    mistake: with(
                        &list,
                        "url",
                        json!(format!("https://lists.test/ours/json?apikey={TYPED}")),
                    ),
                    item: list,
                    secrets: json!({}),
                    field: "url",
                    typed: TYPED.to_owned(),
                },
            ),
            (
                "library",
                KindCase {
                    item: json!({"media_paths": [{"id": "films", "path": films, "download_folder": crate::testing::DOWNLOADS}]}),
                    secrets: json!({}),
                    edit: json!({"media_paths": [{"id": "films", "path": films, "download_folder": crate::testing::DOWNLOADS, "films": true, "shows": true, "tags": [["standup"]]}]}),
                    mistake: json!({"media_paths": [{"id": "films", "path": missing, "download_folder": crate::testing::DOWNLOADS}]}),
                    field: "media_paths.films.path",
                    typed: missing,
                },
            ),
            (
                "profile",
                KindCase {
                    item: json!({"levels": [{"resolution": "1080p", "target": "4GB/h"}]}),
                    secrets: json!({}),
                    edit: json!({"levels": [{"resolution": "1080p", "target": "6GB/h"}]}),
                    // A Rate written as a bare number.
                    mistake: json!({"levels": [{"resolution": "1080p", "target": 7.25}]}),
                    field: "levels.0.target",
                    typed: "7.25".to_owned(),
                },
            ),
            (
                "tracker",
                KindCase {
                    edit: with(&tracker, "pages_per_search", json!(5)),
                    // The password typed where the Secret's name goes.
                    mistake: with(&tracker, "password", json!(TYPED)),
                    item: tracker,
                    secrets: json!({"tracker.made-up.username": "x", "tracker.made-up.password": "x"}),
                    field: "password",
                    typed: TYPED.to_owned(),
                },
            ),
            (
                "automation",
                KindCase {
                    edit: json!({"name": "No long shows", "triggers": ["title.requested"],
                        "code": "fn run(event) { [webhook_send()] }",
                        "webhook": {"url": "https://receiver.example/"}}),
                    // Text where a year goes.
                    mistake: json!({"name": "Old films", "triggers": ["title.requested"],
                        "webhook": {"url": "https://receiver.example/"},
                        "actions": {"webhook_send": true},
                        "conditions": [{"fact": "year", "test": "to", "values": [TYPED]}]}),
                    item: json!({"name": "Old films", "triggers": ["title.requested"],
                        "webhook": {"url": "https://receiver.example/"},
                        "actions": {"webhook_send": true},
                        "conditions": [{"fact": "year", "test": "to", "values": ["1950"]}]}),
                    secrets: json!({}),
                    field: "conditions.0.values.0",
                    typed: TYPED.to_owned(),
                },
            ),
            (
                "adapter",
                KindCase {
                    edit: with(&adapter, "name", json!("Made Up Too")),
                    mistake: with(&adapter, "hosts", json!([format!("https://{TYPED}.test/")])),
                    item: adapter,
                    secrets: json!({}),
                    field: "hosts.0",
                    typed: TYPED.to_owned(),
                },
            ),
        ])
    }

    /// BEHAVIORS.md 9.4: an agent with a Token changes every Config kind `config_schema`
    /// names over MCP alone: adds an item, edits it, and removes it, except the Library,
    /// whose removal is refused (statement 9.18). The kind's commonest
    /// mistake is refused by its field, never echoing the value, and changes nothing.
    #[tokio::test]
    async fn an_agent_changes_each_config_kind_over_mcp_and_a_mistake_names_its_field() {
        let dir = tempfile::tempdir().unwrap();
        let media = tempfile::tempdir().unwrap();
        let (router, _) = router(&dir);
        let session = session_of(&router, "ada@example.com").await;
        let token = token_of(&router, &session).await;
        let cases = kind_cases(media.path());

        let schema = tool(&router, &token, "config_schema", json!({}))
            .await
            .unwrap();
        let mut kinds: Vec<&str> = schema["kinds"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        kinds.sort_unstable();
        assert_eq!(
            kinds,
            cases.keys().copied().collect::<Vec<_>>(),
            "each config kind has a case here"
        );

        let id = "made-up";
        for (kind, case) in &cases {
            let id = if *kind == "library" { "library" } else { id };
            let save = |item: &serde_json::Value, secrets: &serde_json::Value| json!({"config": [{"kind": kind, "id": id, "item": item}], "secrets": secrets});
            let listed = || async {
                let listed = tool(&router, &token, "config_list", json!({"kind": kind}))
                    .await
                    .unwrap();
                let items = listed["kinds"][0]["items"].as_array().unwrap().clone();
                items.into_iter().find(|entry| entry["id"] == id)
            };
            let held = |entry: Option<serde_json::Value>, item: &serde_json::Value| {
                let entry = entry.unwrap_or_else(|| panic!("{kind}: not listed"));
                assert_eq!(entry["errors"], json!([]), "{kind}: {entry}");
                assert!(holds(&entry["item"], item), "{kind}: {entry}");
            };

            let answer = tool(
                &router,
                &token,
                "settings_save",
                save(&case.item, &case.secrets),
            )
            .await
            .unwrap_or_else(|error| panic!("{kind}: {error}"));
            assert_eq!(answer["config"][0]["action"], "create", "{kind}: {answer}");
            held(listed().await, &case.item);

            let answer = tool(
                &router,
                &token,
                "settings_save",
                save(&case.edit, &json!({})),
            )
            .await
            .unwrap_or_else(|error| panic!("{kind}: {error}"));
            assert_eq!(answer["config"][0]["action"], "update", "{kind}: {answer}");
            held(listed().await, &case.edit);

            let refused = tool(
                &router,
                &token,
                "settings_save",
                save(&case.mistake, &json!({})),
            )
            .await
            .expect_err(kind);
            let answer: serde_json::Value = serde_json::from_str(&refused).unwrap();
            let fields: Vec<_> = answer["errors"]
                .as_array()
                .unwrap()
                .iter()
                .map(|refused| (&refused["kind"], &refused["id"], &refused["field"]))
                .collect();
            assert_eq!(
                fields,
                [(&json!(kind), &json!(id), &json!(case.field))],
                "{kind}: {answer}"
            );
            assert!(
                !answer.to_string().contains(&case.typed),
                "{kind}: {answer}"
            );
            held(listed().await, &case.edit);

            let answer = tool(
                &router,
                &token,
                "settings_save",
                save(&json!(null), &json!({})),
            )
            .await;
            if *kind == "library" {
                let refused: serde_json::Value =
                    serde_json::from_str(&answer.expect_err(kind)).unwrap();
                assert_eq!(refused["errors"][0]["id"], "library", "{refused}");
                held(listed().await, &case.edit);
                continue;
            }
            let answer = answer.unwrap_or_else(|error| panic!("{kind}: {error}"));
            assert_eq!(answer["config"][0]["action"], "delete", "{kind}: {answer}");
            assert!(listed().await.is_none(), "{kind}: removed");
        }
    }
}

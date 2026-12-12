use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Context as _;
use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::middleware;
use axum::routing::get;
use bowerbird_auth::Auth;
use bowerbird_core::Registry;
use bowerbird_engine::Engine;
use bowerbird_events::Events;
use bowerbird_mcp::McpServer;
use bowerbird_observability::{Observability, ScrapeRecorder, SetGauges, track_requests};
use bowerbird_schedules::Schedules;
use bowerbird_settings::SettingsSection;
use bowerbird_store::Store;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::signal::{self, unix::SignalKind};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ServeSettings {
    /// Address REST and MCP listen on.
    pub listen: SocketAddr,
    /// `Host` headers MCP over HTTP accepts besides loopback and the host of
    /// `auth.public_url`, e.g. `server` or `server:7979`. REST takes any.
    pub mcp_allowed_hosts: Vec<String>,
}

impl Default for ServeSettings {
    fn default() -> Self {
        Self {
            listen: SocketAddr::from(([127, 0, 0, 1], 7979)),
            mcp_allowed_hosts: Vec::new(),
        }
    }
}

impl SettingsSection for ServeSettings {
    const KEY: &'static str = "serve";
    const LOCKED: &'static [(&'static str, &'static str)] = &[("listen", "could leave no way in")];
}

/// What runs in the background while `serve` does.
pub struct Workers {
    pub engine: Engine,
    pub schedules: Schedules,
}

pub async fn serve(
    registry: Arc<Registry>,
    auth: Auth,
    store: Store,
    events: &Events,
    workers: &Workers,
    settings: ServeSettings,
    observability: &Observability,
) -> anyhow::Result<()> {
    let listen = settings.listen;
    // Before binding, so a bad path or a failed migration fails the process, not a request
    // after the pod is Ready.
    store.check().await.context("store not ready")?;
    auth.seed().await.context("auth.seed")?;
    if !listen.ip().is_loopback() && auth.setup_needed().await.context("setup_needed")? {
        tracing::warn!(%listen, "no user yet: whoever reaches the UI first can set it up");
    }
    let mut mcp_hosts = settings.mcp_allowed_hosts;
    mcp_hosts.extend(auth.public_host().map(str::to_owned));
    let router = surfaces(
        Arc::clone(&registry),
        auth,
        &mcp_hosts,
        events.live_router(),
    )
    // Each Webhook checks its own secret.
    .merge(events.router(registry))
    // Outside auth: a scraper and the kubelet have no credentials.
    .merge(observability.router(set_gauges(store.clone(), workers.engine.clone())))
    .merge(probes(store))
    .layer(middleware::from_fn(track_requests));
    let listener = TcpListener::bind(listen)
        .await
        .with_context(|| format!("binding {listen}"))?;
    events.start_sinks().await?;
    workers.engine.start();
    workers.schedules.start().await;
    // The bound address, so `serve.listen` with port 0 says which port it got.
    let listen = listener.local_addr().unwrap_or(listen);
    tracing::info!(%listen, "serving");
    axum::serve(listener, router)
        .with_graceful_shutdown({
            let close_live = events.live_closer();
            async move {
                shutdown_signal().await;
                close_live();
            }
        })
        .await?;
    Ok(())
}

/// REST, MCP and the Live stream behind sign-in, the sign-in routes, and the UI. The UI's
/// files are served to anyone: they hold no data, and the app shows setup or sign-in until
/// it may call.
fn surfaces(registry: Arc<Registry>, auth: Auth, mcp_hosts: &[String], live: Router) -> Router {
    Router::new()
        .merge(bowerbird_rest::router(Arc::clone(&registry)))
        .merge(live)
        .nest_service("/mcp", McpServer::new(registry).http_service(mcp_hosts))
        .layer(middleware::from_fn_with_state(
            auth.clone(),
            bowerbird_auth::authenticate,
        ))
        .merge(bowerbird_auth::router(auth))
        .fallback(bowerbird_ui::serve)
}

/// Each area's gauges, read from the store for a scrape.
fn set_gauges(store: Store, engine: Engine) -> SetGauges {
    Arc::new(move |recorder: ScrapeRecorder| {
        let (store, engine) = (store.clone(), engine.clone());
        Box::pin(async move {
            let into = Arc::clone(&recorder);
            let areas = store
                .call(move |connection| {
                    let now = bowerbird_core::date::now_seconds();
                    metrics::with_local_recorder(&*into, || {
                        bowerbird_store::gauges::set(connection, now)?;
                        bowerbird_events::gauges::set(connection, now)
                    })
                })
                .await;
            if let Err(error) = areas.and(engine.set_gauges(recorder).await) {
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
mod tests {
    use axum::body::Body;
    use axum::http::{Request, header};
    use bowerbird_core::{CallContext, Caller};
    use bowerbird_settings::Settings;
    use serde_json::json;
    use tower::ServiceExt as _;

    use super::*;

    async fn send(router: &Router, request: Request<Body>) -> (StatusCode, String) {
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

    fn mcp_call(name: &str) -> Request<Body> {
        let call = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": {}},
        });
        Request::post("/mcp")
            .header(header::HOST, "localhost")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .body(Body::from(call.to_string()))
            .unwrap()
    }

    fn local() -> CallContext {
        CallContext {
            caller: Caller::Local,
        }
    }

    fn setup(email: &str) -> Request<Body> {
        let input = json!({"email": email, "password": "root"});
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
            ]
        );
    }

    /// A seeded Token is nobody: setup still shows, and the Token still calls.
    #[tokio::test]
    async fn a_seeded_token_calls_while_setup_shows() {
        let dir = tempfile::tempdir().unwrap();
        let token = dir.path().join("token");
        std::fs::write(&token, "bbt_seed-test").unwrap();
        let flags = [
            format!("paths.data_dir={}", dir.path().display()),
            format!("auth.seed={{token: {{file: '{}'}}}}", token.display()),
        ];
        let settings = Settings::from_sources(None, [], &flags).unwrap();
        let crate::App {
            registry,
            auth,
            events,
            ..
        } = crate::app(settings).unwrap();
        auth.seed().await.unwrap();
        let router = surfaces(Arc::new(registry), auth, &[], events.live_router());
        let (status, body) = send(&router, operation("user_list", Some("bbt_seed-test"))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body.contains(r#""users":[]"#), "{body}");
        let state = Request::get("/auth/session").body(Body::empty()).unwrap();
        let (_, body) = send(&router, state).await;
        assert!(body.contains(r#""setup":true"#), "{body}");
    }

    /// Every operation over REST and MCP refuses a caller without credentials, before setup
    /// and after; setup works once.
    #[tokio::test]
    async fn no_operation_is_reachable_without_signing_in() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = format!("paths.data_dir={}", dir.path().display());
        let settings = Settings::from_sources(None, [], &[data_dir]).unwrap();
        let crate::App {
            registry,
            auth,
            events,
            ..
        } = crate::app(settings).unwrap();
        let registry = Arc::new(registry);
        let router = surfaces(Arc::clone(&registry), auth, &[], events.live_router());
        let names: Vec<&str> = registry.iter().map(|spec| spec.name).collect();
        assert!(names.len() > 20, "the registry is empty: {names:?}");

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
                refused(name, send(&router, mcp_call(name)).await);
            }
            if stage == "before setup" {
                let (status, body) = send(&router, setup("ada@example.com")).await;
                assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
            }
        }
        let (status, body) = send(&router, setup("eve@example.com")).await;
        assert_eq!(status, StatusCode::CONFLICT, "setup works once: {body}");

        let input = json!({"name": "agent", "user": "ada@example.com"});
        let added = registry.call(local(), "token_add", input).await.unwrap();
        let value = added["value"].as_str().unwrap();
        let (status, body) = send(&router, operation("system_info", Some(value))).await;
        assert_eq!(status, StatusCode::OK, "a Token signs in: {body}");
        let page = Request::get("/").body(Body::empty()).unwrap();
        assert_eq!(
            send(&router, page).await.0,
            StatusCode::OK,
            "the UI's files need no sign-in"
        );
    }
}

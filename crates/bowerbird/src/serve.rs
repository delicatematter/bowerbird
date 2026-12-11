use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context as _, bail};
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
use bowerbird_observability::{Observability, track_requests};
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
}

pub async fn serve(
    registry: Arc<Registry>,
    auth: Auth,
    store: Store,
    events: &Events,
    engine: &Engine,
    settings: ServeSettings,
    observability: &Observability,
) -> anyhow::Result<()> {
    let listen = settings.listen;
    // Before binding, so a bad path or a failed migration fails the process, not a request
    // after the pod is Ready.
    store.check().await.context("store not ready")?;
    if !listen.ip().is_loopback() {
        if auth.allow_anonymous() {
            tracing::warn!(
                %listen,
                "auth.allow_anonymous: anyone who reaches this address without credentials can \
                 call every operation but user and API token management, whether or not users \
                 exist. Only safe where everyone who can reach it is trusted, or behind a proxy that \
                 authenticates"
            );
        } else if !auth.configured().await? {
            bail!(
                "refusing to serve on {listen} with no way to sign in: anyone who can reach it \
                 could call every operation. Add a user first (bowerbird user-add --name <name> \
                 --password-stdin), configure auth.oidc, listen on a loopback address, or, \
                 behind a proxy that authenticates, set auth.allow_anonymous"
            );
        }
    }
    let webhooks = events.router(Arc::clone(&registry));
    let mut mcp_hosts = settings.mcp_allowed_hosts;
    mcp_hosts.extend(auth.public_host().map(str::to_owned));
    let router = Router::new()
        .merge(bowerbird_rest::router(Arc::clone(&registry)))
        .nest_service("/mcp", McpServer::new(registry).http_service(&mcp_hosts))
        .fallback(bowerbird_ui::serve)
        .layer(middleware::from_fn_with_state(
            auth.clone(),
            bowerbird_auth::authenticate,
        ))
        // Outside auth: the sign-in pages must be reachable, and a scraper needs no credentials.
        .merge(bowerbird_auth::router(auth))
        // Each Webhook checks its own secret.
        .merge(webhooks)
        .merge(observability.router())
        .merge(probes(store))
        .layer(middleware::from_fn(track_requests));
    let listener = TcpListener::bind(listen)
        .await
        .with_context(|| format!("binding {listen}"))?;
    events.start_sinks().await?;
    engine.start();
    tracing::info!(%listen, "serving");
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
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

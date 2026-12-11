use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context as _, bail};
use axum::Router;
use axum::middleware;
use bowerbird_auth::Auth;
use bowerbird_core::Registry;
use bowerbird_engine::Engine;
use bowerbird_events::Events;
use bowerbird_mcp::McpServer;
use bowerbird_observability::{Observability, track_requests};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::signal::{self, unix::SignalKind};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ServeSettings {
    /// Address REST and MCP listen on.
    pub listen: SocketAddr,
}

impl Default for ServeSettings {
    fn default() -> Self {
        Self {
            listen: SocketAddr::from(([127, 0, 0, 1], 7979)),
        }
    }
}

impl SettingsSection for ServeSettings {
    const KEY: &'static str = "serve";
}

pub async fn serve(
    registry: Arc<Registry>,
    auth: Auth,
    events: &Events,
    engine: &Engine,
    settings: ServeSettings,
    observability: &Observability,
) -> anyhow::Result<()> {
    let listen = settings.listen;
    if !listen.ip().is_loopback() && !auth.configured().await? {
        bail!(
            "refusing to serve on {listen} with no way to sign in: anyone who can reach it \
             could call every operation. Add a user first (bowerbird user-add --name <name> \
             --password <password>), configure auth.oidc, or listen on a loopback address"
        );
    }
    let webhooks = events.router(Arc::clone(&registry))?;
    let router = Router::new()
        .merge(bowerbird_rest::router(Arc::clone(&registry)))
        .nest_service("/mcp", McpServer::new(registry).http_service())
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

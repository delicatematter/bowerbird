use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Context as _;
use axum::Router;
use axum::extract::Request;
use axum::middleware::{self, Next};
use axum::response::Response;
use bowerbird_core::{Caller, Registry};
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
    events: &Events,
    settings: ServeSettings,
    observability: &Observability,
) -> anyhow::Result<()> {
    let listen = settings.listen;
    let webhooks = events.router(Arc::clone(&registry))?;
    let router = Router::new()
        .merge(bowerbird_rest::router(Arc::clone(&registry)))
        .nest_service("/mcp", McpServer::new(registry).http_service())
        .fallback(bowerbird_ui::serve)
        .layer(middleware::from_fn(authenticate))
        // Each Webhook checks its own secret.
        .merge(webhooks)
        // Outside auth, so a scraper needs no credentials once #14 lands.
        .merge(observability.router())
        .layer(middleware::from_fn(track_requests));
    let listener = TcpListener::bind(listen)
        .await
        .with_context(|| format!("binding {listen}"))?;
    events.start_sinks().await?;
    tracing::info!(%listen, "serving");
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

// Placeholder until auth lands: every HTTP caller is anonymous.
async fn authenticate(mut request: Request, next: Next) -> Response {
    request.extensions_mut().insert(Caller::Anonymous);
    next.run(request).await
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

use std::sync::Arc;

use anyhow::Context as _;
use axum::Router;
use axum::extract::Request;
use axum::middleware::{self, Next};
use axum::response::Response;
use bowerbird_core::{Caller, Registry};
use bowerbird_mcp::McpServer;
use tokio::net::TcpListener;
use tokio::signal::{self, unix::SignalKind};

pub async fn serve(registry: Arc<Registry>, listen: &str) -> anyhow::Result<()> {
    let router = Router::new()
        .merge(bowerbird_rest::router(Arc::clone(&registry)))
        .nest_service("/mcp", McpServer::new(registry).http_service())
        .fallback(bowerbird_ui::serve)
        .layer(middleware::from_fn(authenticate));
    let listener = TcpListener::bind(listen)
        .await
        .with_context(|| format!("binding {listen}"))?;
    tracing::info!(listen, "serving");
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

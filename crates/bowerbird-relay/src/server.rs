use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use hyper_util::server::graceful::GracefulShutdown;
use tokio::net::TcpListener;

use crate::relay::{Body, Handler, text};

/// The public listener: `/health`, `/about`, `/settings` and the upstreams. When `stop` resolves
/// it takes no new connection and returns once the answers in flight are sent, or after the
/// request timeout.
pub async fn serve(listener: TcpListener, relay: Arc<Handler>, stop: impl Future<Output = ()>) {
    let drain = relay.request_timeout();
    let answer = move |request: Request<Incoming>| {
        let relay = relay.clone();
        async move {
            let (parts, _body) = request.into_parts();
            let handled = relay.handle(parts);
            tokio::time::timeout(relay.request_timeout(), handled)
                .await
                .unwrap_or_else(|_| text(StatusCode::GATEWAY_TIMEOUT, "timed out"))
        }
    };
    accept(listener, answer, stop, drain).await;
}

/// The private listener: `/metrics`, and `POST /run`, which answers when the feed run ends.
pub async fn serve_metrics(
    listener: TcpListener,
    relay: Arc<Handler>,
    stop: impl Future<Output = ()>,
) {
    let drain = relay.request_timeout();
    let answer = move |request: Request<Incoming>| {
        let relay = relay.clone();
        async move {
            match (request.method(), request.uri().path()) {
                (_, "/metrics") => {}
                (&Method::POST, "/run") => {
                    return match relay.run().await {
                        true => text(StatusCode::OK, "ok"),
                        false => text(StatusCode::BAD_GATEWAY, "not all of it ran"),
                    };
                }
                _ => return text(StatusCode::NOT_FOUND, "not found"),
            }
            let mut response = Response::new(Body::from(relay.metrics_text()));
            response.headers_mut().insert(
                hyper::header::CONTENT_TYPE,
                hyper::header::HeaderValue::from_static("text/plain; version=0.0.4"),
            );
            response
        }
    };
    accept(listener, answer, stop, drain).await;
}

async fn accept<F, Fut>(
    listener: TcpListener,
    answer: F,
    stop: impl Future<Output = ()>,
    drain: Duration,
) where
    F: Fn(Request<Incoming>) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Response<Body>> + Send + 'static,
{
    let graceful = GracefulShutdown::new();
    let mut stop = std::pin::pin!(stop);
    loop {
        let accepted = tokio::select! {
            () = &mut stop => break,
            accepted = listener.accept() => accepted,
        };
        let (stream, _) = match accepted {
            Ok(accepted) => accepted,
            // Out of file descriptors and the like: back off, then the next accept may work.
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let answer = answer.clone();
        let watcher = graceful.watcher();
        tokio::spawn(async move {
            let service = service_fn(move |request| {
                let answer = answer(request);
                async move { Ok::<_, Infallible>(answer.await) }
            });
            let connection = http1::Builder::new().serve_connection(TokioIo::new(stream), service);
            let _ = watcher.watch(connection).await;
        });
    }
    drop(listener);
    // A client reading slower than this is cut off rather than holding up the stop.
    let _ = tokio::time::timeout(drain, graceful.shutdown()).await;
}

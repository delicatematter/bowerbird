use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::server::graceful::GracefulShutdown;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

use crate::relay::{Body, Handler, text};
use crate::unsent::{Handover, Watched};

/// For the request head, and for a TLS handshake: a client that sends nothing holds no task.
/// Both hold a connection, so the connection bound covers them.
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);

/// The public listener: `/health`, `/about` and the upstreams. When `stop` resolves it takes
/// no new connection and returns once the answers in flight are sent, or after `drain`.
pub async fn serve(
    listener: TcpListener,
    relay: Arc<Handler>,
    tls: Option<TlsAcceptor>,
    stop: impl Future<Output = ()>,
) {
    let drain = relay.request_timeout();
    let public = relay.clone();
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
    accept(listener, tls, Some(public), answer, stop, drain).await;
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
    accept(listener, None, None, answer, stop, drain).await;
}

async fn accept<F, Fut>(
    listener: TcpListener,
    tls: Option<TlsAcceptor>,
    // The public listener's relay, for its unread answers and connection bound. The metrics
    // listener has neither.
    public: Option<Arc<Handler>>,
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
        // Taken before the TLS handshake, which holds a descriptor as long as a request does.
        let slot = match &public {
            None => None,
            Some(relay) => match relay.connections().clone().try_acquire_owned() {
                Ok(slot) => Some(slot),
                Err(_) => {
                    relay.refuse_connection();
                    continue;
                }
            },
        };
        let answer = answer.clone();
        let watcher = graceful.watcher();
        let tls = tls.clone();
        // An unregistered writer is never cut: the metrics listener holds no answers.
        let writer = public
            .as_ref()
            .map(|relay| relay.unsent().writer())
            .unwrap_or_default();
        let stream = Watched::new(stream, writer.clone());
        tokio::spawn(async move {
            let _slot = slot;
            let service = service_fn(move |request| {
                let answer = answer.clone();
                let writer = writer.clone();
                async move {
                    let mut response = answer(request).await;
                    let held = response
                        .extensions_mut()
                        .remove::<Handover>()
                        .and_then(|h| h.take());
                    if let Some(held) = held {
                        writer.lock().unwrap_or_else(|p| p.into_inner()).hold(held);
                    }
                    Ok::<_, Infallible>(response)
                }
            });
            let mut builder = http1::Builder::new();
            builder
                .timer(TokioTimer::new())
                .header_read_timeout(HEADER_TIMEOUT);
            match tls {
                None => {
                    let connection = builder.serve_connection(TokioIo::new(stream), service);
                    let _ = watcher.watch(connection).await;
                }
                Some(tls) => {
                    let handshake = tokio::time::timeout(HEADER_TIMEOUT, tls.accept(stream));
                    let Ok(Ok(stream)) = handshake.await else {
                        return;
                    };
                    let connection = builder.serve_connection(TokioIo::new(stream), service);
                    let _ = watcher.watch(connection).await;
                }
            }
        });
    }
    drop(listener);
    // A client reading slower than this is cut off rather than holding up the stop.
    let _ = tokio::time::timeout(drain, graceful.shutdown()).await;
}

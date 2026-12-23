//! `serve`'s HTTP server. axum's own sets no timer, so a request sent halfway would hold its
//! connection for good; this one ends it.

use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::serve::Listener;
use futures::StreamExt as _;
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::server::graceful::GracefulShutdown;
use hyper_util::service::TowerToHyperService;

/// For a request's head, idle time before it included, and then for its whole body.
/// Over a minute, so a client that calls once a minute keeps its connection. An answer may
/// take as long as it takes: a Live stream has no end.
pub(crate) const REQUEST_WAIT: Duration = Duration::from_secs(75);

/// For the requests in flight once Bowerbird stops: longer ones are cut, so none holds a restart.
pub(crate) const STOP_WAIT: Duration = Duration::from_secs(30);

/// Serves `router` until `stop` resolves, then returns once the answers in flight are sent, or
/// after `stop_wait`. `door` gives each connection its router.
pub(crate) async fn serve<L: Listener>(
    mut listener: L,
    router: Router,
    door: impl Fn(&L::Io, Router) -> Router,
    wait: Duration,
    stop_wait: Duration,
    stop: impl Future<Output = ()>,
) {
    let router = router.layer(middleware::from_fn(move |request: Request, next: Next| {
        body_in_time(request, next, wait)
    }));
    let graceful = GracefulShutdown::new();
    let mut stop = std::pin::pin!(stop);
    loop {
        let (stream, _) = tokio::select! {
            () = &mut stop => break,
            accepted = listener.accept() => accepted,
        };
        let mut builder = http1::Builder::new();
        builder.timer(TokioTimer::new()).header_read_timeout(wait);
        let service = TowerToHyperService::new(door(&stream, router.clone()));
        let connection = graceful.watch(builder.serve_connection(TokioIo::new(stream), service));
        tokio::spawn(async move {
            if let Err(error) = connection.await {
                tracing::trace!(%error, "a connection ended");
            }
        });
    }
    drop(listener);
    if tokio::time::timeout(stop_wait, graceful.shutdown())
        .await
        .is_err()
    {
        tracing::warn!("stopped with requests still in flight");
    }
}

/// Fails the body's read once `wait` passed without all of it.
async fn body_in_time(request: Request, next: Next, wait: Duration) -> Response {
    let end = tokio::time::Instant::now() + wait;
    let request = request.map(|body| {
        let parts =
            futures::stream::unfold(Some(body.into_data_stream()), move |body| async move {
                let mut body = body?;
                match tokio::time::timeout_at(end, body.next()).await {
                    Ok(part) => Some((part?.map_err(std::io::Error::other), Some(body))),
                    Err(_) => Some((Err(std::io::ErrorKind::TimedOut.into()), None)),
                }
            });
        Body::from_stream(parts)
    });
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::sync::Arc;

    use axum::body::Bytes;
    use axum::routing::{get, post};
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::{Notify, oneshot};
    use tokio::task::JoinHandle;

    use super::*;

    const WAIT: Duration = Duration::from_millis(200);

    async fn serving(router: Router) -> (SocketAddr, oneshot::Sender<()>, JoinHandle<()>) {
        stopping_in(STOP_WAIT, router).await
    }

    /// `router` served on loopback until the sender is used or dropped.
    async fn stopping_in(
        stop_wait: Duration,
        router: Router,
    ) -> (SocketAddr, oneshot::Sender<()>, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel::<()>();
        let stops = async move {
            let _ = stopped.await;
        };
        let served = tokio::spawn(serve(
            listener,
            router,
            |_, router| router,
            WAIT,
            stop_wait,
            stops,
        ));
        (address, stop, served)
    }

    /// What the server answers to `sent` before it closes the connection.
    async fn answer(address: SocketAddr, sent: &str) -> String {
        let mut stream = TcpStream::connect(address).await.unwrap();
        stream.write_all(sent.as_bytes()).await.unwrap();
        let mut answer = String::new();
        let read = stream.read_to_string(&mut answer);
        let closed = tokio::time::timeout(Duration::from_secs(20), read).await;
        closed.expect("the server closes it").unwrap();
        answer
    }

    fn counting() -> Router {
        let length = async |body: Bytes| body.len().to_string();
        Router::new().route("/", post(length))
    }

    const HALF_A_HEAD: &str = "POST / HTTP/1.1\r\nHost: a";

    #[tokio::test]
    async fn a_request_sent_halfway_is_closed() {
        let (address, _stop, _) = serving(counting()).await;
        let head = answer(address, HALF_A_HEAD).await;
        assert!(!head.contains("200 OK"), "{head}");
        let half = "POST / HTTP/1.1\r\nHost: a\r\nContent-Length: 9\r\n\r\nhalf";
        let body = answer(address, half).await;
        assert!(!body.contains("200 OK"), "{body}");
        let whole = "POST / HTTP/1.1\r\nHost: a\r\nContent-Length: 4\r\n\r\nbody";
        let whole = answer(address, whole).await;
        assert!(whole.contains("200 OK") && whole.ends_with('4'), "{whole}");
    }

    /// A byte at a time, each well within the limit, is still held to one deadline.
    #[tokio::test]
    async fn a_body_sent_slowly_has_one_deadline() {
        let (address, _stop, _) = serving(counting()).await;
        let mut stream = TcpStream::connect(address).await.unwrap();
        let head = "POST / HTTP/1.1\r\nHost: a\r\nContent-Length: 1000\r\n\r\n";
        stream.write_all(head.as_bytes()).await.unwrap();
        let mut answer = [0; 64];
        for _ in 0..500 {
            let read = tokio::time::timeout(WAIT / 10, stream.read(&mut answer)).await;
            if let Ok(read) = read {
                let read = read.unwrap_or(0);
                assert!(!answer[..read].starts_with(b"HTTP/1.1 200"));
                return;
            }
            let _ = stream.write_all(b"x").await;
        }
        panic!("still open after 500 bytes");
    }

    /// Neither a request sent halfway nor an answer without end holds a stop.
    #[tokio::test]
    async fn stopping_waits_only_so_long() {
        let entered = Arc::new(Notify::new());
        let enters = Arc::clone(&entered);
        let endless = get(async move || {
            enters.notify_one();
            std::future::pending::<()>().await;
        });
        let (address, stop, served) = stopping_in(WAIT, Router::new().route("/", endless)).await;
        let mut stream = TcpStream::connect(address).await.unwrap();
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: a\r\n\r\n")
            .await
            .unwrap();
        entered.notified().await;
        stop.send(()).unwrap();
        let stopped = tokio::time::timeout(Duration::from_secs(20), served).await;
        stopped.expect("it stops").unwrap();
    }

    /// The answer waits until another connection has run out of time.
    #[tokio::test]
    async fn an_answer_may_take_longer_than_a_request() {
        let done = Arc::new(Notify::new());
        let waits = Arc::clone(&done);
        let slow = get(async move || {
            waits.notified().await;
            "slow"
        });
        let (address, _stop, _) = serving(Router::new().route("/", slow)).await;
        let (slow, ()) = tokio::join!(
            answer(address, "GET / HTTP/1.1\r\nHost: a\r\n\r\n"),
            async {
                answer(address, HALF_A_HEAD).await;
                done.notify_one();
            }
        );
        assert!(slow.contains("200 OK") && slow.contains("slow"), "{slow}");
    }

    /// The answer waits until the port is closed.
    #[tokio::test]
    async fn stopping_lets_the_answer_in_flight_finish() {
        let (entered, finish) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let (enters, finishes) = (Arc::clone(&entered), Arc::clone(&finish));
        let held = get(async move || {
            enters.notify_one();
            finishes.notified().await;
            "finished"
        });
        let (address, stop, served) = serving(Router::new().route("/", held)).await;
        let (answered, ()) = tokio::join!(
            answer(address, "GET / HTTP/1.1\r\nHost: a\r\n\r\n"),
            async {
                entered.notified().await;
                stop.send(()).unwrap();
                while TcpStream::connect(address).await.is_ok() {
                    tokio::task::yield_now().await;
                }
                finish.notify_one();
            }
        );
        assert!(answered.contains("finished"), "{answered}");
        served.await.unwrap();
    }
}

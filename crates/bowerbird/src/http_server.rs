//! `serve`'s HTTP server: axum's own, which a request still in flight cannot keep from stopping.

use std::fmt::Debug;
use std::future::IntoFuture as _;
use std::time::Duration;

use axum::Router;
use axum::extract::connect_info::Connected;
use axum::serve::{IncomingStream, Listener};
use tokio::sync::oneshot;

/// For the requests in flight once Bowerbird stops: longer ones are cut, so none holds a restart.
pub(crate) const STOP_WAIT: Duration = Duration::from_secs(30);

/// Serves `router` until `stop` resolves, then returns once the answers in flight are sent, or
/// after `stop_wait`. Each request carries its connection's `ConnectInfo<C>`.
pub(crate) async fn serve<L, C>(
    listener: L,
    router: Router,
    stop_wait: Duration,
    stop: impl Future<Output = ()> + Send + 'static,
) where
    L: Listener<Addr: Debug>,
    C: for<'a> Connected<IncomingStream<'a, L>>,
{
    let (stopping, stopped) = oneshot::channel();
    let stop = async move {
        stop.await;
        let _ = stopping.send(());
    };
    let served = axum::serve(listener, router.into_make_service_with_connect_info::<C>())
        .with_graceful_shutdown(stop)
        .into_future();
    let waited = async {
        let _ = stopped.await;
        tokio::time::sleep(stop_wait).await;
    };
    tokio::select! {
        _ = served => {}
        () = waited => tracing::warn!("stopped with requests still in flight"),
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::sync::Arc;

    use axum::routing::get;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::Notify;
    use tokio::task::JoinHandle;

    use super::*;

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
        let served = tokio::spawn(serve::<_, SocketAddr>(listener, router, stop_wait, stops));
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

    /// An answer without end does not hold a stop.
    #[tokio::test]
    async fn stopping_waits_only_so_long() {
        let entered = Arc::new(Notify::new());
        let enters = Arc::clone(&entered);
        let endless = get(async move || {
            enters.notify_one();
            std::future::pending::<()>().await;
        });
        let (address, stop, served) = stopping_in(
            Duration::from_millis(200),
            Router::new().route("/", endless),
        )
        .await;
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

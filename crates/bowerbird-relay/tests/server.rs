#![allow(clippy::unwrap_used, reason = "a failure should be loud")]
use crate::common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_relay::config::{Startup, Tls};
use bowerbird_relay::connections;
use bowerbird_relay::{Deps, Handler, server, tls};
use common::{Captured, Options, Setup, TempDir, clock};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;

async fn relay(setup: &Setup) -> Arc<Handler> {
    relay_bounded(setup, connections::TOTAL).await
}

async fn relay_bounded(setup: &Setup, total: usize) -> Arc<Handler> {
    let config = Startup::from_toml(&setup.config).unwrap();
    let deps = Deps {
        connections: Arc::new(Semaphore::new(total)),
        clock: clock(),
        log: Arc::new(Captured::default()),
    };
    Arc::new(Handler::start(&config, deps).await.unwrap())
}

#[tokio::test]
async fn a_stop_finishes_the_answer_in_flight_and_takes_no_new_connection() {
    let setup = Setup::new(Options::default()).await;
    setup
        .tmdb
        .route("/3/movie/9200001", 200, "tmdb-movie.json")
        .await;
    let gate = setup.tmdb.hold();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let mut serving = tokio::spawn(server::serve(
        listener,
        relay(&setup).await,
        None,
        async move {
            let _ = stopped.await;
        },
    ));

    let in_flight = tokio::spawn(
        common::client()
            .get(format!("http://{addr}/film/tmdb/9200001"))
            .send(),
    );
    setup.tmdb.arrived().await;
    stop.send(()).unwrap();
    // Once the listener is closed, the server is waiting on the one answer left.
    while TcpStream::connect(addr).await.is_ok() {
        tokio::task::yield_now().await;
    }
    assert!(
        !serving.is_finished(),
        "the server waits for the answer in flight"
    );

    gate.add_permits(1);
    let got = in_flight.await.unwrap().unwrap();
    assert_eq!(got.status(), 200, "the answer in flight is sent");
    let film = bowerbird_metadata_api::relay::decode(&got.bytes().await.unwrap()).unwrap();
    assert_eq!(film.name, "The Lighthouse Keeper", "whole");
    (&mut serving).await.unwrap();
}

#[tokio::test]
async fn tls_is_served_from_certificate_files() {
    let setup = Setup::new(Options::default()).await;
    let dir = TempDir::new();
    let made = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let files = Tls {
        cert_file: dir.0.join("cert.pem"),
        key_file: dir.0.join("key.pem"),
    };
    std::fs::write(&files.cert_file, made.cert.pem()).unwrap();
    std::fs::write(&files.key_file, made.signing_key.serialize_pem()).unwrap();
    let acceptor = tls::acceptor(&files).await.unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let serving = tokio::spawn(server::serve(
        listener,
        relay(&setup).await,
        Some(acceptor),
        std::future::pending(),
    ));

    let trusting = reqwest::Client::builder()
        .no_gzip()
        .user_agent(common::AGENT)
        .tls_certs_only([reqwest::Certificate::from_pem(made.cert.pem().as_bytes()).unwrap()])
        .build()
        .unwrap();
    let got = trusting
        .get(format!("https://localhost:{port}/health"))
        .send()
        .await
        .unwrap();
    let plain = common::client()
        .get(format!("http://localhost:{port}/health"))
        .send()
        .await;

    assert_eq!(got.status(), 200, "over TLS");
    assert!(plain.is_err(), "plain HTTP gets no answer");
    serving.abort();
}

#[tokio::test]
async fn a_bad_tls_file_is_refused_by_its_key() {
    let dir = TempDir::new();
    std::fs::write(dir.0.join("cert.pem"), "not a certificate").unwrap();
    let missing = Tls {
        cert_file: dir.0.join("absent.pem"),
        key_file: dir.0.join("key.pem"),
    };
    let garbled = Tls {
        cert_file: dir.0.join("cert.pem"),
        key_file: dir.0.join("key.pem"),
    };

    let missing = tls::acceptor(&missing).await.err().unwrap().to_string();
    let garbled = tls::acceptor(&garbled).await.err().unwrap().to_string();

    assert!(
        missing.starts_with("tls.cert_file: cannot read"),
        "{missing}"
    );
    assert!(garbled.starts_with("tls.cert_file: no PEM"), "{garbled}");
}

#[tokio::test]
async fn an_expired_or_expiring_certificate_starts_with_a_warning() {
    let dir = TempDir::new();
    let mut params = rcgen::CertificateParams::new(vec!["localhost".to_owned()]).unwrap();
    params.not_before = rcgen::date_time_ymd(2020, 1, 1);
    params.not_after = rcgen::date_time_ymd(2020, 2, 1);
    let key = rcgen::KeyPair::generate().unwrap();
    let cert = params.self_signed(&key).unwrap();
    let files = Tls {
        cert_file: dir.0.join("cert.pem"),
        key_file: dir.0.join("key.pem"),
    };
    std::fs::write(&files.cert_file, cert.pem()).unwrap();
    std::fs::write(&files.key_file, key.serialize_pem()).unwrap();
    let day = Duration::from_secs(86_400);
    // 2020-01-01T00:00Z and 2020-02-01T00:00Z.
    let (start, end) = (
        Duration::from_secs(1_577_836_800),
        Duration::from_secs(1_580_515_200),
    );

    assert!(
        tls::acceptor(&files).await.is_ok(),
        "an expired one still starts"
    );
    let validity = tls::validity(&files).await.unwrap();

    let warn = |at: Duration| validity.warning(at).unwrap_or_default();
    assert_eq!(
        warn(end + day),
        "tls.cert_file: the certificate expired on 2020-02-01; renew it and restart",
        "expired"
    );
    assert_eq!(
        warn(end - 13 * day),
        "tls.cert_file: the certificate expires on 2020-02-01; renew it and restart",
        "a missed renewal"
    );
    assert_eq!(validity.warning(end - 15 * day), None, "plenty of time");
    assert_eq!(
        warn(start - day),
        "tls.cert_file: the certificate is not valid until 2020-01-01",
        "too early"
    );
}

/// The relay on a listener of its own, at the returned address.
async fn listening(relay: Arc<Handler>) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(server::serve(listener, relay, None, std::future::pending()));
    addr
}

/// A connection that sends nothing, so it stays open until the head deadline.
async fn silent(to: SocketAddr) -> TcpStream {
    TcpStream::connect(to).await.unwrap()
}

/// Whether a new connection is answered or closed unanswered.
async fn answered(to: SocketAddr) -> bool {
    let mut stream = TcpStream::connect(to).await.unwrap();
    // A closed connection may refuse the write; the read below tells.
    let _ = stream
        .write_all(b"GET /health HTTP/1.1\r\nhost: relay\r\nuser-agent: bowerbird/1.0.0\r\nconnection: close\r\n\r\n")
        .await;
    let mut got = Vec::new();
    // A guard against a hang, not a wait: either way the relay closes at once.
    let read = tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut got)).await;
    assert!(read.is_ok(), "closed, answered or not");
    got.starts_with(b"HTTP/1.1 200")
}

/// What `/metrics` counts as closed at accept.
fn refused(relay: &Handler) -> u64 {
    relay
        .metrics_text()
        .lines()
        .find_map(|l| {
            l.strip_prefix(r#"relay_refusals_total{upstream="none",reason="connections"} "#)
        })
        .map_or(0, |n| n.parse().unwrap())
}

#[tokio::test]
async fn past_the_connection_bound_a_new_connection_is_closed() {
    let setup = Setup::new(Options::default()).await;
    let relay = relay_bounded(&setup, 3).await;
    let addr = listening(relay.clone()).await;

    let mut held = vec![silent(addr).await, silent(addr).await, silent(addr).await];
    let over = answered(addr).await;
    drop(held.pop());
    // The relay sees the close when it next reads that connection; bounded, so a leak fails.
    let mut again = false;
    for _ in 0..1000 {
        if answered(addr).await {
            again = true;
            break;
        }
    }

    assert!(!over, "the fourth is closed unanswered");
    assert!(refused(&relay) >= 1, "counted");
    assert!(again, "a place freed is taken again");
}

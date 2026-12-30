use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::routing::get;
use bowerbird::server_settings::{LetsEncryptSettings, ServerSettings};
use bowerbird_core::certificate::{self, Validity};
use bowerbird_core::store::{Store, Tables};
use bowerbird_secrets::{SecretName, Secrets};
use bowerbird_settings::Live;
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

use super::stand_in::StandIn;
use super::{CertificateWord, LetsEncrypt, run_when_on};

const AREAS: &[Tables] = &[bowerbird_auth::TABLES];
const NAME: &str = "bowerbird.example.com";
const DAY: i64 = 86_400;
/// 2027-01-01T00:00:00Z.
const START: i64 = 1_798_761_600;
/// Let's Encrypt's classic lifetime.
const LIFETIME: i64 = 90 * DAY;

fn settings(on: bool) -> ServerSettings {
    ServerSettings {
        public_url: Some(format!("https://{NAME}")),
        lets_encrypt: LetsEncryptSettings { enabled: Some(on) },
        lets_encrypt_email: Some("you@example.com".to_owned()),
        ..ServerSettings::default()
    }
}

struct Started {
    _dir: tempfile::TempDir,
    _secrets_dir: tempfile::TempDir,
    secrets: Secrets,
    store: Store,
    ca: StandIn,
    lets_encrypt: LetsEncrypt,
    address: SocketAddr,
}

/// Bowerbird's listener at `address` answering `hello`, with Let's Encrypt as `on` says,
/// and the stand-in checking that listener.
async fn started(on: bool) -> Started {
    let dir = tempfile::tempdir().unwrap();
    let (secrets_dir, secrets) = bowerbird_secrets::testing::secrets();
    let store = Store::open(dir.path().join("bowerbird.db"), AREAS).unwrap();
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = tcp.local_addr().unwrap();
    let ca = StandIn::new(address, START, LIFETIME);
    let live = Live::fixed(settings(on));
    let lets_encrypt = LetsEncrypt::new(live, secrets.clone(), store.clone(), ca.acme());
    serve(tcp, &lets_encrypt);
    Started {
        _dir: dir,
        _secrets_dir: secrets_dir,
        secrets,
        store,
        ca,
        lets_encrypt,
        address,
    }
}

fn serve(tcp: TcpListener, lets_encrypt: &LetsEncrypt) {
    let certificates = lets_encrypt.certificates();
    let door = crate::https::door(Arc::clone(&certificates));
    let listener = crate::https::Listener::new(tcp, certificates).unwrap();
    let router = Router::new().route("/", get(|| async { "hello" }));
    let wait = crate::http_server::REQUEST_WAIT;
    let never = std::future::pending();
    tokio::spawn(crate::http_server::serve(
        listener, router, door, wait, wait, never,
    ));
}

/// A client clock inside both the first certificate and the renewed one, never the wall clock.
#[derive(Debug)]
struct Day61;

impl rustls::time_provider::TimeProvider for Day61 {
    fn current_time(&self) -> Option<UnixTime> {
        Some(UnixTime::since_unix_epoch(std::time::Duration::from_secs(
            u64::try_from(START + 61 * DAY).unwrap(),
        )))
    }
}

/// `GET /` over TLS to `NAME`, trusting `root` alone: the served certificate's validity and
/// the answer, or why the handshake failed.
async fn fetch_tls(address: SocketAddr, root: &str) -> Result<(Validity, String), String> {
    let mut roots = rustls::RootCertStore::empty();
    for der in CertificateDer::pem_slice_iter(root.as_bytes()) {
        roots.add(der.unwrap()).unwrap();
    }
    let config =
        rustls::ClientConfig::builder_with_details(Arc::new(super::provider()), Arc::new(Day61))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
    let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
    let tcp = TcpStream::connect(address).await.unwrap();
    let server = ServerName::try_from(NAME).unwrap();
    let mut tls = connector
        .connect(server, tcp)
        .await
        .map_err(|e| e.to_string())?;
    let served = tls.get_ref().1.peer_certificates().unwrap()[0].clone();
    let validity = certificate::validity(&served).unwrap();
    Ok((validity, exchange(&mut tls).await))
}

async fn fetch_plain(address: SocketAddr) -> String {
    exchange(&mut TcpStream::connect(address).await.unwrap()).await
}

/// `request` as sent on `stream`, and the head and body answered, the connection left open.
async fn ask(stream: &mut TcpStream, request: &str) -> String {
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = vec![0; 4096];
    let read = stream.read(&mut answer).await.unwrap();
    String::from_utf8_lossy(&answer[..read]).to_lowercase()
}

async fn exchange(
    stream: &mut (impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin),
) -> String {
    let request = format!("GET / HTTP/1.1\r\nHost: {NAME}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    answer
}

fn is_set(secrets: &Secrets, name: &str) -> bool {
    secrets.is_set(&SecretName::try_new(name).unwrap())
}

#[tokio::test]
async fn lets_encrypt_gets_a_certificate_and_serves_https_with_it() {
    let s = started(true).await;
    let root = s.ca.root();
    let before = s.lets_encrypt.state().await.unwrap();
    assert_eq!(before.state, CertificateWord::Requesting, "{before:?}");
    assert!(
        fetch_tls(s.address, &root).await.is_err(),
        "no certificate yet"
    );
    assert!(
        fetch_plain(s.address).await.ends_with("hello"),
        "plain HTTP until there is a certificate"
    );
    let mut kept_open = TcpStream::connect(s.address).await.unwrap();
    let get = "GET / HTTP/1.1\r\nHost: 192.0.2.1:7979\r\n\r\n";
    assert!(ask(&mut kept_open, get).await.contains("200 ok"));

    let outcome = s.lets_encrypt.run(START).await.unwrap();

    assert_eq!(outcome.said, "certificate until 2027-04-01");
    assert!(!outcome.nothing);
    let after = s.lets_encrypt.state().await.unwrap();
    assert_eq!(after.state, CertificateWord::Active, "{after:?}");
    assert_eq!(after.expires_at.as_deref(), Some("2027-04-01T00:00:00Z"));
    let (validity, answer) = fetch_tls(s.address, &root).await.unwrap();
    assert_eq!(validity.not_after, START + LIFETIME);
    assert!(answer.ends_with("hello"), "{answer}");
    // Then plain HTTP answers only a redirect, to the DNS name whatever the Host.
    let post = "POST /api/x?y=1 HTTP/1.1\r\nHost: 192.0.2.1:7979\r\nContent-Length: 0\r\n\r\n";
    let mut new = TcpStream::connect(s.address).await.unwrap();
    for (case, stream) in [("kept open", &mut kept_open), ("new", &mut new)] {
        let answer = ask(stream, post).await;
        assert!(answer.starts_with("http/1.1 307"), "{case}: {answer}");
        let to = format!("location: https://{NAME}/api/x?y=1\r\n");
        assert!(answer.contains(&to), "{case}: {answer}");
    }
    assert!(is_set(&s.secrets, super::ACCOUNT) && is_set(&s.secrets, super::CERTIFICATE));
}

#[tokio::test]
async fn lets_encrypt_renews_when_a_third_of_its_lifetime_is_left() {
    let s = started(true).await;
    s.lets_encrypt.run(START).await.unwrap();
    let asked = s.ca.asked().len();
    let renew_at = START + LIFETIME - LIFETIME / 3;

    let early = s.lets_encrypt.run(renew_at - 60).await.unwrap();

    assert_eq!(early.said, "valid until 2027-04-01");
    assert!(early.nothing);
    assert_eq!(
        s.ca.asked().len(),
        asked,
        "nothing asked before a third is left"
    );
    s.ca.set(|ca| ca.now = renew_at);
    let renewed = s.lets_encrypt.run(renew_at).await.unwrap();
    assert!(!renewed.nothing, "{renewed:?}");
    let (validity, _) = fetch_tls(s.address, &s.ca.root()).await.unwrap();
    assert_eq!(
        validity.not_after,
        renew_at + LIFETIME,
        "the renewed one is served"
    );
    let new_accounts =
        s.ca.asked()
            .iter()
            .filter(|a| *a == "POST /account")
            .count();
    assert_eq!(new_accounts, 1, "the kept account renews");

    // A restart serves the kept certificate before any request.
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = tcp.local_addr().unwrap();
    let live = Live::fixed(settings(true));
    let restarted = LetsEncrypt::new(live, s.secrets.clone(), s.store.clone(), s.ca.acme());
    serve(tcp, &restarted);
    let (validity, _) = fetch_tls(address, &s.ca.root()).await.unwrap();
    assert_eq!(validity.not_after, renew_at + LIFETIME);
    let state = restarted.state().await.unwrap();
    assert_eq!(state.state, CertificateWord::Active, "{state:?}");
}

#[tokio::test]
async fn a_failed_request_shows_its_reason_and_backs_off() {
    let s = started(true).await;
    let refusing: SocketAddr = bowerbird_http::testing::REFUSING.parse().unwrap();
    s.ca.set(|ca| ca.checks = refusing);
    let orders = |s: &Started| s.ca.asked().iter().filter(|a| *a == "POST /order").count();

    let reason = s.lets_encrypt.run(START).await.unwrap_err();

    let state = s.lets_encrypt.state().await.unwrap();
    assert_eq!(state.state, CertificateWord::Failed, "{state:?}");
    assert_eq!(state.reason.as_deref(), Some(reason.as_str()));
    assert!(
        reason.contains("refused"),
        "the check's own words: {reason}"
    );
    let hour = 3600;
    let waited = s.lets_encrypt.run(START + hour - 1).await.unwrap();
    assert_eq!(waited.said, "waiting until 2027-01-01T01:00:00Z");
    assert_eq!(orders(&s), 1, "a run waits out the hour");
    s.lets_encrypt.run(START + hour).await.unwrap_err();
    assert_eq!(orders(&s), 2, "then asks again");
    s.lets_encrypt.run(START + 2 * hour).await.unwrap();
    assert_eq!(orders(&s), 2, "the second failure waits two hours");

    s.ca.set(|ca| ca.checks = s.address);
    s.lets_encrypt.run(START + 3 * hour).await.unwrap();
    let state = s.lets_encrypt.state().await.unwrap();
    assert_eq!((state.state, state.reason), (CertificateWord::Active, None));
}

/// Pebble failed a check that could not connect after 15 s; the reason is the check's.
#[tokio::test]
async fn a_slow_check_is_waited_for() {
    let s = started(true).await;
    let refusing: SocketAddr = bowerbird_http::testing::REFUSING.parse().unwrap();
    let takes = Some(std::time::Duration::from_secs(20));
    s.ca.set(|ca| (ca.checks, ca.check_takes) = (refusing, takes));

    let reason = s.lets_encrypt.run(START).await.unwrap_err();

    assert!(
        reason.contains("refused"),
        "the check's own words: {reason}"
    );
}

/// Pebble, restarted, refused the kept account at the next renewal.
#[tokio::test]
async fn an_account_the_server_no_longer_knows_is_made_again() {
    let s = started(true).await;
    s.lets_encrypt.run(START).await.unwrap();
    let accounts = |s: &Started| {
        let asked = s.ca.asked();
        asked.iter().filter(|a| *a == "POST /account").count()
    };
    let renew_at = START + LIFETIME - LIFETIME / 3;
    s.ca.set(|ca| (ca.now, ca.forgot_account) = (renew_at, true));

    let renewed = s.lets_encrypt.run(renew_at).await.unwrap();

    assert!(!renewed.nothing, "{renewed:?}");
    assert_eq!(accounts(&s), 2, "a new account renews");

    // A changed email moves the contact first, which meets the lost account too.
    s.ca.set(|ca| ca.forgot_account = true);
    let moved = ServerSettings {
        lets_encrypt_email: Some("moved@example.com".to_owned()),
        ..settings(true)
    };
    let live = Live::fixed(moved);
    let restarted = LetsEncrypt::new(live, s.secrets.clone(), s.store.clone(), s.ca.acme());
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = tcp.local_addr().unwrap();
    serve(tcp, &restarted);
    s.ca.set(|ca| ca.checks = address);
    let renewed = restarted.run(renew_at + LIFETIME).await.unwrap();
    assert!(!renewed.nothing, "{renewed:?}");
    assert_eq!(accounts(&s), 3);
}

#[tokio::test]
async fn with_the_switch_off_nothing_changes() {
    let s = started(false).await;

    let outcome = s.lets_encrypt.run(START).await.unwrap();

    assert_eq!(
        (outcome.said.as_str(), outcome.nothing),
        (super::OFF_OUTCOME, true)
    );
    assert!(s.ca.asked().is_empty(), "Let's Encrypt is never asked");
    let state = s.lets_encrypt.state().await.unwrap();
    assert_eq!(state.state, CertificateWord::Off, "{state:?}");
    assert!(fetch_plain(s.address).await.ends_with("hello"));
    assert!(fetch_tls(s.address, &s.ca.root()).await.is_err(), "no TLS");
}

#[tokio::test]
async fn the_certificate_is_asked_at_start_and_when_the_switch_turns_on() {
    let (_dir, saved, live) = bowerbird_settings::testing::started(&settings(false));
    let (sender, mut asked) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(run_when_on(live, move || {
        let sender = sender.clone();
        async move { sender.send(()).unwrap() }
    }));

    bowerbird_settings::testing::save(
        &saved,
        serde_json::json!({"server.lets_encrypt.enabled": true}),
    );

    arrives(&mut asked).await;
    bowerbird_settings::testing::save(
        &saved,
        serde_json::json!({"server.lets_encrypt.enabled": false}),
    );
    let (_dir, _saved, on) = bowerbird_settings::testing::started(&settings(true));
    let (sender, mut at_start) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(run_when_on(on, move || {
        let sender = sender.clone();
        async move { sender.send(()).unwrap() }
    }));
    arrives(&mut at_start).await;
    assert!(asked.try_recv().is_err(), "turning it off asks nothing");
}

/// A missed call fails rather than hangs: the bound only guards a broken build.
async fn arrives(calls: &mut tokio::sync::mpsc::UnboundedReceiver<()>) {
    let call = tokio::time::timeout(std::time::Duration::from_secs(30), calls.recv()).await;
    assert!(matches!(call, Ok(Some(()))), "run was never called");
}

#[tokio::test]
async fn a_certificate_request_ends_at_the_timeout() {
    // Takes a connection and never answers.
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/directory", silent.local_addr().unwrap());
    let timeout = bowerbird_http::RequestTimeout::new(|| std::time::Duration::from_millis(50));
    let acme = super::Acme::at(&url, timeout).unwrap();
    let request = http::Request::get(&url).body(super::BodyWrapper::default());
    let asked = (acme.client)().request(request.unwrap());
    let ended = tokio::time::timeout(std::time::Duration::from_secs(5), asked).await;
    assert!(ended.unwrap().is_err());
}

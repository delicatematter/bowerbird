use std::net::SocketAddr;

use axum::Router;
use axum::routing::get;
use bowerbird::server_settings::CustomCertificateSettings;
use bowerbird_core::id::{TokenId, UserId};
use bowerbird_core::store::Tables;
use bowerbird_core::{CallContext, TokenScope};
use rustls::pki_types::UnixTime;
use serde_json::json;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

use super::*;

const HOST: &str = "bowerbird.example.com";

const DAY: i64 = 86_400;
/// 2027-01-01T00:00:00Z.
const START: i64 = 1_798_761_600;

fn issued(names: &[&str]) -> (String, String) {
    issued_for(names, 2027, 2028)
}

/// Made in the test, from the first day of year `from` to that of `until`.
fn issued_for(names: &[&str], from: i32, until: i32) -> (String, String) {
    let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
    let key = rcgen::KeyPair::generate().expect("key");
    let mut params = rcgen::CertificateParams::new(names).expect("params");
    params.not_before = rcgen::date_time_ymd(from, 1, 1);
    params.not_after = rcgen::date_time_ymd(until, 1, 1);
    let certificate = params.self_signed(&key).expect("certificate");
    (certificate.pem(), key.serialize_pem())
}

#[test]
fn a_pair_is_used_only_when_whole_matching_and_for_the_host() {
    let (chain, key) = issued(&[HOST]);
    let (other, other_key) = issued(&["other.example.com"]);
    let (wild, wild_key) = issued(&["*.example.com"]);
    let (address, address_key) = issued(&["192.0.2.1"]);
    let garbled = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n";
    let locked = key.replace("PRIVATE KEY", "ENCRYPTED PRIVATE KEY");
    let older = (key.replace("PRIVATE KEY", "RSA PRIVATE KEY")).replacen(
        "KEY-----
",
        "KEY-----
Proc-Type: 4,ENCRYPTED

",
        1,
    );
    let certificate = [Part::Certificate].as_slice();
    let of_key = [Part::Key].as_slice();
    let of_host = [Part::Host].as_slice();
    let good = [].as_slice();
    let cases = [
        ("a pair", chain.clone(), key.clone(), HOST, good),
        (
            "with an issuer",
            format!("{chain}{other}"),
            key.clone(),
            HOST,
            good,
        ),
        (
            "both in one file",
            format!("{key}{chain}"),
            format!("{chain}{key}"),
            HOST,
            good,
        ),
        ("a wildcard", wild.clone(), wild_key.clone(), HOST, good),
        (
            "a wildcard, a level deeper",
            wild,
            wild_key,
            "a.b.example.com",
            of_host,
        ),
        (
            "an address",
            address.clone(),
            address_key.clone(),
            "192.0.2.1",
            good,
        ),
        (
            "another address",
            address,
            address_key,
            "192.0.2.2",
            of_host,
        ),
        (
            "another name",
            other.clone(),
            other_key.clone(),
            HOST,
            of_host,
        ),
        (
            "the issuer first",
            format!("{other}{chain}"),
            key.clone(),
            HOST,
            &[Part::Host, Part::Key],
        ),
        (
            "no certificate",
            String::new(),
            key.clone(),
            HOST,
            certificate,
        ),
        (
            "a key for a certificate",
            key.clone(),
            key.clone(),
            HOST,
            certificate,
        ),
        (
            "garbled",
            garbled.to_owned(),
            key.clone(),
            HOST,
            certificate,
        ),
        (
            "a garbled issuer",
            format!("{chain}{garbled}"),
            key.clone(),
            HOST,
            certificate,
        ),
        (
            "cut short",
            chain[..chain.len() / 2].to_owned(),
            key.clone(),
            HOST,
            certificate,
        ),
        ("another key", chain.clone(), other_key, HOST, of_key),
        ("no key", chain.clone(), String::new(), HOST, of_key),
        (
            "a certificate for a key",
            chain.clone(),
            chain.clone(),
            HOST,
            of_key,
        ),
        (
            "a locked key",
            chain.clone(),
            locked.to_owned(),
            HOST,
            of_key,
        ),
        ("an older locked key", chain, older.to_owned(), HOST, of_key),
    ];
    for (case, chain, key, host, refused) in cases {
        let answer = usable(chain.as_bytes(), key.as_bytes(), host);
        let parts: Vec<Part> = (answer.err().into_iter().flatten())
            .map(|refusal| refusal.part)
            .collect();
        assert_eq!(parts, refused, "{case}");
    }
}

#[test]
fn a_certificate_is_in_time_from_its_start_up_to_its_end() {
    let validity = Validity {
        not_before: 100,
        not_after: 200,
    };
    for (now, good) in [(99, false), (100, true), (199, true), (200, false)] {
        assert_eq!(not_in_time(validity, now).is_none(), good, "{now}");
    }
}

fn serve(tcp: TcpListener, custom: &CustomCertificate) {
    let certificates = custom.certificates();
    let router = Router::new().route("/", get(|| async { "hello" }));
    let router = crate::https::redirecting(router, Arc::clone(&certificates));
    let listener = crate::https::Listener::new(tcp, certificates).expect("answered");
    let wait = crate::http_server::STOP_WAIT;
    let never = std::future::pending();
    tokio::spawn(crate::http_server::serve::<_, crate::https::OverTls>(
        listener, router, wait, never,
    ));
}

/// A client clock inside every certificate served, never the wall clock.
#[derive(Debug)]
struct Day61;

impl rustls::time_provider::TimeProvider for Day61 {
    fn current_time(&self) -> Option<UnixTime> {
        Some(UnixTime::since_unix_epoch(std::time::Duration::from_secs(
            u64::try_from(START + 61 * DAY).expect("answered"),
        )))
    }
}

/// `GET /` over TLS to `HOST`, trusting `root` alone: the
/// answer, or why the handshake failed.
async fn fetch_tls(address: SocketAddr, root: &str) -> Result<String, String> {
    let mut roots = rustls::RootCertStore::empty();
    for der in CertificateDer::pem_slice_iter(root.as_bytes()) {
        roots.add(der.expect("answered")).expect("answered");
    }
    let config = rustls::ClientConfig::builder_with_details(Arc::new(provider()), Arc::new(Day61))
        .with_safe_default_protocol_versions()
        .expect("answered")
        .with_root_certificates(roots)
        .with_no_client_auth();
    let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
    let tcp = TcpStream::connect(address).await.expect("answered");
    let server = ServerName::try_from(HOST).expect("answered");
    let mut tls = connector
        .connect(server, tcp)
        .await
        .map_err(|e| e.to_string())?;
    Ok(exchange(&mut tls).await)
}

async fn fetch_plain(address: SocketAddr) -> String {
    exchange(&mut TcpStream::connect(address).await.expect("answered")).await
}

/// `request` as sent on `stream`, and the head and body answered, the connection left open.
async fn ask(stream: &mut TcpStream, request: &str) -> String {
    stream
        .write_all(request.as_bytes())
        .await
        .expect("answered");
    let mut answer = vec![0; 4096];
    let read = stream.read(&mut answer).await.expect("answered");
    String::from_utf8_lossy(&answer[..read]).to_lowercase()
}

async fn exchange(
    stream: &mut (impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin),
) -> String {
    let request = format!("GET / HTTP/1.1\r\nHost: {HOST}\r\nConnection: close\r\n\r\n");
    stream
        .write_all(request.as_bytes())
        .await
        .expect("answered");
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.expect("answered");
    answer
}

struct Started {
    dir: tempfile::TempDir,
    store: Store,
    custom: CustomCertificate,
    address: SocketAddr,
}

impl Started {
    fn write(&self, (chain, key): &(String, String)) {
        std::fs::write(self.dir.path().join("chain.pem"), chain).expect("written");
        std::fs::write(self.dir.path().join("key.pem"), key).expect("written");
    }

    /// The state's word and reason, and the open Warnings' kinds, once the files are read.
    async fn read_at(&self, now: i64) -> (CertificateWord, Option<String>, Vec<String>) {
        self.custom.load(now);
        self.custom.warn().await.expect("warned");
        let open = (self.store.call(|connection| {
            let mut kinds =
                connection.prepare("SELECT json_extract(body, '$.kind') FROM warning")?;
            let kinds = kinds.query_map([], |row| row.get(0))?;
            Ok(kinds.collect::<Result<Vec<String>, _>>()?)
        }))
        .await
        .expect("read");
        let state = self.custom.state().await.expect("read");
        (state.state, state.reason, open)
    }

    async fn effect(&self) -> Option<String> {
        self.custom.state().await.expect("read").effect
    }
}

/// The listener answering `hello`, with the custom certificate as `enabled` says and no files yet.
async fn started(enabled: bool) -> Started {
    let dir = tempfile::tempdir().expect("temp dir");
    const AREAS: &[Tables] = &[bowerbird_titles::TABLES];
    let store = Store::open(dir.path().join("bowerbird.db"), AREAS).expect("store");
    let settings = Live::fixed(ServerSettings {
        public_url: Some(format!("https://{HOST}")),
        custom_certificate: CustomCertificateSettings {
            enabled,
            certificate_path: Some(dir.path().join("chain.pem")),
            key_path: Some(dir.path().join("key.pem")),
        },
        ..ServerSettings::default()
    });
    let custom = CustomCertificate::new(settings, store.clone(), EventBus::default());
    let tcp = TcpListener::bind("127.0.0.1:0").await.expect("bound");
    let address = tcp.local_addr().expect("address");
    serve(tcp, &custom);
    Started {
        dir,
        store,
        custom,
        address,
    }
}

#[tokio::test]
async fn off_only_plain_http_is_served() {
    let s = started(false).await;
    let pair = issued(&[HOST]);
    s.write(&pair);
    assert_eq!(s.read_at(START).await, (CertificateWord::Off, None, vec![]));
    assert!(fetch_plain(s.address).await.ends_with("hello"));
    assert!(fetch_tls(s.address, &pair.0).await.is_err(), "no TLS");
}

#[tokio::test]
async fn the_files_are_served_and_a_bad_pair_leaves_the_last_good_one() {
    use CertificateWord::{Active, Failed};
    let failed = || vec!["certificate_failed".to_owned()];
    let s = started(true).await;
    let (word, reason, open) = s.read_at(START).await;
    let missing = "certificate: no such file; key: no such file".to_owned();
    assert_eq!((word, reason, open), (Failed, Some(missing), failed()));
    assert_eq!(s.effect().await.as_deref(), Some(PLAIN));
    assert!(
        fetch_plain(s.address).await.ends_with("hello"),
        "no usable file yet: plain HTTP, so the page opens"
    );

    let mut kept_open = TcpStream::connect(s.address).await.expect("connected");
    let get = "GET / HTTP/1.1\r\nHost: 192.0.2.1:7979\r\n\r\n";
    assert!(ask(&mut kept_open, get).await.contains("200 ok"));

    let first = issued(&[HOST]);
    s.write(&first);
    assert_eq!(s.read_at(START).await, (Active, None, vec![]));
    let answer = fetch_tls(s.address, &first.0).await.expect("the first");
    assert!(answer.ends_with("hello"), "{answer}");
    // A reload of a page opened over plain HTTP leads to the same page over HTTPS.
    let mut reload = TcpStream::connect(s.address).await.expect("connected");
    let page = "GET /settings/advanced?key=x HTTP/1.1\r\nHost: 192.0.2.1:7979\r\n\r\n";
    let answer = ask(&mut reload, page).await;
    assert!(answer.starts_with("http/1.1 307"), "{answer}");
    let to = format!("location: https://{HOST}/settings/advanced?key=x\r\n");
    assert!(answer.contains(&to), "{answer}");
    // Plain HTTP answers only a redirect, to the DNS name whatever the Host.
    let post = "POST /api/x?y=1 HTTP/1.1\r\nHost: 192.0.2.1:7979\r\nContent-Length: 0\r\n\r\n";
    let mut new = TcpStream::connect(s.address).await.expect("connected");
    for (case, stream) in [("kept open", &mut kept_open), ("new", &mut new)] {
        let answer = ask(stream, post).await;
        assert!(answer.starts_with("http/1.1 307"), "{case}: {answer}");
        let to = format!("location: https://{HOST}/api/x?y=1\r\n");
        assert!(answer.contains(&to), "{case}: {answer}");
    }

    let renewed = issued_for(&[HOST], 2027, 2029);
    s.write(&renewed);
    assert_eq!(s.read_at(START).await, (Active, None, vec![]));
    (fetch_tls(s.address, &renewed.0).await).expect("the renewed one, with no restart");

    // A key cut short, another certificate's key, one that has run out: each leaves it.
    let other = issued(&[HOST]);
    let late = issued_for(&[HOST], 2020, 2021);
    for (case, pair) in [
        ("cut short", (renewed.0.clone(), String::new())),
        ("another key", (renewed.0.clone(), other.1)),
        ("run out", late.clone()),
    ] {
        s.write(&pair);
        let (word, reason, open) = s.read_at(START).await;
        assert_eq!((word, open), (Failed, failed()), "{case}");
        assert!(reason.is_some(), "{case}");
        assert_eq!(s.effect().await.as_deref(), Some(LAST_GOOD), "{case}");
        let ended = s.custom.state().await.expect("read").ended;
        assert_eq!(ended, case == "run out", "{case}");
        (fetch_tls(s.address, &renewed.0).await).unwrap_or_else(|error| panic!("{case}: {error}"));
    }

    s.write(&renewed);
    assert_eq!(s.read_at(START).await, (Active, None, vec![]));
    // 731 days: a tenth is the last 73.
    let end = s.custom.ends().expect("served");
    for (now, open) in [
        (end - 74 * DAY, vec![]),
        (end - 73 * DAY, vec!["certificate_ending".to_owned()]),
    ] {
        assert_eq!(s.read_at(now).await, (Active, None, open), "{now}");
    }
    let (word, reason, open) = s.read_at(end).await;
    assert_eq!((word, open), (Failed, failed()));
    assert_eq!(reason.as_deref(), Some("ended on 1 Jan 2029"));
    assert!(s.custom.state().await.expect("read").ended);
    assert_eq!(s.effect().await.as_deref(), Some(OUT_OF_TIME));
    assert_eq!(s.custom.ends(), Some(end), "run out, it is still served");
    let plain = fetch_plain(s.address).await;
    assert!(plain.starts_with("HTTP/1.1 307"), "no password in clear");
}

#[tokio::test]
async fn an_open_page_hears_of_a_renewed_certificate() {
    let s = started(true).await;
    let mut nudges = s.custom.0.bus.subscribe_nudges();
    for (case, years, told) in [
        ("the first", (2000, 2100), true),
        ("read again", (2000, 2100), false),
        ("renewed", (2000, 2101), true),
    ] {
        s.write(&issued_for(&[HOST], years.0, years.1));
        s.custom.reload().await.expect("read");
        assert_eq!(nudges.try_recv().is_ok(), told, "{case}");
    }
}

#[tokio::test]
async fn a_save_is_refused_at_the_field_its_files_fail_at() {
    const SWITCH: &str = "server.custom_certificate.enabled";
    const CHAIN: &str = "server.custom_certificate.certificate_path";
    const KEY: &str = "server.custom_certificate.key_path";
    let dir = tempfile::tempdir().expect("temp dir");
    // `server.public_url` is a restart key: the file sets it.
    let file = format!("server:\n  public_url: 'https://{HOST}'\n");
    crate::testing::write_settings(&dir.path().join("app"), &file);
    let app = crate::app_in(&dir.path().join("app"));
    let path = |name: &str| dir.path().join(name);
    let good = issued_for(&[HOST], 2000, 2100);
    let late = issued_for(&[HOST], 2000, 2001);
    let early = issued_for(&[HOST], 2099, 2100);
    let other = issued_for(&["other.example.com"], 2000, 2100);
    for (name, text) in [
        ("good.pem", &good.0),
        ("good.key", &good.1),
        ("late.pem", &late.0),
        ("late.key", &late.1),
        ("early.pem", &early.0),
        ("early.key", &early.1),
        ("other.pem", &other.0),
        ("other.key", &other.1),
        ("large.pem", &"x".repeat(1024 * 1024 + 1)),
    ] {
        std::fs::write(path(name), text).expect("written");
    }
    std::fs::create_dir(path("folder")).expect("folder");
    let user = UserId::generate();
    let person = Caller::User(user.clone());
    let token = Caller::Token {
        user,
        token: TokenId::generate(),
        scopes: TokenScope::ALL.iter().copied().collect(),
    };
    let save = async |caller: &Caller, values: Value| -> Vec<(String, String)> {
        let context = CallContext {
            caller: caller.clone(),
        };
        let input = json!({ "values": values });
        let answer = app.registry.call(context, "settings_save", input).await;
        let answer = answer.expect("answered");
        let text = |of: &Value| of.as_str().expect("text").to_owned();
        (answer["errors"].as_array().expect("errors").iter())
            .map(|error| (text(&error["field"]), text(&error["message"])))
            .collect()
    };
    let chosen = |chain: &str, key: &str| {
        json!({
            SWITCH: true,
            CHAIN: path(chain),
            KEY: path(key),
        })
    };
    for (chain, key, fields) in [
        ("missing.pem", "missing.key", &[CHAIN, KEY][..]),
        ("folder", "good.key", &[CHAIN]),
        ("large.pem", "good.key", &[CHAIN]),
        ("late.pem", "late.key", &[CHAIN]),
        ("early.pem", "early.key", &[CHAIN]),
        ("other.pem", "other.key", &[CHAIN]),
        ("other.pem", "good.key", &[CHAIN, KEY]),
        ("good.pem", "other.key", &[KEY]),
    ] {
        let refused = save(&person, chosen(chain, key)).await;
        let at: Vec<&str> = refused.iter().map(|(field, _)| field.as_str()).collect();
        assert_eq!(at, fields, "{chain} {key}: {refused:?}");
        assert!(!app.custom_certificate.0.certificates.on(), "nothing saved");
    }
    // A token hears that it may not, and nothing of which files are there.
    let there = save(&token, chosen("good.pem", "good.key")).await;
    let missing = save(&token, chosen("missing.pem", "missing.key")).await;
    assert!(
        !there.is_empty() && there == missing,
        "{there:?} {missing:?}"
    );

    assert_eq!(save(&person, chosen("good.pem", "good.key")).await, []);
    let state = app.custom_certificate.state().await.expect("read");
    assert_eq!(state.state, CertificateWord::Active, "at once: {state:?}");
    std::fs::write(path("good.key"), "").expect("written");
    let other = json!({"server.log_level": "debug"});
    assert_eq!(
        save(&person, other).await,
        [],
        "a save about something else"
    );
    std::fs::write(path("good.key"), &good.1).expect("written");
    let moved = json!({"server.public_url": "https://moved.example.com"});
    let refused = save(&person, moved).await;
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert_eq!(refused[0].0, "server.public_url");
    assert_eq!(save(&person, json!({SWITCH: false})).await, []);
    assert!(!app.custom_certificate.0.certificates.on());
}

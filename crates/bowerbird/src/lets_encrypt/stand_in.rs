//! A stand-in for Let's Encrypt, in process: RFC 8555's answers, built per call because each
//! carries a fresh nonce, an order's state and a certificate signed for the request's key, so
//! no fixture file can hold them. It checks TLS-ALPN-01 as Let's Encrypt does, by a TLS
//! connection offering only `acme-tls/1` to the address it was given.

use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use bytes::Bytes;
use http_body_util::{BodyExt as _, Full};
use instant_acme::{BodyWrapper, BytesResponse, HttpClient};
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair, PublicKeyData};
use rustls::DigitallySignedStruct;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use super::{ACME_TLS, Acme, provider};

const BASE: &str = "https://acme.test";

/// What a test reads back and changes between requests.
pub(super) struct Ca {
    /// Unix seconds: the next certificate's start.
    pub(super) now: i64,
    /// Seconds a certificate lasts.
    pub(super) lifetime: i64,
    /// Where the TLS-ALPN-01 check connects.
    pub(super) checks: SocketAddr,
    /// Every request, by method and path.
    pub(super) asked: Vec<String>,
    /// How long a check takes to show, in the clock it pauses: the order stays pending.
    pub(super) check_takes: Option<Duration>,
    pending_until: Option<tokio::time::Instant>,
    /// Refuses the account it made, as a server that lost it does, until a new one is made.
    pub(super) forgot_account: bool,
    thumbprint: String,
    name: String,
    token: u32,
    /// `pending`, `ready`, `invalid` or `valid`.
    order: &'static str,
    problem: Option<String>,
    issued: Option<String>,
    root: String,
    issuer: Issuer<'static, KeyPair>,
}

#[derive(Clone)]
pub(super) struct StandIn(pub(super) Arc<Mutex<Ca>>);

impl StandIn {
    pub(super) fn new(checks: SocketAddr, now: i64, lifetime: i64) -> Self {
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(Vec::<String>::new()).unwrap();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let root = params.self_signed(&key).unwrap().pem();
        Self(Arc::new(Mutex::new(Ca {
            now,
            lifetime,
            checks,
            asked: Vec::new(),
            check_takes: None,
            pending_until: None,
            forgot_account: false,
            thumbprint: String::new(),
            name: String::new(),
            token: 0,
            order: "pending",
            problem: None,
            issued: None,
            root,
            issuer: Issuer::new(params, key),
        })))
    }

    pub(super) fn acme(&self) -> Acme {
        let stand_in = self.clone();
        Acme {
            directory: format!("{BASE}/directory"),
            client: Arc::new(move || Box::new(stand_in.clone())),
        }
    }

    /// The root its certificates chain to, PEM.
    pub(super) fn root(&self) -> String {
        self.0.lock().unwrap().root.clone()
    }

    pub(super) fn set(&self, change: impl FnOnce(&mut Ca)) {
        change(&mut self.0.lock().unwrap());
    }

    pub(super) fn asked(&self) -> Vec<String> {
        self.0.lock().unwrap().asked.clone()
    }

    async fn answer(&self, method: &str, path: &str, body: &[u8]) -> (u16, Value) {
        self.0
            .lock()
            .unwrap()
            .asked
            .push(format!("{method} {path}"));
        let jws: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
        let part = |key: &str| -> Value {
            let text = jws[key].as_str().unwrap_or_default();
            let bytes = URL_SAFE_NO_PAD.decode(text).unwrap_or_default();
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        };
        let (protected, payload) = (part("protected"), part("payload"));
        if path == "/challenge" {
            self.check().await;
        }
        let mut ca = self.0.lock().unwrap();
        if ca.forgot_account && matches!(path, "/order" | "/account/1") {
            let gone = "urn:ietf:params:acme:error:accountDoesNotExist";
            return (400, json!({"type": gone, "detail": "Account not found."}));
        }
        match path {
            "/directory" => (
                200,
                json!({
                    "newNonce": format!("{BASE}/nonce"),
                    "newAccount": format!("{BASE}/account"),
                    "newOrder": format!("{BASE}/order"),
                }),
            ),
            "/nonce" | "/account/1" => (200, json!({"status": "valid"})),
            "/account" => {
                let jwk = &protected["jwk"];
                let canonical = format!(
                    r#"{{"crv":"{}","kty":"{}","x":"{}","y":"{}"}}"#,
                    jwk["crv"].as_str().unwrap_or_default(),
                    jwk["kty"].as_str().unwrap_or_default(),
                    jwk["x"].as_str().unwrap_or_default(),
                    jwk["y"].as_str().unwrap_or_default(),
                );
                ca.thumbprint = URL_SAFE_NO_PAD.encode(Sha256::digest(canonical));
                ca.forgot_account = false;
                (201, json!({"status": "valid"}))
            }
            "/order" => {
                ca.name = payload["identifiers"][0]["value"]
                    .as_str()
                    .unwrap_or_default()
                    .into();
                ca.token += 1;
                (ca.order, ca.problem, ca.issued) = ("pending", None, None);
                ca.pending_until = None;
                (201, ca.order_body())
            }
            "/order/1" => (200, ca.order_body()),
            "/authorization" => {
                let status = match ca.shown() {
                    "pending" => "pending",
                    "invalid" => "invalid",
                    _ => "valid",
                };
                let mut challenge = json!({
                    "type": "tls-alpn-01",
                    "url": format!("{BASE}/challenge"),
                    "token": ca.token(),
                    "status": status,
                });
                if let Some(problem) = &ca.problem {
                    challenge["error"] =
                        json!({"type": "urn:ietf:params:acme:error:connection", "detail": problem});
                }
                let identifier = json!({"type": "dns", "value": ca.name});
                (
                    200,
                    json!({"identifier": identifier, "status": status, "challenges": [challenge]}),
                )
            }
            "/challenge" => (
                200,
                json!({"type": "tls-alpn-01", "url": format!("{BASE}/challenge"), "token": ca.token(), "status": "processing"}),
            ),
            "/finalize" => {
                let csr = payload["csr"].as_str().unwrap_or_default();
                let csr = URL_SAFE_NO_PAD.decode(csr).unwrap_or_default();
                ca.issued = Some(ca.issue(&csr));
                ca.order = "valid";
                (200, ca.order_body())
            }
            _ => (
                404,
                json!({"type": "urn:ietf:params:acme:error:malformed", "detail": path}),
            ),
        }
    }

    /// The TLS-ALPN-01 check: the answer certificate must hold the key authorization's
    /// digest, as RFC 8737 says.
    async fn check(&self) {
        let (checks, name, expected) = {
            let ca = self.0.lock().unwrap();
            let authorization = format!("{}.{}", ca.token(), ca.thumbprint);
            (
                ca.checks,
                ca.name.clone(),
                Sha256::digest(authorization).to_vec(),
            )
        };
        let mut config = rustls::ClientConfig::builder_with_provider(Arc::new(provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyCertificate))
            .with_no_client_auth();
        config.alpn_protocols = vec![ACME_TLS.to_vec()];
        let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
        let server = ServerName::try_from(name).unwrap();
        let checked = async {
            let tcp = tokio::net::TcpStream::connect(checks)
                .await
                .map_err(|e| e.to_string())?;
            let tls = connector
                .connect(server, tcp)
                .await
                .map_err(|e| e.to_string())?;
            let answered = tls
                .get_ref()
                .1
                .peer_certificates()
                .and_then(|c| c.first().cloned());
            let holds =
                answered.is_some_and(|der| der.windows(expected.len()).any(|w| w == expected));
            holds
                .then_some(())
                .ok_or_else(|| "the answer holds another digest".to_owned())
        };
        let result = checked.await;
        let mut ca = self.0.lock().unwrap();
        match result {
            Ok(()) => ca.order = "ready",
            Err(problem) => (ca.order, ca.problem) = ("invalid", Some(problem)),
        }
        if let Some(takes) = ca.check_takes {
            tokio::time::pause();
            ca.pending_until = Some(tokio::time::Instant::now() + takes);
        }
    }
}

impl Ca {
    fn token(&self) -> String {
        format!("token{}", self.token)
    }

    /// The order's state as a client sees it: pending until a slow check shows.
    fn shown(&self) -> &'static str {
        match self.pending_until {
            Some(until) if tokio::time::Instant::now() < until => "pending",
            _ => self.order,
        }
    }

    fn order_body(&self) -> Value {
        let mut body = json!({
            "status": self.shown(),
            "identifiers": [{"type": "dns", "value": self.name}],
            "authorizations": [format!("{BASE}/authorization")],
            "finalize": format!("{BASE}/finalize"),
        });
        if self.issued.is_some() {
            body["certificate"] = json!(format!("{BASE}/certificate"));
        }
        body
    }

    /// A certificate for the request's key and name, from `now` for `lifetime`, then the root.
    fn issue(&self, csr: &[u8]) -> String {
        let key = RequestKey(request_point(csr).unwrap_or_default());
        let mut params = CertificateParams::new(vec![self.name.clone()]).unwrap();
        let epoch = rcgen::date_time_ymd(1970, 1, 1);
        let seconds = |at: i64| std::time::Duration::from_secs(u64::try_from(at).unwrap());
        params.not_before = epoch + seconds(self.now);
        params.not_after = epoch + seconds(self.now + self.lifetime);
        let leaf = params.signed_by(&key, &self.issuer).unwrap();
        format!("{}{}", leaf.pem(), self.root)
    }
}

/// The EC point in a certificate request: CertificationRequestInfo's
/// SubjectPublicKeyInfo's BIT STRING, past its unused-bits byte.
fn request_point(csr: &[u8]) -> Option<Vec<u8>> {
    let (_, request, _) = element(csr)?;
    let (_, info, _) = element(request)?;
    let (_, _, rest) = element(info)?; // version
    let (_, _, rest) = element(rest)?; // subject
    let (_, spki, _) = element(rest)?;
    let (_, _, rest) = element(spki)?; // algorithm
    let (_, bits, _) = element(rest)?;
    Some(bits.get(1..)?.to_vec())
}

fn element(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = input.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (length, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let count = usize::from(first & 0x7f);
        let length = rest
            .get(..count)?
            .iter()
            .fold(0, |n, &b| (n << 8) | usize::from(b));
        (length, rest.get(count..)?)
    };
    Some((tag, rest.get(..length)?, rest.get(length..)?))
}

struct RequestKey(Vec<u8>);

impl PublicKeyData for RequestKey {
    fn der_bytes(&self) -> &[u8] {
        &self.0
    }

    fn algorithm(&self) -> &'static rcgen::SignatureAlgorithm {
        // An uncompressed point: 65 bytes on P-256, 97 on P-384, rcgen's default.
        if self.0.len() == 65 {
            &rcgen::PKCS_ECDSA_P256_SHA256
        } else {
            &rcgen::PKCS_ECDSA_P384_SHA384
        }
    }
}

impl HttpClient for StandIn {
    fn request(
        &self,
        request: http::Request<BodyWrapper<Bytes>>,
    ) -> Pin<Box<dyn Future<Output = Result<BytesResponse, instant_acme::Error>> + Send>> {
        let stand_in = self.clone();
        Box::pin(async move {
            let (parts, body) = request.into_parts();
            let body = match body.collect().await {
                Ok(collected) => collected.to_bytes(),
                Err(never) => match never {},
            };
            let path = parts.uri.path().to_owned();
            let response = http::Response::builder().header("Replay-Nonce", "nonce");
            if path == "/certificate" {
                stand_in
                    .0
                    .lock()
                    .unwrap()
                    .asked
                    .push(format!("POST {path}"));
                let chain = stand_in
                    .0
                    .lock()
                    .unwrap()
                    .issued
                    .clone()
                    .unwrap_or_default();
                let response = response
                    .status(200)
                    .body(Full::new(Bytes::from(chain)))
                    .unwrap();
                return Ok(BytesResponse::from(response));
            }
            let (status, answer) = stand_in.answer(parts.method.as_str(), &path, &body).await;
            let location = match path.as_str() {
                "/account" => format!("{BASE}/account/1"),
                _ => format!("{BASE}/order/1"),
            };
            let response = response
                .status(status)
                .header("Location", location)
                .header("Content-Type", "application/json")
                .body(Full::new(Bytes::from(answer.to_string())))
                .unwrap();
            Ok(BytesResponse::from(response))
        })
    }
}

/// The check trusts no certificate: it reads the digest in the one answered. webpki would
/// refuse that certificate's critical `acmeIdentifier`, so its signature goes unchecked too.
#[derive(Debug)]
struct AnyCertificate;

impl ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

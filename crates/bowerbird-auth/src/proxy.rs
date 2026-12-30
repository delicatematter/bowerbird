//! Sign-in at a proxy in front of Bowerbird: each request it lets through carries a JWT it
//! signed, naming who signed in there (docs/architecture/auth.md). [`Proxy::vouched`] is the one
//! place that reads it. Nothing the proxy sends unsigned is read.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use axum::http::header::{HeaderMap, HeaderValue, SET_COOKIE};
use bowerbird_core::address_filter::AddressFilter;
use bowerbird_http::FilteredDns;
use bowerbird_secrets::Plaintext;
use reqwest::StatusCode;
use serde::Deserialize;
use url::{Origin, Url};

use crate::auth::AuthError;
use crate::auth_settings::{AuthSettings, SignInProvider};
use crate::jwt::{Audience, Jwks, Jwt, PublicKey};
use crate::oidc::{Vouched, http_client, vouched_name};
use crate::user::{Email, InvalidEmail};

/// How far the proxy's clock and this one may differ, in seconds.
const SKEW: i64 = 30;
/// Then they are read again, beside the request that finds it so.
const KEYS_KEPT: i64 = 3600;
/// Keys are not read again for an id they lack before this: anyone can send one.
const UNKNOWN_KEPT: i64 = 60;
/// Requests after a failed read share its error, not a read each.
const FAILURE_KEPT: i64 = 5;
const MAX_KEYS_BYTES: usize = 1_000_000;

#[derive(Debug)]
pub(crate) struct Proxy {
    pub(crate) name: &'static str,
    header: &'static str,
    alg: &'static str,
    signed_for: SignedFor,
    /// Where the browser goes to sign out of the proxy, at Bowerbird's own address.
    sign_out: &'static str,
    /// The cookies Bowerbird must end itself, for a proxy without a sign-out address.
    cookies: &'static [&'static str],
    keys: Arc<Keys>,
    /// Where it serves Bowerbird, when its settings say so.
    pub(crate) at: Option<Origin>,
}

/// What ties a signature to this Bowerbird.
#[derive(Debug)]
enum SignedFor {
    Audience { issuer: String, audience: String },
    LoadBalancer(String),
}

#[derive(Debug)]
struct Keys {
    at: KeysAt,
    client: reqwest::Client,
    known: Mutex<Known>,
    /// One read at a time.
    reading: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Debug)]
enum KeysAt {
    /// One JWK set.
    Set(Url),
    /// A PEM each, at its id under this address.
    PerId(Url),
}

#[derive(Debug, Default)]
struct Known {
    /// By key id: when it was read, and the key.
    keys: HashMap<String, (i64, PublicKey)>,
    failed: Option<(i64, String)>,
    /// When a read last showed that the keys lack an id.
    missed: Option<i64>,
}

/// An Application Load Balancer, from its ARN.
#[derive(Debug)]
pub(crate) struct LoadBalancer<'a> {
    region: &'a str,
    gov: bool,
}

impl<'a> LoadBalancer<'a> {
    pub(crate) fn parse(arn: &'a str) -> Option<Self> {
        let parts: Vec<&str> = arn.split(':').collect();
        let [
            "arn",
            partition @ ("aws" | "aws-us-gov"),
            "elasticloadbalancing",
            region,
            account,
            resource,
        ] = parts[..]
        else {
            return None;
        };
        // The region becomes a part of a host name.
        let is_region = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        (!region.is_empty()
            && region.chars().all(is_region)
            && !account.is_empty()
            && resource.starts_with("loadbalancer/app/"))
        .then_some(Self {
            region,
            gov: partition == "aws-us-gov",
        })
    }

    fn keys(&self) -> String {
        let region = self.region;
        if self.gov {
            format!("https://s3-{region}.amazonaws.com/aws-elb-public-keys-prod-{region}/")
        } else {
            format!("https://public-keys.auth.elb.{region}.amazonaws.com/")
        }
    }
}

#[derive(Debug, Deserialize)]
struct Header {
    alg: String,
    kid: String,
    /// Extensions the reader must understand (RFC 7515 4.1.11): none is.
    crit: Option<serde_json::Value>,
    /// A load balancer's ARN and the end of its signature, which it puts here.
    signer: Option<String>,
    exp: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct Claims {
    iss: Option<String>,
    aud: Option<Audience>,
    exp: Option<i64>,
    iat: Option<i64>,
    nbf: Option<i64>,
    email: Option<String>,
    /// Some send it as text.
    email_verified: Option<serde_json::Value>,
    name: Option<String>,
}

const LOAD_BALANCER_COOKIES: [&str; 4] = [
    "AWSELBAuthSessionCookie-0=; Path=/; Max-Age=0; Secure; HttpOnly",
    "AWSELBAuthSessionCookie-1=; Path=/; Max-Age=0; Secure; HttpOnly",
    "AWSELBAuthSessionCookie-2=; Path=/; Max-Age=0; Secure; HttpOnly",
    "AWSELBAuthSessionCookie-3=; Path=/; Max-Age=0; Secure; HttpOnly",
];

impl Proxy {
    /// The proxy `settings` chose, if it chose one and what that needs is set.
    pub(crate) fn new(settings: &AuthSettings) -> Result<Option<Self>, AuthError> {
        if !settings.runs() {
            return Ok(None);
        }
        let url = |text: &str| {
            Url::parse(text).map_err(|error| AuthError::Settings(format!("keys address: {error}")))
        };
        let proxy = match settings.provider {
            SignInProvider::None | SignInProvider::Oidc => return Ok(None),
            SignInProvider::GoogleIap => Self {
                name: "Google IAP",
                header: "x-goog-iap-jwt-assertion",
                alg: "ES256",
                signed_for: SignedFor::Audience {
                    issuer: "https://cloud.google.com/iap".into(),
                    audience: settings.google_iap.audience.clone(),
                },
                sign_out: "/?gcp-iap-mode=CLEAR_LOGIN_COOKIE",
                cookies: &[],
                keys: Keys::new(KeysAt::Set(url(
                    "https://www.gstatic.com/iap/verify/public_key-jwk",
                )?))?,
                at: None,
            },
            SignInProvider::CloudflareAccess => {
                let team = settings.cloudflare_access.team.to_ascii_lowercase();
                let issuer = format!("https://{team}.cloudflareaccess.com");
                Self {
                    name: "Cloudflare Access",
                    header: "cf-access-jwt-assertion",
                    alg: "RS256",
                    keys: Keys::new(KeysAt::Set(url(&format!("{issuer}/cdn-cgi/access/certs"))?))?,
                    signed_for: SignedFor::Audience {
                        issuer,
                        audience: settings.cloudflare_access.audience.to_ascii_lowercase(),
                    },
                    sign_out: "/cdn-cgi/access/logout",
                    cookies: &[],
                    at: None,
                }
            }
            SignInProvider::Pomerium => {
                let mut at = url(&settings.pomerium.url)?;
                let served_at = at.origin();
                let host = at.host_str().unwrap_or_default().to_owned();
                at.set_path("/.well-known/pomerium/jwks.json");
                Self {
                    name: "Pomerium",
                    header: "x-pomerium-jwt-assertion",
                    alg: "ES256",
                    signed_for: SignedFor::Audience {
                        issuer: host.clone(),
                        audience: host,
                    },
                    sign_out: "/.pomerium/sign_out",
                    cookies: &[],
                    keys: Keys::new(KeysAt::Set(at))?,
                    at: Some(served_at),
                }
            }
            SignInProvider::Aws => {
                let arn = &settings.aws.load_balancer;
                let balancer = LoadBalancer::parse(arn)
                    .ok_or_else(|| AuthError::Settings("aws.load_balancer".into()))?;
                Self {
                    name: "AWS",
                    header: "x-amzn-oidc-data",
                    alg: "ES256",
                    signed_for: SignedFor::LoadBalancer(arn.clone()),
                    sign_out: "/",
                    cookies: &LOAD_BALANCER_COOKIES,
                    keys: Keys::new(KeysAt::PerId(url(&balancer.keys())?))?,
                    at: None,
                }
            }
        };
        Ok(Some(proxy))
    }

    pub(crate) fn sign_out(&self) -> &'static str {
        self.sign_out
    }

    /// Ends the proxy's cookies, where it has no address that does.
    pub(crate) fn end_cookies(&self, headers: &mut HeaderMap) {
        for cookie in self.cookies {
            headers.append(SET_COOKIE, HeaderValue::from_static(cookie));
        }
    }

    /// The request came through the proxy, as far as an unchecked header says.
    pub(crate) fn sent(&self, headers: &HeaderMap) -> bool {
        headers.contains_key(self.header)
    }

    /// Who the proxy says made this request; `None` without its header. The lists are not
    /// looked at here.
    pub(crate) async fn vouched(
        &self,
        headers: &HeaderMap,
        now: i64,
    ) -> Result<Option<Vouched>, AuthError> {
        let mut given = headers.get_all(self.header).iter();
        let Some(token) = given.next() else {
            return Ok(None);
        };
        // The proxy replaces the header, so two means it did not.
        if given.next().is_some() {
            return Err(self.wrong("the header was sent twice"));
        }
        let token = token.to_str().map_err(|error| self.wrong(error))?;
        let token = Plaintext::new(token.to_owned());
        let jwt = Jwt::split(&token).map_err(|error| self.wrong(error))?;
        let header: Header = jwt.header().map_err(|error| self.wrong(error))?;
        if header.crit.is_some() {
            return Err(self.wrong("it needs an extension"));
        }
        if header.alg != self.alg {
            return Err(self.wrong(format!("signed with {}, not {}", header.alg, self.alg)));
        }
        let key = (self.keys.find(&header.kid, now).await)
            .map_err(|error| AuthError::ProxyKeys(format!("{}: {error}", self.name)))?
            .ok_or_else(|| self.wrong("no key of the proxy's signed it"))?;
        let claims: Claims = (jwt.claims(&header.alg, &key)).map_err(|error| self.wrong(error))?;
        self.check(&header, &claims, now)?;
        self.email(claims).map(Some)
    }

    fn check(&self, header: &Header, claims: &Claims, now: i64) -> Result<(), AuthError> {
        let exp = match &self.signed_for {
            SignedFor::Audience { issuer, audience } => {
                if claims.iss.as_deref() != Some(issuer) {
                    let got = serde_json::json!(claims.iss);
                    return Err(self.wrong(format!("its issuer is {got}, not {issuer:?}")));
                }
                if !(claims.aud.as_ref()).is_some_and(|aud| aud.contains(audience)) {
                    let got = serde_json::json!(claims.aud);
                    return Err(self.wrong(format!("its audience is {got}, not {audience:?}")));
                }
                claims.exp
            }
            SignedFor::LoadBalancer(arn) => {
                if header.signer.as_ref() != Some(arn) {
                    let got = serde_json::json!(header.signer);
                    return Err(self.wrong(format!("its signer is {got}, not {arn:?}")));
                }
                header.exp
            }
        };
        let exp = exp.ok_or_else(|| self.wrong("it says no end"))?;
        if exp.saturating_add(SKEW) <= now {
            let ago = now.saturating_sub(exp);
            return Err(self.wrong(format!("it ended {ago} s ago by this server's clock")));
        }
        let starts = claims.iat.into_iter().chain(claims.nbf).max();
        if let Some(starts) = starts.filter(|starts| *starts > now.saturating_add(SKEW)) {
            let ahead = starts.saturating_sub(now);
            return Err(self.wrong(format!("it begins in {ahead} s by this server's clock")));
        }
        Ok(())
    }

    fn email(&self, claims: Claims) -> Result<Vouched, AuthError> {
        let unverified =
            matches!(&claims.email_verified, Some(value) if *value != true && *value != "true");
        let email = claims
            .email
            .filter(|email| !email.is_empty() && !unverified);
        let email = email.ok_or_else(|| {
            AuthError::Refused(format!("{} did not vouch for an email address.", self.name))
        })?;
        let email: Email = email
            .parse()
            .map_err(|error: InvalidEmail| AuthError::Refused(error.to_string()))?;
        Ok(Vouched {
            email,
            name: vouched_name(claims.name),
        })
    }

    fn wrong(&self, why: impl std::fmt::Display) -> AuthError {
        AuthError::Proxy {
            name: self.name,
            why: why.to_string(),
        }
    }
}

impl Keys {
    fn new(at: KeysAt) -> Result<Arc<Self>, AuthError> {
        let (KeysAt::Set(url) | KeysAt::PerId(url)) = &at;
        // An address in digits never reaches the resolver.
        if let Some(why) = AddressFilter::WEBHOOK.refused_host(url) {
            return Err(AuthError::Settings(format!("keys address: {why}")));
        }
        let client = http_client(|builder| {
            builder
                .redirect(reqwest::redirect::Policy::none())
                .dns_resolver(FilteredDns::new(AddressFilter::WEBHOOK))
        });
        Ok(Arc::new(Self {
            at,
            client: client.map_err(AuthError::Settings)?,
            known: Mutex::default(),
            reading: Arc::default(),
        }))
    }

    /// The key of this id. One an hour old still counts: it is read again beside the request, and
    /// kept while its address does not answer.
    async fn find(self: &Arc<Self>, kid: &str, now: i64) -> Result<Option<PublicKey>, String> {
        if let Some(kept) = self.kept(kid, now) {
            return kept;
        }
        let _reading = self.reading.lock().await;
        // The one before may have read it.
        if let Some(kept) = self.kept(kid, now) {
            return kept;
        }
        self.read_and_keep(kid, now).await?;
        Ok(self.known().keys.get(kid).map(|(_, key)| key.clone()))
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What is known of the id now; `None` needs a read.
    fn kept(self: &Arc<Self>, kid: &str, now: i64) -> Option<Result<Option<PublicKey>, String>> {
        let known = self.known();
        let failed = (known.failed.as_ref()).filter(|(until, _)| now < *until);
        if let Some((read, key)) = known.keys.get(kid) {
            if now - read >= KEYS_KEPT && failed.is_none() {
                self.read_again(kid, now);
            }
            return Some(Ok(Some(key.clone())));
        }
        if let Some((_, error)) = failed {
            return Some(Err(error.clone()));
        }
        // However many unknown ids are sent, they cost one read a minute.
        (known.missed)
            .is_some_and(|missed| (0..UNKNOWN_KEPT).contains(&(now - missed)))
            .then_some(Ok(None))
    }

    fn read_again(self: &Arc<Self>, kid: &str, now: i64) {
        let Ok(reading) = Arc::clone(&self.reading).try_lock_owned() else {
            return;
        };
        let (keys, kid) = (Arc::clone(self), kid.to_owned());
        tokio::spawn(async move {
            let _reading = reading;
            if let Err(error) = keys.read_and_keep(&kid, now).await {
                tracing::warn!(%error, "reading a proxy's keys again");
            }
        });
    }

    async fn read_and_keep(&self, kid: &str, now: i64) -> Result<(), String> {
        let read = self.read(kid).await;
        let mut known = self.known();
        let read = match read {
            Ok(read) => read,
            Err(error) => {
                known.failed = Some((now + FAILURE_KEPT, error.clone()));
                return Err(error);
            }
        };
        known.failed = None;
        // A key the proxy no longer has ends here.
        match self.at {
            KeysAt::Set(_) => known.keys.clear(),
            KeysAt::PerId(_) => {
                known.keys.remove(kid);
            }
        }
        known
            .keys
            .extend(read.into_iter().map(|(id, key)| (id, (now, key))));
        // A set just read holds no other id either.
        let missed = matches!(self.at, KeysAt::Set(_)) || !known.keys.contains_key(kid);
        if missed {
            known.missed = Some(now);
        }
        Ok(())
    }

    async fn read(&self, kid: &str) -> Result<Vec<(String, PublicKey)>, String> {
        let url = match &self.at {
            KeysAt::Set(url) => url.clone(),
            KeysAt::PerId(base) => {
                // It becomes a path: a load balancer's ids are UUIDs.
                if !kid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                    return Ok(Vec::new());
                }
                base.join(kid).map_err(|error| error.to_string())?
            }
        };
        let answer = self.client.get(url).send().await;
        let answer = answer.map_err(|error| error.without_url().to_string())?;
        let status = answer.status();
        let missing = [StatusCode::NOT_FOUND, StatusCode::FORBIDDEN].contains(&status);
        if missing && matches!(self.at, KeysAt::PerId(_)) {
            return Ok(Vec::new());
        }
        if !status.is_success() {
            return Err(format!("its keys address answered {status}"));
        }
        let body = bowerbird_http::read_body(answer, MAX_KEYS_BYTES)
            .await
            .map_err(|error| error.to_string())?;
        match &self.at {
            KeysAt::Set(_) => {
                let set: Jwks = serde_json::from_slice(&body)
                    .map_err(|error| format!("its keys do not read: {error}"))?;
                Ok((set.keys.into_iter())
                    .filter_map(|jwk| Some((jwk.kid.clone()?, jwk.key()?)))
                    .collect())
            }
            KeysAt::PerId(_) => (std::str::from_utf8(&body).ok())
                .and_then(PublicKey::from_pem)
                .map(|key| vec![(kid.to_owned(), key)])
                .ok_or_else(|| "its key does not read".to_owned()),
        }
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use aws_lc_rs::rand::SystemRandom;
    use aws_lc_rs::rsa::{KeyPair as RsaKey, KeySize};
    use aws_lc_rs::signature::{
        ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair as _, RSA_PKCS1_SHA256,
    };
    use axum::http::Uri;
    use serde_json::{Value, json};

    use crate::value::base64url;

    pub(crate) enum TestKey {
        P256(EcdsaKeyPair),
        Rsa(RsaKey),
    }

    impl TestKey {
        pub(crate) fn p256() -> Self {
            Self::P256(EcdsaKeyPair::generate(&ECDSA_P256_SHA256_FIXED_SIGNING).unwrap())
        }

        pub(crate) fn rsa() -> Self {
            Self::Rsa(RsaKey::generate(KeySize::Rsa2048).unwrap())
        }

        pub(crate) fn sign(&self, header: &Value, claims: &Value) -> String {
            let part = |value: &Value| base64url(value.to_string().as_bytes());
            let signed = format!("{}.{}", part(header), part(claims));
            let random = SystemRandom::new();
            let signature = match self {
                Self::P256(key) => key
                    .sign(&random, signed.as_bytes())
                    .unwrap()
                    .as_ref()
                    .to_vec(),
                Self::Rsa(key) => {
                    let mut signature = vec![0; key.public_modulus_len()];
                    key.sign(
                        &RSA_PKCS1_SHA256,
                        &random,
                        signed.as_bytes(),
                        &mut signature,
                    )
                    .unwrap();
                    signature
                }
            };
            format!("{signed}.{}", base64url(&signature))
        }

        pub(crate) fn jwks(&self, kid: &str) -> Value {
            let jwk = match self {
                Self::P256(key) => {
                    let point = key.public_key().as_ref();
                    json!({"kty": "EC", "crv": "P-256", "kid": kid, "alg": "ES256",
                        "x": base64url(&point[1..33]), "y": base64url(&point[33..])})
                }
                Self::Rsa(key) => {
                    let (n, e) = modulus_and_exponent(key.public_key().as_ref());
                    json!({"kty": "RSA", "kid": kid, "use": "sig",
                        "n": base64url(n),
                        "e": base64url(e)})
                }
            };
            json!({"keys": [jwk]})
        }

        pub(crate) fn pem(&self) -> String {
            use base64::Engine as _;
            let Self::P256(key) = self else {
                panic!("a load balancer signs with P-256")
            };
            let der = [&super::super::jwt::P256_SPKI, key.public_key().as_ref()].concat();
            let body = base64::engine::general_purpose::STANDARD.encode(der);
            let lines: Vec<&str> = (0..body.len())
                .step_by(64)
                .map(|at| &body[at..(at + 64).min(body.len())])
                .collect();
            format!(
                "-----BEGIN PUBLIC KEY-----\n{}\n-----END PUBLIC KEY-----\n",
                lines.join("\n")
            )
        }
    }

    /// The two INTEGERs of a DER `RSAPublicKey` (RFC 8017 A.1.1), leading zero dropped.
    pub(crate) fn modulus_and_exponent(der: &[u8]) -> (&[u8], &[u8]) {
        fn element(der: &[u8]) -> (&[u8], &[u8]) {
            let (length, header) = match der[1] {
                short @ 0..0x80 => (usize::from(short), 2),
                long => {
                    let bytes = usize::from(long - 0x80);
                    let length = der[2..2 + bytes]
                        .iter()
                        .fold(0, |length, byte| length << 8 | usize::from(*byte));
                    (length, 2 + bytes)
                }
            };
            (&der[header..header + length], &der[header + length..])
        }
        let (sequence, _) = element(der);
        let (n, rest) = element(sequence);
        let (e, _) = element(rest);
        let n = n.strip_prefix(&[0]).unwrap_or(n);
        (n, e)
    }

    /// What a keys address answers by path, and how often it was asked.
    #[derive(Default)]
    pub(crate) struct Served {
        pub(crate) files: BTreeMap<String, String>,
        pub(crate) asked: usize,
        pub(crate) down: bool,
    }

    /// A stand-in keys address on loopback.
    pub(crate) async fn keys_address() -> (String, Arc<Mutex<Served>>) {
        let served = Arc::new(Mutex::new(Served::default()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let answers = Arc::clone(&served);
        let routes = axum::Router::new().fallback(move |uri: Uri| async move {
            use axum::http::StatusCode;
            let mut served = answers.lock().unwrap();
            served.asked += 1;
            if served.down {
                return (StatusCode::BAD_GATEWAY, String::new());
            }
            match served.files.get(uri.path()) {
                Some(body) => (StatusCode::OK, body.clone()),
                None => (StatusCode::NOT_FOUND, String::new()),
            }
        });
        tokio::spawn(async move { axum::serve(listener, routes).await });
        (url, served)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use serde_json::{Value, json};

    use super::testing::{Served, TestKey, keys_address};
    use super::*;

    const NOW: i64 = 1_800_000_000;
    const ARN: &str = "arn:aws:elasticloadbalancing:eu-west-1:123456789012:loadbalancer/app/example/50dc6c495c0c9188";
    const GOOGLE: &str = "/projects/123456789012/global/backendServices/9876543210";
    const TAG: &str = "4714c1358e65fe4b408ad6d432a5f878f08194bdb4752441fd56faefa9b2b6f2";

    /// One provider with its keys at a stand-in, and a request it would sign.
    struct Case {
        proxy: Proxy,
        key: TestKey,
        served: Arc<Mutex<Served>>,
        header: Value,
        claims: Value,
    }

    impl Case {
        async fn of(provider: SignInProvider) -> Self {
            let mut settings = AuthSettings {
                provider,
                ..AuthSettings::default()
            };
            settings.google_iap.audience = GOOGLE.into();
            settings.cloudflare_access.team = "Example".into();
            settings.cloudflare_access.audience = TAG.into();
            settings.pomerium.url = "https://bowerbird.example.com/".into();
            settings.aws.load_balancer = ARN.into();
            let mut proxy = Proxy::new(&settings).unwrap().unwrap();
            let key = match provider {
                SignInProvider::CloudflareAccess => TestKey::rsa(),
                _ => TestKey::p256(),
            };
            let (url, served) = keys_address().await;
            let mut header = json!({"alg": proxy.alg, "kid": "key-1", "typ": "JWT"});
            let mut claims = json!({"email": "ada@example.com", "sub": "1",
                "iat": NOW - 5, "exp": NOW + 600});
            let (iss, aud) = match provider {
                SignInProvider::GoogleIap => ("https://cloud.google.com/iap", json!(GOOGLE)),
                SignInProvider::CloudflareAccess => {
                    ("https://example.cloudflareaccess.com", json!([TAG]))
                }
                _ => ("bowerbird.example.com", json!("bowerbird.example.com")),
            };
            if provider == SignInProvider::Aws {
                header["signer"] = ARN.into();
                header["exp"] = (NOW + 120).into();
                claims = json!({"email": "ada@example.com", "sub": "1", "email_verified": "true"});
                Arc::get_mut(&mut proxy.keys).unwrap().at =
                    KeysAt::PerId(Url::parse(&format!("{url}/")).unwrap());
                let files = &mut served.lock().unwrap().files;
                files.insert("/key-1".into(), key.pem());
            } else {
                claims["iss"] = iss.into();
                claims["aud"] = aud;
                Arc::get_mut(&mut proxy.keys).unwrap().at =
                    KeysAt::Set(Url::parse(&format!("{url}/keys")).unwrap());
                let files = &mut served.lock().unwrap().files;
                files.insert("/keys".into(), key.jwks("key-1").to_string());
            }
            Self {
                proxy,
                key,
                served,
                header,
                claims,
            }
        }

        fn headers(&self) -> HeaderMap {
            self.sent(&self.key.sign(&self.header, &self.claims))
        }

        fn sent(&self, token: &str) -> HeaderMap {
            let mut headers = HeaderMap::new();
            headers.append(self.proxy.header, token.parse().unwrap());
            headers
        }

        async fn email(&self, headers: &HeaderMap, now: i64) -> Result<Option<String>, AuthError> {
            let vouched = self.proxy.vouched(headers, now).await?;
            Ok(vouched.map(|vouched| vouched.email.to_string()))
        }

        async fn signs_in(&self) -> bool {
            matches!(self.email(&self.headers(), NOW).await, Ok(Some(_)))
        }

        fn asked(&self) -> usize {
            self.served.lock().unwrap().asked
        }

        /// Asked so often, and the answer kept.
        async fn until_asked(&self, times: usize) {
            let mut poll = tokio::time::interval(Duration::from_millis(1));
            let asked = async {
                while self.asked() < times {
                    poll.tick().await;
                }
            };
            let asked = tokio::time::timeout(Duration::from_secs(10), asked).await;
            assert!(asked.is_ok(), "asked {} times, not {times}", self.asked());
            let _kept = self.proxy.keys.reading.lock().await;
        }
    }

    const PROXIES: [SignInProvider; 4] = [
        SignInProvider::GoogleIap,
        SignInProvider::CloudflareAccess,
        SignInProvider::Pomerium,
        SignInProvider::Aws,
    ];

    #[tokio::test]
    async fn each_proxy_signs_in_who_it_signed_for_and_nobody_without_its_header() {
        for provider in PROXIES {
            let case = Case::of(provider).await;
            let email = case.email(&case.headers(), NOW).await.unwrap();
            assert_eq!(email.as_deref(), Some("ada@example.com"), "{provider:?}");
            let mut plain = HeaderMap::new();
            for name in [
                "x-goog-authenticated-user-email",
                "cf-access-authenticated-user-email",
                "x-pomerium-claim-email",
                "x-amzn-oidc-identity",
            ] {
                plain.append(name, "ada@example.com".parse().unwrap());
            }
            let email = case.email(&plain, NOW).await.unwrap();
            assert_eq!(email, None, "{provider:?}: a plain header");
        }
    }

    #[tokio::test]
    async fn a_signature_that_is_not_the_proxys_for_this_bowerbird_is_refused() {
        for provider in PROXIES {
            let good = Case::of(provider).await;
            assert!(good.signs_in().await, "{provider:?}");
            let other = match provider {
                SignInProvider::CloudflareAccess => TestKey::rsa(),
                _ => TestKey::p256(),
            };
            let mut tokens = vec![("another key", other.sign(&good.header, &good.claims))];
            for alg in ["none", "HS256", "RS256", "ES256", "ES384"] {
                if alg != good.proxy.alg {
                    let mut header = good.header.clone();
                    header["alg"] = alg.into();
                    tokens.push((alg, good.key.sign(&header, &good.claims)));
                }
            }
            let signed = good.key.sign(&good.header, &good.claims);
            let (unsigned, _) = signed.rsplit_once('.').unwrap();
            tokens.push(("no signature", format!("{unsigned}.")));
            tokens.push(("not a JWT", "ada@example.com".into()));
            let mut crit = good.header.clone();
            crit["crit"] = json!(["b64"]);
            tokens.push(("crit", good.key.sign(&crit, &good.claims)));
            let mut unknown = good.header.clone();
            unknown["kid"] = "key-2".into();
            tokens.push(("another key id", good.key.sign(&unknown, &good.claims)));
            if provider == SignInProvider::Aws {
                for signer in [json!(null), json!(ARN.replace("example", "other"))] {
                    let mut header = good.header.clone();
                    header["signer"] = signer;
                    tokens.push(("signer", good.key.sign(&header, &good.claims)));
                }
            } else {
                for name in ["iss", "aud"] {
                    for value in [json!(null), json!("https://evil.example.org")] {
                        let mut claims = good.claims.clone();
                        claims[name] = value;
                        tokens.push((name, good.key.sign(&good.header, &claims)));
                    }
                }
            }
            for (what, token) in tokens {
                let got = good.email(&good.sent(&token), NOW).await;
                assert!(
                    matches!(got, Err(AuthError::Proxy { .. })),
                    "{provider:?}, {what}: {got:?}"
                );
            }
            let mut twice = good.headers();
            twice.append(good.proxy.header, signed.parse().unwrap());
            let got = good.email(&twice, NOW).await;
            assert!(matches!(got, Err(AuthError::Proxy { .. })), "sent twice");
        }
    }

    /// The two clocks may differ by 30 seconds.
    #[tokio::test]
    async fn a_signature_counts_from_its_begin_to_its_end() {
        for provider in PROXIES {
            let mut case = Case::of(provider).await;
            let end = NOW + 100;
            let ends = if provider == SignInProvider::Aws {
                &mut case.header
            } else {
                &mut case.claims
            };
            ends["exp"] = end.into();
            let headers = case.headers();
            assert!(case.email(&headers, end + 29).await.is_ok(), "{provider:?}");
            assert!(
                case.email(&headers, end + 31).await.is_err(),
                "{provider:?}"
            );
            for name in ["iat", "nbf"] {
                case.claims[name] = NOW.into();
                let headers = case.headers();
                assert!(case.email(&headers, NOW - 29).await.is_ok(), "{name}");
                assert!(case.email(&headers, NOW - 31).await.is_err(), "{name}");
            }
            let ends = if provider == SignInProvider::Aws {
                &mut case.header
            } else {
                &mut case.claims
            };
            ends["exp"] = json!(null);
            assert!(!case.signs_in().await, "{provider:?}: no end");
        }
    }

    #[tokio::test]
    async fn an_email_the_proxy_does_not_vouch_for_is_refused() {
        let mut case = Case::of(SignInProvider::Aws).await;
        for (verified, signs_in) in [
            (json!(null), true),
            (json!(true), true),
            (json!("true"), true),
            (json!(false), false),
            (json!("false"), false),
        ] {
            case.claims["email_verified"] = verified.clone();
            assert_eq!(case.signs_in().await, signs_in, "{verified}");
        }
        for email in [json!(null), json!(""), json!("ada")] {
            case.claims["email"] = email.clone();
            let got = case.email(&case.headers(), NOW).await;
            assert!(matches!(got, Err(AuthError::Refused(_))), "{email}");
        }
    }

    #[tokio::test]
    async fn the_keys_are_read_once_an_hour_and_once_a_minute_for_an_unknown_id() {
        for provider in PROXIES {
            let case = Case::of(provider).await;
            let headers = case.headers();
            let ask = || case.email(&headers, NOW);
            let (one, two, three) = tokio::join!(ask(), ask(), ask());
            for got in [one, two, three, ask().await] {
                assert!(got.unwrap().is_some(), "{provider:?}");
            }
            assert_eq!(case.asked(), 1, "{provider:?}");

            let mut header = case.header.clone();
            header["kid"] = "key-2".into();
            let unknown = case.sent(&case.key.sign(&header, &case.claims));
            for later in [61, 62, 100] {
                assert!(case.email(&unknown, NOW + later).await.is_err());
            }
            assert_eq!(case.asked(), 2, "{provider:?}");
            assert!(case.email(&unknown, NOW + 125).await.is_err());
            assert_eq!(case.asked(), 3, "{provider:?}");
        }
    }

    /// After an hour the request goes on with the key it has, also while the address is down. The
    /// read that follows ends a key the proxy took back.
    #[tokio::test]
    async fn the_keys_are_read_again_beside_a_request() {
        for provider in PROXIES {
            let mut case = Case::of(provider).await;
            let exp = NOW + 100_000;
            case.header["exp"] = exp.into();
            case.claims["exp"] = exp.into();
            let headers = case.headers();
            for later in [0, 3599] {
                assert!(case.email(&headers, NOW + later).await.is_ok());
            }
            assert_eq!(case.asked(), 1, "{provider:?}");
            // The test runs on one thread: a read beside the request has not begun at its answer.
            assert!(case.email(&headers, NOW + 3660).await.is_ok());
            assert_eq!(case.asked(), 1, "{provider:?}: the request waited");
            case.until_asked(2).await;
            case.served.lock().unwrap().down = true;
            for (later, asked) in [(7400, 3), (90_000, 4)] {
                assert!(case.email(&headers, NOW + later).await.is_ok());
                case.until_asked(asked).await;
            }

            let taken_back = {
                let mut served = case.served.lock().unwrap();
                served.down = false;
                std::mem::take(&mut served.files)
            };
            let empty = |path: &String| (path.clone(), r#"{"keys": []}"#.to_owned());
            if provider != SignInProvider::Aws {
                case.served.lock().unwrap().files = taken_back.keys().map(empty).collect();
            }
            assert!(case.email(&headers, NOW + 90_010).await.is_ok());
            case.until_asked(5).await;
            let gone = case.email(&headers, NOW + 90_011).await;
            assert!(matches!(gone, Err(AuthError::Proxy { .. })), "{gone:?}");
        }
    }

    /// Many different unknown ids cost one read a minute.
    #[tokio::test]
    async fn made_up_key_ids_do_not_flood_the_keys_address() {
        for provider in PROXIES {
            let case = Case::of(provider).await;
            assert!(case.signs_in().await);
            let before = case.asked();
            for id in 0..50 {
                let mut header = case.header.clone();
                header["kid"] = format!("made-up-{id}").into();
                let made_up = case.sent(&case.key.sign(&header, &case.claims));
                assert!(case.email(&made_up, NOW + 60).await.is_err());
            }
            assert_eq!(case.asked(), before + 1, "{provider:?}");
            assert!(case.signs_in().await);
        }
    }

    #[tokio::test]
    async fn a_failed_read_of_the_keys_is_shared_for_5_seconds() {
        for provider in PROXIES {
            let case = Case::of(provider).await;
            case.served.lock().unwrap().down = true;
            for later in 0..5 {
                let got = case.email(&case.headers(), NOW + later).await;
                assert!(matches!(got, Err(AuthError::ProxyKeys(_))), "{got:?}");
            }
            assert_eq!(case.asked(), 1);
            case.served.lock().unwrap().down = false;
            assert!(case.email(&case.headers(), NOW + 5).await.is_ok());
        }
    }

    #[test]
    fn keys_are_never_read_from_a_link_local_address() {
        let at = |address: &str| Keys::new(KeysAt::Set(Url::parse(address).unwrap())).is_ok();
        assert!(!at("https://[fe80::1]/keys"));
        assert!(at("https://[fd00::5]/keys"));
        assert!(at("https://127.0.0.1/keys"));
    }

    #[test]
    fn an_arn_says_where_its_keys_are() {
        let keys = |arn: &str| LoadBalancer::parse(arn).map(|balancer| balancer.keys());
        assert_eq!(
            keys(ARN).as_deref(),
            Some("https://public-keys.auth.elb.eu-west-1.amazonaws.com/")
        );
        let gov = ARN
            .replace("arn:aws:", "arn:aws-us-gov:")
            .replace("eu-west-1", "us-gov-west-1");
        assert_eq!(
            keys(&gov).as_deref(),
            Some("https://s3-us-gov-west-1.amazonaws.com/aws-elb-public-keys-prod-us-gov-west-1/")
        );
        for wrong in [
            "".to_owned(),
            ARN.replace("loadbalancer/app/", "loadbalancer/net/"),
            ARN.replace("eu-west-1", "evil.example.org/"),
            ARN.replace("elasticloadbalancing", "s3"),
            ARN.replace("arn:aws:", "arn:aws-cn:"),
        ] {
            assert_eq!(keys(&wrong), None, "{wrong}");
        }
    }
}

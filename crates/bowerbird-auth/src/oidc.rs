//! OpenID Connect sign-in: authorization code with PKCE, written by hand
//! (docs/architecture/auth.md).

use std::sync::Arc;
use std::time::{Duration, Instant};

use aws_lc_rs::signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents};
use bowerbird_secrets::{Plaintext, SecretName, SecretUse, Secrets};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use tokio::sync::Mutex;
use url::Url;
use url::form_urlencoded;

use crate::auth::AuthError;
use crate::auth_settings::OidcSettings;
use crate::user::Email;
use crate::value::{base64url, from_base64url, random};

pub const START_PATH: &str = "/auth/oidc";
pub const CALLBACK_PATH: &str = "/auth/oidc/callback";
/// The provider redirects to the UI's sign-in page, which posts to [`CALLBACK_PATH`].
pub const SIGN_IN_PAGE: &str = "/sign-in";

/// Anyone may start a sign-in, so a flood of starts must not become one at the provider. The
/// settings cannot change under it: a save of them restarts.
const DISCOVERY_KEPT: Duration = Duration::from_secs(3600);
/// Starts that waited on a failed one share its error, not a request each.
const FAILURE_KEPT: Duration = Duration::from_secs(5);

/// The last discovery answer and until when it is used.
type Kept = Option<(Instant, Result<Arc<Discovery>, String>)>;

#[derive(Debug)]
pub struct Oidc {
    issuer: String,
    client_id: String,
    client_secret: SecretName,
    secrets: Secrets,
    provider_name: String,
    allowed_emails: Vec<Email>,
    allowed_domains: Vec<String>,
    redirect_url: Url,
    client: reqwest::Client,
    discovery: Mutex<Kept>,
}

#[derive(Debug, Deserialize)]
struct Discovery {
    issuer: String,
    authorization_endpoint: Url,
    token_endpoint: Url,
    jwks_uri: Url,
}

/// The provider's signing keys. Only RSA keys are read: RS256 is the one algorithm every
/// provider must offer (OIDC Core 15.1).
#[derive(Debug, Deserialize)]
struct Jwks {
    keys: Vec<Jwk>,
}

#[derive(Debug, Deserialize)]
struct Jwk {
    kty: String,
    kid: Option<String>,
    #[serde(rename = "use")]
    usage: Option<String>,
    n: Option<String>,
    e: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Header {
    alg: String,
    kid: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    id_token: Plaintext,
}

#[derive(Debug, Deserialize)]
struct IdTokenClaims {
    iss: String,
    aud: Audience,
    exp: i64,
    nonce: Option<String>,
    azp: Option<String>,
    email: Option<String>,
    #[serde(default)]
    email_verified: bool,
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

impl Audience {
    fn is_many(&self) -> bool {
        matches!(self, Self::Many(audiences) if audiences.len() > 1)
    }

    fn contains(&self, client_id: &str) -> bool {
        match self {
            Self::One(audience) => audience == client_id,
            Self::Many(audiences) => audiences.iter().any(|audience| audience == client_id),
        }
    }
}

/// Who the provider vouched for.
#[derive(Debug)]
pub struct Vouched {
    pub email: Email,
    /// The `name` claim: a new user's display name.
    pub name: Option<String>,
}

/// What the page keeps in its session storage between the redirect out and the callback,
/// so only the browser that started a sign-in can finish it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    state: String,
    nonce: String,
    verifier: Plaintext,
}

impl Pending {
    fn new() -> Result<Self, getrandom::Error> {
        Ok(Self {
            state: random(16)?,
            nonce: random(16)?,
            verifier: Plaintext::new(random(32)?),
        })
    }

    pub fn state(&self) -> &str {
        &self.state
    }

    /// base64url never contains `.`, so it separates the parts.
    pub fn encode(&self) -> String {
        format!("{}.{}.{}", self.state, self.nonce, self.verifier.expose())
    }

    pub fn decode(value: &str) -> Option<Self> {
        let mut parts = value.split('.');
        let pending = Self {
            state: parts.next()?.to_owned(),
            nonce: parts.next()?.to_owned(),
            verifier: Plaintext::new(parts.next()?.to_owned()),
        };
        parts.next().is_none().then_some(pending)
    }
}

/// Where to send the browser, and what to remember until it comes back.
pub struct Started {
    pub url: Url,
    pub pending: Pending,
}

impl Oidc {
    pub fn new(
        settings: OidcSettings,
        public_url: &Url,
        secrets: Secrets,
    ) -> Result<Self, AuthError> {
        let issuer = Url::parse(&settings.issuer)
            .map_err(|error| AuthError::Settings(format!("oidc.issuer: {error}")))?;
        if issuer.scheme() != "https" && !crate::mcp_login::loopback(&issuer) {
            return Err(AuthError::Settings(
                "oidc.issuer must be https unless it is on loopback".into(),
            ));
        }
        let redirect = format!(
            "{}{SIGN_IN_PAGE}",
            public_url.as_str().trim_end_matches('/')
        );
        let redirect_url = Url::parse(&redirect)
            .map_err(|error| AuthError::Settings(format!("public_url: {error}")))?;
        Ok(Self {
            allowed_emails: settings.emails(),
            allowed_domains: settings.domains(),
            issuer: settings.issuer,
            client_id: settings.client_id,
            client_secret: settings.client_secret,
            secrets,
            provider_name: settings.provider_name,
            redirect_url,
            client: http_client(|builder| builder).map_err(AuthError::Oidc)?,
            discovery: Mutex::new(None),
        })
    }

    pub fn provider_name(&self) -> &str {
        &self.provider_name
    }

    /// Both lists are empty: nobody signs in through it.
    pub(crate) fn allows_no_one(&self) -> bool {
        self.allowed_emails.is_empty() && self.allowed_domains.is_empty()
    }

    /// Its client secret is set: until then OIDC is off.
    pub(crate) fn ready(&self) -> bool {
        self.secrets.is_set(&self.client_secret)
    }

    async fn discover(&self) -> Result<Arc<Discovery>, AuthError> {
        let mut kept = self.discovery.lock().await;
        if let Some((until, answer)) = &*kept
            && Instant::now() < *until
        {
            return answer.clone().map_err(AuthError::Oidc);
        }
        let answer = self.fetch_discovery().await.map(Arc::new);
        let answer = answer.map_err(|error| match error {
            AuthError::Oidc(message) => message,
            other => other.to_string(),
        });
        let length = if answer.is_ok() {
            DISCOVERY_KEPT
        } else {
            FAILURE_KEPT
        };
        *kept = Some((Instant::now() + length, answer.clone()));
        answer.map_err(AuthError::Oidc)
    }

    /// The next sign-in asks again: the provider may have moved its endpoints or keys.
    async fn forget_discovery(&self) {
        *self.discovery.lock().await = None;
    }

    async fn fetch_discovery(&self) -> Result<Discovery, AuthError> {
        let url = format!(
            "{}/.well-known/openid-configuration",
            self.issuer.trim_end_matches('/')
        );
        let discovery: Discovery = get_json(&self.client, &url, "discovery").await?;
        if discovery.issuer != self.issuer {
            return Err(AuthError::Oidc(format!(
                "the provider calls itself {}, settings say {}",
                discovery.issuer, self.issuer
            )));
        }
        Ok(discovery)
    }

    pub async fn start(&self) -> Result<Started, AuthError> {
        let discovery = self.discover().await?;
        let pending = Pending::new()?;
        let challenge = base64url(&Sha256::digest(pending.verifier.expose().as_bytes()));
        let mut url = discovery.authorization_endpoint.clone();
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.client_id)
            .append_pair("redirect_uri", self.redirect_url.as_str())
            .append_pair("scope", "openid profile email")
            .append_pair("state", &pending.state)
            .append_pair("nonce", &pending.nonce)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        Ok(Started { url, pending })
    }

    /// Redeems the code and returns who the provider vouched for, if either list lets them in.
    pub async fn finish(
        &self,
        pending: &Pending,
        code: &Plaintext,
        now: i64,
    ) -> Result<Vouched, AuthError> {
        let discovery = self.discover().await?;
        let body = form_urlencoded::Serializer::new(String::new())
            .append_pair("grant_type", "authorization_code")
            .append_pair("code", code.expose())
            .append_pair("redirect_uri", self.redirect_url.as_str())
            .append_pair("code_verifier", pending.verifier.expose())
            .finish();
        // client_secret_basic, the spec's default; RFC 6749 wants both halves form-encoded.
        let encode = |value: &str| form_urlencoded::byte_serialize(value.as_bytes()).collect();
        let user: String = encode(&self.client_id);
        let secret = self
            .secrets
            .get(&self.client_secret, SecretUse::part("oidc"))
            .ok_or_else(|| AuthError::Oidc(format!("Secret {} is not set", self.client_secret)))?;
        let password: String = encode(secret.expose());
        let response = self
            .client
            .post(discovery.token_endpoint.clone())
            .basic_auth(user, Some(password))
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(body)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status);
        let response = match response {
            Ok(response) => response,
            Err(error) => {
                // A refused code answers 400, and anyone can send one.
                if error.status() != Some(reqwest::StatusCode::BAD_REQUEST) {
                    self.forget_discovery().await;
                }
                let message = format!("token: {}", error.without_url());
                return Err(AuthError::Oidc(message));
            }
        };
        let response: TokenResponse = read_json(response, "token").await?;
        // Read at each sign-in, so new keys work at once.
        let jwks = get_json(&self.client, discovery.jwks_uri.as_str(), "keys").await;
        let claims = jwks.and_then(|jwks| verified_claims(&response.id_token, &jwks));
        let claims = match claims {
            Ok(claims) => claims,
            Err(error) => {
                self.forget_discovery().await;
                return Err(error);
            }
        };
        self.check(&claims, pending, now)?;
        self.vouched(claims)
    }

    fn vouched(&self, claims: IdTokenClaims) -> Result<Vouched, AuthError> {
        let email = match claims.email {
            Some(email) if claims.email_verified => email,
            _ => {
                return Err(AuthError::Refused(
                    "The provider did not vouch for an email address.".into(),
                ));
            }
        };
        let email: Email = email
            .parse()
            .map_err(|error: crate::user::InvalidEmail| AuthError::Refused(error.to_string()))?;
        if self.allows_no_one() {
            return Err(AuthError::Refused(format!(
                "No one may sign in with {} yet: auth.oidc.allowed_emails and \
                 auth.oidc.allowed_domains are empty.",
                self.provider_name
            )));
        }
        let allowed = self.allowed_emails.contains(&email)
            || (self.allowed_domains.iter()).any(|domain| domain == email.domain());
        if !allowed {
            return Err(AuthError::NotAllowed(email));
        }
        let name = claims
            .name
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty());
        Ok(Vouched { email, name })
    }

    fn check(&self, claims: &IdTokenClaims, pending: &Pending, now: i64) -> Result<(), AuthError> {
        let problem = if claims.iss != self.issuer {
            "issuer"
        } else if !claims.aud.contains(&self.client_id) {
            "audience"
        } else if claims.aud.is_many() && claims.azp.as_deref() != Some(self.client_id.as_str()) {
            "authorized party"
        } else if claims.exp <= now {
            "expiry"
        } else if claims.nonce.as_deref() != Some(pending.nonce.as_str()) {
            "nonce"
        } else {
            return Ok(());
        };
        Err(AuthError::Oidc(format!("ID token has the wrong {problem}")))
    }
}

/// Its own client, not the shared `HttpClient`: a person waiting to sign in should wait 15 s at
/// most, whatever `http.request_timeout` is.
pub(crate) fn http_client(
    set: impl FnOnce(reqwest::ClientBuilder) -> reqwest::ClientBuilder,
) -> Result<reqwest::Client, String> {
    bowerbird_http::client_builder()
        .and_then(|builder| {
            set(builder.timeout(Duration::from_secs(15)))
                .build()
                .map_err(bowerbird_http::HttpError::Build)
        })
        .map_err(|error| error.to_string())
}

async fn get_json<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
    what: &str,
) -> Result<T, AuthError> {
    let response = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| AuthError::Oidc(format!("{what}: {}", error.without_url())))?;
    read_json(response, what).await
}

/// A provider's document, keys and tokens each run to a few KB.
const MAX_ANSWER_BYTES: usize = 1_000_000;

async fn read_json<T: serde::de::DeserializeOwned>(
    response: reqwest::Response,
    what: &str,
) -> Result<T, AuthError> {
    let body = bowerbird_http::read_body(response, MAX_ANSWER_BYTES)
        .await
        .map_err(|error| AuthError::Oidc(format!("{what}: {error}")))?;
    serde_json::from_slice(&body).map_err(|error| AuthError::Oidc(format!("{what}: {error}")))
}

/// The ID token's claims, once an RS256 signature by one of the provider's keys checks out.
/// Any other `alg` is refused: the token never chooses how it is checked.
fn verified_claims(id_token: &Plaintext, jwks: &Jwks) -> Result<IdTokenClaims, AuthError> {
    let invalid = |what: String| AuthError::Oidc(format!("ID token: {what}"));
    let decode = |part: &str| from_base64url(part).map_err(|error| invalid(error.to_string()));
    let Some((signed, signature)) = id_token.expose().rsplit_once('.') else {
        return Err(invalid("not a JWT".into()));
    };
    let Some((header, payload)) = signed.split_once('.') else {
        return Err(invalid("not a JWT".into()));
    };
    let header: Header =
        serde_json::from_slice(&decode(header)?).map_err(|error| invalid(error.to_string()))?;
    if header.alg != "RS256" {
        return Err(invalid(format!("signed with {}, not RS256", header.alg)));
    }
    let signature = decode(signature)?;
    let verified = jwks
        .keys
        .iter()
        .filter(|key| key.kty == "RSA" && key.usage.as_deref().is_none_or(|usage| usage == "sig"))
        .filter(|key| header.kid.is_none() || key.kid == header.kid)
        .filter_map(|key| {
            Some((
                from_base64url(key.n.as_deref()?).ok()?,
                from_base64url(key.e.as_deref()?).ok()?,
            ))
        })
        .any(|(n, e)| {
            RsaPublicKeyComponents {
                n: without_leading_zeros(&n),
                e: without_leading_zeros(&e),
            }
            .verify(&RSA_PKCS1_2048_8192_SHA256, signed.as_bytes(), &signature)
            .is_ok()
        });
    if !verified {
        return Err(invalid("no key of the provider's signed it".into()));
    }
    serde_json::from_slice(&decode(payload)?).map_err(|error| invalid(error.to_string()))
}

/// A JWK's integers carry no leading zeros, but some encoders add one.
fn without_leading_zeros(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|byte| *byte != 0)
        .unwrap_or(bytes.len());
    &bytes[start..]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(issuer: &str) -> OidcSettings {
        OidcSettings {
            enabled: true,
            issuer: issuer.into(),
            client_id: "bowerbird".into(),
            client_secret: SecretName::try_new("auth.oidc.client_secret").unwrap(),
            provider_name: "Example".into(),
            allowed_emails: Vec::new(),
            allowed_domains: vec!["Example.com".into()],
        }
    }

    fn public_url() -> Url {
        Url::parse("https://bowerbird.example.com").unwrap()
    }

    fn oidc() -> Oidc {
        let (_dir, secrets) = bowerbird_secrets::testing::secrets();
        Oidc::new(settings("https://id.example.com"), &public_url(), secrets).unwrap()
    }

    fn pending() -> Pending {
        Pending {
            state: "state".into(),
            nonce: "nonce".into(),
            verifier: Plaintext::new("verifier".into()),
        }
    }

    fn good() -> IdTokenClaims {
        IdTokenClaims {
            iss: "https://id.example.com".into(),
            aud: Audience::One("bowerbird".into()),
            exp: i64::MAX,
            nonce: Some("nonce".into()),
            azp: None,
            email: Some("Ada@example.com".into()),
            email_verified: true,
            name: Some(" Ada Lovelace ".into()),
        }
    }

    /// Either list is enough: allowed emails and allowed domains work together.
    #[test]
    fn an_email_signs_in_by_either_list_and_nobody_by_two_empty_ones() {
        const LISTED: &str = concat!("ada@", "gmail.com");
        let lets_in = |emails: &[&str], domains: &[&str], email: &str| {
            let owned = |list: &[&str]| list.iter().map(|&one| one.to_owned()).collect();
            let settings = OidcSettings {
                allowed_emails: owned(emails),
                allowed_domains: owned(domains),
                ..settings("https://id.example.com")
            };
            let (_dir, secrets) = bowerbird_secrets::testing::secrets();
            let claims = IdTokenClaims {
                email: Some(email.to_owned()),
                ..good()
            };
            let oidc = Oidc::new(settings, &public_url(), secrets).unwrap();
            oidc.vouched(claims).is_ok()
        };
        let (emails, domains) = (&[" Ada@Example.org"][..], &["@Example.com"][..]);
        for (emails, domains, email, expected) in [
            (emails, domains, "ada@example.org", true),
            (emails, domains, "bob@example.com", true),
            (emails, domains, "bob@example.org", false),
            (emails, &[], "ada@example.org", true),
            (emails, &[], "bob@example.com", false),
            (&[], domains, "bob@example.com", true),
            (&[], domains, "bob@sub.example.com", false),
            (&[], &[], "ada@example.org", false),
            (&[LISTED], &["Gmail.com"], LISTED, true),
            (emails, &["Gmail.com"], concat!("bob@", "gmail.com"), false),
            (&[" "], &["", "@"], "ada@example.org", false),
        ] {
            let got = lets_in(emails, domains, email);
            assert_eq!(got, expected, "{emails:?} {domains:?} {email}");
        }
    }

    #[test]
    fn only_an_rs256_jwt_signed_by_a_listed_key_is_read() {
        let none = Jwks { keys: Vec::new() };
        let header = |json: &str| base64url(json.as_bytes());
        let payload = base64url(br#"{"iss":"i","aud":"a","exp":1}"#);
        for (what, token) in [
            ("not a JWT", "abc".to_owned()),
            (
                "alg none",
                format!("{}.{payload}.", header(r#"{"alg":"none"}"#)),
            ),
            (
                "HS256",
                format!("{}.{payload}.c2ln", header(r#"{"alg":"HS256"}"#)),
            ),
            (
                "no key",
                format!("{}.{payload}.c2ln", header(r#"{"alg":"RS256"}"#)),
            ),
        ] {
            assert!(
                verified_claims(&Plaintext::new(token), &none).is_err(),
                "{what}"
            );
        }
    }

    #[test]
    fn check_accepts_only_matching_claims() {
        let oidc = oidc();
        let pending = pending();
        let now = 1_000;
        assert!(oidc.check(&good(), &pending, now).is_ok());
        let wrong: Vec<(&str, IdTokenClaims)> = vec![
            (
                "issuer",
                IdTokenClaims {
                    iss: "https://evil.example.com".into(),
                    ..good()
                },
            ),
            (
                "audience",
                IdTokenClaims {
                    aud: Audience::One("other".into()),
                    ..good()
                },
            ),
            (
                "audiences",
                IdTokenClaims {
                    aud: Audience::Many(vec!["other".into()]),
                    ..good()
                },
            ),
            ("expiry", IdTokenClaims { exp: now, ..good() }),
            (
                "no nonce",
                IdTokenClaims {
                    nonce: None,
                    ..good()
                },
            ),
            (
                "nonce",
                IdTokenClaims {
                    nonce: Some("other".into()),
                    ..good()
                },
            ),
            (
                "azp",
                IdTokenClaims {
                    aud: Audience::Many(vec!["bowerbird".into(), "other".into()]),
                    azp: Some("other".into()),
                    ..good()
                },
            ),
        ];
        for (what, claims) in wrong {
            assert!(
                oidc.check(&claims, &pending, now).is_err(),
                "accepted wrong {what}"
            );
        }
        let shared = IdTokenClaims {
            aud: Audience::Many(vec!["bowerbird".into(), "other".into()]),
            azp: Some("bowerbird".into()),
            ..good()
        };
        assert!(oidc.check(&shared, &pending, now).is_ok(), "azp names us");
    }

    #[test]
    fn email_must_be_verified_and_allowed() {
        let oidc = oidc();
        let vouched = oidc.vouched(good()).unwrap();
        assert_eq!(vouched.email.as_str(), "ada@example.com");
        assert_eq!(vouched.name.as_deref(), Some("Ada Lovelace"));
        let unverified = IdTokenClaims {
            email_verified: false,
            ..good()
        };
        assert!(oidc.vouched(unverified).is_err(), "unverified");
        let missing = IdTokenClaims {
            email: None,
            ..good()
        };
        assert!(oidc.vouched(missing).is_err(), "no email");
        let elsewhere = IdTokenClaims {
            email: Some("ada@example.org".into()),
            ..good()
        };
        assert!(oidc.vouched(elsewhere).is_err(), "domain not allowed");
    }

    #[tokio::test]
    async fn an_answer_past_the_limit_is_refused() {
        let answer = |bytes: usize| {
            reqwest::Response::from(axum::http::Response::new(format!(
                "\"{}\"",
                "a".repeat(bytes - 2)
            )))
        };
        let read = read_json::<String>(answer(MAX_ANSWER_BYTES), "keys").await;
        assert_eq!(read.unwrap().len(), MAX_ANSWER_BYTES - 2);
        let error = read_json::<String>(answer(MAX_ANSWER_BYTES + 1), "keys").await;
        assert!(matches!(error, Err(AuthError::Oidc(_))), "{error:?}");
    }

    #[test]
    fn issuer_must_be_https_off_loopback() {
        let (_dir, secrets) = bowerbird_secrets::testing::secrets();
        let new = |issuer| Oidc::new(settings(issuer), &public_url(), secrets.clone());
        assert!(new("http://id.example.com").is_err());
        assert!(new("http://localhost:8080").is_ok());
    }

    #[test]
    fn pending_round_trips_through_its_encoding() {
        let pending = pending();
        assert_eq!(Pending::decode(&pending.encode()), Some(pending));
        assert_eq!(Pending::decode("a.b"), None);
        assert_eq!(Pending::decode("a.b.c.d"), None);
    }
}

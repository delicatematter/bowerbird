//! OpenID Connect sign-in: authorization code with PKCE, written by hand
//! (docs/architecture/auth.md).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bowerbird_settings::Secret;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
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

#[derive(Debug)]
pub struct Oidc {
    issuer: String,
    client_id: String,
    client_secret: Secret,
    provider_name: String,
    allowed_domains: Vec<String>,
    redirect_url: Url,
    client: reqwest::Client,
}

#[derive(Debug, Deserialize)]
struct Discovery {
    issuer: String,
    authorization_endpoint: Url,
    token_endpoint: Url,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    id_token: String,
}

#[derive(Debug, Deserialize)]
struct Claims {
    iss: String,
    aud: Audience,
    exp: u64,
    nonce: Option<String>,
    azp: Option<String>,
    email: Option<String>,
    #[serde(default, deserialize_with = "bool_or_string")]
    email_verified: bool,
}

/// Cognito and some Keycloak mappers send `"true"`.
fn bool_or_string<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Flag {
        Bool(bool),
        Text(String),
    }
    Ok(match Flag::deserialize(deserializer)? {
        Flag::Bool(flag) => flag,
        Flag::Text(text) => text.eq_ignore_ascii_case("true"),
    })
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

/// What the page keeps in its session storage between the redirect out and the callback,
/// so only the browser that started a sign-in can finish it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    state: String,
    nonce: String,
    verifier: String,
}

impl Pending {
    fn new() -> Result<Self, getrandom::Error> {
        Ok(Self {
            state: random(16)?,
            nonce: random(16)?,
            verifier: random(32)?,
        })
    }

    pub fn state(&self) -> &str {
        &self.state
    }

    /// base64url never contains `.`, so it separates the parts.
    pub fn encode(&self) -> String {
        format!("{}.{}.{}", self.state, self.nonce, self.verifier)
    }

    pub fn decode(value: &str) -> Option<Self> {
        let mut parts = value.split('.');
        let pending = Self {
            state: parts.next()?.to_owned(),
            nonce: parts.next()?.to_owned(),
            verifier: parts.next()?.to_owned(),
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
    pub fn new(settings: OidcSettings, public_url: &Url) -> Result<Self, AuthError> {
        // Skipping the ID token's signature rests on TLS to the provider.
        let issuer = Url::parse(&settings.issuer)
            .map_err(|error| AuthError::Settings(format!("oidc.issuer: {error}")))?;
        let loopback = matches!(issuer.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if issuer.scheme() != "https" && !loopback {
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
        let client = bowerbird_http::client_builder()
            .and_then(|builder| {
                builder
                    .timeout(Duration::from_secs(15))
                    .build()
                    .map_err(bowerbird_http::HttpError::Build)
            })
            .map_err(|error| AuthError::Oidc(error.to_string()))?;
        Ok(Self {
            issuer: settings.issuer,
            client_id: settings.client_id,
            client_secret: settings.client_secret,
            provider_name: settings.provider_name,
            allowed_domains: settings
                .allowed_domains
                .iter()
                .map(|domain| domain.trim().trim_start_matches('@').to_lowercase())
                .collect(),
            redirect_url,
            client,
        })
    }

    pub fn provider_name(&self) -> &str {
        &self.provider_name
    }

    // Fetched on every sign-in rather than cached: two requests per sign-in cost nothing,
    // and a provider that rotates endpoints keeps working.
    async fn discover(&self) -> Result<Discovery, AuthError> {
        let url = format!(
            "{}/.well-known/openid-configuration",
            self.issuer.trim_end_matches('/')
        );
        let discovery: Discovery = self
            .client
            .get(&url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| AuthError::Oidc(format!("discovery: {}", error.without_url())))?
            .json()
            .await
            .map_err(|error| AuthError::Oidc(format!("discovery: {error}")))?;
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
        let challenge = base64url(&Sha256::digest(pending.verifier.as_bytes()));
        let mut url = discovery.authorization_endpoint;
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

    /// Redeems the code and returns the verified email, if its domain is allowed.
    pub async fn finish(&self, pending: &Pending, code: &str) -> Result<Email, AuthError> {
        let discovery = self.discover().await?;
        let body = form_urlencoded::Serializer::new(String::new())
            .append_pair("grant_type", "authorization_code")
            .append_pair("code", code)
            .append_pair("redirect_uri", self.redirect_url.as_str())
            .append_pair("code_verifier", &pending.verifier)
            .finish();
        // client_secret_basic, the spec's default; RFC 6749 wants both halves form-encoded.
        let encode = |value: &str| form_urlencoded::byte_serialize(value.as_bytes()).collect();
        let user: String = encode(&self.client_id);
        let password: String = encode(self.client_secret.expose());
        let response: TokenResponse = self
            .client
            .post(discovery.token_endpoint)
            .basic_auth(user, Some(password))
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(body)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| AuthError::Oidc(format!("token: {}", error.without_url())))?
            .json()
            .await
            .map_err(|error| AuthError::Oidc(format!("token: {error}")))?;
        let claims = claims(&response.id_token)?;
        self.check(&claims, pending)?;
        self.email(claims)
    }

    fn email(&self, claims: Claims) -> Result<Email, AuthError> {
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
        let allowed = self.allowed_domains.is_empty()
            || self
                .allowed_domains
                .iter()
                .any(|domain| domain == email.domain());
        if !allowed {
            return Err(AuthError::Refused(format!("{email} may not sign in here.")));
        }
        Ok(email)
    }

    fn check(&self, claims: &Claims, pending: &Pending) -> Result<(), AuthError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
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

/// The ID token's claims, signature unchecked: OIDC Core 3.1.3.7 lets a client trust the
/// TLS connection to the token endpoint instead (docs/architecture/auth.md).
fn claims(id_token: &str) -> Result<Claims, AuthError> {
    let payload = id_token
        .split('.')
        .nth(1)
        .ok_or_else(|| AuthError::Oidc("ID token is not a JWT".into()))?;
    let json =
        from_base64url(payload).map_err(|error| AuthError::Oidc(format!("ID token: {error}")))?;
    serde_json::from_slice(&json).map_err(|error| AuthError::Oidc(format!("ID token: {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(issuer: &str) -> OidcSettings {
        OidcSettings {
            issuer: issuer.into(),
            client_id: "bowerbird".into(),
            // Secret has no constructor outside settings loading; PATH is always set.
            client_secret: serde_json::from_str(r#"{"env":"PATH"}"#).unwrap(),
            provider_name: "Example".into(),
            allowed_domains: vec!["Example.com".into()],
        }
    }

    fn public_url() -> Url {
        Url::parse("https://bowerbird.example.com").unwrap()
    }

    fn oidc() -> Oidc {
        Oidc::new(settings("https://id.example.com"), &public_url()).unwrap()
    }

    fn pending() -> Pending {
        Pending {
            state: "state".into(),
            nonce: "nonce".into(),
            verifier: "verifier".into(),
        }
    }

    fn good() -> Claims {
        Claims {
            iss: "https://id.example.com".into(),
            aud: Audience::One("bowerbird".into()),
            exp: u64::MAX,
            nonce: Some("nonce".into()),
            azp: None,
            email: Some("Ada@example.com".into()),
            email_verified: true,
        }
    }

    fn jwt(payload: &str) -> String {
        format!("e30.{}.sig", base64url(payload.as_bytes()))
    }

    #[test]
    fn claims_decode_the_payload_only() {
        let token = jwt(
            r#"{"iss":"https://id.example.com","sub":"ada","aud":["a","b"],"exp":1,"nonce":"n"}"#,
        );
        let decoded = claims(&token).unwrap();
        assert!(decoded.aud.contains("b"));
        assert!(claims("not-a-jwt").is_err(), "no payload part");
        assert!(claims("e30.!!!.sig").is_err(), "bad base64");
        assert!(claims(&jwt("[]")).is_err(), "not claims");
        for (flag, verified) in [("true", true), ("\"true\"", true), ("\"false\"", false)] {
            let payload = format!(
                r#"{{"iss":"i","aud":"a","exp":1,"email":"a@b.c","email_verified":{flag}}}"#
            );
            assert_eq!(
                claims(&jwt(&payload)).unwrap().email_verified,
                verified,
                "{flag}"
            );
        }
    }

    #[test]
    fn check_accepts_only_matching_claims() {
        let oidc = oidc();
        let pending = pending();
        assert!(oidc.check(&good(), &pending).is_ok());
        let wrong: Vec<(&str, Claims)> = vec![
            (
                "issuer",
                Claims {
                    iss: "https://evil.example.com".into(),
                    ..good()
                },
            ),
            (
                "audience",
                Claims {
                    aud: Audience::One("other".into()),
                    ..good()
                },
            ),
            (
                "audiences",
                Claims {
                    aud: Audience::Many(vec!["other".into()]),
                    ..good()
                },
            ),
            ("expiry", Claims { exp: 1, ..good() }),
            (
                "no nonce",
                Claims {
                    nonce: None,
                    ..good()
                },
            ),
            (
                "nonce",
                Claims {
                    nonce: Some("other".into()),
                    ..good()
                },
            ),
            (
                "azp",
                Claims {
                    aud: Audience::Many(vec!["bowerbird".into(), "other".into()]),
                    azp: Some("other".into()),
                    ..good()
                },
            ),
        ];
        for (what, claims) in wrong {
            assert!(
                oidc.check(&claims, &pending).is_err(),
                "accepted wrong {what}"
            );
        }
        let shared = Claims {
            aud: Audience::Many(vec!["bowerbird".into(), "other".into()]),
            azp: Some("bowerbird".into()),
            ..good()
        };
        assert!(oidc.check(&shared, &pending).is_ok(), "azp names us");
    }

    #[test]
    fn email_must_be_verified_and_allowed() {
        let oidc = oidc();
        assert_eq!(oidc.email(good()).unwrap().as_str(), "ada@example.com");
        let unverified = Claims {
            email_verified: false,
            ..good()
        };
        assert!(oidc.email(unverified).is_err(), "unverified");
        let missing = Claims {
            email: None,
            ..good()
        };
        assert!(oidc.email(missing).is_err(), "no email");
        let elsewhere = Claims {
            email: Some("ada@example.org".into()),
            ..good()
        };
        assert!(oidc.email(elsewhere).is_err(), "domain not allowed");
    }

    #[test]
    fn issuer_must_be_https_off_loopback() {
        assert!(Oidc::new(settings("http://id.example.com"), &public_url()).is_err());
        assert!(Oidc::new(settings("http://localhost:8080"), &public_url()).is_ok());
    }

    #[test]
    fn pending_round_trips_through_its_encoding() {
        let pending = pending();
        assert_eq!(Pending::decode(&pending.encode()), Some(pending));
        assert_eq!(Pending::decode("a.b"), None);
        assert_eq!(Pending::decode("a.b.c.d"), None);
    }
}

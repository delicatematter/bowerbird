//! MCP login: Bowerbird is the authorization server for its own MCP endpoint, as MCP
//! 2026-07-28 "Authorization" describes. Clients are identified by Client ID Metadata
//! Documents only; codes live in memory (docs/architecture/auth.md).

use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;

use bowerbird_core::TokenScope;
use bowerbird_core::address_filter::AddressFilter;
use bowerbird_core::id::UserId;
use bowerbird_http::FilteredDns;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use url::{Url, form_urlencoded};

use crate::auth::AuthError;
use crate::credential::Claims;
use crate::user::display_name_cut;
use crate::value::{base64url, random};

pub const MCP_PATH: &str = "/mcp";
pub const PROTECTED_RESOURCE_PATH: &str = "/.well-known/oauth-protected-resource/mcp";
pub const AUTHORIZATION_SERVER_PATH: &str = "/.well-known/oauth-authorization-server";
/// The UI page a person lands on: sign-in, then consent.
pub const AUTHORIZE_PAGE: &str = "/authorize";
/// Who is asking, for the consent screen. Needs a Session.
pub const AUTHORIZE_PATH: &str = "/auth/authorize";
/// Allow or Deny. Needs a Session.
pub const CONSENT_PATH: &str = "/auth/consent";
pub const TOKEN_PATH: &str = "/auth/token";

/// Long enough for a browser's redirect and the client's exchange, nothing more.
const CODE_SECONDS: i64 = 60;
/// The draft's suggested ceiling; real documents are a few hundred bytes.
const MAX_DOCUMENT_BYTES: usize = 5 * 1024;
/// What an agent is told to ask for: the smallest useful set. Whatever it asks, the person
/// picks.
pub const ASKED_SCOPES: [TokenScope; 2] = [TokenScope::Read, TokenScope::Request];

pub struct McpLogin {
    /// `public_url` without a trailing slash.
    issuer: String,
    /// The MCP endpoint: every Token's audience.
    resource: String,
    client: reqwest::Client,
    /// Bowerbird itself is on loopback, so an agent beside it may be too.
    local: bool,
    codes: Mutex<HashMap<String, Code>>,
}

struct Code {
    client_id: String,
    client_name: String,
    redirect_uri: String,
    challenge: String,
    /// Who allowed it: the code ends with their sign-in.
    by: Grantor,
    scopes: BTreeSet<TokenScope>,
    expires: i64,
}

/// The person who allowed an agent in.
#[derive(Debug, Clone)]
pub enum Grantor {
    Session(Claims),
    ProxyUser(UserId),
}

impl Grantor {
    pub fn user_id(&self) -> &UserId {
        match self {
            Self::Session(claims) => claims.sub(),
            Self::ProxyUser(id) => id,
        }
    }
}

/// The query string of an authorization request, as the client sent it.
#[derive(Debug, Deserialize)]
struct AuthorizationRequest {
    response_type: String,
    client_id: String,
    redirect_uri: String,
    code_challenge: String,
    code_challenge_method: String,
    state: Option<String>,
    resource: Option<String>,
}

/// The parts of a Client ID Metadata Document Bowerbird reads.
#[derive(Debug, Deserialize)]
struct ClientMetadata {
    client_id: String,
    client_name: String,
    redirect_uris: Vec<String>,
    token_endpoint_auth_method: Option<String>,
    token_endpoint_auth_methods_supported: Option<Vec<String>>,
}

impl ClientMetadata {
    /// The list is every method the client can use; beside it the single field is only a
    /// preference. Without the list, the single field binds.
    fn may_be_public(&self) -> bool {
        match (
            &self.token_endpoint_auth_methods_supported,
            &self.token_endpoint_auth_method,
        ) {
            (Some(methods), _) => methods.iter().any(|method| method == "none"),
            (None, Some(method)) => method == "none",
            (None, None) => true,
        }
    }
}

/// What the consent screen names.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Agent {
    pub name: String,
    /// The host serving its metadata document: who vouches for the name.
    pub host: String,
    /// Where the code goes; the spec requires showing it.
    pub redirect_host: String,
}

struct Checked {
    request: AuthorizationRequest,
    agent: Agent,
}

/// An error of the token endpoint, RFC 6749 5.2.
#[derive(Debug, Serialize)]
pub struct TokenError {
    pub error: &'static str,
    pub error_description: String,
}

impl TokenError {
    pub(crate) fn new(error: &'static str, description: impl Into<String>) -> Self {
        Self {
            error,
            error_description: description.into(),
        }
    }
}

/// A redeemed code: who allowed the Token to mint, its name, and what it may do.
pub struct Grant {
    pub by: Grantor,
    pub name: String,
    pub scopes: BTreeSet<TokenScope>,
}

impl McpLogin {
    pub fn new(public_url: &Url) -> Result<Self, AuthError> {
        let issuer = public_url.as_str().trim_end_matches('/').to_owned();
        let local = loopback(public_url);
        Ok(Self {
            resource: format!("{issuer}{MCP_PATH}"),
            issuer,
            // A document is at its client_id, nowhere it redirects to.
            client: crate::oidc::http_client(|builder| {
                builder
                    .redirect(reqwest::redirect::Policy::none())
                    .dns_resolver(FilteredDns::new(
                        AddressFilter::PUBLIC_ONLY.or_loopback(local),
                    ))
            })
            .map_err(AuthError::Settings)?,
            local,
            codes: Mutex::new(HashMap::new()),
        })
    }

    pub fn resource(&self) -> &str {
        &self.resource
    }

    pub fn resource_metadata_url(&self) -> String {
        format!("{}{PROTECTED_RESOURCE_PATH}", self.issuer)
    }

    /// RFC 9728.
    pub fn protected_resource(&self) -> serde_json::Value {
        serde_json::json!({
            "resource": self.resource,
            "authorization_servers": [self.issuer],
            "bearer_methods_supported": ["header"],
            "scopes_supported": ASKED_SCOPES,
        })
    }

    /// RFC 8414.
    pub fn authorization_server(&self) -> serde_json::Value {
        serde_json::json!({
            "issuer": self.issuer,
            "authorization_endpoint": format!("{}{AUTHORIZE_PAGE}", self.issuer),
            "token_endpoint": format!("{}{TOKEN_PATH}", self.issuer),
            "response_types_supported": ["code"],
            "grant_types_supported": ["authorization_code"],
            "code_challenge_methods_supported": ["S256"],
            "scopes_supported": ASKED_SCOPES,
            "token_endpoint_auth_methods_supported": ["none"],
            "client_id_metadata_document_supported": true,
            "authorization_response_iss_parameter_supported": true,
        })
    }

    /// Who is asking, if the request is one Bowerbird would grant.
    pub async fn agent(&self, query: &str) -> Result<Agent, AuthError> {
        Ok(self.check(query).await?.agent)
    }

    /// Where to send the browser: back to the client with a code for a Token with the scopes
    /// `allowed`, or with `access_denied`.
    pub async fn consent(
        &self,
        query: &str,
        by: Grantor,
        allowed: Option<BTreeSet<TokenScope>>,
        now: i64,
    ) -> Result<String, AuthError> {
        let Checked { request, agent } = self.check(query).await?;
        let mut redirect = Url::parse(&request.redirect_uri)
            .map_err(|error| refused(format!("redirect_uri: {error}")))?;
        {
            let mut answer = redirect.query_pairs_mut();
            if let Some(scopes) = allowed {
                let code = random(32)?;
                let mut codes = self
                    .codes
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                codes.retain(|_, code| code.expires > now);
                codes.insert(
                    code.clone(),
                    Code {
                        client_id: request.client_id,
                        client_name: agent.name,
                        redirect_uri: request.redirect_uri.clone(),
                        challenge: request.code_challenge,
                        by,
                        scopes,
                        expires: now + CODE_SECONDS,
                    },
                );
                answer.append_pair("code", &code);
            } else {
                answer.append_pair("error", "access_denied");
            }
            if let Some(state) = &request.state {
                answer.append_pair("state", state);
            }
            answer.append_pair("iss", &self.issuer);
        }
        Ok(redirect.into())
    }

    /// Redeems a code once: any attempt, right or wrong, uses it up.
    pub fn exchange(&self, body: &[u8], now: i64) -> Result<Grant, TokenError> {
        let mut form: HashMap<String, String> = HashMap::new();
        for (name, value) in form_urlencoded::parse(body) {
            if form
                .insert(name.clone().into_owned(), value.into_owned())
                .is_some()
            {
                return Err(TokenError::new(
                    "invalid_request",
                    format!("{name} given twice"),
                ));
            }
        }
        let field = |name: &str| {
            form.get(name)
                .map(String::as_str)
                .ok_or_else(|| TokenError::new("invalid_request", format!("{name} is missing")))
        };
        if field("grant_type")? != "authorization_code" {
            return Err(TokenError::new(
                "unsupported_grant_type",
                "only authorization_code",
            ));
        }
        if let Some(resource) = form.get("resource")
            && !same_url(resource, &self.resource)
        {
            return Err(TokenError::new(
                "invalid_target",
                format!("this server is {}", self.resource),
            ));
        }
        let code = self
            .codes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(field("code")?)
            .filter(|code| code.expires > now)
            .ok_or_else(|| TokenError::new("invalid_grant", "unknown, used or expired code"))?;
        let challenge = base64url(&Sha256::digest(field("code_verifier")?.as_bytes()));
        if field("client_id")? != code.client_id
            || field("redirect_uri")? != code.redirect_uri
            || challenge != code.challenge
        {
            return Err(TokenError::new(
                "invalid_grant",
                "client_id, redirect_uri or code_verifier does not match the authorization",
            ));
        }
        Ok(Grant {
            by: code.by,
            name: code.client_name,
            scopes: code.scopes,
        })
    }

    async fn check(&self, query: &str) -> Result<Checked, AuthError> {
        let request: AuthorizationRequest = parse_request(query)?;
        if request.response_type != "code" {
            return Err(refused("response_type must be code"));
        }
        // An S256 challenge is the base64url of a SHA-256: always 43 characters.
        if request.code_challenge_method != "S256" || request.code_challenge.len() != 43 {
            return Err(refused("PKCE with S256 is required"));
        }
        if let Some(resource) = &request.resource
            && !same_url(resource, &self.resource)
        {
            return Err(refused(format!("resource must be {}", self.resource)));
        }
        let redirect = redirect_url(&request.redirect_uri)?;
        let document_url = client_id_url(&request.client_id, self.local)?;
        let metadata = self.fetch(&document_url).await?;
        if metadata.client_id != request.client_id {
            return Err(refused("the client's document names another client_id"));
        }
        if !metadata.may_be_public() {
            return Err(refused(
                "only public clients: the client's document does not allow the token endpoint auth method none",
            ));
        }
        if !metadata
            .redirect_uris
            .iter()
            .any(|registered| redirect_matches(registered, &redirect))
        {
            return Err(refused("redirect_uri is not in the client's document"));
        }
        let client_name = agent_name(&metadata.client_name);
        if client_name.is_empty() {
            return Err(refused("the client's document has no client_name"));
        }
        Ok(Checked {
            agent: Agent {
                name: client_name,
                host: document_url.host_str().unwrap_or_default().to_owned(),
                redirect_host: redirect.host_str().unwrap_or_default().to_owned(),
            },
            request,
        })
    }

    /// Fetched at each authorization, not cached: a login happens every `token_lifetime`.
    async fn fetch(&self, url: &Url) -> Result<ClientMetadata, AuthError> {
        let failed = |error: String| refused(format!("reading the client's document: {error}"));
        let mut response = self
            .client
            .get(url.clone())
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| failed(error.without_url().to_string()))?;
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| failed(error.without_url().to_string()))?
        {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_DOCUMENT_BYTES {
                return Err(failed(format!("larger than {MAX_DOCUMENT_BYTES} bytes")));
            }
        }
        serde_json::from_slice(&body).map_err(|error| failed(error.to_string()))
    }
}

fn refused(message: impl Into<String>) -> AuthError {
    AuthError::Refused(message.into())
}

fn parse_request(query: &str) -> Result<AuthorizationRequest, AuthError> {
    let pairs: serde_json::Map<String, serde_json::Value> =
        form_urlencoded::parse(query.as_bytes())
            .map(|(name, value)| {
                (
                    name.into_owned(),
                    serde_json::Value::String(value.into_owned()),
                )
            })
            .collect();
    serde_json::from_value(serde_json::Value::Object(pairs))
        .map_err(|error| refused(format!("authorization request: {error}")))
}

pub(crate) fn loopback(url: &Url) -> bool {
    matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

/// What an agent's document calls it, as Bowerbird shows it: one line of at most
/// `DISPLAY_NAME_MAX` characters, none of which hides or turns the text around it.
fn agent_name(given: &str) -> String {
    let shown: String = given
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control() && !bowerbird_core::invisible(*c))
        .collect();
    display_name_cut(&shown).trim_end().to_owned()
}

/// A Client ID Metadata Document's address: https with a path, on the public internet. On
/// loopback, plain http too, only while Bowerbird itself is there (`local`). A name is
/// checked as it is resolved, by [`FilteredDns`].
fn client_id_url(client_id: &str, local: bool) -> Result<Url, AuthError> {
    let url = Url::parse(client_id).map_err(|error| refused(format!("client_id: {error}")))?;
    let secure = url.scheme() == "https" || (url.scheme() == "http" && loopback(&url));
    if !secure || url.path() == "/" || url.fragment().is_some() || !url.username().is_empty() {
        return Err(refused(
            "client_id must be the https address of the client's metadata document",
        ));
    }
    let internal = url.host_str() == Some("localhost")
        || AddressFilter::PUBLIC_ONLY.refused_host(&url).is_some();
    if internal && !(local && loopback(&url)) {
        return Err(refused(
            "client_id must be on the public internet, or on this machine while server.public_url is",
        ));
    }
    Ok(url)
}

/// https, or http on loopback (the spec's only two kinds).
fn redirect_url(redirect_uri: &str) -> Result<Url, AuthError> {
    let url =
        Url::parse(redirect_uri).map_err(|error| refused(format!("redirect_uri: {error}")))?;
    if url.fragment().is_some()
        || !(url.scheme() == "https" || (url.scheme() == "http" && loopback(&url)))
    {
        return Err(refused("redirect_uri must be https or http on loopback"));
    }
    Ok(url)
}

/// Exactly as registered, except that a loopback address may use any port (RFC 8252 7.3):
/// a native client binds whichever port is free.
fn redirect_matches(registered: &str, given: &Url) -> bool {
    if registered == given.as_str() {
        return true;
    }
    let Ok(registered) = Url::parse(registered) else {
        return false;
    };
    loopback(&registered)
        && registered.scheme() == "http"
        && given.scheme() == "http"
        && registered.host_str() == given.host_str()
        && registered.path() == given.path()
        && registered.query() == given.query()
}

/// Parsed, so scheme and host case and a default port do not matter.
fn same_url(given: &str, ours: &str) -> bool {
    match (Url::parse(given), Url::parse(ours)) {
        (Ok(given), Ok(ours)) => given == ours,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loopback_redirect_may_change_port_and_nothing_else() {
        let given = |text: &str| Url::parse(text).unwrap();
        let registered = "http://localhost/callback";
        assert!(redirect_matches(
            registered,
            &given("http://localhost:53682/callback")
        ));
        assert!(!redirect_matches(
            registered,
            &given("http://localhost:53682/other")
        ));
        assert!(!redirect_matches(
            registered,
            &given("http://127.0.0.1:53682/callback")
        ));
        assert!(!redirect_matches(
            registered,
            &given("https://localhost/callback")
        ));
        let web = "https://claude.ai/api/mcp/auth_callback";
        assert!(redirect_matches(web, &given(web)));
        assert!(!redirect_matches(
            web,
            &given("https://claude.ai:8443/api/mcp/auth_callback")
        ));
        assert!(!redirect_matches(
            web,
            &given("https://claude.ai/api/mcp/auth_callback?x=1")
        ));
    }

    #[test]
    fn client_ids_and_redirects_are_https_or_loopback() {
        assert!(
            client_id_url("https://claude.ai/oauth/claude-code-client-metadata", false).is_ok()
        );
        assert!(
            client_id_url("https://claude.ai/", false).is_err(),
            "no path"
        );
        assert!(client_id_url("http://example.com/client.json", true).is_err());
        assert!(client_id_url("http://127.0.0.1:9/client.json", true).is_ok());
        for private in [
            "http://127.0.0.1:9/client.json",
            "https://localhost/client.json",
            "https://127.0.0.2/client.json",
            "https://[fd00::1]/client.json",
        ] {
            assert!(client_id_url(private, false).is_err(), "{private}");
        }
        assert!(client_id_url("https://[fd00::1]/client.json", true).is_err());
        assert!(client_id_url("claude-code", false).is_err(), "not a URL");
        assert!(redirect_url("http://evil.example.com/callback").is_err());
        assert!(redirect_url("http://[::1]:4000/callback").is_ok());
    }

    #[test]
    fn an_agents_name_is_one_short_line() {
        assert_eq!(agent_name(" Claude\n Code "), "Claude Code");
        assert_eq!(
            agent_name("Claude\u{202e}\u{200b}\u{7} Code"),
            "Claude Code"
        );
        assert_eq!(agent_name("\u{200b}\u{202e}"), "");
        assert_eq!(agent_name(&"é".repeat(500)).chars().count(), 64);
    }

    #[test]
    fn the_resource_compares_as_a_url() {
        assert!(same_url(
            "HTTPS://Bowerbird.example.com:443/mcp",
            "https://bowerbird.example.com/mcp"
        ));
        assert!(!same_url(
            "https://bowerbird.example.com/",
            "https://bowerbird.example.com/mcp"
        ));
    }
}

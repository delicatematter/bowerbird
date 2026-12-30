//! The HTTP side: the layers that resolve a Caller, and the routes people and agents sign in
//! with.

use std::collections::BTreeSet;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::handler::Handler;
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::{Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, get, post};
use axum::{Json, Router};
use bowerbird_core::{Caller, ErrorKind, OperationError, TokenScope};
use bowerbird_http::rest::{self, ApiError};
use bowerbird_secrets::Plaintext;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::auth::{Auth, AuthError, OidcButton};
use crate::mcp_login::{self, Agent, Grantor, McpLogin, TokenError};
use crate::oidc::{self, Pending};
use crate::operations;
use crate::password::Password;
use crate::proxy::Proxy;
use crate::user::{Email, User};
use crate::value::TokenValue;

/// Every route here, which the UI must leave to the server.
/// Keep in step with `bowerbird_ui::SERVER_PREFIXES`.
pub const AUTH_PATH: &str = "/auth";
const SESSION_PATH: &str = "/auth/session";
/// The one write anyone may make, and only while no user exists.
pub const SETUP_PATH: &str = "/auth/setup";
const SIGN_IN_PATH: &str = "/auth/sign-in";
const SIGN_OUT_PATH: &str = "/auth/sign-out";

/// Every route outside [`authenticate`]. Only [`SETUP_PATH`] adds anything but a Session or
/// a Token; a test in `bowerbird::serve` holds this list fixed.
pub const ANONYMOUS_PATHS: &[&str] = &[
    SESSION_PATH,
    SETUP_PATH,
    SIGN_IN_PATH,
    SIGN_OUT_PATH,
    oidc::START_PATH,
    oidc::CALLBACK_PATH,
    mcp_login::PROTECTED_RESOURCE_PATH,
    mcp_login::AUTHORIZATION_SERVER_PATH,
    mcp_login::AUTHORIZE_PATH,
    mcp_login::CONSENT_PATH,
    mcp_login::TOKEN_PATH,
];

/// Signing in, out, setting up, and MCP login. Mount outside [`authenticate`], or nobody
/// could reach them.
pub fn router(auth: Auth) -> Router {
    Router::new()
        .route(SESSION_PATH, get(session))
        .route(
            SETUP_PATH,
            json_post(setup, r#"{"email", "password", "display_name"?}"#),
        )
        .route(SIGN_IN_PATH, json_post(sign_in, SIGN_IN_BODY))
        .route(SIGN_OUT_PATH, post(sign_out))
        .route(oidc::START_PATH, get(oidc_start))
        .route(
            oidc::CALLBACK_PATH,
            json_post(oidc_finish, r#"{"code", "state", "pending"}"#),
        )
        .route(mcp_login::PROTECTED_RESOURCE_PATH, get(protected_resource))
        .route(
            mcp_login::AUTHORIZATION_SERVER_PATH,
            get(authorization_server),
        )
        .route(
            mcp_login::AUTHORIZE_PATH,
            json_post(authorize, r#"{"request"}"#),
        )
        .route(
            mcp_login::CONSENT_PATH,
            json_post(consent, r#"{"request", "allow", "scopes"?}"#),
        )
        .route(mcp_login::TOKEN_PATH, post(token))
        // Anyone may post here, and each sign-in waits its turn to hash holding its body.
        .layer(DefaultBodyLimit::max(ANONYMOUS_BODY_BYTES))
        .with_state(auth)
}

const SIGN_IN_BODY: &str = r#"{"email", "password"}"#;

/// A route that takes a JSON body: another method answers 405 and another body 415, each
/// naming what the route takes. Requiring `application/json` forces a CORS preflight, so no
/// page a LAN user visits can set up a fresh instance with a text/plain post.
fn json_post<H, T>(handler: H, takes: &'static str) -> MethodRouter<Auth>
where
    H: Handler<T, Auth>,
    T: 'static,
{
    post(handler).layer(middleware::from_fn(
        move |request: Request, next: Next| async move {
            let path = request.uri().path().to_owned();
            let hint =
                || format!("send POST {path} with Content-Type: application/json and {takes}");
            if request.method() != Method::POST {
                let mut refused = refused(
                    StatusCode::METHOD_NOT_ALLOWED,
                    format!("{path} takes POST only"),
                    hint(),
                );
                refused
                    .headers_mut()
                    .insert(header::ALLOW, HeaderValue::from_static("POST"));
                return refused;
            }
            let json = request
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.split(';').next())
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"));
            if !json {
                return refused(
                    StatusCode::UNSUPPORTED_MEDIA_TYPE,
                    format!("{path} takes a JSON body only"),
                    hint(),
                );
            }
            next.run(request).await
        },
    ))
}

/// The error envelope under a status no [`ErrorKind`] maps to.
fn refused(status: StatusCode, message: String, hint: String) -> Response {
    let error = OperationError::new(ErrorKind::InvalidInput, message).with_hint(hint);
    let mut response = ApiError(error).into_response();
    *response.status_mut() = status;
    response
}

/// The answer to a UI page called with any method but GET: what an agent calls instead.
/// Lives here, not in the UI crate, because the hint names the auth routes.
pub fn page_takes_get(path: &str) -> Response {
    let mut response = refused(
        StatusCode::METHOD_NOT_ALLOWED,
        format!("{path} is a page and takes GET only"),
        format!(
            "set up with POST {SETUP_PATH}, sign in with POST {SIGN_IN_PATH}, then call POST \
            {}/<name> with the session",
            bowerbird_http::rest::OPERATIONS_PATH
        ),
    );
    response
        .headers_mut()
        .insert(header::ALLOW, HeaderValue::from_static("GET, HEAD"));
    response
}

/// Every form here is an email, a password or an OAuth request of a few hundred bytes.
const ANONYMOUS_BODY_BYTES: usize = 16 * 1024;

/// Puts the [`Caller`] in the request extensions: a bearer Session or Token signs in, and
/// without one the proxy `auth.provider` names. With neither, or with one that fails, the request
/// is refused.
pub async fn authenticate(State(auth): State<Auth>, mut request: Request, next: Next) -> Response {
    let caller = match signed_in_caller(&auth, request.method(), request.headers()).await {
        Ok(caller) => caller,
        Err(refused) => return refused,
    };
    request.extensions_mut().insert(caller);
    next.run(request).await
}

/// [`authenticate`] for `/metrics`: a Token needs the scope `metrics`.
pub async fn authenticate_metrics(
    State(auth): State<Auth>,
    request: Request,
    next: Next,
) -> Response {
    let allowed = match signed_in_caller(&auth, request.method(), request.headers()).await {
        Ok(caller) => rest::needs(&caller, TokenScope::Metrics),
        Err(refused) => return refused,
    };
    match allowed {
        Ok(()) => next.run(request).await,
        Err(refused) => refused.into_response(),
    }
}

async fn signed_in_caller(
    auth: &Auth,
    method: &Method,
    headers: &HeaderMap,
) -> Result<Caller, Response> {
    let refused = |message, hint: String| Err(refuse(message, &hint, "Bearer".into()));
    match auth.caller(headers).await {
        Ok(Some(caller)) => same_site(auth, method, headers)
            .map(|()| caller)
            .map_err(|error| ApiError(error).into_response()),
        Ok(None) if bearer(headers).is_some() => refused(
            "the credential is unknown, revoked or expired",
            sign_in_hint(),
        ),
        Ok(None) => match auth.setup_needed().await {
            Ok(true) => refused("set up first", setup_hint()),
            Ok(false) => refused("sign in first", sign_in_hint()),
            Err(error) => Err(failure(error.into())),
        },
        Err(error) => Err(fail(error).into_response()),
    }
}

/// The proxy signs in every request a browser sends it, one another site made too, so a write
/// must come from Bowerbird's own page. A bearer is only ever sent by that page.
fn same_site(auth: &Auth, method: &Method, headers: &HeaderMap) -> Result<(), OperationError> {
    if bearer(headers).is_some() || method.is_safe() || from_own_page(auth, headers) {
        return Ok(());
    }
    tracing::warn!("a write through the proxy that Bowerbird's own page did not send is refused");
    Err(OperationError::new(
        ErrorKind::Forbidden,
        "this write did not come from Bowerbird's own page",
    )
    .with_hint("set server.public_url to the address people open Bowerbird at"))
}

/// By `Sec-Fetch-Site`, or without one by `Origin`: a browser sends the first only over HTTPS or
/// to its own machine. A request with neither is not.
fn from_own_page(auth: &Auth, headers: &HeaderMap) -> bool {
    let text = |name: &str| headers.get(name).map(|value| value.to_str().unwrap_or(""));
    if let Some(site) = text("sec-fetch-site") {
        return site == "same-origin";
    }
    let Some(origin) = text("origin") else {
        return false;
    };
    let host = origin.split_once("://").map(|(_, host)| host);
    // A proxy may put another name in `Host`.
    (host.is_some() && host == text("host")) || auth.served_at(origin)
}

/// [`authenticate`] for the MCP endpoint, which takes a Token only: a Session was not issued
/// for it. A refusal points the client at MCP login.
pub async fn authenticate_agent(
    State(auth): State<Auth>,
    mut request: Request,
    next: Next,
) -> Response {
    let given = bearer(request.headers());
    let caller = match &given {
        Some(value) => match auth.token(value).await {
            Ok(caller) => caller,
            Err(error) => return failure(error.into()),
        },
        None => None,
    };
    let Some(caller) = caller else {
        let challenge = match auth.mcp_login() {
            Some(login) => {
                let error = if given.is_some() {
                    r#"error="invalid_token", "#
                } else {
                    ""
                };
                format!(
                    r#"Bearer {error}resource_metadata="{}", scope="{}""#,
                    login.resource_metadata_url(),
                    scope_list(&mcp_login::ASKED_SCOPES),
                )
            }
            None => "Bearer".into(),
        };
        let rest = format!(
            "POST {}/<name> takes a session from POST {SIGN_IN_PATH} instead",
            bowerbird_http::rest::OPERATIONS_PATH
        );
        let hint = match (auth.setup_needed().await, auth.mcp_login()) {
            (Ok(true), _) => setup_hint(),
            (_, Some(_)) => format!(
                "get a token through MCP login: OAuth from WWW-Authenticate's \
                resource_metadata, which a signed-in person allows in a browser. {rest}"
            ),
            (_, None) => format!("MCP login is off without server.public_url. {rest}"),
        };
        return refuse("MCP needs a token", &hint, challenge);
    };
    request.extensions_mut().insert(caller);
    next.run(request).await
}

/// As OAuth writes scopes.
fn scope_list<'a>(scopes: impl IntoIterator<Item = &'a TokenScope>) -> String {
    let scopes: Vec<_> = scopes.into_iter().map(|scope| scope.as_str()).collect();
    scopes.join(" ")
}

fn bearer(headers: &HeaderMap) -> Option<TokenValue> {
    bowerbird_http::rest::bearer_token(headers).map(TokenValue::new)
}

fn sign_in_hint() -> String {
    format!(
        "send Authorization: Bearer with a session, which POST {SIGN_IN_PATH} with \
        Content-Type: application/json and {SIGN_IN_BODY} answers, or a token from MCP login"
    )
}

fn setup_hint() -> String {
    format!(
        "create the first user with POST {SETUP_PATH}, Content-Type: application/json and \
        {SIGN_IN_BODY}; it answers a session to send as Authorization: Bearer"
    )
}

fn refuse(message: &str, hint: &str, challenge: String) -> Response {
    let error = OperationError::new(ErrorKind::Unauthenticated, message).with_hint(hint);
    let mut response = ApiError(error).into_response();
    if let Ok(challenge) = HeaderValue::from_str(&challenge) {
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, challenge);
    }
    response
}

// Not an operation call, so the registry does not log it: do it here.
fn failure(error: OperationError) -> Response {
    tracing::error!(%error, "authenticating a request failed");
    ApiError(error).into_response()
}

/// What the UI needs before it can show anything.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SessionState {
    /// No user exists: only setup, or the provider's first sign-in, works.
    setup: bool,
    /// The OIDC provider's name, when OIDC sign-in is on.
    oidc: Option<String>,
    /// The OIDC button on the setup and sign-in pages: absent until setup is finished, while a
    /// password signs in.
    oidc_button: OidcButton,
    /// A password signs in, and may be set (`auth.password.enabled`).
    password_sign_in: bool,
    /// Who the bearer session, or without a bearer the proxy, signs in as.
    user: Option<User>,
    /// How they signed in. Only someone the provider signed in turns password sign-in off, and
    /// only a session made with a password leaves the provider.
    signed_in_by: Option<SignInMethod>,
    /// The proxy `auth.provider` names, which signs people in without this page.
    proxy: Option<&'static str>,
    /// Where that proxy serves Bowerbird, when the settings say so.
    proxy_address: Option<String>,
    /// Why the proxy's sign-in does not sign in here.
    proxy_refused: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SignInMethod {
    Password,
    Oidc,
    Proxy,
}

async fn session(State(auth): State<Auth>, headers: HeaderMap) -> Response {
    match session_state(&auth, &headers).await {
        Ok(state) => ([(header::CACHE_CONTROL, "no-store")], Json(state)).into_response(),
        Err(error) => failure(error.into()),
    }
}

async fn session_state(auth: &Auth, headers: &HeaderMap) -> Result<SessionState, AuthError> {
    let (caller, proxy_refused) = match auth.caller(headers).await {
        Ok(caller) => (caller, None),
        Err(
            error @ (AuthError::Refused(_)
            | AuthError::NotAllowed(_)
            | AuthError::Proxy { .. }
            | AuthError::ProxyKeys(_)),
        ) => {
            let ApiError(refused) = fail(error);
            (None, Some(refused.message))
        }
        Err(error) => return Err(error),
    };
    let signed_in = caller.and_then(|caller| match caller {
        Caller::User(id) => Some((id, SignInMethod::Password)),
        Caller::OidcUser(id) => Some((id, SignInMethod::Oidc)),
        Caller::ProxyUser(id) => Some((id, SignInMethod::Proxy)),
        Caller::Token { .. } => None,
    });
    let (user, signed_in_by) = match signed_in {
        Some((id, method)) => (Some(auth.user(id).await?), Some(method)),
        None => (None, None),
    };
    Ok(SessionState {
        setup: auth.setup_needed().await?,
        oidc: auth.oidc().map(|oidc| oidc.provider_name().to_owned()),
        oidc_button: auth.oidc_button().await?,
        password_sign_in: auth.password_sign_in(),
        user,
        signed_in_by,
        proxy: auth.proxy().map(|proxy| proxy.name),
        proxy_address: auth.proxy_address(),
        proxy_refused,
    })
}

/// Parsed here rather than by axum's `Json`, so a bad body gets the error envelope. The
/// content type is [`json_post`]'s check.
fn body<T: DeserializeOwned>(body: &Bytes) -> Result<T, ApiError> {
    serde_json::from_slice(body)
        .map_err(|error| OperationError::new(ErrorKind::InvalidInput, error.to_string()).into())
}

/// The UI keeps `session` in local storage and sends it as `Authorization: Bearer`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SignedIn {
    #[serde(serialize_with = "TokenValue::serialize_exposed")]
    #[schemars(with = "String")]
    session: TokenValue,
}

fn signed_in(value: TokenValue) -> Response {
    let body = SignedIn { session: value };
    ([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetupInput {
    email: Email,
    #[serde(default)]
    display_name: Option<String>,
    password: Password,
}

async fn setup(State(auth): State<Auth>, bytes: Bytes) -> Result<Response, ApiError> {
    let input: SetupInput = body(&bytes)?;
    let display_name = input
        .display_name
        .map(|name| operations::display_name(&name))
        .transpose()?;
    operations::new_password(&input.password)?;
    match auth.setup(input.email, display_name, input.password).await {
        Ok(Some(value)) => Ok(signed_in(value)),
        Ok(None) => Err(OperationError::new(ErrorKind::Conflict, "already set up")
            .with_hint("sign in instead")
            .into()),
        Err(error) => Err(fail(error)),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignInInput {
    email: Email,
    password: Password,
}

async fn sign_in(State(auth): State<Auth>, bytes: Bytes) -> Result<Response, ApiError> {
    let input: SignInInput = body(&bytes)?;
    match auth.sign_in(input.email, input.password).await {
        Ok(Some(value)) => Ok(signed_in(value)),
        Ok(None) => {
            // No email: people type their password into it.
            tracing::warn!("sign-in refused");
            Err(OperationError::new(ErrorKind::Unauthenticated, "wrong email or password").into())
        }
        Err(error @ AuthError::TooMany(seconds)) => {
            tracing::warn!("sign-in refused: too many attempts");
            let mut response = ApiError(error.into()).into_response();
            *response.status_mut() = StatusCode::TOO_MANY_REQUESTS;
            (response.headers_mut()).insert(header::RETRY_AFTER, HeaderValue::from(seconds));
            Ok(response)
        }
        Err(error) => Err(fail(error)),
    }
}

fn fail(error: AuthError) -> ApiError {
    match &error {
        AuthError::Refused(_) | AuthError::Proxy { .. } => {
            tracing::warn!(%error, "sign-in refused");
        }
        AuthError::NotAllowed(_) => tracing::warn!("sign-in refused: neither list has the email"),
        _ => tracing::error!(%error, "sign-in failed"),
    }
    ApiError(error.into())
}

/// Where the browser goes next: the proxy's own sign-out, for someone who came through it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SignedOut {
    next: Option<&'static str>,
}

async fn sign_out(State(auth): State<Auth>, headers: HeaderMap) -> Response {
    if let Some(value) = bearer(&headers)
        && let Err(error) = auth.end_session(&value).await
    {
        return failure(error.into());
    }
    let proxy = auth.proxy().filter(|proxy| proxy.sent(&headers));
    if proxy.is_some()
        && let Err(error) = same_site(&auth, &Method::POST, &headers)
    {
        return ApiError(error).into_response();
    }
    let body = SignedOut {
        next: proxy.map(Proxy::sign_out),
    };
    let mut response = Json(body).into_response();
    if let Some(proxy) = proxy {
        proxy.end_cookies(response.headers_mut());
    }
    response
}

/// Where to send the browser, and what its page keeps until the provider sends it back.
#[derive(Serialize, JsonSchema)]
pub struct OidcStarted {
    url: String,
    pending: String,
}

async fn oidc_start(State(auth): State<Auth>) -> Result<Response, ApiError> {
    let Some(oidc) = auth.oidc() else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let started = oidc.start().await.map_err(oidc_failed)?;
    let body = OidcStarted {
        url: started.url.into(),
        pending: started.pending.encode(),
    };
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OidcFinish {
    code: Plaintext,
    state: String,
    pending: String,
}

async fn oidc_finish(State(auth): State<Auth>, bytes: Bytes) -> Result<Response, ApiError> {
    let Some(oidc) = auth.oidc() else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let input: OidcFinish = body(&bytes)?;
    let pending = Pending::decode(&input.pending).filter(|pending| pending.state() == input.state);
    let Some(pending) = pending else {
        return Err(OperationError::new(
            ErrorKind::Unauthenticated,
            "sign-in expired or came from elsewhere",
        )
        .with_hint("try again")
        .into());
    };
    let vouched = oidc
        .finish(&pending, &input.code, auth.now())
        .await
        .map_err(oidc_failed)?;
    let user_id = auth
        .provider_user(vouched, Caller::OidcUser)
        .await
        .map_err(oidc_failed)?;
    tracing::info!(user = %user_id, "signed in through OIDC");
    Ok(signed_in(
        auth.start_session(user_id, true).await.map_err(fail)?,
    ))
}

/// A refusal is shown as it is; anything else only in the log.
fn oidc_failed(error: AuthError) -> ApiError {
    match &error {
        AuthError::Refused(message) => tracing::warn!(message, "OIDC sign-in refused"),
        AuthError::NotAllowed(_) => {
            tracing::warn!("OIDC sign-in refused: neither list has the email")
        }
        _ => {
            tracing::error!(%error, "OIDC sign-in failed");
            return OperationError::new(ErrorKind::Unavailable, "OIDC sign-in failed")
                .with_hint("the server log says why")
                .into();
        }
    }
    ApiError(error.into())
}

fn metadata(auth: &Auth, document: impl Fn(&McpLogin) -> serde_json::Value) -> Response {
    match auth.mcp_login() {
        Some(login) => Json(document(login)).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn protected_resource(State(auth): State<Auth>) -> Response {
    metadata(&auth, McpLogin::protected_resource)
}

async fn authorization_server(State(auth): State<Auth>) -> Response {
    metadata(&auth, McpLogin::authorization_server)
}

/// The authorization request's query string, as the UI's `/authorize` page got it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthorizeInput {
    request: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConsentInput {
    request: String,
    allow: bool,
    /// What the Token may do: at least one when allowed.
    #[serde(default)]
    scopes: BTreeSet<TokenScope>,
}

#[derive(Serialize, JsonSchema)]
pub struct Consented {
    /// Where the browser goes next: back to the agent.
    redirect: String,
}

/// MCP login and the person consenting. A Token cannot consent: an agent must not grant itself
/// another.
async fn consenting<'a>(
    auth: &'a Auth,
    headers: &HeaderMap,
) -> Result<(&'a McpLogin, Grantor), ApiError> {
    let login = auth.mcp_login().ok_or_else(|| {
        OperationError::new(ErrorKind::NotFound, "MCP login is off")
            .with_hint("set server.public_url")
    })?;
    let by = match bearer(headers) {
        Some(value) => (auth.session(&value).await.map_err(fail)?).map(Grantor::Session),
        None => match auth.proxy_user(headers).await.map_err(fail)? {
            Some(user) => {
                same_site(auth, &Method::POST, headers)?;
                Some(Grantor::ProxyUser(user))
            }
            None => None,
        },
    };
    let by = by.ok_or_else(|| OperationError::new(ErrorKind::Unauthenticated, "sign in first"))?;
    Ok((login, by))
}

fn login_refused(error: AuthError) -> ApiError {
    if let AuthError::Refused(message) = &error {
        tracing::warn!(message, "MCP login refused");
        return OperationError::new(ErrorKind::InvalidInput, message.clone()).into();
    }
    fail(error)
}

async fn authorize(
    State(auth): State<Auth>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Json<Agent>, ApiError> {
    let input: AuthorizeInput = body(&bytes)?;
    let (login, _) = consenting(&auth, &headers).await?;
    Ok(Json(
        login.agent(&input.request).await.map_err(login_refused)?,
    ))
}

async fn consent(
    State(auth): State<Auth>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Json<Consented>, ApiError> {
    let input: ConsentInput = body(&bytes)?;
    if input.allow {
        operations::some_scope(&input.scopes)?;
    }
    let allowed = input.allow.then_some(input.scopes);
    let (login, by) = consenting(&auth, &headers).await?;
    let redirect = login
        .consent(&input.request, by, allowed, auth.now())
        .await
        .map_err(login_refused)?;
    Ok(Json(Consented { redirect }))
}

/// RFC 6749 5.1, without a refresh token: when a Token ends, the agent logs in again.
#[derive(Serialize)]
struct Issued {
    #[serde(serialize_with = "TokenValue::serialize_exposed")]
    access_token: TokenValue,
    token_type: &'static str,
    expires_in: i64,
    /// What the person picked, which may not be what was asked for.
    scope: String,
}

async fn token(State(auth): State<Auth>, bytes: Bytes) -> Response {
    let no_store = || [(header::CACHE_CONTROL, "no-store")];
    let Some(login) = auth.mcp_login() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let refused = |error: TokenError| {
        tracing::warn!(
            error = error.error,
            description = error.error_description,
            "MCP login token request refused"
        );
        (StatusCode::BAD_REQUEST, no_store(), Json(error)).into_response()
    };
    let grant = match login.exchange(&bytes, auth.now()) {
        Ok(grant) => grant,
        Err(error) => return refused(error),
    };
    let name = grant.name.clone();
    let scope = scope_list(&grant.scopes);
    match auth.start_token(grant.by, grant.name, grant.scopes).await {
        Ok(Some((value, expires_in))) => {
            tracing::info!(name, "MCP login issued a token");
            let issued = Issued {
                access_token: value,
                token_type: "Bearer",
                expires_in,
                scope,
            };
            (no_store(), Json(issued)).into_response()
        }
        Ok(None) => refused(TokenError::new(
            "invalid_grant",
            "the sign-in that allowed this code has ended",
        )),
        Err(error) => failure(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicI64, Ordering};
    use std::sync::{Arc, Mutex};

    use aws_lc_rs::rand::SystemRandom;
    use aws_lc_rs::rsa::{KeyPair as RsaKey, KeySize};
    use aws_lc_rs::signature::{KeyPair as _, RSA_PKCS1_SHA256};
    use axum::body::Body;
    use axum::extract::Extension;
    use axum::middleware;
    use bowerbird_core::EventBus;
    use bowerbird_core::Registry;
    use bowerbird_core::date::{self, now_seconds};
    use bowerbird_core::id::{SessionId, UserId};
    use bowerbird_core::store::{Store, event_log};
    use serde_json::{Value, json};
    use sha2::{Digest as _, Sha256};
    use tower::ServiceExt as _;

    use super::*;
    use bowerbird_secrets::{SecretName, Secrets};

    use crate::auth_settings::{AuthSettings, OidcSettings, PasswordSettings, SignInProvider};
    use crate::credential::Claims;
    use crate::proxy::testing::{Served, TestKey, keys_address, modulus_and_exponent};
    use crate::session::{SigningKey, session_key};
    use crate::value::{base64url, from_base64url};
    use bowerbird_settings::SavedSettings;

    async fn whoami(Extension(caller): Extension<Caller>) -> String {
        format!("{caller:?}")
    }

    fn store(dir: &tempfile::TempDir) -> Store {
        Store::open(dir.path().join("test.db"), &[crate::TABLES]).unwrap()
    }

    /// The Secrets in `dir`: a restart opens the same folders and key.
    fn secrets(dir: &tempfile::TempDir) -> Secrets {
        let key = dir.path().join("key");
        let folder = dir.path().join("secrets");
        std::fs::create_dir_all(&key).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        Secrets::open(&key, &folder).unwrap()
    }

    const OIDC_PUBLIC_URL: &str = "http://127.0.0.1:7979";

    async fn started(settings: AuthSettings, dir: &tempfile::TempDir) -> Auth {
        let (_settings, _saved, live) = bowerbird_settings::testing::started(&settings);
        // OIDC does not start without one.
        let public_url = settings.oidc.as_ref().map(|_| OIDC_PUBLIC_URL);
        Auth::new(
            live,
            public_url,
            store(dir),
            EventBus::default(),
            secrets(dir),
            Arc::new(|_| Ok(false)),
        )
        .unwrap()
    }

    /// The sign-in routes beside one protected route, as `serve` mounts them.
    fn app(auth: &Auth) -> Router {
        Router::new()
            .route("/api/x", get(whoami))
            .layer(middleware::from_fn_with_state(auth.clone(), authenticate))
            .merge(router(auth.clone()))
    }

    struct Reply {
        status: StatusCode,
        body: String,
    }

    impl Reply {
        fn json(&self) -> Value {
            serde_json::from_str(&self.body).unwrap()
        }

        fn session(&self) -> String {
            assert_eq!(self.status, StatusCode::OK, "{}", self.body);
            self.json()["session"].as_str().unwrap().to_owned()
        }
    }

    async fn send(
        app: &Router,
        method: &str,
        path: &str,
        bearer: Option<&str>,
        body: Option<Value>,
    ) -> Reply {
        let mut request = Request::builder().method(method).uri(path);
        if body.is_some() {
            request = request.header(header::CONTENT_TYPE, "application/json");
        }
        if let Some(bearer) = bearer {
            request = request.header(header::AUTHORIZATION, format!("Bearer {bearer}"));
        }
        let body = body.map_or(Body::empty(), |body| Body::from(body.to_string()));
        let response = app
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        assert!(
            response.headers().get(header::SET_COOKIE).is_none(),
            "{method} {path} set a cookie"
        );
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        Reply {
            status,
            body: String::from_utf8(body.to_vec()).unwrap(),
        }
    }

    const ADA: &str = "ada@example.com";

    async fn sign_in(app: &Router) -> String {
        let input = json!({"email": ADA, "password": "correct horse"});
        send(app, "POST", SIGN_IN_PATH, None, Some(input))
            .await
            .session()
    }

    /// Ada set up, on a store in `dir`.
    async fn ada(dir: &tempfile::TempDir) -> (Auth, Router, String) {
        let auth = started(AuthSettings::default(), dir).await;
        let app = app(&auth);
        let input = json!({"email": ADA, "password": "correct horse"});
        let session = send(&app, "POST", SETUP_PATH, None, Some(input))
            .await
            .session();
        (auth, app, session)
    }

    async fn status(app: &Router, session: &str) -> StatusCode {
        send(app, "GET", "/api/x", Some(session), None).await.status
    }

    #[tokio::test]
    async fn an_oversized_sign_in_is_refused_unread() {
        let dir = tempfile::tempdir().unwrap();
        let (_, app, _) = ada(&dir).await;
        let huge = json!({"email": ADA, "password": "x".repeat(ANONYMOUS_BODY_BYTES)});
        let refused = send(&app, "POST", SIGN_IN_PATH, None, Some(huge)).await;
        assert_eq!(refused.status, StatusCode::PAYLOAD_TOO_LARGE);
        sign_in(&app).await;
    }

    #[tokio::test]
    async fn setup_first_then_sign_in() {
        let dir = tempfile::tempdir().unwrap();
        let auth = started(AuthSettings::default(), &dir).await;
        let app = app(&auth);

        let state = send(&app, "GET", SESSION_PATH, None, None).await.json();
        assert_eq!(state["setup"], json!(true));
        assert_eq!(state["user"], Value::Null);
        let refused = send(&app, "GET", "/api/x", None, None).await;
        assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
        assert!(refused.body.contains("set up first"), "{}", refused.body);
        let forged = send(&app, "GET", "/api/x", Some("forged"), None).await;
        assert_eq!(forged.status, StatusCode::UNAUTHORIZED);

        let empty = json!({"email": ADA, "password": ""});
        let empty = send(&app, "POST", SETUP_PATH, None, Some(empty)).await;
        assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
        let input =
            json!({"email": "Ada@Example.com", "display_name": "Ada", "password": "correct horse"});
        let plain = app
            .clone()
            .oneshot(
                Request::post(SETUP_PATH)
                    .header(header::CONTENT_TYPE, "text/plain")
                    .body(Body::from(input.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            plain.status(),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "a cross-site simple request cannot set up"
        );
        let session = send(&app, "POST", SETUP_PATH, None, Some(input.clone()))
            .await
            .session();
        let again = send(&app, "POST", SETUP_PATH, None, Some(input)).await;
        assert_eq!(again.status, StatusCode::CONFLICT, "setup runs once");

        let state = send(&app, "GET", SESSION_PATH, Some(&session), None)
            .await
            .json();
        assert_eq!(state["setup"], json!(false));
        assert_eq!(state["user"]["email"], json!(ADA));
        assert_eq!(state["user"]["display_name"], json!("Ada"));
        let refused = send(&app, "GET", "/api/x", None, None).await;
        assert!(refused.body.contains("sign in first"), "{}", refused.body);
        let ok = send(&app, "GET", "/api/x", Some(&session), None).await;
        assert_eq!(ok.status, StatusCode::OK);
        assert!(ok.body.starts_with("User("), "{}", ok.body);

        let wrong = json!({"email": ADA, "password": "wrong horse"});
        let wrong = send(&app, "POST", SIGN_IN_PATH, None, Some(wrong)).await;
        assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
        let second = sign_in(&app).await;
        assert_eq!(status(&app, &second).await, StatusCode::OK);
    }

    /// An agent finds setup and sign-in from the answers alone.
    #[tokio::test]
    async fn refusals_name_the_call_that_sets_up_or_signs_in() {
        let dir = tempfile::tempdir().unwrap();
        let auth = started(AuthSettings::default(), &dir).await;
        let app = app(&auth);
        let hint = |reply: &Reply| reply.json()["error"]["hint"].as_str().unwrap().to_owned();

        let refused = send(&app, "GET", "/api/x", None, None).await;
        assert!(
            hint(&refused).contains("POST /auth/setup"),
            "{}",
            refused.body
        );
        let get = send(&app, "GET", SETUP_PATH, None, None).await;
        assert_eq!(get.status, StatusCode::METHOD_NOT_ALLOWED, "{}", get.body);
        assert!(hint(&get).contains("/auth/setup"), "{}", get.body);
        let form = app
            .clone()
            .oneshot(
                Request::post(SIGN_IN_PATH)
                    .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .body(Body::from("email=ada%40example.com&password=x"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(form.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
        let body = axum::body::to_bytes(form.into_body(), usize::MAX)
            .await
            .unwrap();
        let body = String::from_utf8_lossy(&body);
        assert!(body.contains("application/json"), "{body}");

        let input = json!({"email": ADA, "password": "correct horse"});
        send(&app, "POST", SETUP_PATH, None, Some(input))
            .await
            .session();
        let refused = send(&app, "GET", "/api/x", None, None).await;
        assert!(
            hint(&refused).contains("POST /auth/sign-in"),
            "{}",
            refused.body
        );
    }

    #[tokio::test]
    async fn sign_out_ends_that_session_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (_, app, first) = ada(&dir).await;
        let second = sign_in(&app).await;
        let out = send(&app, "POST", SIGN_OUT_PATH, Some(&second), None).await;
        assert_eq!(out.json(), json!({"next": null}));
        assert_eq!(status(&app, &second).await, StatusCode::UNAUTHORIZED);
        assert_eq!(
            status(&app, &first).await,
            StatusCode::OK,
            "the other stays"
        );
        let state = send(&app, "GET", SESSION_PATH, Some(&second), None)
            .await
            .json();
        assert_eq!(state["user"], Value::Null);
    }

    #[tokio::test]
    async fn a_restart_keeps_sessions_and_another_key_refuses_them() {
        let dir = tempfile::tempdir().unwrap();
        let (auth, _, session) = ada(&dir).await;
        drop(auth);
        let restarted = started(AuthSettings::default(), &dir).await;
        assert_eq!(status(&app(&restarted), &session).await, StatusCode::OK);

        let other = Plaintext::new(base64url(&[7; 32]));
        secrets(&dir).set(session_key(), other).await.unwrap();
        let rekeyed = started(AuthSettings::default(), &dir).await;
        assert_eq!(
            status(&app(&rekeyed), &session).await,
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn a_key_of_the_wrong_size_stops_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let secrets = secrets(&dir);
        let short = Plaintext::new(base64url(b"short"));
        secrets.set(session_key(), short).await.unwrap();
        let (_settings, _saved, live) =
            bowerbird_settings::testing::started(&AuthSettings::default());
        let error = Auth::new(
            live,
            None,
            store(&dir),
            EventBus::default(),
            secrets,
            Arc::new(|_| Ok(false)),
        )
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("auth.session_signing_key"),
            "names it: {error}"
        );
    }

    #[tokio::test]
    async fn forged_expired_and_revoked_sessions_get_the_same_answer() {
        let dir = tempfile::tempdir().unwrap();
        let (auth, app, session) = ada(&dir).await;
        let key = SigningKey::load_or_create(&secrets(&dir)).unwrap();
        let user_id = match auth
            .verify(&TokenValue::new(session.clone()))
            .await
            .unwrap()
        {
            Some(Caller::User(user_id)) => user_id,
            other => panic!("{other:?}"),
        };
        let mint = |claims: &Claims| key.mint(claims).unwrap().expose().to_owned();
        let later = now_seconds() + 86_400;
        let expired = mint(&Claims::Ui {
            sub: user_id.clone(),
            jti: SessionId::generate(),
            exp: now_seconds() - 1,
            by_oidc: false,
        });
        let parts: Vec<&str> = session.split('.').collect();
        let signed: serde_json::Value =
            serde_json::from_slice(&from_base64url(parts[1]).unwrap()).unwrap();
        let other_user = mint(&Claims::Ui {
            sub: UserId::generate(),
            jti: signed["jti"].as_str().unwrap().parse().unwrap(),
            exp: later,
            by_oidc: false,
        });
        let never_recorded = mint(&Claims::Ui {
            sub: user_id.clone(),
            jti: SessionId::generate(),
            exp: later,
            by_oidc: false,
        });
        let mut as_mcp = signed.clone();
        as_mcp["aud"] = "mcp".into();
        let as_token = key.mint(&as_mcp).unwrap().expose().to_owned();
        let other_payload = other_user.split('.').nth(1).unwrap();
        let tampered_payload = format!("{}.{other_payload}.{}", parts[0], parts[2]);
        let flipped = if parts[2].starts_with('A') { "B" } else { "A" };
        let tampered_signature = format!("{}.{}.{flipped}{}", parts[0], parts[1], &parts[2][1..]);
        let header = |json: &str| base64url(json.as_bytes());
        let none = format!("{}.{}.", header(r#"{"alg":"none","typ":"JWT"}"#), parts[1]);
        let hs512 = format!(
            "{}.{}.{}",
            header(r#"{"alg":"HS512","typ":"JWT"}"#),
            parts[1],
            parts[2]
        );
        let revoked = sign_in(&app).await;
        send(&app, "POST", SIGN_OUT_PATH, Some(&revoked), None).await;

        let answer = |reply: Reply| (reply.status, reply.body);
        let refused = answer(send(&app, "GET", "/api/x", Some("x.y.z"), None).await);
        assert_eq!(refused.0, StatusCode::UNAUTHORIZED);
        for (what, jwt) in [
            ("expired", expired),
            ("revoked", revoked),
            ("tampered payload", tampered_payload),
            ("tampered signature", tampered_signature),
            ("alg none", none),
            ("another alg", hs512),
            ("a user that does not exist", other_user),
            ("a session id never recorded", never_recorded),
            ("a session's id as a token", as_token),
        ] {
            let reply = answer(send(&app, "GET", "/api/x", Some(&jwt), None).await);
            assert_eq!(reply, refused, "{what}");
        }
        assert_eq!(status(&app, &session).await, StatusCode::OK);
    }

    /// A test's OIDC provider: discovery, a token endpoint whose ID token it signs with its
    /// own RSA key, and that key's JWKS. The browser's visit to its authorization endpoint is
    /// skipped by calling the callback directly.
    struct Issuer {
        url: String,
        key: RsaKey,
        /// The nonce of the sign-in under way, echoed into the ID token.
        nonce: Option<String>,
        email: String,
        /// What goes wrong in the next ID token, if anything.
        wrong: Option<&'static str>,
        /// The `Authorization` header of the last token request: the client secret's.
        authorization: Option<String>,
        /// How many times its discovery document was read.
        discoveries: usize,
    }

    impl Issuer {
        fn id_token(&self) -> String {
            let mut claims = json!({
                "iss": self.url,
                "sub": "provider-subject",
                "aud": "bowerbird",
                "exp": now_seconds() + 300,
                "nonce": self.nonce,
                "email": self.email,
                "email_verified": true,
                "name": "Ada Lovelace",
            });
            let mut key = &self.key;
            let other = RsaKey::generate(KeySize::Rsa2048).unwrap();
            match self.wrong {
                Some("audience") => claims["aud"] = json!("someone-else"),
                Some("issuer") => claims["iss"] = json!("https://evil.example.com"),
                Some("nonce") => claims["nonce"] = json!("replayed"),
                Some("signature") => key = &other,
                _ => {}
            }
            let header = base64url(br#"{"alg":"RS256","typ":"JWT","kid":"one"}"#);
            let signed = format!("{header}.{}", base64url(claims.to_string().as_bytes()));
            let mut signature = vec![0; key.public_modulus_len()];
            key.sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                signed.as_bytes(),
                &mut signature,
            )
            .unwrap();
            format!("{signed}.{}", base64url(&signature))
        }

        fn jwks(&self) -> Value {
            let (n, e) = modulus_and_exponent(self.key.public_key().as_ref());
            json!({"keys": [{
                "kty": "RSA", "kid": "one", "use": "sig", "alg": "RS256",
                "n": base64url(n), "e": base64url(e),
            }]})
        }
    }

    async fn issuer(email: &str) -> Arc<Mutex<Issuer>> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let issuer = Arc::new(Mutex::new(Issuer {
            url,
            key: RsaKey::generate(KeySize::Rsa2048).unwrap(),
            nonce: None,
            email: email.to_owned(),
            wrong: None,
            authorization: None,
            discoveries: 0,
        }));
        let discovery = {
            let issuer = Arc::clone(&issuer);
            move || async move {
                let url = {
                    let mut issuer = issuer.lock().unwrap();
                    issuer.discoveries += 1;
                    issuer.url.clone()
                };
                Json(json!({
                    "issuer": url,
                    "authorization_endpoint": format!("{url}/authorize"),
                    "token_endpoint": format!("{url}/token"),
                    "jwks_uri": format!("{url}/jwks"),
                }))
            }
        };
        let token = {
            let issuer = Arc::clone(&issuer);
            move |headers: HeaderMap| async move {
                let mut issuer = issuer.lock().unwrap();
                issuer.authorization = (headers.get(header::AUTHORIZATION))
                    .map(|value| value.to_str().unwrap().to_owned());
                let id_token = issuer.id_token();
                Json(json!({"id_token": id_token, "token_type": "Bearer"}))
            }
        };
        let jwks = {
            let issuer = Arc::clone(&issuer);
            move || async move { Json(issuer.lock().unwrap().jwks()) }
        };
        let routes = Router::new()
            .route("/.well-known/openid-configuration", get(discovery))
            .route("/token", post(token))
            .route("/jwks", get(jwks));
        tokio::spawn(async move { axum::serve(listener, routes).await });
        issuer
    }

    /// The provider's answers are kept while its settings stay the same. A sign-in that fails on
    /// the provider's keys has the next one ask again; a refused code does not.
    #[tokio::test]
    async fn many_oidc_starts_ask_the_provider_once() {
        let issuer = issuer(ADA).await;
        let url = issuer.lock().unwrap().url.clone();
        let dir = tempfile::tempdir().unwrap();
        let app = app(&oidc_auth(&dir, &url).await);
        let asked = || issuer.lock().unwrap().discoveries;
        let start = || send(&app, "GET", oidc::START_PATH, None, None);
        let (one, two) = tokio::join!(start(), start());
        assert_eq!([one.status, two.status], [StatusCode::OK; 2]);
        for _ in 0..20 {
            assert_eq!(start().await.status, StatusCode::OK);
        }
        oidc_sign_in(&app, &issuer).await.session();
        assert_eq!(asked(), 1);

        issuer.lock().unwrap().wrong = Some("signature");
        let refused = oidc_sign_in(&app, &issuer).await;
        assert_ne!(refused.status, StatusCode::OK);
        issuer.lock().unwrap().wrong = None;
        oidc_sign_in(&app, &issuer).await.session();
        assert_eq!(asked(), 2);
    }

    async fn oidc_auth(dir: &tempfile::TempDir, issuer: &str) -> Auth {
        let name = SecretName::try_new("auth.oidc.client_secret").unwrap();
        let value = Plaintext::new("client secret".to_owned());
        secrets(dir).set(name, value).await.unwrap();
        started(oidc_settings(issuer), dir).await
    }

    fn oidc_settings(issuer: &str) -> AuthSettings {
        AuthSettings {
            oidc: Some(OidcSettings {
                issuer: issuer.to_owned(),
                client_id: "bowerbird".into(),
                client_secret: SecretName::try_new("auth.oidc.client_secret").unwrap(),
                provider_name: "Example".into(),
            }),
            provider: SignInProvider::Oidc,
            allowed_domains: vec!["example.com".into()],
            ..AuthSettings::default()
        }
    }

    /// Start, the provider's redirect back, and the page finishing with what it kept.
    async fn oidc_sign_in(app: &Router, issuer: &Mutex<Issuer>) -> Reply {
        let started = send(app, "GET", oidc::START_PATH, None, None).await.json();
        let authorize = url::Url::parse(started["url"].as_str().unwrap()).unwrap();
        let query = |name: &str| {
            authorize
                .query_pairs()
                .find(|(key, _)| key == name)
                .unwrap()
                .1
                .into_owned()
        };
        issuer.lock().unwrap().nonce = Some(query("nonce"));
        let back = url::Url::parse(&query("redirect_uri")).unwrap();
        assert_eq!(back.path(), oidc::SIGN_IN_PAGE);
        let finish = json!({"code": "c", "state": query("state"), "pending": started["pending"]});
        send(app, "POST", oidc::CALLBACK_PATH, None, Some(finish)).await
    }

    #[tokio::test]
    async fn an_oidc_sign_in_adds_its_user_once_and_checks_the_id_token() {
        let issuer = issuer("Ada@Example.com").await;
        let url = issuer.lock().unwrap().url.clone();
        let dir = tempfile::tempdir().unwrap();
        let auth = oidc_auth(&dir, &url).await;
        let app = app(&auth);

        let state = send(&app, "GET", SESSION_PATH, None, None).await.json();
        assert_eq!(state["setup"], json!(true), "no user yet");
        assert_eq!(state["oidc"], json!("Example"));

        let first = oidc_sign_in(&app, &issuer).await.session();
        let state = send(&app, "GET", SESSION_PATH, Some(&first), None)
            .await
            .json();
        assert_eq!(state["user"]["email"], json!(ADA));
        assert_eq!(state["user"]["display_name"], json!("Ada Lovelace"));
        assert_eq!(state["setup"], json!(false));
        let second = oidc_sign_in(&app, &issuer).await.session();
        assert_ne!(first, second, "a session each");
        let again = send(&app, "GET", SESSION_PATH, Some(&second), None)
            .await
            .json();
        assert_eq!(again["user"]["id"], state["user"]["id"], "the same user");

        let elsewhere = json!({"code": "c", "state": "s", "pending": "a.b.c"});
        let elsewhere = send(&app, "POST", oidc::CALLBACK_PATH, None, Some(elsewhere)).await;
        assert_eq!(
            elsewhere.status,
            StatusCode::UNAUTHORIZED,
            "another browser's state"
        );

        for wrong in ["audience", "issuer", "nonce", "signature"] {
            issuer.lock().unwrap().wrong = Some(wrong);
            let refused = oidc_sign_in(&app, &issuer).await;
            assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE, "{wrong}");
            assert!(refused.json()["session"].is_null(), "{wrong}");
        }
        issuer.lock().unwrap().wrong = None;
        issuer.lock().unwrap().email = "eve@example.org".into();
        let refused = oidc_sign_in(&app, &issuer).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "domain not allowed");
    }

    /// With password sign-in off, setup and sign-in by password are refused, naming
    /// the setting, while OIDC sets up and signs in; `/auth/session` says so and which way
    /// the Session was made. On again, the password set up before signs in.
    /// Over the limit even the right password is refused; OIDC, setup and Sessions go on.
    #[tokio::test]
    async fn over_the_limit_no_password_signs_in_and_oidc_does() {
        let issuer = issuer(ADA).await;
        let url = issuer.lock().unwrap().url.clone();
        let dir = tempfile::tempdir().unwrap();
        let settings = AuthSettings {
            password: PasswordSettings {
                tries: "1/m".parse().unwrap(),
                ..PasswordSettings::default()
            },
            ..oidc_settings(&url)
        };
        let (_settings, saved, live) = bowerbird_settings::testing::started(&settings);
        let auth = Auth::new(
            live,
            Some(OIDC_PUBLIC_URL),
            store(&dir),
            EventBus::default(),
            secrets(&dir),
            Arc::new(|_| Ok(false)),
        )
        .unwrap();
        let name = SecretName::try_new("auth.oidc.client_secret").unwrap();
        let value = Plaintext::new("client secret".to_owned());
        secrets(&dir).set(name, value).await.unwrap();
        let app = app(&auth);
        let right = json!({"email": ADA, "password": "correct horse"});
        let session = send(&app, "POST", SETUP_PATH, None, Some(right.clone()))
            .await
            .session();

        let wrong = json!({"email": ADA, "password": "wrong horse"});
        let first = send(&app, "POST", SIGN_IN_PATH, None, Some(wrong)).await;
        assert_eq!(first.status, StatusCode::UNAUTHORIZED, "setup took no turn");
        let refused = send(&app, "POST", SIGN_IN_PATH, None, Some(right)).await;
        assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
        let message = refused.json()["error"]["message"].clone();
        let message = message.as_str().unwrap();
        assert!(
            message.starts_with("too many sign-in attempts, try again in "),
            "{message}"
        );
        assert_eq!(status(&app, &session).await, StatusCode::OK);
        for _ in 0..2 {
            oidc_sign_in(&app, &issuer).await.session();
        }

        let raised = json!({"auth.password.tries": "60000/m"});
        bowerbird_settings::testing::save(&saved, raised);
        sign_in(&app).await;
    }

    #[tokio::test]
    async fn with_password_sign_in_off_only_oidc_sets_up_and_signs_in() {
        let issuer = issuer(ADA).await;
        let url = issuer.lock().unwrap().url.clone();
        let dir = tempfile::tempdir().unwrap();
        let on = oidc_auth(&dir, &url).await;
        let input = json!({"email": ADA, "password": "correct horse"});
        let by_password = send(&app(&on), "POST", SETUP_PATH, None, Some(input.clone()))
            .await
            .session();
        drop(on);
        let settings = AuthSettings {
            password: PasswordSettings {
                enabled: false,
                ..PasswordSettings::default()
            },
            ..oidc_settings(&url)
        };
        let (_settings, saved, live) = bowerbird_settings::testing::started(&settings);
        let auth = Auth::new(
            live,
            Some(OIDC_PUBLIC_URL),
            store(&dir),
            EventBus::default(),
            secrets(&dir),
            Arc::new(|_| Ok(false)),
        )
        .unwrap();
        let app = app(&auth);

        let refused = send(&app, "POST", SIGN_IN_PATH, None, Some(input.clone())).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
        assert!(
            refused.body.contains("auth.password.enabled"),
            "{}",
            refused.body
        );
        let state = send(&app, "GET", SESSION_PATH, Some(&by_password), None)
            .await
            .json();
        assert_eq!(state["password_sign_in"], json!(false));
        assert_eq!(
            state["signed_in_by"],
            json!("password"),
            "a session made with a password stays"
        );
        let by_oidc = oidc_sign_in(&app, &issuer).await.session();
        let state = send(&app, "GET", SESSION_PATH, Some(&by_oidc), None)
            .await
            .json();
        assert_eq!(state["signed_in_by"], json!("oidc"));
        let caller = auth.verify(&TokenValue::new(by_oidc)).await.unwrap();
        assert!(matches!(caller, Some(Caller::OidcUser(_))), "{caller:?}");

        bowerbird_settings::testing::save(&saved, json!({"auth.password.enabled": true}));
        sign_in(&app).await;

        let empty = tempfile::tempdir().unwrap();
        let name = SecretName::try_new("auth.oidc.client_secret").unwrap();
        let value = Plaintext::new("client secret".to_owned());
        secrets(&empty).set(name, value).await.unwrap();
        let fresh = AuthSettings {
            password: PasswordSettings {
                enabled: false,
                ..PasswordSettings::default()
            },
            ..oidc_settings(&url)
        };
        let fresh = self::app(&started(fresh, &empty).await);
        let refused = send(&fresh, "POST", SETUP_PATH, None, Some(input)).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
        let first = oidc_sign_in(&fresh, &issuer).await.session();
        let state = send(&fresh, "GET", SESSION_PATH, Some(&first), None)
            .await
            .json();
        assert_eq!(state["user"]["email"], json!(ADA), "OIDC set up");
    }

    /// Beside a password it is absent until setup is finished, then disabled while both lists
    /// are empty. With password sign-in off it is the only way in, so always enabled.
    #[tokio::test]
    async fn the_oidc_button_waits_for_setup_and_is_disabled_while_it_lets_nobody_in() {
        let (email, domain) = (["ada@example.com"].as_slice(), ["example.com"].as_slice());
        for (case, emails, domains, password, button) in [
            ("both lists empty", &[][..], &[][..], true, "disabled"),
            ("an email", email, &[], true, "enabled"),
            ("a domain", &[], domain, true, "enabled"),
            ("both empty, no password", &[], &[], false, "enabled"),
            ("a domain, no password", &[], domain, false, "enabled"),
        ] {
            let mut settings = oidc_settings("http://127.0.0.1:9");
            settings.password.enabled = password;
            settings.allowed_emails = emails.iter().map(ToString::to_string).collect();
            settings.allowed_domains = domains.iter().map(ToString::to_string).collect();
            let before = if password { "absent" } else { "enabled" };
            for (unfinished, expected) in [(true, before), (false, button)] {
                let dir = tempfile::tempdir().unwrap();
                let name = SecretName::try_new("auth.oidc.client_secret").unwrap();
                let value = Plaintext::new("client secret".to_owned());
                secrets(&dir).set(name, value).await.unwrap();
                let (_settings, _saved, live) = bowerbird_settings::testing::started(&settings);
                let auth = Auth::new(
                    live,
                    Some(OIDC_PUBLIC_URL),
                    store(&dir),
                    EventBus::default(),
                    secrets(&dir),
                    Arc::new(move |_| Ok(unfinished)),
                )
                .unwrap();
                let state = send(&app(&auth), "GET", SESSION_PATH, None, None).await;
                let shown = state.json()["oidc_button"].clone();
                assert_eq!(shown, json!(expected), "{case}, unfinished: {unfinished}");
            }
        }
    }

    async fn sign_up(app: &Router) -> String {
        let input = json!({"email": ADA, "password": "correct horse"});
        send(app, "POST", SETUP_PATH, None, Some(input))
            .await
            .session()
    }

    const POMERIUM: &str = "x-pomerium-jwt-assertion";

    /// Pomerium on loopback, with its keys at a stand-in.
    struct Pomerium {
        key: TestKey,
        settings: AuthSettings,
        served: Arc<Mutex<Served>>,
    }

    impl Pomerium {
        async fn new() -> Self {
            let (url, served) = keys_address().await;
            let key = TestKey::p256();
            (served.lock().unwrap().files).insert(
                "/.well-known/pomerium/jwks.json".into(),
                key.jwks("key-1").to_string(),
            );
            let mut settings = AuthSettings {
                provider: SignInProvider::Pomerium,
                allowed_domains: vec!["example.com".into()],
                ..AuthSettings::default()
            };
            settings.pomerium.url = url;
            Self {
                key,
                settings,
                served,
            }
        }

        fn signed(&self, email: &str) -> String {
            let claims = json!({"iss": "127.0.0.1", "aud": "127.0.0.1", "email": email,
                "name": "Ada Lovelace", "exp": now_seconds() + 300});
            (self.key).sign(&json!({"alg": "ES256", "kid": "key-1"}), &claims)
        }
    }

    async fn through(
        app: &Router,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> Response {
        let mut request = Request::builder().method(method).uri(path);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        if body.is_some() {
            request = request.header(header::CONTENT_TYPE, "application/json");
        }
        let body = body.map_or(Body::empty(), |body| Body::from(body.to_string()));
        app.clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap()
    }

    async fn json_of(response: Response) -> Value {
        let bytes = axum::body::to_bytes(response.into_body(), 1_000_000).await;
        serde_json::from_slice(&bytes.unwrap()).unwrap()
    }

    #[tokio::test]
    async fn the_proxys_sign_in_is_bowerbirds_and_adds_its_user_once() {
        let pomerium = Pomerium::new().await;
        let dir = tempfile::tempdir().unwrap();
        let auth = started(pomerium.settings.clone(), &dir).await;
        let app = app(&auth);
        let signed = pomerium.signed("Ada@Example.com");
        let ada = [(POMERIUM, signed.as_str())];
        for _ in 0..3 {
            let called = through(&app, "GET", "/api/x", &ada, None).await;
            assert_eq!(called.status(), StatusCode::OK);
        }
        let state = json_of(through(&app, "GET", SESSION_PATH, &ada, None).await).await;
        assert_eq!(state["user"]["email"], json!(ADA));
        assert_eq!(state["user"]["display_name"], json!("Ada Lovelace"));
        assert_eq!(state["signed_in_by"], json!("proxy"));
        assert_eq!(state["proxy"], json!("Pomerium"));
        let users = auth.store().call(|c| crate::user::list(c)).await.unwrap();
        assert_eq!(users.len(), 1);
        let logged = (auth.store())
            .call(|c| {
                event_log::recent(
                    c,
                    &event_log::Recent {
                        limit: 10,
                        ..Default::default()
                    },
                )
            })
            .await;
        assert_eq!(logged.unwrap().items.len(), 1, "added once");

        let without = through(&app, "GET", "/api/x", &[], None).await;
        assert_eq!(without.status(), StatusCode::UNAUTHORIZED);
        let eve = pomerium.signed("eve@example.org");
        let eve = [(POMERIUM, eve.as_str())];
        let refused = through(&app, "GET", "/api/x", &eve, None).await;
        assert_eq!(refused.status(), StatusCode::FORBIDDEN);
        let state = json_of(through(&app, "GET", SESSION_PATH, &eve, None).await).await;
        assert_eq!(state["user"], json!(null));
        let why = "eve@example.org may not sign in here.";
        assert_eq!(state["proxy_refused"], json!(why));
        let forged = TestKey::p256().sign(
            &json!({"alg": "ES256", "kid": "key-1"}),
            &json!({"iss": "127.0.0.1", "aud": "127.0.0.1", "email": ADA, "exp": i64::MAX}),
        );
        let forged = through(&app, "GET", "/api/x", &[(POMERIUM, &forged)], None).await;
        assert_eq!(forged.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn a_user_removed_here_stays_out_at_the_proxy() {
        let pomerium = Pomerium::new().await;
        let dir = tempfile::tempdir().unwrap();
        let auth = started(pomerium.settings.clone(), &dir).await;
        let app = app(&auth);
        for email in [ADA, "bob@example.com"] {
            let signed = pomerium.signed(email);
            let called = through(&app, "GET", "/api/x", &[(POMERIUM, &signed)], None).await;
            assert_eq!(called.status(), StatusCode::OK);
        }
        let bob: Email = "bob@example.com".parse().unwrap();
        (auth.store())
            .call(move |c| {
                let by = Caller::User(UserId::generate());
                crate::user::remove(c, &bob, &by).map(|_| ())
            })
            .await
            .unwrap();
        let signed = pomerium.signed("bob@example.com");
        let called = through(&app, "GET", "/api/x", &[(POMERIUM, &signed)], None).await;
        assert_eq!(called.status(), StatusCode::FORBIDDEN);
    }

    /// Without a bearer the proxy signs in; with one, even one that ended, the bearer decides.
    #[tokio::test]
    async fn a_bearer_is_never_replaced_by_the_proxys_identity() {
        let pomerium = Pomerium::new().await;
        let dir = tempfile::tempdir().unwrap();
        let auth = started(pomerium.settings.clone(), &dir).await;
        let app = app(&auth).merge(Router::new().route("/mcp", post(whoami)).layer(
            middleware::from_fn_with_state(auth.clone(), authenticate_agent),
        ));
        let session = sign_up(&app).await;
        let signed = pomerium.signed("bob@example.com");
        let who = |bearer: Option<String>| {
            let bearer = bearer.map(|value| format!("Bearer {value}"));
            let (app, signed) = (&app, &signed);
            async move {
                let mut headers = vec![(POMERIUM, signed.as_str())];
                headers.extend(bearer.as_deref().map(|value| ("authorization", value)));
                let answer = through(app, "GET", "/api/x", &headers, None).await;
                let status = answer.status();
                let bytes = axum::body::to_bytes(answer.into_body(), 1_000_000).await;
                (status, String::from_utf8(bytes.unwrap().to_vec()).unwrap())
            }
        };
        let (_, by_proxy) = who(None).await;
        assert!(by_proxy.starts_with("ProxyUser"), "{by_proxy}");
        let (_, by_session) = who(Some(session)).await;
        assert!(by_session.starts_with("User"), "{by_session}");
        assert_eq!(who(Some("ended".into())).await.0, StatusCode::UNAUTHORIZED);
        let agent = through(&app, "POST", "/mcp", &[(POMERIUM, &signed)], None).await;
        assert_eq!(
            agent.status(),
            StatusCode::UNAUTHORIZED,
            "MCP takes a token"
        );
    }

    /// The proxy vouches for whatever the browser sends, another site's form too.
    #[tokio::test]
    async fn a_write_another_site_made_through_the_proxy_is_refused() {
        let pomerium = Pomerium::new().await;
        let dir = tempfile::tempdir().unwrap();
        let auth = started(pomerium.settings.clone(), &dir).await;
        let app = Router::new()
            .route("/api/x", get(whoami).post(whoami))
            .layer(middleware::from_fn_with_state(auth.clone(), authenticate))
            .merge(router(auth.clone()));
        let signed = pomerium.signed(ADA);
        let (site, origin) = ("sec-fetch-site", "origin");
        let named = pomerium
            .settings
            .pomerium
            .url
            .trim_end_matches('/')
            .to_owned();
        for (headers, write) in [
            (vec![(site, "same-origin")], StatusCode::OK),
            (vec![(site, "none")], StatusCode::FORBIDDEN),
            (vec![(site, "cross-site")], StatusCode::FORBIDDEN),
            (vec![(site, "same-site")], StatusCode::FORBIDDEN),
            (vec![(origin, "https://b.example.com")], StatusCode::OK),
            (
                vec![(origin, "https://evil.example.org")],
                StatusCode::FORBIDDEN,
            ),
            (vec![(origin, "null")], StatusCode::FORBIDDEN),
            (vec![(origin, "")], StatusCode::FORBIDDEN),
            // Named by the settings, whatever `Host` the proxy sends.
            (vec![(origin, named.as_str())], StatusCode::OK),
            // Something on the way changed `Host`.
            (
                vec![(origin, "https://a.example.com"), (site, "same-origin")],
                StatusCode::OK,
            ),
            (
                vec![(origin, named.as_str()), (site, "cross-site")],
                StatusCode::FORBIDDEN,
            ),
            (vec![], StatusCode::FORBIDDEN),
        ] {
            let mut sent = vec![(POMERIUM, signed.as_str()), ("host", "b.example.com")];
            sent.extend(&headers);
            let read = through(&app, "GET", "/api/x", &sent, None).await;
            assert_eq!(read.status(), StatusCode::OK, "{headers:?}");
            let written = through(&app, "POST", "/api/x", &sent, None).await;
            assert_eq!(written.status(), write, "{headers:?}");
        }
    }

    #[tokio::test]
    async fn sign_out_goes_to_the_proxys_sign_out() {
        let pomerium = Pomerium::new().await;
        let dir = tempfile::tempdir().unwrap();
        let app = app(&started(pomerium.settings.clone(), &dir).await);
        let signed = pomerium.signed(ADA);
        let own = ("sec-fetch-site", "same-origin");
        let elsewhere = through(&app, "POST", SIGN_OUT_PATH, &[(POMERIUM, &signed)], None).await;
        assert_eq!(elsewhere.status(), StatusCode::FORBIDDEN);
        let out = through(
            &app,
            "POST",
            SIGN_OUT_PATH,
            &[(POMERIUM, &signed), own],
            None,
        )
        .await;
        assert!(out.headers().get(header::SET_COOKIE).is_none());
        assert_eq!(json_of(out).await, json!({"next": "/.pomerium/sign_out"}));
        let past = through(&app, "POST", SIGN_OUT_PATH, &[], None).await;
        assert_eq!(json_of(past).await, json!({"next": null}));

        let mut settings = AuthSettings {
            provider: SignInProvider::Aws,
            ..AuthSettings::default()
        };
        settings.aws.load_balancer =
            "arn:aws:elasticloadbalancing:us-east-1:1:loadbalancer/app/example/2".into();
        let dir = tempfile::tempdir().unwrap();
        let app = self::app(&started(settings, &dir).await);
        let headers = [("x-amzn-oidc-data", "x"), own];
        let out = through(&app, "POST", SIGN_OUT_PATH, &headers, None).await;
        let ended: Vec<_> = (out.headers().get_all(header::SET_COOKIE).iter())
            .map(|cookie| {
                cookie
                    .to_str()
                    .unwrap()
                    .split('=')
                    .next()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        let shards = [0, 1, 2, 3].map(|at| format!("AWSELBAuthSessionCookie-{at}"));
        assert_eq!(ended, shards);
        assert_eq!(json_of(out).await, json!({"next": "/"}));
    }

    /// While the keys cannot be read the proxy signs nobody in, and a password still does.
    #[tokio::test]
    async fn without_the_proxys_keys_a_password_signs_in() {
        let pomerium = Pomerium::new().await;
        pomerium.served.lock().unwrap().down = true;
        let dir = tempfile::tempdir().unwrap();
        let app = app(&started(pomerium.settings.clone(), &dir).await);
        let session = sign_up(&app).await;
        assert_eq!(status(&app, &session).await, StatusCode::OK);
        sign_in(&app).await;
        let signed = pomerium.signed(ADA);
        let refused = through(&app, "GET", "/api/x", &[(POMERIUM, &signed)], None).await;
        assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    /// Beside a password the proxy waits for setup to finish, as the OIDC button does. With
    /// passwords off it sets up.
    #[tokio::test]
    async fn the_proxy_waits_for_setup_while_a_password_signs_in() {
        for (password, expected) in [(true, StatusCode::UNAUTHORIZED), (false, StatusCode::OK)] {
            let pomerium = Pomerium::new().await;
            let mut settings = pomerium.settings.clone();
            settings.password.enabled = password;
            let dir = tempfile::tempdir().unwrap();
            let (_settings, _saved, live) = bowerbird_settings::testing::started(&settings);
            let auth = Auth::new(
                live,
                None,
                store(&dir),
                EventBus::default(),
                secrets(&dir),
                Arc::new(|_| Ok(true)),
            )
            .unwrap();
            let signed = pomerium.signed(ADA);
            let headers = [(POMERIUM, signed.as_str())];
            let called = through(&app(&auth), "GET", "/api/x", &headers, None).await;
            assert_eq!(called.status(), expected, "password: {password}");
        }
    }

    /// The lists are read at each request: someone taken off is out at once.
    #[tokio::test]
    async fn a_list_change_counts_at_the_next_request() {
        let pomerium = Pomerium::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (_settings, saved, live) = bowerbird_settings::testing::started(&pomerium.settings);
        let auth = Auth::new(
            live,
            None,
            store(&dir),
            EventBus::default(),
            secrets(&dir),
            Arc::new(|_| Ok(false)),
        )
        .unwrap();
        let app = app(&auth);
        let signed = pomerium.signed(ADA);
        let headers = [(POMERIUM, signed.as_str())];
        let call = || through(&app, "GET", "/api/x", &headers, None);
        assert_eq!(call().await.status(), StatusCode::OK);
        let other = json!({"auth.allowed_domains": ["example.org"]});
        bowerbird_settings::testing::save(&saved, other);
        assert_eq!(call().await.status(), StatusCode::FORBIDDEN);
    }

    const PUBLIC_URL: &str = "http://localhost:7979";
    const RESOURCE: &str = "http://localhost:7979/mcp";
    const REDIRECT: &str = "http://127.0.0.1:4567/callback";
    const VERIFIER: &str = "a-verifier-of-forty-three-or-more-characters-long";

    /// Serves a Client ID Metadata Document, as an agent's publisher does. Its address is the
    /// client id. `more` is laid over the usual fields; a null leaves one out.
    async fn agent(more: Value) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client_id = format!("http://{}/client.json", listener.local_addr().unwrap());
        let mut document = json!({
            "client_id": client_id,
            "client_name": "Test agent",
            "redirect_uris": ["http://127.0.0.1/callback"],
            "grant_types": ["authorization_code"],
            "token_endpoint_auth_method": "none",
        });
        for (field, value) in more.as_object().unwrap() {
            document[field] = value.clone();
        }
        document
            .as_object_mut()
            .unwrap()
            .retain(|_, value| !value.is_null());
        let routes = Router::new().route(
            "/client.json",
            get(move || {
                let document = document.clone();
                async move { Json(document) }
            }),
        );
        tokio::spawn(async move { axum::serve(listener, routes).await });
        client_id
    }

    /// Ada set up with MCP login on, a clock the test moves, and the agent's client id.
    struct Login {
        app: Router,
        session: String,
        clock: Arc<AtomicI64>,
        client_id: String,
        _settings_dir: tempfile::TempDir,
        saved: SavedSettings,
    }

    async fn login(dir: &tempfile::TempDir) -> Login {
        login_with(dir, AuthSettings::default()).await
    }

    async fn login_with(dir: &tempfile::TempDir, settings: AuthSettings) -> Login {
        let clock = Arc::new(AtomicI64::new(now_seconds()));
        let ticks = Arc::clone(&clock);
        let (settings_dir, saved, live) = bowerbird_settings::testing::started(&settings);
        let auth = Auth::with_clock(
            live,
            Some(PUBLIC_URL),
            store(dir),
            EventBus::default(),
            secrets(dir),
            Arc::new(|_| Ok(false)),
            Arc::new(move || ticks.load(Ordering::Relaxed)),
        )
        .unwrap();
        let mut registry = Registry::default();
        crate::register(&mut registry, &auth).unwrap();
        // As `serve` mounts them: REST takes a Session or a Token, MCP a Token only.
        let app = Router::new()
            .merge(bowerbird_http::rest::router(Arc::new(registry)))
            .layer(middleware::from_fn_with_state(auth.clone(), authenticate))
            .merge(
                Router::new()
                    .route(mcp_login::MCP_PATH, post(whoami))
                    .layer(middleware::from_fn_with_state(
                        auth.clone(),
                        authenticate_agent,
                    )),
            )
            .merge(
                Router::new()
                    .route("/metrics", get(|| async { "the metrics" }))
                    .layer(middleware::from_fn_with_state(
                        auth.clone(),
                        authenticate_metrics,
                    )),
            )
            .merge(router(auth.clone()));
        let input = json!({"email": ADA, "password": "correct horse"});
        let session = send(&app, "POST", SETUP_PATH, None, Some(input))
            .await
            .session();
        Login {
            app,
            session,
            clock,
            client_id: agent(json!({})).await,
            _settings_dir: settings_dir,
            saved,
        }
    }

    impl Login {
        fn request(&self, redirect: &str) -> String {
            let challenge = base64url(&Sha256::digest(VERIFIER.as_bytes()));
            url::form_urlencoded::Serializer::new(String::new())
                .append_pair("response_type", "code")
                .append_pair("client_id", &self.client_id)
                .append_pair("redirect_uri", redirect)
                .append_pair("code_challenge", &challenge)
                .append_pair("code_challenge_method", "S256")
                .append_pair("state", "the-agents-state")
                .append_pair("resource", RESOURCE)
                .finish()
        }

        /// The person allows (or denies) the agent; the query string the browser is sent
        /// back with.
        async fn consent(
            &self,
            redirect: &str,
            allow: Option<&[TokenScope]>,
        ) -> Vec<(String, String)> {
            let input = json!({"request": self.request(redirect), "allow": allow.is_some(),
                "scopes": allow.unwrap_or_default()});
            let reply = self.post_consent(input).await;
            assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
            let back = url::Url::parse(reply.json()["redirect"].as_str().unwrap()).unwrap();
            assert_eq!(&back[..url::Position::AfterPath], redirect);
            back.query_pairs()
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect()
        }

        async fn post_consent(&self, input: Value) -> Reply {
            let (session, path) = (Some(self.session.as_str()), mcp_login::CONSENT_PATH);
            send(&self.app, "POST", path, session, Some(input)).await
        }

        /// With every scope.
        async fn code(&self) -> String {
            let answer = self.consent(REDIRECT, Some(TokenScope::ALL)).await;
            let get = |name: &str| {
                answer
                    .iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.clone())
            };
            assert_eq!(get("state").as_deref(), Some("the-agents-state"));
            assert_eq!(get("iss").as_deref(), Some(PUBLIC_URL));
            get("code").unwrap()
        }

        async fn exchange(&self, code: &str, verifier: &str, redirect: &str) -> Reply {
            let form = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("grant_type", "authorization_code")
                .append_pair("code", code)
                .append_pair("client_id", &self.client_id)
                .append_pair("redirect_uri", redirect)
                .append_pair("code_verifier", verifier)
                .append_pair("resource", RESOURCE)
                .finish();
            let request = Request::post(mcp_login::TOKEN_PATH)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(form))
                .unwrap();
            let response = self.app.clone().oneshot(request).await.unwrap();
            let status = response.status();
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            Reply {
                status,
                body: String::from_utf8(body.to_vec()).unwrap(),
            }
        }

        async fn token(&self) -> String {
            let reply = self.exchange(&self.code().await, VERIFIER, REDIRECT).await;
            assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
            let issued = reply.json();
            assert_eq!(issued["token_type"], json!("Bearer"));
            assert_eq!(issued["expires_in"], json!(90 * 86_400), "token_lifetime");
            assert!(issued["refresh_token"].is_null(), "no refresh tokens");
            issued["access_token"].as_str().unwrap().to_owned()
        }

        /// An MCP request: its status and `WWW-Authenticate`.
        async fn mcp(&self, bearer: Option<&str>) -> (StatusCode, String) {
            let mut request = Request::post(mcp_login::MCP_PATH);
            if let Some(bearer) = bearer {
                request = request.header(header::AUTHORIZATION, format!("Bearer {bearer}"));
            }
            let response = self
                .app
                .clone()
                .oneshot(request.body(Body::empty()).unwrap())
                .await
                .unwrap();
            let challenge = response
                .headers()
                .get(header::WWW_AUTHENTICATE)
                .map(|value| value.to_str().unwrap().to_owned())
                .unwrap_or_default();
            (response.status(), challenge)
        }

        async fn tokens(&self) -> Value {
            let listed = self.operation("token_list", &self.session, json!({}));
            listed.await.json()["tokens"].clone()
        }

        async fn operation(&self, name: &str, bearer: &str, input: Value) -> Reply {
            let path = format!("{}/{name}", bowerbird_http::rest::OPERATIONS_PATH);
            send(&self.app, "POST", &path, Some(bearer), Some(input)).await
        }
    }

    #[tokio::test]
    async fn an_agent_logs_in_calls_and_is_refused_after_revoke_or_its_days() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let pointer =
            format!(r#"resource_metadata="{PUBLIC_URL}/.well-known/oauth-protected-resource/mcp""#);
        let (status, challenge) = login.mcp(None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(
            challenge,
            format!(r#"Bearer {pointer}, scope="read request""#)
        );
        let (status, challenge) = login.mcp(Some(&login.session)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "a session is not for MCP");
        assert!(
            challenge.contains(r#"error="invalid_token""#),
            "{challenge}"
        );

        let resource = send(
            &login.app,
            "GET",
            mcp_login::PROTECTED_RESOURCE_PATH,
            None,
            None,
        )
        .await
        .json();
        assert_eq!(resource["resource"], json!(RESOURCE));
        assert_eq!(resource["authorization_servers"], json!([PUBLIC_URL]));
        let server = send(
            &login.app,
            "GET",
            mcp_login::AUTHORIZATION_SERVER_PATH,
            None,
            None,
        )
        .await
        .json();
        assert_eq!(server["issuer"], json!(PUBLIC_URL));
        assert_eq!(
            server["authorization_endpoint"],
            json!(format!("{PUBLIC_URL}/authorize"))
        );
        assert_eq!(
            server["token_endpoint"],
            json!(format!("{PUBLIC_URL}/auth/token"))
        );
        assert_eq!(server["code_challenge_methods_supported"], json!(["S256"]));
        assert_eq!(server["client_id_metadata_document_supported"], json!(true));

        let asking = json!({"request": login.request(REDIRECT)});
        let anonymous = send(
            &login.app,
            "POST",
            mcp_login::AUTHORIZE_PATH,
            None,
            Some(asking.clone()),
        )
        .await;
        assert_eq!(
            anonymous.status,
            StatusCode::UNAUTHORIZED,
            "the person signs in first"
        );
        let client = send(
            &login.app,
            "POST",
            mcp_login::AUTHORIZE_PATH,
            Some(&login.session),
            Some(asking.clone()),
        )
        .await;
        assert_eq!(client.status, StatusCode::OK, "{}", client.body);
        assert_eq!(
            client.json(),
            json!({"name": "Test agent", "host": "127.0.0.1", "redirect_host": "127.0.0.1"})
        );

        let token = login.token().await;
        let (status, _) = login.mcp(Some(&token)).await;
        assert_eq!(status, StatusCode::OK, "the agent calls MCP");
        let rest = login.operation("token_list", &token, json!({})).await;
        assert_eq!(rest.status, StatusCode::OK, "and REST: {}", rest.body);
        let listed = rest.json()["tokens"].clone();
        assert_eq!(listed[0]["name"], json!("Test agent"));
        assert_eq!(listed[0]["user"], json!(ADA));

        let as_person = send(
            &login.app,
            "POST",
            mcp_login::AUTHORIZE_PATH,
            Some(&token),
            Some(asking),
        )
        .await;
        assert_eq!(
            as_person.status,
            StatusCode::UNAUTHORIZED,
            "a token cannot consent"
        );
        let state = send(&login.app, "GET", SESSION_PATH, Some(&token), None)
            .await
            .json();
        assert_eq!(state["user"], Value::Null, "a token is no session");

        let revoked = login
            .operation(
                "token_remove",
                &login.session,
                json!({"token_id": listed[0]["id"]}),
            )
            .await;
        assert_eq!(revoked.status, StatusCode::OK, "{}", revoked.body);
        let (status, challenge) = login.mcp(Some(&token)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "revoked");
        assert!(
            challenge.contains(&pointer),
            "back to MCP login: {challenge}"
        );

        let token = login.token().await;
        login.clock.fetch_add(90 * 86_400 - 1, Ordering::Relaxed);
        assert_eq!(
            login.mcp(Some(&token)).await.0,
            StatusCode::OK,
            "within token_lifetime"
        );
        login.clock.fetch_add(1, Ordering::Relaxed);
        assert_eq!(
            login.mcp(Some(&token)).await.0,
            StatusCode::UNAUTHORIZED,
            "token_lifetime passed"
        );
    }

    /// Bowerbird checks no secret or key of an agent, so an agent that must send one is refused.
    /// Someone the proxy signed in allows an agent, on our own page only; removed before the
    /// exchange, they gave nothing.
    #[tokio::test]
    async fn someone_the_proxy_signed_in_allows_an_agent() {
        let pomerium = Pomerium::new().await;
        let dir = tempfile::tempdir().unwrap();
        let login = login_with(&dir, pomerium.settings.clone()).await;
        let signed = pomerium.signed("bob@example.com");
        let input = json!({"request": login.request(REDIRECT), "allow": true, "scopes": ["read"]});
        let consent = |site: &'static str| {
            let headers = [(POMERIUM, signed.as_str()), ("sec-fetch-site", site)];
            let (app, input) = (login.app.clone(), input.clone());
            async move {
                let path = mcp_login::CONSENT_PATH;
                through(&app, "POST", path, &headers, Some(input)).await
            }
        };
        let elsewhere = consent("cross-site").await;
        assert_eq!(elsewhere.status(), StatusCode::FORBIDDEN);
        let code = |answer: Value| {
            let back = url::Url::parse(answer["redirect"].as_str().unwrap()).unwrap();
            let code = back.query_pairs().find(|(name, _)| name == "code");
            code.unwrap().1.into_owned()
        };
        let allowed = code(json_of(consent("same-origin").await).await);
        let issued = login.exchange(&allowed, VERIFIER, REDIRECT).await.json();
        let token = issued["access_token"].as_str().unwrap();
        assert_eq!(login.mcp(Some(token)).await.0, StatusCode::OK);
        let bearer = format!("Bearer {token}");
        let ada = pomerium.signed(ADA);
        let both = [(POMERIUM, ada.as_str()), ("authorization", bearer.as_str())];
        let agent = through(&login.app, "POST", "/mcp", &both, None).await;
        assert_eq!(agent.status(), StatusCode::OK, "through the proxy too");

        let late = code(json_of(consent("same-origin").await).await);
        let removed = json!({"email": "bob@example.com"});
        let removed = login
            .operation("user_remove", &login.session, removed)
            .await;
        assert_eq!(removed.status, StatusCode::OK, "{}", removed.body);
        let refused = login.exchange(&late, VERIFIER, REDIRECT).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn an_agent_signs_in_only_if_its_document_allows_no_secret_or_key() {
        let dir = tempfile::tempdir().unwrap();
        let mut login = login(&dir).await;
        let one = "token_endpoint_auth_method";
        let list = "token_endpoint_auth_methods_supported";
        for (what, document, allowed) in [
            ("neither field", json!({one: null}), true),
            (
                "a key preferred, none listed",
                json!({one: "private_key_jwt", list: ["none", "private_key_jwt"]}),
                true,
            ),
            ("only the list", json!({one: null, list: ["none"]}), true),
            ("a key", json!({one: "private_key_jwt"}), false),
            ("a secret", json!({one: "client_secret_post"}), false),
            (
                "a key alone listed",
                json!({one: "private_key_jwt", list: ["private_key_jwt"]}),
                false,
            ),
            (
                "none preferred but not listed",
                json!({list: ["private_key_jwt"]}),
                false,
            ),
            ("nothing listed", json!({list: []}), false),
        ] {
            login.client_id = agent(document).await;
            let input = json!({"request": login.request(REDIRECT)});
            let session = Some(login.session.as_str());
            let path = mcp_login::AUTHORIZE_PATH;
            let reply = send(&login.app, "POST", path, session, Some(input)).await;
            let expected = if allowed {
                StatusCode::OK
            } else {
                StatusCode::UNPROCESSABLE_ENTITY
            };
            assert_eq!(reply.status, expected, "{what}: {}", reply.body);
            if allowed {
                login.token().await;
            }
        }
    }

    #[tokio::test]
    async fn a_saved_token_lifetime_applies_to_the_next_token_only() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let before = login.token().await;
        bowerbird_settings::testing::save(&login.saved, json!({"auth.token_lifetime": "1d"}));
        let reply = login
            .exchange(&login.code().await, VERIFIER, REDIRECT)
            .await;
        let issued = reply.json();
        assert_eq!(issued["expires_in"], json!(86_400), "{}", reply.body);
        let after = issued["access_token"].as_str().unwrap();
        login.clock.fetch_add(86_400, Ordering::Relaxed);
        assert_eq!(
            login.mcp(Some(&before)).await.0,
            StatusCode::OK,
            "keeps 90d"
        );
        assert_eq!(login.mcp(Some(after)).await.0, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn a_new_password_ends_every_session_of_its_user_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let token = login.token().await;
        let other = sign_in(&login.app).await;
        let changed = login
            .operation(
                "user_set",
                &login.session,
                json!({"password": "new white horse", "current_password": "correct horse"}),
            )
            .await;
        assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
        for session in [&login.session, &other] {
            let reply = login.operation("user_list", session, json!({})).await;
            assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
        }
        assert_eq!(
            login.mcp(Some(&token)).await.0,
            StatusCode::UNAUTHORIZED,
            "a token ends too"
        );
        let input = json!({"email": ADA, "password": "new white horse"});
        let after = send(&login.app, "POST", SIGN_IN_PATH, None, Some(input))
            .await
            .session();
        let reply = login.operation("user_list", &after, json!({})).await;
        assert_eq!(reply.status, StatusCode::OK, "a sign-in right after");
    }

    /// It lasts until it is removed, through a password change and with no end date.
    #[tokio::test]
    async fn a_metrics_token_lasts_until_it_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let made = login
            .operation(
                "token_add",
                &login.session,
                json!({"name": "Prometheus", "scopes": ["metrics"]}),
            )
            .await;
        assert_eq!(made.status, StatusCode::OK, "{}", made.body);
        let value = made.json()["value"].as_str().unwrap().to_owned();
        let changed = login
            .operation(
                "user_set",
                &login.session,
                json!({"password": "new white horse", "current_password": "correct horse"}),
            )
            .await;
        assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
        login.clock.fetch_add(100 * 365 * 86_400, Ordering::Relaxed);
        let scrape = || send(&login.app, "GET", "/metrics", Some(&value), None);
        assert_eq!(scrape().await.status, StatusCode::OK);

        let input = json!({"email": ADA, "password": "new white horse"});
        let session = send(&login.app, "POST", SIGN_IN_PATH, None, Some(input))
            .await
            .session();
        let id = json!({"token_id": made.json()["token"]["id"]});
        let removed = login.operation("token_remove", &session, id).await;
        assert_eq!(removed.status, StatusCode::OK, "{}", removed.body);
        assert_eq!(scrape().await.status, StatusCode::UNAUTHORIZED);
        let ends: i64 = store(&dir)
            .call(|c| {
                Ok(c.query_row(
                    "SELECT max(expires_at) FROM credential WHERE revoked",
                    [],
                    |row| row.get(0),
                )?)
            })
            .await
            .unwrap();
        assert_eq!(
            ends,
            login.clock.load(Ordering::Relaxed),
            "retention forgets it in time"
        );
    }

    /// Its end is listed, a password change leaves it, and once over it is refused and gone
    /// from the list.
    #[tokio::test]
    async fn a_metrics_token_given_a_lifetime_ends_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let add = |lifetime: &str| {
            let input = json!({"name": "Prometheus", "scopes": ["metrics"], "lifetime": lifetime});
            login.operation("token_add", &login.session, input)
        };
        for refused in ["0s", "soon"] {
            let status = add(refused).await.status;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
        }
        let start = login.clock.load(Ordering::Relaxed);
        let made = add("7d").await;
        assert_eq!(made.status, StatusCode::OK, "{}", made.body);
        let value = made.json()["value"].as_str().unwrap().to_owned();
        let scrape = || send(&login.app, "GET", "/metrics", Some(&value), None);

        let password = json!({"password": "new white horse", "current_password": "correct horse"});
        let changed = login.operation("user_set", &login.session, password).await;
        assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
        let input = json!({"email": ADA, "password": "new white horse"});
        let session = send(&login.app, "POST", SIGN_IN_PATH, None, Some(input))
            .await
            .session();
        let listed = || async {
            let reply = login.operation("token_list", &session, json!({})).await;
            reply.json()["tokens"].clone()
        };
        let before = listed().await;
        assert_eq!(before[0]["scopes"], json!(["metrics"]), "{before}");
        let ends = date::timestamp(start + 7 * 86_400);
        assert_eq!(before[0]["expires_at"], json!(ends), "{before}");

        login.clock.fetch_add(7 * 86_400 - 1, Ordering::Relaxed);
        assert_eq!(scrape().await.status, StatusCode::OK, "within its lifetime");
        login.clock.fetch_add(1, Ordering::Relaxed);
        assert_eq!(scrape().await.status, StatusCode::UNAUTHORIZED, "over");
        assert_eq!(listed().await, json!([]));
    }

    #[tokio::test]
    async fn removing_a_user_ends_their_sessions_and_tokens_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let token = login.token().await;
        let bob = json!({"email": "bob@example.com", "password": "bobs horse"});
        let added = login
            .operation("user_add", &login.session, bob.clone())
            .await;
        assert_eq!(added.status, StatusCode::OK, "{}", added.body);
        let bob = send(&login.app, "POST", SIGN_IN_PATH, None, Some(bob))
            .await
            .session();
        let removed = login
            .operation("user_remove", &bob, json!({"email": ADA}))
            .await;
        assert_eq!(removed.status, StatusCode::OK, "{}", removed.body);
        let reply = login
            .operation("user_list", &login.session, json!({}))
            .await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "Session");
        assert_eq!(
            login.mcp(Some(&token)).await.0,
            StatusCode::UNAUTHORIZED,
            "Token"
        );
        let reply = login.operation("user_list", &bob, json!({})).await;
        assert_eq!(reply.status, StatusCode::OK, "another user's stays");
    }

    /// Making and revoking a Token logs an Event naming its Caller, never the value.
    #[tokio::test]
    async fn a_token_made_or_revoked_logs_who_did_it() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let ada = send(&login.app, "GET", SESSION_PATH, Some(&login.session), None)
            .await
            .json()["user"]["id"]
            .clone();
        let values = [
            login.token().await,
            login.token().await,
            login.token().await,
        ];
        let listed = login
            .operation("token_list", &values[0], json!({}))
            .await
            .json()["tokens"]
            .clone();
        // Newest first: `ids[2]` is `values[0]`'s.
        let ids: Vec<Value> = (0..3).map(|i| listed[i]["id"].clone()).collect();
        let by_session = login
            .operation("token_remove", &login.session, json!({"token_id": ids[2]}))
            .await;
        assert_eq!(by_session.status, StatusCode::OK, "{}", by_session.body);
        let by_token = login
            .operation("token_remove", &values[2], json!({"token_id": ids[1]}))
            .await;
        assert_eq!(by_token.status, StatusCode::FORBIDDEN, "{}", by_token.body);

        let query = event_log::Recent {
            limit: 10,
            ..event_log::Recent::default()
        };
        let events = store(&dir)
            .call(move |connection| event_log::recent(connection, &query))
            .await
            .unwrap()
            .items;
        let logged: Vec<Value> = events
            .iter()
            .rev()
            .map(|event| serde_json::to_value(&event.event).unwrap())
            .collect();
        let event = |name: &str, by: &Value, id: &Value| json!({"name": name, "by": by, "token_id": id, "token": "Test agent", "user": ADA});
        let added = |id: &Value| {
            let mut event = event("token.added", &ada, id);
            event["scopes"] = listed[0]["scopes"].clone();
            event
        };
        assert_eq!(
            logged,
            [
                added(&ids[2]),
                added(&ids[1]),
                added(&ids[0]),
                event("token.removed", &ada, &ids[2]),
            ]
        );
        let bodies = serde_json::to_string(&logged).unwrap();
        for value in &values {
            assert!(!bodies.contains(value.as_str()), "no token value logged");
        }
    }

    #[tokio::test]
    async fn a_code_is_single_use_short_lived_and_bound_to_its_verifier_and_redirect() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let refused = |reply: Reply, what: &str| {
            assert_eq!(
                reply.status,
                StatusCode::BAD_REQUEST,
                "{what}: {}",
                reply.body
            );
            assert_eq!(reply.json()["error"], json!("invalid_grant"), "{what}");
        };

        let code = login.code().await;
        refused(
            login
                .exchange(
                    &code,
                    "another-verifier-of-forty-three-characters!!",
                    REDIRECT,
                )
                .await,
            "wrong verifier",
        );
        refused(
            login.exchange(&code, VERIFIER, REDIRECT).await,
            "used by the failed try",
        );

        let code = login.code().await;
        refused(
            login
                .exchange(&code, VERIFIER, "http://127.0.0.1:9999/callback")
                .await,
            "another redirect",
        );

        let code = login.code().await;
        assert_eq!(
            login.exchange(&code, VERIFIER, REDIRECT).await.status,
            StatusCode::OK
        );
        refused(
            login.exchange(&code, VERIFIER, REDIRECT).await,
            "used twice",
        );

        let code = login.code().await;
        login.clock.fetch_add(61, Ordering::Relaxed);
        refused(login.exchange(&code, VERIFIER, REDIRECT).await, "expired");

        let denied = login.consent(REDIRECT, None).await;
        assert!(
            denied.contains(&("error".into(), "access_denied".into())),
            "{denied:?}"
        );
        assert!(!denied.iter().any(|(key, _)| key == "code"), "{denied:?}");

        for (what, redirect) in [
            ("not in the document", "http://127.0.0.1:4567/elsewhere"),
            ("not loopback", "http://evil.example.com/callback"),
        ] {
            let input = json!({"request": login.request(redirect), "allow": true});
            let reply = send(
                &login.app,
                "POST",
                mcp_login::CONSENT_PATH,
                Some(&login.session),
                Some(input),
            )
            .await;
            assert_eq!(
                reply.status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{what}: {}",
                reply.body
            );
        }
    }

    #[tokio::test]
    async fn nobody_resets_another_users_password() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let bob = json!({"email": "bob@example.com", "password": "bobs horse"});
        let added = login.operation("user_add", &login.session, bob).await;
        assert_eq!(added.status, StatusCode::OK, "{}", added.body);
        let reset = json!({"email": "bob@example.com", "password": "mine now, Bob"});
        let reset = login.operation("user_set", &login.session, reset).await;
        assert_eq!(reset.status, StatusCode::FORBIDDEN, "{}", reset.body);
        let renamed = json!({"email": "bob@example.com", "display_name": "Bob"});
        let renamed = login.operation("user_set", &login.session, renamed).await;
        assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.body);
        let own = json!({"email": ADA, "password": "new white horse", "current_password": "correct horse"});
        let own = login.operation("user_set", &login.session, own).await;
        assert_eq!(own.status, StatusCode::OK, "{}", own.body);
    }

    #[tokio::test]
    async fn a_display_name_over_the_limit_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let longest = "é".repeat(crate::user::DISPLAY_NAME_MAX);
        let input = json!({"display_name": format!("{longest}e")});
        let reply = login.operation("user_set", &login.session, input).await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            reply.body
        );
        let bob = json!({"email": "bob@example.com", "display_name": format!("{longest}e")});
        let reply = login.operation("user_add", &login.session, bob).await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            reply.body
        );
        let input = json!({"display_name": format!(" {longest} ")});
        let reply = login.operation("user_set", &login.session, input).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        assert_eq!(reply.json()["display_name"], json!(longest));
    }

    /// Characters, not bytes: nine `é` are eighteen bytes and still too short.
    const NINE: &str = "ééééééééé";

    #[tokio::test]
    async fn setup_refuses_a_password_shorter_than_10_characters() {
        let dir = tempfile::tempdir().unwrap();
        let auth = started(AuthSettings::default(), &dir).await;
        let app = app(&auth);
        let short = json!({"email": ADA, "password": NINE});
        let short = send(&app, "POST", SETUP_PATH, None, Some(short)).await;
        assert_eq!(short.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(short.body.contains("shorter than 10"), "{}", short.body);
        let state = send(&app, "GET", SESSION_PATH, None, None).await.json();
        assert_eq!(state["setup"], json!(true));
        let ten = json!({"email": ADA, "password": format!("{NINE}é")});
        send(&app, "POST", SETUP_PATH, None, Some(ten))
            .await
            .session();
    }

    /// Each wrong one counts as a sign-in try. Who has no password yet sets one without.
    #[tokio::test]
    async fn a_new_password_needs_the_current_one() {
        let issuer = issuer("eve@example.com").await;
        let url = issuer.lock().unwrap().url.clone();
        let dir = tempfile::tempdir().unwrap();
        let auth = oidc_auth(&dir, &url).await;
        let mut registry = Registry::default();
        crate::register(&mut registry, &auth).unwrap();
        let app = Router::new()
            .merge(bowerbird_http::rest::router(Arc::new(registry)))
            .layer(middleware::from_fn_with_state(auth.clone(), authenticate))
            .merge(router(auth.clone()));
        let set = async |session: &str, input: Value| {
            let path = format!("{}/user_set", bowerbird_http::rest::OPERATIONS_PATH);
            send(&app, "POST", &path, Some(session), Some(input)).await
        };
        let ada = json!({"email": ADA, "password": "correct horse"});
        let ada = (send(&app, "POST", SETUP_PATH, None, Some(ada)).await).session();
        let eve = oidc_sign_in(&app, &issuer).await.session();
        let first = set(&eve, json!({"password": "new white horse"})).await;
        assert_eq!(first.status, StatusCode::OK, "{}", first.body);

        for (case, input) in [
            ("none", json!({"password": "new white horse"})),
            (
                "a wrong one",
                json!({"password": "new white horse", "current_password": "new white horse"}),
            ),
        ] {
            let refused = set(&ada, input).await;
            assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{case}");
        }
        let right = json!({"password": "new white horse", "current_password": "correct horse"});
        let state = send(&app, "GET", SESSION_PATH, Some(&ada), None).await;
        assert_eq!(state.json()["user"]["email"], json!(ADA), "still signed in");
        for _ in 2..10 {
            set(&ada, json!({"password": "new white horse"})).await;
        }
        let over = set(&ada, right).await;
        assert_eq!(
            over.status,
            StatusCode::SERVICE_UNAVAILABLE,
            "{}",
            over.body
        );
    }

    /// `user_set` and `user_add` refuse a short one too; a stored short one signs in.
    #[tokio::test]
    async fn a_new_password_shorter_than_10_characters_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let short = json!({"password": NINE});
        let reply = login.operation("user_set", &login.session, short).await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            reply.body
        );
        assert!(
            reply.body.contains("password is shorter than 10"),
            "names the field: {}",
            reply.body
        );
        let old = json!({"email": ADA, "password": "correct horse"});
        let reply = send(&login.app, "POST", SIGN_IN_PATH, None, Some(old)).await;
        assert_eq!(reply.status, StatusCode::OK, "the password is unchanged");
        let bob = json!({"email": "bob@example.com", "password": NINE});
        let reply = login.operation("user_add", &login.session, bob).await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            reply.body
        );
        let bob = json!({"email": "bob@example.com", "password": format!("{NINE}é")});
        let reply = login.operation("user_add", &login.session, bob).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);

        let dir = tempfile::tempdir().unwrap();
        let auth = started(AuthSettings::default(), &dir).await;
        auth.setup(ADA.parse().unwrap(), None, NINE.into())
            .await
            .unwrap()
            .unwrap();
        let stored = json!({"email": ADA, "password": NINE});
        let reply = send(&app(&auth), "POST", SIGN_IN_PATH, None, Some(stored)).await;
        assert_eq!(
            reply.status,
            StatusCode::OK,
            "a stored short password signs in"
        );
    }

    /// An agent could add a user, sign in as it and remove the owner, or give itself a scope.
    #[tokio::test]
    async fn a_token_manages_no_user_and_no_token() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let token = login.token().await;
        let bob = json!({"email": "bob@example.com", "password": "bobs horse"});
        let ada = json!({"email": ADA});
        let new_password =
            json!({"password": "new white horse", "current_password": "correct horse"});
        let own = login.tokens().await[0]["id"].clone();
        for (name, input) in [
            ("user_add", bob.clone()),
            ("user_remove", ada.clone()),
            ("user_set", new_password),
            (
                "token_add",
                json!({"name": "Another", "scopes": ["delete"]}),
            ),
            ("token_set", json!({"token_id": own, "scopes": ["delete"]})),
            ("token_remove", json!({"token_id": own})),
        ] {
            let reply = login.operation(name, &token, input).await;
            assert_eq!(
                reply.status,
                StatusCode::FORBIDDEN,
                "{name}: {}",
                reply.body
            );
            assert!(reply.body.contains("agent's token"), "{}", reply.body);
        }
        let users = login
            .operation("user_list", &login.session, json!({}))
            .await
            .json();
        assert_eq!(users["users"].as_array().unwrap().len(), 1, "nobody added");
        let old = json!({"email": ADA, "password": "correct horse"});
        let reply = send(&login.app, "POST", SIGN_IN_PATH, None, Some(old)).await;
        assert_eq!(reply.status, StatusCode::OK, "the password is unchanged");
        let renamed = login
            .operation("user_set", &token, json!({"display_name": "Ada"}))
            .await;
        assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.body);

        let added = login.operation("user_add", &login.session, bob).await;
        assert_eq!(
            added.status,
            StatusCode::OK,
            "a session adds: {}",
            added.body
        );
        let refused = login.operation("user_remove", &token, ada.clone()).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
        let removed = login.operation("user_remove", &login.session, ada).await;
        assert_eq!(
            removed.status,
            StatusCode::OK,
            "a session removes: {}",
            removed.body
        );
    }

    /// The agent asks for everything and gets what the person picked, which the answer names.
    #[tokio::test]
    async fn an_agent_gets_only_the_scopes_a_person_picked() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let request = format!(
            "{}&scope=read+request+manage+delete+metrics",
            login.request(REDIRECT)
        );
        let consent = |scopes: Value| {
            login.post_consent(json!({"request": request, "allow": true, "scopes": scopes}))
        };
        for wrong in [json!([]), json!(["everything"])] {
            let reply = consent(wrong).await;
            let status = reply.status;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{}", reply.body);
        }
        let reply = consent(json!(["read"])).await;
        let back = url::Url::parse(reply.json()["redirect"].as_str().unwrap()).unwrap();
        let (_, code) = back.query_pairs().find(|(name, _)| name == "code").unwrap();
        let issued = login.exchange(&code, VERIFIER, REDIRECT).await.json();
        assert_eq!(issued["scope"], json!("read"));
        let token = issued["access_token"].as_str().unwrap();
        let read = login.operation("user_list", token, json!({})).await;
        assert_eq!(read.status, StatusCode::OK, "{}", read.body);
        let named = json!({"display_name": "Ada"});
        let refused = login.operation("user_set", token, named).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
        assert_eq!(refused.json()["error"]["lacks"], json!(["manage"]));
        assert_eq!(login.tokens().await[0]["scopes"], json!(["read"]));
    }

    /// No new sign-in: the same Token is refused, then allowed, at its next call.
    #[tokio::test]
    async fn a_changed_scope_counts_at_the_next_call() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let token = login.token().await;
        let id = login.tokens().await[0]["id"].clone();
        let set = async |scopes: Value| {
            let input = json!({"token_id": id, "scopes": scopes});
            login.operation("token_set", &login.session, input).await
        };
        let rename = async || {
            let named = json!({"display_name": "Ada"});
            login.operation("user_set", &token, named).await.status
        };
        assert_eq!(rename().await, StatusCode::OK);

        let off = set(json!(["read", "request"])).await.json();
        assert!(off["change"].is_string(), "{off}");
        assert_eq!(off["scopes"], json!(["read", "request"]));
        assert_eq!(rename().await, StatusCode::FORBIDDEN);
        let again = set(json!(["request", "read"])).await.json();
        assert_eq!(again["change"], Value::Null, "nothing changed");
        let none = set(json!([])).await.status;
        assert_eq!(none, StatusCode::UNPROCESSABLE_ENTITY);

        assert_eq!(set(json!(["manage"])).await.status, StatusCode::OK);
        assert_eq!(rename().await, StatusCode::OK);
        let changes = store(&dir)
            .call(|c| {
                Ok(c.query_row(
                    "SELECT json_group_array(json(payload)) FROM event WHERE name = 'token.changed'",
                    [],
                    |row| row.get::<_, String>(0),
                )?)
            })
            .await
            .unwrap();
        let changes: Value = serde_json::from_str(&changes).unwrap();
        assert_eq!(changes.as_array().unwrap().len(), 2, "{changes}");
        assert_eq!(changes[1]["added"], json!(["manage"]));
        assert_eq!(changes[1]["removed"], json!(["read", "request"]));
    }

    /// Two people edit one Token: with `was`, neither save takes back what the other changed.
    #[tokio::test]
    async fn a_token_edit_changes_only_what_it_turned() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        login.token().await;
        let id = login.tokens().await[0]["id"].clone();
        let set = async |was: Value, scopes: Value| {
            let input = json!({"token_id": id, "scopes": scopes, "was": was});
            let reply = login.operation("token_set", &login.session, input).await;
            (reply.status, reply.json()["scopes"].clone())
        };
        let ok = StatusCode::OK;
        let read = json!(["read"]);
        login
            .operation(
                "token_set",
                &login.session,
                json!({"token_id": id, "scopes": read}),
            )
            .await;
        let first = set(read.clone(), json!(["read", "request"])).await;
        assert_eq!(first, (ok, json!(["read", "request"])));
        let second = set(read.clone(), json!(["read", "manage"])).await;
        assert_eq!(second, (ok, json!(["read", "request", "manage"])));
        let third = set(json!(["read", "request"]), read.clone()).await;
        assert_eq!(third, (ok, json!(["read", "manage"])));
        set(json!(["manage"]), json!(["read"])).await;
        let none = set(read, json!(["request"])).await;
        assert_eq!(none, (ok, json!(["request"])));
        let (status, _) = set(json!(["request", "read"]), json!(["read"])).await;
        assert_eq!(status, StatusCode::CONFLICT, "none would be left");
    }

    /// Revoked or past its end, it takes no scope, and the refusal names it.
    #[tokio::test]
    async fn an_ended_token_is_refused_by_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let input = json!({"name": "Script", "scopes": ["read"], "lifetime": "1h"});
        let mut ids = Vec::new();
        for _ in 0..2 {
            let made = login
                .operation("token_add", &login.session, input.clone())
                .await;
            ids.push(made.json()["token"]["id"].clone());
        }
        let revoked = json!({"token_id": ids[0]});
        login
            .operation("token_remove", &login.session, revoked)
            .await;
        login.clock.fetch_add(3_600, Ordering::Relaxed);
        for id in ids {
            for (name, input) in [
                ("token_set", json!({"token_id": id, "scopes": ["manage"]})),
                ("token_remove", json!({"token_id": id})),
            ] {
                let reply = login.operation(name, &login.session, input).await;
                assert_eq!(reply.status, StatusCode::CONFLICT, "{name}: {}", reply.body);
                assert!(reply.body.contains("Script"), "{}", reply.body);
            }
        }
    }

    /// A lifetime past the year 9999 is long, but an end all the same.
    #[tokio::test]
    async fn a_token_with_a_lifetime_always_ends() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let input = json!({"name": "Long", "scopes": ["delete"], "lifetime": "99999999d"});
        let made = login.operation("token_add", &login.session, input).await;
        assert_eq!(made.status, StatusCode::OK, "{}", made.body);
        assert!(made.json()["token"]["expires_at"].is_string());
    }

    /// One a person made ends as an agent's does, unless it only reads `/metrics`.
    #[tokio::test]
    async fn a_made_token_ends_after_the_token_lifetime() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let input = json!({"name": "Script", "scopes": ["read", "metrics"]});
        let made = login.operation("token_add", &login.session, input).await;
        let ends = date::timestamp(login.clock.load(Ordering::Relaxed) + 90 * 86_400);
        assert_eq!(made.json()["token"]["expires_at"], json!(ends));
    }

    /// With a lifetime it takes them: the end is what counts.
    #[tokio::test]
    async fn a_token_that_never_ends_gains_no_scope() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        for (lifetime, status) in [
            (Value::Null, StatusCode::CONFLICT),
            (json!("7d"), StatusCode::OK),
        ] {
            let input = json!({"name": "One", "scopes": ["metrics"], "lifetime": lifetime});
            let made = login.operation("token_add", &login.session, input).await;
            let id = made.json()["token"]["id"].clone();
            for scopes in [json!(["read", "metrics"]), json!(["read"])] {
                let input = json!({"token_id": id, "scopes": scopes});
                let set = login.operation("token_set", &login.session, input).await;
                assert_eq!(set.status, status, "{lifetime} {scopes}: {}", set.body);
            }
        }
    }

    /// One from before scopes has no `token_scope` row, and its JWT another `aud`: either
    /// alone keeps it out.
    #[tokio::test]
    async fn a_token_from_before_scopes_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let token = login.token().await;
        store(&dir)
            .call(|c| Ok(c.execute("DELETE FROM token_scope", [])?))
            .await
            .unwrap();
        for path in [bowerbird_http::rest::OPERATIONS_PATH, "/metrics"] {
            let reply = send(&login.app, "GET", path, Some(&token), None).await;
            assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{path}");
        }
        assert_eq!(login.mcp(Some(&token)).await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(login.tokens().await, json!([]), "nor listed");
        for aud in ["mcp", "metrics"] {
            let old = json!({"aud": aud, "sub": UserId::generate(),
                "jti": bowerbird_core::id::TokenId::generate(), "exp": 1});
            assert!(serde_json::from_value::<Claims>(old).is_err(), "{aud}");
        }
    }

    #[tokio::test]
    async fn the_last_user_cannot_be_removed() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let ada = json!({"email": ADA});
        let reply = login
            .operation("user_remove", &login.session, ada.clone())
            .await;
        assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.body);
        let bob = json!({"email": "bob@example.com", "password": "bobs horse"});
        let added = login.operation("user_add", &login.session, bob).await;
        assert_eq!(added.status, StatusCode::OK, "{}", added.body);
        let reply = login.operation("user_remove", &login.session, ada).await;
        assert_eq!(reply.status, StatusCode::OK, "one of two: {}", reply.body);
    }

    /// The history names who added or changed a user, and the user as named before the
    /// change, never a password.
    #[tokio::test]
    async fn adding_or_changing_a_user_logs_who_did_it() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let ada = send(&login.app, "GET", SESSION_PATH, Some(&login.session), None)
            .await
            .json()["user"]["id"]
            .clone();
        let bob =
            json!({"email": "bob@example.com", "display_name": "Robert", "password": "bobs horse"});
        let bob = login
            .operation("user_add", &login.session, bob)
            .await
            .json()["id"]
            .clone();
        for input in [
            json!({"email": "bob@example.com", "display_name": "Bob"}),
            json!({"password": "new white horse", "current_password": "correct horse"}),
        ] {
            let reply = login.operation("user_set", &login.session, input).await;
            assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        }

        let query = event_log::Recent {
            limit: 10,
            ..event_log::Recent::default()
        };
        let events = store(&dir)
            .call(move |connection| event_log::recent(connection, &query))
            .await
            .unwrap()
            .items;
        let logged: Vec<Value> = events
            .iter()
            .rev()
            .map(|event| serde_json::to_value(&event.event).unwrap())
            .collect();
        assert_eq!(
            logged,
            [
                json!({"name": "user.added", "by": ada, "user_id": bob, "user": "bob@example.com",
                    "user_name": "Robert"}),
                json!({"name": "user.changed", "by": ada, "user_id": bob, "user": "bob@example.com",
                    "user_name": "Robert", "display_name": "Bob", "password": false}),
                json!({"name": "user.changed", "by": ada, "user_id": ada, "user": ADA, "user_name": "ada",
                    "display_name": null, "password": true}),
            ]
        );
        let bodies = serde_json::to_string(&logged).unwrap();
        for password in ["bobs horse", "new white horse", "correct horse"] {
            assert!(!bodies.contains(password), "no password logged");
        }
    }

    /// OIDC whose client secret is unset offers no button and cannot start.
    /// Once the page seals it, with no restart, the next sign-on sends it.
    #[tokio::test]
    async fn single_sign_on_waits_for_its_client_secret_and_the_next_sign_on_sends_it() {
        use base64::Engine as _;
        let issuer = issuer("Ada@Example.com").await;
        let url = issuer.lock().unwrap().url.clone();
        let dir = tempfile::tempdir().unwrap();
        let auth = started(oidc_settings(&url), &dir).await;
        let app = app(&auth);
        let state = send(&app, "GET", SESSION_PATH, None, None).await.json();
        assert_eq!(state["oidc"], Value::Null, "no button: {state}");
        let start = send(&app, "GET", oidc::START_PATH, None, None).await;
        assert_eq!(start.status, StatusCode::NOT_FOUND);

        let name = SecretName::try_new("auth.oidc.client_secret").unwrap();
        let value = Plaintext::new("typed-on-the-page".to_owned());
        secrets(&dir).set(name, value).await.unwrap();
        let state = send(&app, "GET", SESSION_PATH, None, None).await.json();
        assert_eq!(state["oidc"], json!("Example"));
        assert_eq!(oidc_sign_in(&app, &issuer).await.status, StatusCode::OK);
        let sent = issuer.lock().unwrap().authorization.clone().unwrap();
        let basic = base64::engine::general_purpose::STANDARD.encode("bowerbird:typed-on-the-page");
        assert_eq!(sent, format!("Basic {basic}"));
    }

    /// Every address MCP login states starts with `server.public_url`, whatever host
    /// the request came in under.
    #[tokio::test]
    async fn every_address_mcp_login_states_starts_with_the_dns_name_whatever_the_host() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let elsewhere = |request: axum::http::request::Builder| {
            request
                .header(header::HOST, "elsewhere.example:8080")
                .body(Body::empty())
                .unwrap()
        };
        let mut addresses: Vec<String> = Vec::new();
        for path in [
            mcp_login::PROTECTED_RESOURCE_PATH,
            mcp_login::AUTHORIZATION_SERVER_PATH,
        ] {
            let response = login.app.clone().oneshot(elsewhere(Request::get(path)));
            let response = response.await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{path}");
            let body = axum::body::to_bytes(response.into_body(), usize::MAX);
            let metadata: Value = serde_json::from_slice(&body.await.unwrap()).unwrap();
            let text = metadata.to_string();
            let found = text.split('"').filter(|piece| piece.contains("://"));
            addresses.extend(found.map(str::to_owned));
        }
        let response = login
            .app
            .clone()
            .oneshot(elsewhere(Request::post(mcp_login::MCP_PATH)));
        let response = response.await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let challenge = response.headers()[header::WWW_AUTHENTICATE]
            .to_str()
            .unwrap();
        addresses.extend(
            challenge
                .split('"')
                .filter(|piece| piece.contains("://"))
                .map(str::to_owned),
        );
        let listed = login
            .operation("token_list", &login.session, json!({}))
            .await
            .json();
        addresses.push(listed["mcp_url"].as_str().unwrap().to_owned());
        // The resource, the authorization server, the issuer, two endpoints, the pointer
        // to the metadata and the MCP address.
        assert_eq!(addresses.len(), 7, "{addresses:?}");
        for address in &addresses {
            assert!(
                address == PUBLIC_URL || address.starts_with(&format!("{PUBLIC_URL}/")),
                "{address}"
            );
        }
    }

    /// Without `server.public_url` MCP login is off, as before: no metadata and no MCP
    /// address.
    #[tokio::test]
    async fn without_a_dns_name_mcp_login_states_no_address() {
        let dir = tempfile::tempdir().unwrap();
        let auth = started(AuthSettings::default(), &dir).await;
        let app = app(&auth);
        for path in [
            mcp_login::PROTECTED_RESOURCE_PATH,
            mcp_login::AUTHORIZATION_SERVER_PATH,
        ] {
            assert_eq!(
                send(&app, "GET", path, None, None).await.status,
                StatusCode::NOT_FOUND
            );
        }
        assert!(auth.mcp_login().is_none());
    }

    /// Removed, a person comes back through OIDC only once `user_add` adds them.
    #[tokio::test]
    async fn a_removed_oidc_user_stays_removed_until_added_again() {
        let issuer = issuer("eve@example.com").await;
        let url = issuer.lock().unwrap().url.clone();
        let dir = tempfile::tempdir().unwrap();
        let auth = oidc_auth(&dir, &url).await;
        let app = app(&auth);
        let owner = auth
            .setup(ADA.parse().unwrap(), None, "correct horse".into())
            .await
            .unwrap()
            .unwrap();
        let owner = auth.verify(&owner).await.unwrap().unwrap();
        oidc_sign_in(&app, &issuer).await.session();
        let by = owner.clone();
        store(&dir)
            .call(move |c| crate::user::remove(c, &"eve@example.com".parse().unwrap(), &by))
            .await
            .unwrap();
        let back = oidc_sign_in(&app, &issuer).await;
        assert_eq!(back.status, StatusCode::FORBIDDEN, "{}", back.body);
        let added = json!({"email": "eve@example.com"});
        let mut registry = Registry::default();
        crate::operations::register(&mut registry, &auth).unwrap();
        let context = bowerbird_core::CallContext { caller: owner };
        registry.call(context, "user_add", added).await.unwrap();
        oidc_sign_in(&app, &issuer).await.session();
    }

    /// A code allowed before a password change must not become a Token after it.
    #[tokio::test]
    async fn a_new_password_ends_codes_not_yet_redeemed() {
        let dir = tempfile::tempdir().unwrap();
        let login = login(&dir).await;
        let code = login.code().await;
        let changed = login
            .operation(
                "user_set",
                &login.session,
                json!({"password": "new white horse", "current_password": "correct horse"}),
            )
            .await;
        assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
        let late = login.exchange(&code, VERIFIER, REDIRECT).await;
        assert_eq!(late.status, StatusCode::BAD_REQUEST, "issued a token");
    }
}

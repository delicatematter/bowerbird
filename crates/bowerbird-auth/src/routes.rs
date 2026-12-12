//! The HTTP side: the layer that resolves a Caller, and the routes the UI signs in with.

use axum::body::Bytes;
use axum::extract::{Query, Request, State};
use axum::http::StatusCode;
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bowerbird_core::{ErrorKind, OperationError};
use bowerbird_rest::ApiError;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use url::form_urlencoded;

use crate::auth::{Auth, AuthError, Credential};
use crate::oidc::{self, Pending};
use crate::operations;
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

/// Every route that answers without a Session or Token. Only [`SETUP_PATH`] adds anything
/// but a Session; a test in `bowerbird::serve` holds this list fixed.
pub const ANONYMOUS_PATHS: &[&str] = &[
    SESSION_PATH,
    SETUP_PATH,
    SIGN_IN_PATH,
    SIGN_OUT_PATH,
    oidc::START_PATH,
    oidc::CALLBACK_PATH,
];
/// The UI's sign-in page, where a failed OIDC sign-in lands with `?error=`.
const SIGN_IN_PAGE: &str = "/sign-in";
const SESSION_COOKIE: &str = "bowerbird_session";
const OIDC_COOKIE: &str = "bowerbird_oidc";
/// Long enough to type a password and pass a second factor at the provider.
const OIDC_COOKIE_SECONDS: u32 = 600;

/// Signing in, out and setting up. Mount outside [`authenticate`], or nobody could reach
/// them.
pub fn router(auth: Auth) -> Router {
    Router::new()
        .route(SESSION_PATH, get(session))
        .route(SETUP_PATH, post(setup))
        .route(SIGN_IN_PATH, post(sign_in))
        .route(SIGN_OUT_PATH, post(sign_out))
        .route(oidc::START_PATH, get(oidc_start))
        .route(oidc::CALLBACK_PATH, get(oidc_callback))
        .with_state(auth)
}

/// Puts the [`Caller`] in the request extensions: a bearer Token or a Session cookie signs
/// in. Without one, or with one that fails, the request is refused.
pub async fn authenticate(State(auth): State<Auth>, mut request: Request, next: Next) -> Response {
    let caller = match credential(request.headers()) {
        Some(credential) => match auth.verify(&credential).await {
            Ok(Some(caller)) => caller,
            Ok(None) => {
                return refuse(
                    "the credential is unknown, revoked or expired",
                    SIGN_IN_HINT,
                );
            }
            Err(error) => return failure(error.into()),
        },
        None => match auth.setup_needed().await {
            Ok(true) => return refuse("set up first", SETUP_HINT),
            Ok(false) => return refuse("sign in first", SIGN_IN_HINT),
            Err(error) => return failure(error.into()),
        },
    };
    request.extensions_mut().insert(caller);
    next.run(request).await
}

fn credential(headers: &HeaderMap) -> Option<Credential> {
    if let Some(value) = bowerbird_rest::bearer_token(headers) {
        return Some(Credential::Token(TokenValue::new(value)));
    }
    cookie(headers, SESSION_COOKIE).map(|value| Credential::Session(TokenValue::new(value)))
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let pairs = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'));
    for pair in pairs {
        if let Some((key, value)) = pair.trim().split_once('=')
            && key == name
        {
            return Some(value);
        }
    }
    None
}

const SIGN_IN_HINT: &str = "send Authorization: Bearer <Token>; token_add creates one";
const SETUP_HINT: &str = "open the setup page, /setup in a browser, to create the first user; \
                          an install with a shell can run bowerbird user-add instead";

fn refuse(message: &str, hint: &str) -> Response {
    let error = OperationError::new(ErrorKind::Unauthenticated, message).with_hint(hint);
    let mut response = ApiError(error).into_response();
    response
        .headers_mut()
        .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    response
}

// Not an operation call, so the registry does not log it: do it here.
fn failure(error: OperationError) -> Response {
    tracing::error!(%error, "authenticating a request failed");
    ApiError(error).into_response()
}

/// A `Set-Cookie` value. Lax, not Strict: the browser must send the OIDC cookie on the
/// provider's redirect back, and a link into the UI from elsewhere should stay signed in.
fn set_cookie(auth: &Auth, name: &str, value: &str, path: &str, max_age: u64) -> String {
    let secure = if auth.secure_cookies() {
        "; Secure"
    } else {
        ""
    };
    format!("{name}={value}; Path={path}; Max-Age={max_age}; HttpOnly; SameSite=Lax{secure}")
}

fn session_cookie(auth: &Auth, value: &TokenValue) -> (header::HeaderName, String) {
    let seconds = u64::from(auth.session_days()) * 24 * 60 * 60;
    (
        header::SET_COOKIE,
        set_cookie(auth, SESSION_COOKIE, value.expose(), "/", seconds),
    )
}

/// What the UI needs before it can show anything.
#[derive(Debug, Serialize)]
struct SessionState {
    /// No user exists: only setup, or a first OIDC sign-in, works.
    setup: bool,
    /// Email and password sign-in is on.
    password: bool,
    /// The OIDC provider's name, when OIDC sign-in is on.
    oidc: Option<String>,
    /// Who the Session cookie signs in as.
    user: Option<User>,
}

async fn session(State(auth): State<Auth>, headers: HeaderMap) -> Response {
    let setup = match auth.setup_needed().await {
        Ok(setup) => setup,
        Err(error) => return failure(error.into()),
    };
    let user = match cookie(&headers, SESSION_COOKIE) {
        Some(value) => match auth.session_user(&TokenValue::new(value)).await {
            Ok(user) => user,
            Err(error) => return failure(error.into()),
        },
        None => None,
    };
    let state = SessionState {
        setup,
        password: auth.password(),
        oidc: auth.oidc().map(|oidc| oidc.provider_name().to_owned()),
        user,
    };
    ([(header::CACHE_CONTROL, "no-store")], Json(state)).into_response()
}

/// Parsed here rather than by axum's `Json`, so a bad body gets the error envelope.
/// Requiring `application/json` forces a CORS preflight; without it any page a LAN user
/// visits could post a text/plain body to claim a fresh instance, or sign them in as the
/// attacker.
fn body<T: DeserializeOwned>(headers: &HeaderMap, body: &Bytes) -> Result<T, ApiError> {
    let json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"));
    if !json {
        return Err(OperationError::new(
            ErrorKind::InvalidInput,
            "send the body as Content-Type: application/json",
        )
        .into());
    }
    serde_json::from_slice(body)
        .map_err(|error| OperationError::new(ErrorKind::InvalidInput, error.to_string()).into())
}

fn signed_in(auth: &Auth, value: &TokenValue) -> Response {
    ([session_cookie(auth, value)], StatusCode::NO_CONTENT).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetupInput {
    email: Email,
    #[serde(default)]
    display_name: Option<String>,
    password: String,
}

async fn setup(
    State(auth): State<Auth>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Response, ApiError> {
    let input: SetupInput = body(&headers, &bytes)?;
    let display_name = input
        .display_name
        .map(|name| operations::non_empty("display_name", &name))
        .transpose()?;
    operations::password_given(&input.password)?;
    let email = input.email.clone();
    match auth.setup(input.email, display_name, input.password).await {
        Ok(Some(value)) => {
            tracing::info!(%email, "set up with the first user");
            Ok(signed_in(&auth, &value))
        }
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
    password: String,
}

async fn sign_in(
    State(auth): State<Auth>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Response, ApiError> {
    let input: SignInInput = body(&headers, &bytes)?;
    let email = input.email.clone();
    match auth.sign_in(input.email, input.password).await {
        Ok(Some(value)) => {
            tracing::info!(%email, "signed in");
            Ok(signed_in(&auth, &value))
        }
        Ok(None) => {
            // No email: people type their password into it.
            tracing::warn!("sign-in refused");
            Err(OperationError::new(ErrorKind::Unauthenticated, "wrong email or password").into())
        }
        Err(error) => Err(fail(error)),
    }
}

fn fail(error: AuthError) -> ApiError {
    tracing::error!(%error, "sign-in failed");
    ApiError(error.into())
}

async fn sign_out(State(auth): State<Auth>, headers: HeaderMap) -> Response {
    if let Some(value) = cookie(&headers, SESSION_COOKIE)
        && let Err(error) = auth.end_session(&TokenValue::new(value)).await
    {
        return failure(error.into());
    }
    let clear = set_cookie(&auth, SESSION_COOKIE, "", "/", 0);
    ([(header::SET_COOKIE, clear)], StatusCode::NO_CONTENT).into_response()
}

async fn oidc_start(State(auth): State<Auth>) -> Response {
    let Some(oidc) = auth.oidc() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match oidc.start().await {
        Ok(started) => (
            [(
                header::SET_COOKIE,
                set_cookie(
                    &auth,
                    OIDC_COOKIE,
                    &started.pending.to_cookie(),
                    oidc::START_PATH,
                    OIDC_COOKIE_SECONDS.into(),
                ),
            )],
            Redirect::to(started.url.as_str()),
        )
            .into_response(),
        Err(error) => back_to_sign_in(&error_message(error)),
    }
}

#[derive(Deserialize)]
struct Callback {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

async fn oidc_callback(
    State(auth): State<Auth>,
    headers: HeaderMap,
    Query(callback): Query<Callback>,
) -> Response {
    let Some(oidc) = auth.oidc() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let pending = cookie(&headers, OIDC_COOKIE).and_then(Pending::from_cookie);
    let mut response = match (callback, pending) {
        (
            Callback {
                error: Some(error), ..
            },
            _,
        ) => back_to_sign_in(&format!("The provider refused: {error}.")),
        (
            Callback {
                code: Some(code),
                state: Some(state),
                ..
            },
            Some(pending),
        ) if state == pending.state() => match finish(&auth, oidc, &pending, &code).await {
            Ok(value) => ([session_cookie(&auth, &value)], Redirect::to("/")).into_response(),
            Err(error) => back_to_sign_in(&error_message(error)),
        },
        _ => back_to_sign_in("That sign-in expired or came from elsewhere. Try again."),
    };
    // Single use: a replayed callback finds no pending sign-in.
    let clear = set_cookie(&auth, OIDC_COOKIE, "", oidc::START_PATH, 0);
    if let Ok(clear) = HeaderValue::try_from(clear) {
        response.headers_mut().append(header::SET_COOKIE, clear);
    }
    response
}

async fn finish(
    auth: &Auth,
    oidc: &oidc::Oidc,
    pending: &Pending,
    code: &str,
) -> Result<TokenValue, AuthError> {
    let email = oidc.finish(pending, code).await?;
    let user_id = auth.oidc_user(email.clone()).await?;
    tracing::info!(%email, "signed in through OIDC");
    auth.start_session(user_id).await
}

fn error_message(error: AuthError) -> String {
    if let AuthError::Refused(message) = error {
        tracing::warn!(message, "OIDC sign-in refused");
        return message;
    }
    tracing::error!(%error, "OIDC sign-in failed");
    "Signing in failed on our side; the server log says why.".to_owned()
}

fn back_to_sign_in(message: &str) -> Response {
    let query: String = form_urlencoded::Serializer::new(String::new())
        .append_pair("error", message)
        .finish();
    Redirect::to(&format!("{SIGN_IN_PAGE}?{query}")).into_response()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use axum::body::Body;
    use axum::extract::Extension;
    use axum::middleware;
    use bowerbird_core::Caller;
    use bowerbird_store::{Store, StoreSettings};
    use serde_json::{Value, json};
    use tower::ServiceExt as _;

    use super::*;
    use crate::auth_settings::{AuthSettings, OidcSettings};
    use crate::value::base64url;

    fn headers(pairs: &[(header::HeaderName, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.append(name, HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    #[test]
    fn cookie_finds_the_exact_name_across_headers() {
        let headers = headers(&[
            (header::COOKIE, "a=1; bowerbird_session_x=no"),
            (header::COOKIE, "b=2;bowerbird_session=yes; c=3"),
        ]);
        assert_eq!(cookie(&headers, SESSION_COOKIE), Some("yes"));
        assert_eq!(cookie(&headers, "c"), Some("3"));
        let prefix_only = self::headers(&[(header::COOKIE, "bowerbird_session_x=no")]);
        assert_eq!(cookie(&prefix_only, SESSION_COOKIE), None);
    }

    #[test]
    fn bearer_wins_over_the_cookie_in_any_case() {
        let both = headers(&[
            (header::AUTHORIZATION, "bearer bbt_x"),
            (header::COOKIE, "bowerbird_session=s"),
        ]);
        assert!(matches!(credential(&both), Some(Credential::Token(t)) if t.expose() == "bbt_x"));
        let cookie_only = headers(&[(header::COOKIE, "bowerbird_session=s")]);
        assert!(
            matches!(credential(&cookie_only), Some(Credential::Session(t)) if t.expose() == "s")
        );
        let basic = headers(&[(header::AUTHORIZATION, "Basic YTpi")]);
        assert!(credential(&basic).is_none());
    }

    async fn whoami(Extension(caller): Extension<Caller>) -> String {
        format!("{caller:?}")
    }

    fn store(dir: &tempfile::TempDir) -> Store {
        Store::new(
            StoreSettings {
                path: dir.path().join("test.db"),
            },
            &[crate::MIGRATIONS],
        )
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
        headers: HeaderMap,
        body: String,
    }

    impl Reply {
        fn cookie(&self, name: &str) -> Option<String> {
            self.headers
                .get_all(header::SET_COOKIE)
                .iter()
                .filter_map(|value| value.to_str().ok())
                .find_map(|value| {
                    let pair = value.split(';').next()?;
                    let (key, value) = pair.split_once('=')?;
                    (key == name && !value.is_empty()).then(|| value.to_owned())
                })
        }

        fn location(&self) -> &str {
            self.headers
                .get(header::LOCATION)
                .unwrap()
                .to_str()
                .unwrap()
        }

        fn json(&self) -> Value {
            serde_json::from_str(&self.body).unwrap()
        }
    }

    async fn send(
        app: &Router,
        method: &str,
        path: &str,
        headers: &[(header::HeaderName, String)],
        body: Option<Value>,
    ) -> Reply {
        let mut request = Request::builder().method(method).uri(path);
        if body.is_some() && !headers.iter().any(|(name, _)| name == header::CONTENT_TYPE) {
            request = request.header(header::CONTENT_TYPE, "application/json");
        }
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let body = body.map_or(Body::empty(), |body| Body::from(body.to_string()));
        let response = app
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        Reply {
            status,
            headers,
            body: String::from_utf8(body.to_vec()).unwrap(),
        }
    }

    fn with_session(value: &str) -> Vec<(header::HeaderName, String)> {
        vec![(header::COOKIE, format!("{SESSION_COOKIE}={value}"))]
    }

    #[tokio::test]
    async fn setup_first_then_sign_in() {
        let dir = tempfile::tempdir().unwrap();
        let auth = Auth::new(AuthSettings::default(), store(&dir)).unwrap();
        let app = app(&auth);

        let state = send(&app, "GET", SESSION_PATH, &[], None).await.json();
        assert_eq!(state["setup"], json!(true));
        assert_eq!(state["user"], Value::Null);
        let refused = send(&app, "GET", "/api/x", &[], None).await;
        assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
        assert!(refused.body.contains("set up first"), "{}", refused.body);
        let forged = [(header::AUTHORIZATION, "Bearer bbt_forged".to_owned())];
        let forged = send(&app, "GET", "/api/x", &forged, None).await;
        assert_eq!(forged.status, StatusCode::UNAUTHORIZED);

        let empty = json!({"email": "ada@example.com", "password": ""});
        let empty = send(&app, "POST", SETUP_PATH, &[], Some(empty)).await;
        assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
        let input =
            json!({"email": "Ada@Example.com", "display_name": "Ada", "password": "correct horse"});
        let plain = [(header::CONTENT_TYPE, "text/plain".to_owned())];
        let plain = send(&app, "POST", SETUP_PATH, &plain, Some(input.clone())).await;
        assert_eq!(
            plain.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "a cross-site simple request cannot set up"
        );
        let done = send(&app, "POST", SETUP_PATH, &[], Some(input.clone())).await;
        assert_eq!(done.status, StatusCode::NO_CONTENT, "{}", done.body);
        let session = done.cookie(SESSION_COOKIE).unwrap();
        let again = send(&app, "POST", SETUP_PATH, &[], Some(input)).await;
        assert_eq!(again.status, StatusCode::CONFLICT, "setup runs once");

        let state = send(&app, "GET", SESSION_PATH, &with_session(&session), None)
            .await
            .json();
        assert_eq!(state["setup"], json!(false));
        assert_eq!(state["user"]["email"], json!("ada@example.com"));
        assert_eq!(state["user"]["display_name"], json!("Ada"));
        let refused = send(&app, "GET", "/api/x", &[], None).await;
        assert!(refused.body.contains("sign in first"), "{}", refused.body);
        let ok = send(&app, "GET", "/api/x", &with_session(&session), None).await;
        assert_eq!(ok.status, StatusCode::OK);
        assert!(ok.body.starts_with("User("), "{}", ok.body);

        let wrong = json!({"email": "ada@example.com", "password": "wrong horse"});
        let wrong = send(&app, "POST", SIGN_IN_PATH, &[], Some(wrong)).await;
        assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
        let right = json!({"email": "ada@example.com", "password": "correct horse"});
        let right = send(&app, "POST", SIGN_IN_PATH, &[], Some(right)).await;
        assert_eq!(right.status, StatusCode::NO_CONTENT);
        let second = right.cookie(SESSION_COOKIE).unwrap();

        let out = send(&app, "POST", SIGN_OUT_PATH, &with_session(&second), None).await;
        assert_eq!(out.status, StatusCode::NO_CONTENT);
        let gone = send(&app, "GET", "/api/x", &with_session(&second), None).await;
        assert_eq!(gone.status, StatusCode::UNAUTHORIZED, "signed out");
    }

    #[derive(Default)]
    struct Issuer {
        url: String,
        /// The nonce of the sign-in under way, echoed into the ID token.
        nonce: Option<String>,
        email: String,
    }

    /// A provider with discovery and a token endpoint; the browser's visit to its
    /// authorization endpoint is skipped by calling the callback directly.
    async fn issuer(email: &str) -> Arc<Mutex<Issuer>> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let issuer = Arc::new(Mutex::new(Issuer {
            url,
            nonce: None,
            email: email.to_owned(),
        }));
        let discovery = {
            let issuer = Arc::clone(&issuer);
            move || async move {
                let url = issuer.lock().unwrap().url.clone();
                Json(json!({
                    "issuer": url,
                    "authorization_endpoint": format!("{url}/authorize"),
                    "token_endpoint": format!("{url}/token"),
                }))
            }
        };
        let token = {
            let issuer = Arc::clone(&issuer);
            move || async move {
                let issuer = issuer.lock().unwrap();
                let claims = json!({
                    "iss": issuer.url,
                    "sub": "provider-subject",
                    "aud": "bowerbird",
                    "exp": u64::MAX / 2,
                    "nonce": issuer.nonce,
                    "email": issuer.email,
                    "email_verified": true,
                });
                let jwt = format!("e30.{}.sig", base64url(claims.to_string().as_bytes()));
                Json(json!({"id_token": jwt, "token_type": "Bearer"}))
            }
        };
        let routes = Router::new()
            .route("/.well-known/openid-configuration", get(discovery))
            .route("/token", post(token));
        tokio::spawn(async move { axum::serve(listener, routes).await });
        issuer
    }

    fn oidc_auth(dir: &tempfile::TempDir, issuer: &str) -> Auth {
        let settings = AuthSettings {
            public_url: Some("http://127.0.0.1:7979".into()),
            password: false,
            oidc: Some(OidcSettings {
                issuer: issuer.to_owned(),
                client_id: "bowerbird".into(),
                // Secret has no constructor outside settings loading; PATH is always set.
                client_secret: serde_json::from_str(r#"{"env":"PATH"}"#).unwrap(),
                provider_name: "Stub".into(),
                allowed_domains: vec!["example.com".into()],
            }),
            ..AuthSettings::default()
        };
        Auth::new(settings, store(dir)).unwrap()
    }

    async fn oidc_sign_in(app: &Router, issuer: &Mutex<Issuer>) -> Reply {
        let started = send(app, "GET", oidc::START_PATH, &[], None).await;
        assert_eq!(started.status, StatusCode::SEE_OTHER);
        let authorize = url::Url::parse(started.location()).unwrap();
        let query = |name: &str| {
            authorize
                .query_pairs()
                .find(|(key, _)| key == name)
                .unwrap()
                .1
                .into_owned()
        };
        issuer.lock().unwrap().nonce = Some(query("nonce"));
        let pending = started.cookie(OIDC_COOKIE).unwrap();
        let callback = format!("{}?code=c&state={}", oidc::CALLBACK_PATH, query("state"));
        let cookie = [(header::COOKIE, format!("{OIDC_COOKIE}={pending}"))];
        send(app, "GET", &callback, &cookie, None).await
    }

    #[tokio::test]
    async fn a_first_oidc_sign_in_adds_its_user_and_ends_setup() {
        let issuer = issuer("Ada@Example.com").await;
        let url = issuer.lock().unwrap().url.clone();
        let dir = tempfile::tempdir().unwrap();
        let auth = oidc_auth(&dir, &url);
        let app = app(&auth);

        let state = send(&app, "GET", SESSION_PATH, &[], None).await.json();
        assert_eq!(state["setup"], json!(true), "no user yet");
        assert_eq!(state["password"], json!(false));
        assert_eq!(state["oidc"], json!("Stub"));
        let password = json!({"email": "ada@example.com", "password": "correct horse"});
        let password = send(&app, "POST", SIGN_IN_PATH, &[], Some(password)).await;
        assert_eq!(password.status, StatusCode::UNAUTHORIZED, "password is off");
        let setup = json!({"email": "ada@example.com", "password": "correct horse"});
        let setup = send(&app, "POST", SETUP_PATH, &[], Some(setup)).await;
        assert_eq!(setup.status, StatusCode::FORBIDDEN, "so is setting one up");

        let back = oidc_sign_in(&app, &issuer).await;
        assert_eq!(back.location(), "/");
        let session = back.cookie(SESSION_COOKIE).unwrap();
        let state = send(&app, "GET", SESSION_PATH, &with_session(&session), None)
            .await
            .json();
        assert_eq!(state["user"]["email"], json!("ada@example.com"));
        assert_eq!(state["user"]["display_name"], Value::Null, "asked next");
        assert_eq!(state["setup"], json!(false));

        issuer.lock().unwrap().email = "eve@example.org".into();
        let refused = oidc_sign_in(&app, &issuer).await;
        assert!(refused.location().starts_with("/sign-in?error="));
        assert!(
            refused.cookie(SESSION_COOKIE).is_none(),
            "domain not allowed"
        );
    }
}

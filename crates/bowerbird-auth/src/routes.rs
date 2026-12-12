//! The HTTP side: the layer that resolves a Caller, and the routes the UI signs in with.

use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bowerbird_core::{ErrorKind, OperationError};
use bowerbird_rest::ApiError;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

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

/// Signing in, out and setting up. Mount outside [`authenticate`], or nobody could reach
/// them.
pub fn router(auth: Auth) -> Router {
    Router::new()
        .route(SESSION_PATH, get(session))
        .route(SETUP_PATH, post(setup))
        .route(SIGN_IN_PATH, post(sign_in))
        .route(SIGN_OUT_PATH, post(sign_out))
        .route(oidc::START_PATH, get(oidc_start))
        .route(oidc::CALLBACK_PATH, post(oidc_finish))
        .with_state(auth)
}

/// Puts the [`Caller`] in the request extensions: a bearer Session or Token signs in.
/// Without one, or with one that fails, the request is refused.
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
    bowerbird_rest::bearer_token(headers).map(Credential::bearer)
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

/// What the UI needs before it can show anything.
#[derive(Debug, Serialize)]
struct SessionState {
    /// No user exists: only setup, or a first OIDC sign-in, works.
    setup: bool,
    /// Email and password sign-in is on.
    password: bool,
    /// The OIDC provider's name, when OIDC sign-in is on.
    oidc: Option<String>,
    /// Who the bearer Session signs in as.
    user: Option<User>,
}

async fn session(State(auth): State<Auth>, headers: HeaderMap) -> Response {
    let setup = match auth.setup_needed().await {
        Ok(setup) => setup,
        Err(error) => return failure(error.into()),
    };
    let user = match credential(&headers) {
        Some(credential) => match auth.user(&credential).await {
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
/// Requiring `application/json` forces a CORS preflight, so no page a LAN user visits can
/// set up a fresh instance with a text/plain post.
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

/// The UI keeps `session` in local storage and sends it as `Authorization: Bearer`.
#[derive(Debug, Serialize)]
struct SignedIn {
    session: String,
}

fn signed_in(value: TokenValue) -> Response {
    let body = SignedIn {
        session: value.into_exposed(),
    };
    ([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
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
            Ok(signed_in(value))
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
            Ok(signed_in(value))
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
    if let Some(Credential::Session(value)) = credential(&headers)
        && let Err(error) = auth.end_session(&value).await
    {
        return failure(error.into());
    }
    StatusCode::NO_CONTENT.into_response()
}

/// Where to send the browser, and what its page keeps until the provider sends it back.
#[derive(Debug, Serialize)]
struct OidcStarted {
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
    code: String,
    state: String,
    pending: String,
}

async fn oidc_finish(
    State(auth): State<Auth>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Response, ApiError> {
    let Some(oidc) = auth.oidc() else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let input: OidcFinish = body(&headers, &bytes)?;
    let pending = Pending::decode(&input.pending).filter(|pending| pending.state() == input.state);
    let Some(pending) = pending else {
        return Err(OperationError::new(
            ErrorKind::Unauthenticated,
            "sign-in expired or came from elsewhere",
        )
        .with_hint("try again")
        .into());
    };
    let email = oidc
        .finish(&pending, &input.code)
        .await
        .map_err(oidc_failed)?;
    let user_id = auth.oidc_user(email.clone()).await.map_err(oidc_failed)?;
    tracing::info!(%email, "signed in through OIDC");
    Ok(signed_in(auth.start_session(user_id).await.map_err(fail)?))
}

/// A refusal is shown as it is; anything else only in the log.
fn oidc_failed(error: AuthError) -> ApiError {
    if let AuthError::Refused(message) = &error {
        tracing::warn!(message, "OIDC sign-in refused");
        return ApiError(error.into());
    }
    tracing::error!(%error, "OIDC sign-in failed");
    OperationError::new(ErrorKind::Unavailable, "OIDC sign-in failed")
        .with_hint("the server log says why")
        .into()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use axum::body::Body;
    use axum::extract::Extension;
    use axum::middleware;
    use bowerbird_core::Caller;
    use bowerbird_core::id::UserId;
    use bowerbird_store::Store;
    use serde_json::{Value, json};
    use tower::ServiceExt as _;

    use super::*;
    use crate::auth_settings::{AuthSettings, OidcSettings};
    use crate::session::{SessionClaims, SigningKey, now};
    use crate::value::base64url;

    #[test]
    fn a_token_is_told_from_a_session_by_its_prefix() {
        let headers = |value: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::AUTHORIZATION, HeaderValue::from_str(value).unwrap());
            headers
        };
        let token = credential(&headers("bearer bbt_x"));
        assert!(
            matches!(token, Some(Credential::Token(t)) if t.expose() == "bbt_x"),
            "any case"
        );
        let session = credential(&headers("Bearer a.b.c"));
        assert!(
            matches!(session, Some(Credential::Session(t)) if t.expose() == "a.b.c"),
            "a JWT"
        );
        assert!(credential(&headers("Basic YTpi")).is_none(), "not a bearer");
    }

    async fn whoami(Extension(caller): Extension<Caller>) -> String {
        format!("{caller:?}")
    }

    fn store(dir: &tempfile::TempDir) -> Store {
        Store::new(dir.path().join("test.db"), &[crate::MIGRATIONS])
    }

    async fn started(settings: AuthSettings, dir: &tempfile::TempDir) -> Auth {
        let auth = Auth::new(settings, store(dir)).unwrap();
        auth.load_key().await.unwrap();
        auth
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
        let forged = send(&app, "GET", "/api/x", Some("bbt_forged"), None).await;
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
            StatusCode::UNPROCESSABLE_ENTITY,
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

    #[tokio::test]
    async fn sign_out_ends_that_session_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (_, app, first) = ada(&dir).await;
        let second = sign_in(&app).await;
        let out = send(&app, "POST", SIGN_OUT_PATH, Some(&second), None).await;
        assert_eq!(out.status, StatusCode::NO_CONTENT);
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
        let key = auth.key_path();
        drop(auth);
        let restarted = started(AuthSettings::default(), &dir).await;
        assert_eq!(status(&app(&restarted), &session).await, StatusCode::OK);

        std::fs::write(&key, [7; 32]).unwrap();
        let rekeyed = started(AuthSettings::default(), &dir).await;
        assert_eq!(
            status(&app(&rekeyed), &session).await,
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn two_starts_at_once_make_one_key() {
        for _ in 0..20 {
            let dir = tempfile::tempdir().unwrap();
            let first = Auth::new(AuthSettings::default(), store(&dir)).unwrap();
            let second = Auth::new(AuthSettings::default(), store(&dir)).unwrap();
            let (a, b) = tokio::join!(first.load_key(), second.load_key());
            a.unwrap();
            b.unwrap();
            let input = json!({"email": ADA, "password": "correct horse"});
            let session = send(&app(&first), "POST", SETUP_PATH, None, Some(input))
                .await
                .session();
            assert_eq!(status(&app(&second), &session).await, StatusCode::OK);
            let other = sign_in(&app(&second)).await;
            assert_eq!(status(&app(&first), &other).await, StatusCode::OK);
            let files: Vec<_> = std::fs::read_dir(dir.path())
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .filter(|name| name.to_string_lossy().contains("session.key"))
                .collect();
            assert_eq!(files.len(), 1, "{files:?}");
        }
    }

    #[tokio::test]
    async fn a_key_file_of_the_wrong_size_stops_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let auth = Auth::new(AuthSettings::default(), store(&dir)).unwrap();
        std::fs::write(auth.key_path(), b"short").unwrap();
        let error = auth.load_key().await.unwrap_err().to_string();
        assert!(
            error.contains("test.db-session.key"),
            "names the path: {error}"
        );
    }

    #[tokio::test]
    async fn a_made_key_file_is_the_owners_alone() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let (auth, _, _) = ada(&dir).await;
        let mode = std::fs::metadata(auth.key_path()).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
    }

    #[tokio::test]
    async fn forged_expired_and_revoked_sessions_get_the_same_answer() {
        let dir = tempfile::tempdir().unwrap();
        let (auth, app, session) = ada(&dir).await;
        let key = SigningKey::load_or_create(&auth.key_path()).unwrap();
        let user_id = match auth.verify(&Credential::bearer(&session)).await.unwrap() {
            Some(Caller::User(user_id)) => user_id,
            other => panic!("{other:?}"),
        };
        let mint = |claims: &SessionClaims| key.mint(claims).unwrap();
        let expired = mint(&SessionClaims {
            exp: now() - 1,
            ..SessionClaims::new(user_id.clone(), now() - 100, 1)
        });
        let parts: Vec<&str> = session.split('.').collect();
        let other_user = mint(&SessionClaims::new(UserId::generate(), now(), 1));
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
        ] {
            let reply = answer(send(&app, "GET", "/api/x", Some(&jwt), None).await);
            assert_eq!(reply, refused, "{what}");
        }
        assert_eq!(status(&app, &session).await, StatusCode::OK);
    }

    #[tokio::test]
    async fn a_new_password_ends_every_earlier_session() {
        let dir = tempfile::tempdir().unwrap();
        let (auth, app, before) = ada(&dir).await;
        let hash = auth.hash_password("new horse".into()).await.unwrap();
        auth.store()
            .call(move |connection| {
                let ada = crate::user::get(connection, &ADA.parse().unwrap())?;
                crate::user::set_password(connection, &ada.id, &hash)
            })
            .await
            .unwrap();
        assert_eq!(status(&app, &before).await, StatusCode::UNAUTHORIZED);
        let input = json!({"email": ADA, "password": "new horse"});
        let after = send(&app, "POST", SIGN_IN_PATH, None, Some(input))
            .await
            .session();
        assert_eq!(
            status(&app, &after).await,
            StatusCode::OK,
            "a sign-in right after the reset"
        );
    }

    #[tokio::test]
    async fn removing_a_user_ends_their_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let (auth, app, session) = ada(&dir).await;
        auth.store()
            .call(|connection| crate::user::remove(connection, &ADA.parse().unwrap()))
            .await
            .unwrap();
        assert_eq!(status(&app, &session).await, StatusCode::UNAUTHORIZED);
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

    async fn oidc_auth(dir: &tempfile::TempDir, issuer: &str) -> Auth {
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
        started(settings, dir).await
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
    async fn a_first_oidc_sign_in_adds_its_user_and_ends_setup() {
        let issuer = issuer("Ada@Example.com").await;
        let url = issuer.lock().unwrap().url.clone();
        let dir = tempfile::tempdir().unwrap();
        let auth = oidc_auth(&dir, &url).await;
        let app = app(&auth);

        let state = send(&app, "GET", SESSION_PATH, None, None).await.json();
        assert_eq!(state["setup"], json!(true), "no user yet");
        assert_eq!(state["password"], json!(false));
        assert_eq!(state["oidc"], json!("Stub"));
        let password = json!({"email": ADA, "password": "correct horse"});
        let password = send(&app, "POST", SIGN_IN_PATH, None, Some(password)).await;
        assert_eq!(password.status, StatusCode::UNAUTHORIZED, "password is off");
        let setup = json!({"email": ADA, "password": "correct horse"});
        let setup = send(&app, "POST", SETUP_PATH, None, Some(setup)).await;
        assert_eq!(setup.status, StatusCode::FORBIDDEN, "so is setting one up");

        let session = oidc_sign_in(&app, &issuer).await.session();
        let state = send(&app, "GET", SESSION_PATH, Some(&session), None)
            .await
            .json();
        assert_eq!(state["user"]["email"], json!(ADA));
        assert_eq!(state["user"]["display_name"], Value::Null, "asked next");
        assert_eq!(state["setup"], json!(false));

        let elsewhere = json!({"code": "c", "state": "s", "pending": "a.b.c"});
        let elsewhere = send(&app, "POST", oidc::CALLBACK_PATH, None, Some(elsewhere)).await;
        assert_eq!(
            elsewhere.status,
            StatusCode::UNAUTHORIZED,
            "another browser's state"
        );

        issuer.lock().unwrap().email = "eve@example.org".into();
        let refused = oidc_sign_in(&app, &issuer).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "domain not allowed");
    }
}

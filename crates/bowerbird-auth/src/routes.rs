//! The HTTP side: the layer that resolves a Caller, and the sign-in pages.

use axum::Router;
use axum::extract::{Form, Query, Request, State};
use axum::http::StatusCode;
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use bowerbird_core::{Caller, ErrorKind, OperationError};
use bowerbird_rest::ApiError;
use serde::Deserialize;

use crate::auth::{Auth, AuthError, Credential};
use crate::oidc::{self, Pending};
use crate::token::Token;

pub const LOGIN_PATH: &str = "/login";
pub const LOGOUT_PATH: &str = "/logout";
const SESSION_COOKIE: &str = "bowerbird_session";
const OIDC_COOKIE: &str = "bowerbird_oidc";
/// Long enough to type a password and pass a second factor at the provider.
const OIDC_COOKIE_SECONDS: u32 = 600;
/// Paths whose clients want the error envelope, not a redirect.
/// Keep in step with `bowerbird_ui::SERVER_PREFIXES`.
const API_PREFIXES: &[&str] = &["/api", "/mcp"];

/// The sign-in pages. Mount outside [`authenticate`], or nobody could reach them.
pub fn router(auth: Auth) -> Router {
    Router::new()
        .route(LOGIN_PATH, get(login_page).post(login))
        .route(LOGOUT_PATH, post(logout))
        .route(oidc::START_PATH, get(oidc_start))
        .route(oidc::CALLBACK_PATH, get(oidc_callback))
        .with_state(auth)
}

/// Puts the [`Caller`] in the request extensions. A bearer API token or a session cookie
/// signs in; without either the caller is `Anonymous` until auth is configured, or always
/// under `auth.allow_anonymous`, and refused otherwise. A credential that fails is refused
/// outright, never downgraded to `Anonymous`.
pub async fn authenticate(State(auth): State<Auth>, mut request: Request, next: Next) -> Response {
    let path = request.uri().path().to_owned();
    let caller = match credential(request.headers()) {
        Some(credential) => match auth.verify(&credential).await {
            Ok(Some(user_id)) => Caller::User(user_id),
            Ok(None) => return refuse(&path, "the credential is unknown, revoked or expired"),
            Err(error) => return failure(error.into()),
        },
        None if auth.allow_anonymous() => Caller::Anonymous,
        None => match auth.configured().await {
            Ok(false) => Caller::Anonymous,
            Ok(true) => return refuse(&path, "sign in first"),
            Err(error) => return failure(error.into()),
        },
    };
    request.extensions_mut().insert(caller);
    next.run(request).await
}

fn credential(headers: &HeaderMap) -> Option<Credential> {
    if let Some(token) = bowerbird_rest::bearer_token(headers) {
        return Some(Credential::ApiToken(Token::new(token)));
    }
    cookie(headers, SESSION_COOKIE).map(|token| Credential::Session(Token::new(token)))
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

/// API and MCP clients get the error envelope; a browser goes to the sign-in page.
fn refuse(path: &str, message: &str) -> Response {
    let is_api = API_PREFIXES
        .iter()
        .any(|prefix| path == *prefix || path.starts_with(&format!("{prefix}/")));
    if !is_api {
        return Redirect::to(LOGIN_PATH).into_response();
    }
    let error = OperationError::new(ErrorKind::Unauthenticated, message)
        .with_hint("send Authorization: Bearer <API token>; api_token_add creates one");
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

fn session_response(auth: &Auth, token: &Token) -> Response {
    let seconds = u64::from(auth.session_days()) * 24 * 60 * 60;
    let cookie = set_cookie(auth, SESSION_COOKIE, token.expose(), "/", seconds);
    ([(header::SET_COOKIE, cookie)], Redirect::to("/")).into_response()
}

async fn login_page(State(auth): State<Auth>) -> Response {
    page(&auth, StatusCode::OK, None)
}

#[derive(Deserialize)]
struct LoginForm {
    name: String,
    password: String,
}

async fn login(State(auth): State<Auth>, Form(form): Form<LoginForm>) -> Response {
    let name = form.name.clone();
    match auth.sign_in(form.name, form.password).await {
        Ok(Some(token)) => {
            tracing::info!(user = name, "signed in");
            session_response(&auth, &token)
        }
        Ok(None) => {
            // No name: people type their password into it.
            tracing::warn!("sign-in refused");
            page(
                &auth,
                StatusCode::UNAUTHORIZED,
                Some("Wrong name or password."),
            )
        }
        Err(error) => error_page(&auth, error),
    }
}

async fn logout(State(auth): State<Auth>, headers: HeaderMap) -> Response {
    if let Some(token) = cookie(&headers, SESSION_COOKIE)
        && let Err(error) = auth.end_session(&Token::new(token)).await
    {
        return failure(error.into());
    }
    (
        [(
            header::SET_COOKIE,
            set_cookie(&auth, SESSION_COOKIE, "", "/", 0),
        )],
        Redirect::to(LOGIN_PATH),
    )
        .into_response()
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
        Err(error) => error_page(&auth, error),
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
    let (code, pending) = match (callback, pending) {
        (
            Callback {
                error: Some(error), ..
            },
            _,
        ) => {
            let message = format!("The provider refused: {error}.");
            return page(&auth, StatusCode::UNAUTHORIZED, Some(&message));
        }
        (
            Callback {
                code: Some(code),
                state: Some(state),
                ..
            },
            Some(pending),
        ) if state == pending.state() => (code, pending),
        _ => {
            return page(
                &auth,
                StatusCode::BAD_REQUEST,
                Some("That sign-in expired or came from elsewhere. Try again."),
            );
        }
    };
    let subject = match oidc.finish(&pending, &code).await {
        Ok(subject) => subject,
        Err(error) => return error_page(&auth, error),
    };
    let lookup = subject.clone();
    let user_id = auth
        .store()
        .call(move |connection| crate::user::by_oidc_subject(connection, &lookup))
        .await;
    let response = match user_id {
        Ok(Some(user_id)) => match auth.start_session(user_id).await {
            Ok(token) => session_response(&auth, &token),
            Err(error) => error_page(&auth, error),
        },
        Ok(None) => {
            tracing::warn!(subject, "OIDC sign-in with no linked user");
            let message = format!(
                "No user is linked to this sign-in. Ask an admin to run: bowerbird user-add --name <name> --oidc-subject {subject}"
            );
            page(&auth, StatusCode::FORBIDDEN, Some(&message))
        }
        Err(error) => error_page(&auth, error.into()),
    };
    let mut response = response;
    // Single use: a replayed callback finds no pending sign-in.
    let clear = set_cookie(&auth, OIDC_COOKIE, "", oidc::START_PATH, 0);
    if let Ok(clear) = HeaderValue::try_from(clear) {
        response.headers_mut().append(header::SET_COOKIE, clear);
    }
    response
}

fn error_page(auth: &Auth, error: AuthError) -> Response {
    tracing::error!(%error, "sign-in failed");
    let status = match error {
        AuthError::Oidc(_) => StatusCode::BAD_GATEWAY,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    page(
        auth,
        status,
        Some("Signing in failed on our side; the server log says why."),
    )
}

fn page(auth: &Auth, status: StatusCode, message: Option<&str>) -> Response {
    let message = message
        .map(|message| format!("<p class=\"error\">{}</p>", escape(message)))
        .unwrap_or_default();
    let oidc = auth
        .oidc()
        .map(|oidc| {
            format!(
                "<p><a href=\"{}\">Sign in with {}</a></p>",
                oidc::START_PATH,
                escape(oidc.provider_name())
            )
        })
        .unwrap_or_default();
    let html = format!(
        r#"<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Sign in · Bowerbird</title>
<style>
body {{ font-family: system-ui, sans-serif; max-width: 20rem; margin: 15vh auto; padding: 0 1rem; }}
label, input, button {{ display: block; width: 100%; box-sizing: border-box; }}
input {{ margin: 0.25rem 0 1rem; padding: 0.5rem; }}
button {{ padding: 0.5rem; }}
.error {{ color: #b00020; }}
</style>
<h1>Bowerbird</h1>
{message}
<form method="post" action="{LOGIN_PATH}">
<label>Name <input name="name" autocomplete="username" required autofocus></label>
<label>Password <input name="password" type="password" autocomplete="current-password" required></label>
<button>Sign in</button>
</form>
{oidc}
</html>
"#
    );
    (
        status,
        [
            (header::CACHE_CONTROL, "no-store"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'",
            ),
        ],
        Html(html),
    )
        .into_response()
}

fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            other => escaped.push(other),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::extract::Extension;
    use axum::middleware;
    use bowerbird_store::{Store, StoreSettings};
    use tower::ServiceExt as _;

    use super::*;
    use crate::auth_settings::AuthSettings;
    use crate::user::{self, NewUser};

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
        assert!(
            matches!(credential(&both), Some(Credential::ApiToken(t)) if t.expose() == "bbt_x")
        );
        let cookie_only = headers(&[(header::COOKIE, "bowerbird_session=s")]);
        assert!(
            matches!(credential(&cookie_only), Some(Credential::Session(t)) if t.expose() == "s")
        );
        let basic = headers(&[(header::AUTHORIZATION, "Basic YTpi")]);
        assert!(credential(&basic).is_none());
    }

    #[test]
    fn refuse_redirects_browsers_only() {
        for path in ["/api", "/api/v1/operations", "/mcp", "/mcp/x"] {
            assert_eq!(
                refuse(path, "no").status(),
                StatusCode::UNAUTHORIZED,
                "{path}"
            );
        }
        for path in ["/", "/apix", "/wants"] {
            assert_eq!(refuse(path, "no").status(), StatusCode::SEE_OTHER, "{path}");
        }
    }

    async fn whoami(Extension(caller): Extension<Caller>) -> String {
        format!("{caller:?}")
    }

    async fn send(app: &Router, path: &str, authorization: Option<&str>) -> (StatusCode, String) {
        let mut request = Request::builder().uri(path);
        if let Some(authorization) = authorization {
            request = request.header(header::AUTHORIZATION, authorization);
        }
        let response = app
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn authenticate_gates_on_configuration_and_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(
            StoreSettings {
                path: dir.path().join("test.db"),
            },
            &[crate::MIGRATIONS],
        );
        let auth = Auth::new(AuthSettings::default(), store).unwrap();
        let app = Router::new()
            .route("/", get(whoami))
            .route("/api/x", get(whoami))
            .layer(middleware::from_fn_with_state(auth.clone(), authenticate));

        assert_eq!(
            send(&app, "/api/x", None).await,
            (StatusCode::OK, "Anonymous".into())
        );
        let bad = send(&app, "/api/x", Some("Bearer bbt_forged")).await;
        assert_eq!(
            bad.0,
            StatusCode::UNAUTHORIZED,
            "never downgraded to Anonymous"
        );

        let ada = auth
            .store()
            .call(|connection| {
                user::add(
                    connection,
                    NewUser {
                        name: "ada".into(),
                        password_hash: None,
                        oidc_subject: Some("ada".into()),
                    },
                )
            })
            .await
            .unwrap()
            .id;
        auth.mark_configured();
        assert_eq!(send(&app, "/api/x", None).await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(send(&app, "/", None).await.0, StatusCode::SEE_OTHER);

        let token = Token::api_token().unwrap();
        let hash = token.hash();
        let user_id = ada.clone();
        auth.store()
            .call(move |connection| crate::api_token::add(connection, &user_id, "agent", &hash))
            .await
            .unwrap();
        let bearer = format!("Bearer {}", token.expose());
        let signed_in = send(&app, "/api/x", Some(&bearer)).await;
        assert_eq!(
            signed_in,
            (StatusCode::OK, format!("{:?}", Caller::User(ada)))
        );
    }

    #[tokio::test]
    async fn caller_resolution_table() {
        let anonymous = || (StatusCode::OK, "Anonymous".to_owned());
        let refused = || (StatusCode::UNAUTHORIZED, String::new());
        for allow_anonymous in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::new(
                StoreSettings {
                    path: dir.path().join("test.db"),
                },
                &[crate::MIGRATIONS],
            );
            let settings = AuthSettings {
                allow_anonymous,
                ..AuthSettings::default()
            };
            let auth = Auth::new(settings, store).unwrap();
            let app = Router::new()
                .route("/api/x", get(whoami))
                .layer(middleware::from_fn_with_state(auth.clone(), authenticate));
            // The error body is not part of the table.
            let call = |authorization: Option<String>| {
                let app = app.clone();
                async move {
                    let (status, body) = send(&app, "/api/x", authorization.as_deref()).await;
                    let body = if status == StatusCode::OK {
                        body
                    } else {
                        String::new()
                    };
                    (status, body)
                }
            };
            let wrong = || Some("Bearer bbt_forged".to_owned());
            let case = format!("allow_anonymous {allow_anonymous}");

            assert_eq!(call(None).await, anonymous(), "{case}, no users, none");
            assert_eq!(call(wrong()).await, refused(), "{case}, no users, wrong");

            let token = Token::api_token().unwrap();
            let hash = token.hash();
            let ada = auth
                .store()
                .call(move |connection| {
                    let ada = user::add(
                        connection,
                        NewUser {
                            name: "ada".into(),
                            password_hash: None,
                            oidc_subject: Some("ada".into()),
                        },
                    )?;
                    crate::api_token::add(connection, &ada.id, "agent", &hash)?;
                    Ok(ada.id)
                })
                .await
                .unwrap();
            assert!(auth.configured().await.unwrap());

            let absent = if allow_anonymous {
                anonymous()
            } else {
                refused()
            };
            assert_eq!(call(None).await, absent, "{case}, users, none");
            assert_eq!(call(wrong()).await, refused(), "{case}, users, wrong");
            let valid = Some(format!("Bearer {}", token.expose()));
            assert_eq!(
                call(valid).await,
                (StatusCode::OK, format!("{:?}", Caller::User(ada))),
                "{case}, users, valid"
            );
        }
    }
}

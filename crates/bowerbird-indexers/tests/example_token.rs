//! The made-up `example-token` Adapter's sign-in end to end, against a site of our own whose
//! form gives a token: what the POST carries, and that a refusal is held rather than posted
//! again, which a real site may answer by locking the account.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]
#![allow(clippy::disallowed_methods, reason = "the test reads its fixtures")]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::{RawQuery, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{AppendHeaders, IntoResponse, Response};
use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::{IndexerProtocol, SearchQuery};
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{CallContext, Caller, ErrorKind, EventBus, Registry};
use bowerbird_http::testing::StandInProxy;
use bowerbird_indexers::Indexers;
use bowerbird_secrets::{Plaintext, SecretName, Secrets};
use common::{PASSWORD, USERNAME, drop_connection};
use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

/// The form token: the page's `token`, which is the value of its `form_token` cookie.
const TOKEN: &str = "0123456789abcdef0123";

fn fixture(case: &str) -> Value {
    let path = format!(
        "{}/adapters/example-token/fixtures/{case}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// One request the site got.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Asked {
    method: Method,
    path: String,
    query: Option<String>,
    cookie: Option<String>,
    user_agent: Option<String>,
    form: BTreeMap<String, String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    SignsIn,
    /// `do-login.php` sends the post back to the form.
    SendsBack,
    /// The connection drops once `do-login.php` has the post.
    DropsPost,
    /// `/t` claims gzip and is not.
    UnreadableLanding,
    /// The connection drops on `login.php`.
    DropsForm,
    /// `login.php` shows a CAPTCHA.
    Captcha,
    /// `do-login.php` answers the post with the CAPTCHA page.
    CaptchaAfterPost,
    /// `do-login.php` redirects as for a sign-in but sets `uid` alone, no `pass`.
    NoSessionCookie,
    /// `do-login.php` redirects with its cookies, and the connection closes in its body.
    CutsRedirectBody,
    /// `/t` sends its headers, and the connection closes in its body.
    CutsLandingBody,
    /// Signs in, and the search's `t.json` closes in its body.
    CutsSearchBody,
}

/// Where [`cut_front`] closes the connection: the headers and the body before it have
/// gone out.
const CUT: &str = "<!-- the connection closes here -->";

/// An answer whose body [`cut_front`] cuts at [`CUT`]: headers, then EOF before the
/// Content-Length is reached, as a peer closing TLS without close_notify reads.
fn cut_body(status: StatusCode, headers: Vec<(&'static str, String)>) -> Response {
    let mut response = Response::new(Body::from(format!("<html><body>{CUT}</body></html>")));
    *response.status_mut() = status;
    for (name, value) in headers {
        response.headers_mut().append(name, value.parse().unwrap());
    }
    response
}

/// A front on its own port that passes every connection to `site` and closes one the
/// moment the site's answer reaches [`CUT`]: its URL.
async fn cut_front(site: &str) -> String {
    let site: std::net::SocketAddr = site
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .parse()
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            tokio::spawn(async move {
                let Ok(upstream) = tokio::net::TcpStream::connect(site).await else {
                    return;
                };
                let (mut from_client, mut to_client) = client.into_split();
                let (mut from_site, mut to_site) = upstream.into_split();
                let asking = tokio::spawn(async move {
                    let _ = tokio::io::copy(&mut from_client, &mut to_site).await;
                });
                let mut seen = Vec::new();
                let mut chunk = [0; 16 * 1024];
                while let Ok(read) = from_site.read(&mut chunk).await {
                    if read == 0 {
                        break;
                    }
                    let start = seen.len();
                    seen.extend_from_slice(&chunk[..read]);
                    let at = (seen.windows(CUT.len())).position(|window| window == CUT.as_bytes());
                    if let Some(at) = at {
                        let _ = to_client.write_all(&seen[start..at.max(start)]).await;
                        break;
                    }
                    if to_client.write_all(&seen[start..]).await.is_err() {
                        break;
                    }
                }
                asking.abort();
            });
        }
    });
    url
}

#[derive(Clone)]
struct Site {
    asked: Arc<Mutex<Vec<Asked>>>,
    mode: Arc<Mutex<Mode>>,
}

async fn answer(
    State(site): State<Site>,
    method: Method,
    uri: Uri,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    body: String,
) -> Response {
    let cookie = (headers.get("cookie"))
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let user_agent = (headers.get("user-agent"))
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let form = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    let path = uri.path().to_owned();
    let mode = *site.mode.lock().unwrap();
    (site.asked.lock().unwrap()).push(Asked {
        method: method.clone(),
        path: path.clone(),
        query: query.clone(),
        cookie,
        user_agent,
        form,
    });
    match (method, path.as_str()) {
        (Method::GET, "/login.php") if mode == Mode::DropsForm => drop_connection(),
        (Method::GET, "/login.php") if mode == Mode::Captcha => {
            let page = fixture("login-captcha");
            (page["response"]["body"].as_str().unwrap().to_owned()).into_response()
        }
        (Method::GET, "/login.php") => {
            let page = fixture("login-form");
            let body = (page["response"]["body"].as_str().unwrap())
                .replace("⟦access:session.form_token⟧", TOKEN);
            let cookie = format!("form_token={TOKEN}; path=/; HttpOnly; SameSite=Lax");
            ([("set-cookie", cookie)], body).into_response()
        }
        (Method::POST, "/do-login.php") if mode == Mode::DropsPost => drop_connection(),
        (Method::POST, "/do-login.php") if mode == Mode::CutsRedirectBody => cut_body(
            StatusCode::FOUND,
            vec![
                ("location", "/".to_owned()),
                ("set-cookie", "uid=4096; path=/".to_owned()),
                (
                    "set-cookie",
                    "pass=fedcba9876543210fedcba; path=/".to_owned(),
                ),
            ],
        ),
        (Method::POST, "/do-login.php") if mode == Mode::CaptchaAfterPost => {
            let page = fixture("login-captcha");
            (page["response"]["body"].as_str().unwrap().to_owned()).into_response()
        }
        (Method::POST, "/do-login.php") if mode == Mode::NoSessionCookie => (
            StatusCode::FOUND,
            [("location", "/"), ("set-cookie", "uid=4096; path=/")],
        )
            .into_response(),
        (Method::POST, "/do-login.php") if mode != Mode::SendsBack => (
            StatusCode::FOUND,
            AppendHeaders([
                ("location", "/"),
                ("set-cookie", "uid=4096; path=/"),
                ("set-cookie", "pass=fedcba9876543210fedcba; path=/"),
            ]),
        )
            .into_response(),
        (Method::POST, "/do-login.php") => {
            (StatusCode::FOUND, [("location", "/login.php")]).into_response()
        }
        (Method::GET, "/") => (StatusCode::FOUND, [("location", "/t")]).into_response(),
        (Method::GET, "/t") if mode == Mode::CutsLandingBody => cut_body(
            StatusCode::OK,
            vec![("content-type", "text/html".to_owned())],
        ),
        (Method::GET, "/t.json") if mode == Mode::CutsSearchBody => cut_body(
            StatusCode::OK,
            vec![("content-type", "application/json".to_owned())],
        ),
        (Method::GET, "/t") if mode == Mode::UnreadableLanding => {
            ([("content-encoding", "gzip")], "<html>not gzip</html>").into_response()
        }
        // gzip unasked, as a real site answered.
        (Method::GET, "/t") => {
            let page = fixture("login-signed-in");
            // Long enough that no word survives compression as plain bytes.
            let rows = "<tr><td>a torrent</td></tr>".repeat(200);
            let page = (page["response"]["body"].as_str().unwrap())
                .replace("<body>", &format!("<body>{rows}"));
            let mut gz = GzEncoder::new(Vec::new(), Compression::default());
            gz.write_all(page.as_bytes()).unwrap();
            let body = gz.finish().unwrap();
            ([("content-encoding", "gzip")], body).into_response()
        }
        (Method::GET, "/t.json") if query.is_some() => {
            let feed = fixture("feed");
            let body = feed["response"]["body"].as_str().unwrap().to_owned();
            ([("content-type", "application/json")], body).into_response()
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

struct Run {
    indexers: Arc<Indexers>,
    secrets: Secrets,
    asked: Arc<Mutex<Vec<Asked>>>,
    mode: Arc<Mutex<Mode>>,
    url: String,
    dir: TempDir,
}

impl Run {
    async fn new(mode: Mode) -> Self {
        let asked = Arc::default();
        let mode = Arc::new(Mutex::new(mode));
        let site = Site {
            asked: Arc::clone(&asked),
            mode: Arc::clone(&mode),
        };
        let site = common::serve(Router::new().fallback(answer).with_state(site)).await;
        let url = cut_front(&site).await;
        let id = IndexerId::new("site");
        let (_, dir) = common::indexers("example-token", &id, &url);
        let (indexers, secrets) = common::open("example-token", &id, &url, dir.path());
        Self {
            indexers: Arc::new(indexers),
            secrets,
            asked,
            mode,
            url,
            dir,
        }
    }

    /// Bowerbird again over the same Secrets and Store, its Site sessions forgotten.
    fn restart(&mut self) {
        let (indexers, secrets) = common::open(
            "example-token",
            &IndexerId::new("site"),
            &self.url,
            self.dir.path(),
        );
        self.indexers = Arc::new(indexers);
        self.secrets = secrets;
    }

    /// The same site under `tracker.invalid`, reached only through `proxy`, with a Store
    /// of its own.
    fn with_proxy(&self, proxy: &str) -> Self {
        let id = IndexerId::new("site");
        let (dir, _) = bowerbird_secrets::testing::secrets_with(&[
            ("username", USERNAME),
            ("password", PASSWORD),
        ]);
        let fields = json!({"url": "http://tracker.invalid/", "proxy": proxy});
        let (indexers, secrets) =
            common::open_trackers("example-token", &[(id, fields)], dir.path());
        Self {
            indexers: Arc::new(indexers),
            secrets,
            asked: Arc::clone(&self.asked),
            mode: Arc::clone(&self.mode),
            url: self.url.clone(),
            dir,
        }
    }

    async fn call(
        &self,
        name: &str,
        input: Value,
    ) -> Result<Value, bowerbird_core::OperationError> {
        let mut registry = Registry::default();
        bowerbird_indexers::register(
            &mut registry,
            &self.indexers,
            &EventBus::default(),
            10,
            Arc::new(|_| Box::pin(async {})),
            bowerbird_settings::config::no_source(),
        )
        .unwrap();
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        registry.call(context, name, input).await
    }

    async fn hold(&self) -> Value {
        let listed = self.call("tracker_list", json!({})).await.unwrap();
        listed["trackers"][0]["sign_in_hold"].clone()
    }

    fn posts(&self) -> usize {
        (self.asked().iter())
            .filter(|asked| asked.method == Method::POST)
            .count()
    }

    fn indexer(&self) -> Arc<dyn IndexerProtocol> {
        let id = IndexerId::new("site");
        Arc::new(
            self.indexers
                .adapter_indexer(&id, &self.indexers.get(&id).unwrap())
                .unwrap(),
        )
    }

    fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }

    /// Each call's error, then what the site was asked.
    async fn fail(&self, calls: usize) -> (Vec<String>, Vec<(Method, String)>) {
        let mut errors = Vec::new();
        for _ in 0..calls {
            errors.push(self.indexer().feed_page(None).await.unwrap_err().message);
        }
        let steps = (self.asked().into_iter())
            .map(|asked| (asked.method, asked.path))
            .collect();
        (errors, steps)
    }
}

fn the_post() -> BTreeMap<String, String> {
    BTreeMap::from(
        [
            ("token", TOKEN),
            ("keep", "1"),
            ("username", USERNAME),
            ("password", PASSWORD),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned())),
    )
}

#[tokio::test]
async fn the_recorded_form_is_posted_to_its_action_with_its_token_and_cookie() {
    let run = Run::new(Mode::SignsIn).await;
    let page = run.indexer().feed_page(None).await.unwrap();
    assert_eq!(page.releases.len(), 4, "the feed");

    let asked = run.asked();
    let steps: Vec<(Method, &str)> = (asked.iter())
        .map(|a| (a.method.clone(), a.path.as_str()))
        .collect();
    assert_eq!(
        steps,
        [
            (Method::GET, "/login.php"),
            (Method::POST, "/do-login.php"),
            (Method::GET, "/"),
            (Method::GET, "/t"),
            (Method::GET, "/t.json"),
        ]
    );
    assert_eq!(asked[0].cookie, None);
    assert_eq!(
        asked[1].form,
        the_post(),
        "every field, under the form's names"
    );
    let token_cookie = format!("form_token={TOKEN}");
    assert_eq!(asked[1].cookie.as_deref(), Some(token_cookie.as_str()));
    let session = format!("form_token={TOKEN}; pass=fedcba9876543210fedcba; uid=4096");
    for after in &asked[2..] {
        assert_eq!(after.cookie.as_deref(), Some(session.as_str()), "{after:?}");
    }
}

#[tokio::test]
async fn a_post_sent_back_to_the_form_is_held_and_never_posted_again() {
    let run = Run::new(Mode::SendsBack).await;
    for _ in 0..2 {
        let refused = run.indexer().feed_page(None).await.unwrap_err();
        assert_eq!(refused.kind, ErrorKind::Forbidden, "{refused:?}");
        assert_eq!(refused.message, UNAUTHORIZED, "{refused:?}");
    }
    let asked = run.asked();
    assert_eq!(asked.len(), 2, "one GET and one POST: {asked:?}");
    assert_eq!(asked[1].form, the_post());
    assert_eq!(run.hold().await["why"], "refused");
}

fn step(method: Method, path: &str) -> (Method, String) {
    (method, path.to_owned())
}

/// No answer is no refusal: the site may have seen the password, but a hold only a person
/// clears would stop every search over a dropped connection.
#[tokio::test]
async fn a_post_the_connection_drops_on_sets_no_hold_and_the_next_poll_signs_in() {
    let run = Run::new(Mode::DropsPost).await;
    let dropped = run.indexer().feed_page(None).await.unwrap_err();
    assert!(dropped.unanswered(), "{dropped:?}");
    assert_eq!(dropped.indexer_failing, None, "reads Not answering");
    assert_eq!(run.hold().await, Value::Null);

    *run.mode.lock().unwrap() = Mode::SignsIn;
    run.indexer().feed_page(None).await.unwrap();
    assert_eq!(run.posts(), 2);
}

/// A Tracker's proxy closes the connection under the sign-in, as one did when a deploy
/// stopped it.
#[tokio::test]
async fn a_sign_in_cut_off_through_its_proxy_sets_no_hold_and_the_next_poll_signs_in() {
    let run = Run::new(Mode::DropsPost).await;
    let site = run.url.trim_start_matches("http://").trim_end_matches('/');
    let proxy = StandInProxy::start(Some(site.parse().unwrap()))
        .await
        .unwrap();
    let proxied = run.with_proxy(&proxy.url);
    let dropped = proxied.indexer().feed_page(None).await.unwrap_err();
    assert_eq!(dropped.message, "connection_closed · tracker.invalid");
    assert!(dropped.unanswered(), "{dropped:?}");
    assert_eq!(dropped.indexer_failing, None, "{dropped:?}");
    assert_eq!(proxied.hold().await, Value::Null);

    *run.mode.lock().unwrap() = Mode::SignsIn;
    proxied.indexer().feed_page(None).await.unwrap();
    assert_eq!(run.posts(), 2, "signed in at the next poll");
}

/// Seen at the first sign-in after a restart: the site sent its headers, then the connection
/// closed without TLS close_notify while the body was read.
#[tokio::test]
async fn a_sign_in_after_a_restart_cut_mid_body_sets_no_hold_and_the_next_poll_signs_in() {
    let mut run = Run::new(Mode::SignsIn).await;
    run.indexer().feed_page(None).await.unwrap();
    run.restart();
    *run.mode.lock().unwrap() = Mode::CutsLandingBody;
    let cut = run.indexer().feed_page(None).await.unwrap_err();
    let host = run.url.trim_start_matches("http://").trim_end_matches('/');
    assert_eq!(cut.message, format!("connection_closed · {host}"));
    assert!(cut.unanswered(), "{cut:?}");
    assert_eq!(cut.indexer_failing, None, "reads Not answering");
    assert_eq!(run.hold().await, Value::Null);

    *run.mode.lock().unwrap() = Mode::SignsIn;
    run.indexer().feed_page(None).await.unwrap();
    assert_eq!(run.posts(), 3, "signed in at the next poll");
}

/// A redirect's status and cookies decide the sign-in: its body is never read.
#[tokio::test]
async fn a_sign_in_redirect_whose_body_is_cut_signs_in() {
    let run = Run::new(Mode::CutsRedirectBody).await;
    run.indexer().feed_page(None).await.unwrap();
    assert_eq!(run.posts(), 1);
}

#[tokio::test]
async fn a_search_cut_mid_body_is_a_failed_call() {
    let run = Run::new(Mode::CutsSearchBody).await;
    let cut = run.indexer().search(&mecanajje()).await.unwrap_err();
    let host = run.url.trim_start_matches("http://").trim_end_matches('/');
    assert_eq!(cut.message, format!("connection_closed · {host}"));
    assert!(cut.unanswered(), "{cut:?}");
    assert_eq!(cut.indexer_failing, None, "{cut:?}");
    assert_eq!(run.hold().await, Value::Null);
    assert_eq!(run.posts(), 1, "the session stands");
}

/// A deploy's stop takes the proxy down with Bowerbird: a sign-in it cuts off is no
/// failure, so nothing reads Not answering for it.
#[tokio::test]
async fn a_sign_in_cut_off_by_our_own_stop_records_nothing() {
    let run = Run::new(Mode::DropsPost).await;
    run.indexers.stop();
    let cut = run.indexer().feed_page(None).await.unwrap_err();
    assert!(!cut.unanswered(), "{cut:?}");
    assert_eq!(cut.indexer_failing, None, "{cut:?}");
    assert!(cut.message.starts_with("stopping: "), "{cut:?}");
    assert_eq!(run.hold().await, Value::Null);
}

#[tokio::test]
async fn an_unreadable_landing_page_is_spent_and_never_posted_again() {
    let run = Run::new(Mode::UnreadableLanding).await;
    let (errors, steps) = run.fail(2).await;
    assert_eq!(
        steps,
        [
            step(Method::GET, "/login.php"),
            step(Method::POST, "/do-login.php"),
            step(Method::GET, "/"),
            step(Method::GET, "/t"),
        ],
        "{errors:?}"
    );
    assert_eq!(run.hold().await["why"], "unexpected", "the site answered");
}

#[tokio::test]
async fn a_form_the_connection_drops_on_is_given_back_and_tried_again() {
    let run = Run::new(Mode::DropsForm).await;
    // One more than the day's sign-ins: none of them counted.
    let calls = bowerbird_indexers::SIGN_INS_PER_DAY as usize + 1;
    let (errors, steps) = run.fail(calls).await;
    assert_eq!(
        steps,
        vec![step(Method::GET, "/login.php"); calls],
        "{errors:?}"
    );
}

#[tokio::test]
async fn a_captcha_on_the_form_posts_nothing() {
    let run = Run::new(Mode::Captcha).await;
    let (errors, steps) = run.fail(2).await;
    assert_eq!(steps, [step(Method::GET, "/login.php")], "{errors:?}");
    assert!(errors[0].contains("CAPTCHA"), "{errors:?}");
}

/// The hold ends only by a person: later polls post nothing more.
#[tokio::test]
async fn a_captcha_answering_the_post_is_held_and_never_posted_again() {
    let run = Run::new(Mode::CaptchaAfterPost).await;
    let (errors, steps) = run.fail(1).await;
    assert_eq!(
        steps,
        [
            step(Method::GET, "/login.php"),
            step(Method::POST, "/do-login.php")
        ]
    );
    assert_eq!(errors, ["signed out: the site asks for a CAPTCHA"]);
    let hold = run.hold().await;
    assert_eq!(hold["why"], "refused");
    assert_eq!(hold["message"], errors[0]);

    for _ in 0..2 {
        let held = run.indexer().feed_page(None).await.unwrap_err();
        assert_eq!(held.message, errors[0]);
    }
    assert_eq!(run.asked().len(), 2, "no request after the hold");
}

/// The Adapter's `session_cookie` is `pass`.
#[tokio::test]
async fn a_sign_in_that_sets_no_pass_cookie_is_held_and_never_posted_again() {
    let run = Run::new(Mode::NoSessionCookie).await;
    let (errors, steps) = run.fail(2).await;
    assert_eq!(
        steps,
        [
            step(Method::GET, "/login.php"),
            step(Method::POST, "/do-login.php"),
            step(Method::GET, "/"),
            step(Method::GET, "/t"),
        ]
    );
    assert_eq!(errors[0], "signed out: the site set no pass cookie");
    assert_eq!(errors[1], errors[0]);
    assert_eq!(run.hold().await["why"], "refused");
}

fn mecanajje() -> SearchQuery {
    serde_json::from_value(
        json!({"kind": "show", "name": "Mecanajje", "year": 2022, "ids": {}, "season": 2}),
    )
    .unwrap()
}

#[tokio::test]
async fn a_hold_outlasts_a_restart_and_once_cleared_the_next_search_posts_once() {
    let mut run = Run::new(Mode::CaptchaAfterPost).await;
    run.fail(1).await;
    assert_eq!(run.posts(), 1);
    assert_eq!(run.hold().await["why"], "refused");

    run.restart();
    assert_eq!(
        run.hold().await["why"],
        "refused",
        "read back after a restart"
    );
    let held = run.indexer().feed_page(None).await.unwrap_err();
    assert!(held.message.contains("CAPTCHA"), "{held:?}");
    assert_eq!(run.posts(), 1, "the restart posted nothing");

    *run.mode.lock().unwrap() = Mode::SignsIn;
    let cleared = run
        .call("sign_in_hold_clear", json!({"indexer_id": "site"}))
        .await;
    assert_eq!(cleared.unwrap()["why"], "refused");
    assert_eq!(run.hold().await, Value::Null);
    assert_eq!(run.posts(), 1, "clearing signs in nothing");
    for _ in 0..2 {
        run.indexer().search(&mecanajje()).await.unwrap();
    }
    assert_eq!(run.posts(), 2, "one sign-in for both searches");

    let again = run
        .call("sign_in_hold_clear", json!({"indexer_id": "site"}))
        .await;
    assert_eq!(again.unwrap_err().kind, ErrorKind::NotFound);
}

#[tokio::test]
async fn a_changed_secret_releases_a_hold_with_one_post_restarted_or_not() {
    let mut run = Run::new(Mode::SendsBack).await;
    run.fail(1).await;
    assert_eq!(run.posts(), 1);
    assert_eq!(run.hold().await["why"], "refused");

    let password = |value: &str| {
        (
            SecretName::try_new("password").unwrap(),
            Plaintext::new(value.to_owned()),
        )
    };
    let (name, value) = password("changed while stopped");
    run.secrets.set(name, value).await.unwrap();
    run.restart();
    run.fail(2).await;
    assert_eq!(run.posts(), 2, "the new password posted once, then held");

    let (name, value) = password("changed while running");
    run.secrets.set(name, value).await.unwrap();
    run.fail(2).await;
    assert_eq!(run.posts(), 3, "the new password posted once, then held");
    assert_eq!(run.hold().await["why"], "refused");
}

#[tokio::test]
async fn the_feed_names_the_headers_categories_and_a_search_its_kinds_or_every_category() {
    let run = Run::new(Mode::SignsIn).await;
    let id = IndexerId::new("site");
    let adapter = (run.indexers)
        .adapter_indexer(&id, &run.indexers.get(&id).unwrap())
        .unwrap();
    let film = |ids: Value| -> SearchQuery {
        serde_json::from_value(json!({
            "kind": "film", "name": "Nija Sackipte The Rirpovmoe Dep", "year": 2019, "ids": ids,
        }))
        .unwrap()
    };
    let by_imdb = film(json!({ "imdb_id": "tt9000703" }));
    let by_name = film(json!({}));
    adapter.search_releases(&by_imdb, false).await.unwrap();
    adapter.search_releases(&by_name, false).await.unwrap();
    adapter.search_releases(&by_name, true).await.unwrap();
    adapter.feed_page(None).await.unwrap();

    let searched: Vec<(BTreeSet<u32>, String)> = (run.asked().into_iter())
        .filter(|asked| asked.path == "/t.json")
        .map(|asked| {
            let query = asked.query.unwrap();
            let (categories, words) = query.split_once("q=").unwrap();
            let categories = categories.split(';').filter(|c| !c.is_empty());
            (
                categories.map(|c| c.parse().unwrap()).collect(),
                words.to_owned(),
            )
        })
        .collect();
    let films = [1, 2];
    let shows = [3, 4];
    let others = [5, 6];
    let set = |lists: &[&[u32]]| lists.concat().into_iter().collect::<BTreeSet<_>>();
    let name = "Nija%20Sackipte%20The%20Rirpovmoe%20Dep".to_owned();
    assert_eq!(
        searched,
        [
            // By id, its shows' categories and 5 hold films too.
            (set(&[&films, &shows, &[5]]), "tt9000703".to_owned()),
            (set(&[&films]), name.clone()),
            (set(&[&films, &shows, &others]), name),
            (set(&[&films, &shows]), String::new()),
        ]
    );
}

/// An honest user agent, `bowerbird/<version> (+repo)`, on every call.
/// Sign-in, its redirects, the Feed and a search alike.
#[tokio::test]
async fn every_request_names_bowerbird_and_its_version() {
    let run = Run::new(Mode::SignsIn).await;
    run.indexer().feed_page(None).await.unwrap();
    run.indexer().search(&mecanajje()).await.unwrap();

    let honest = format!(
        "bowerbird/{} (+https://github.com/delicatematter/bowerbird)",
        bowerbird_core::build::version()
    );
    let asked = run.asked();
    assert!(asked.len() > 5, "{asked:?}");
    for asked in asked {
        assert_eq!(
            asked.user_agent.as_deref(),
            Some(honest.as_str()),
            "{asked:?}"
        );
    }
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A Tracker's DEBUG lines say which call and how it went, never what was sent.
#[tokio::test]
async fn a_trackers_debug_lines_hold_no_access_cookie_or_query() {
    let log = Log::default();
    let writer = log.clone();
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_env_filter("bowerbird=debug")
            .with_writer(move || writer.clone())
            .with_ansi(false)
            .finish(),
    )
    .unwrap();
    let run = Run::new(Mode::SignsIn).await;
    let id = IndexerId::new("site");
    let adapter = (run.indexers)
        .adapter_indexer(&id, &run.indexers.get(&id).unwrap())
        .unwrap();
    adapter.feed_page(None).await.unwrap();
    adapter.search_releases(&mecanajje(), false).await.unwrap();
    let logged = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();

    for said in ["signed in to a tracker", "called a tracker"] {
        assert!(logged.contains(said), "{said}: {logged}");
    }
    let cookie = "fedcba9876543210fedcba";
    for sent in [PASSWORD, USERNAME, TOKEN, cookie, "q=", "t.json", "login"] {
        assert!(!logged.contains(sent), "{sent}: {logged}");
    }
}

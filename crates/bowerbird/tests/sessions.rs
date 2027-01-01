//! Sessions, Tokens and Secrets through the built binary: what a restart keeps, what ends
//! one, and that no value leaks.
#![allow(
    clippy::disallowed_methods,
    reason = "tests set up and read their own files"
)]
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};

use reqwest::StatusCode;
use serde_json::{Value, json};

use crate::common;
use common::{Serving, serve, serves_again, write_settings};

const EMAIL: &str = "test@example.com";
/// MCP login's issuer; the test reaches the server at its real address.
const PUBLIC_URL: &str = "http://localhost:7979";
/// A dummy, set through `settings_save`.
const SECRET: &str = "dummy-secret-c0ffee";

struct Bowerbird {
    child: Child,
    url: String,
    serving: Serving,
    http: reqwest::Client,
    dir: PathBuf,
    /// Every line Bowerbird logged, and every operation answer this test saw.
    log: Arc<Mutex<Vec<String>>>,
    answers: Mutex<Vec<String>>,
}

impl Drop for Bowerbird {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Bowerbird {
    async fn start(dir: &Path) -> Self {
        write_settings(dir, &format!(", public_url: '{PUBLIC_URL}'"));
        let log: Arc<Mutex<Vec<String>>> = Arc::default();
        let (child, url, serving) =
            serve(Command::new(env!("CARGO_BIN_EXE_bowerbird")), dir, &log).await;
        Self {
            child,
            url,
            serving,
            http: reqwest::Client::new(),
            dir: dir.to_owned(),
            log,
            answers: Mutex::default(),
        }
    }

    /// Kills Bowerbird and starts it again on the same files, its log kept.
    async fn restart(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let (child, url, serving) = serve(
            Command::new(env!("CARGO_BIN_EXE_bowerbird")),
            &self.dir,
            &self.log,
        )
        .await;
        self.child = child;
        self.url = url;
        self.serving = serving;
    }

    /// Waits for the process to serve again after an in-place restart, and follows it.
    async fn served_again(&mut self) {
        self.url = serves_again(&mut self.serving)
            .await
            .unwrap_or_else(|| panic!("exited instead of serving again"));
    }

    async fn post(&self, path: &str, bearer: Option<&str>, body: Value) -> (StatusCode, String) {
        let mut request = self.http.post(format!("{}{path}", self.url)).json(&body);
        if let Some(bearer) = bearer {
            request = request.bearer_auth(bearer);
        }
        let response = request.send().await.unwrap();
        let cookie = response.headers().get(reqwest::header::SET_COOKIE);
        assert!(cookie.is_none(), "{path} set a cookie");
        let status = response.status();
        let body = response.text().await.unwrap();
        // Sign-in answers hold a Session by design.
        if path.starts_with("/api/") {
            self.answers.lock().unwrap().push(body.clone());
        }
        (status, body)
    }

    async fn session(&self, path: &str, password: &str) -> String {
        let (status, body) = self
            .post(path, None, json!({"email": EMAIL, "password": password}))
            .await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
        let body: Value = serde_json::from_str(&body).unwrap();
        body["session"].as_str().unwrap().to_owned()
    }

    async fn sign_in(&self, password: &str) -> String {
        self.session("/auth/sign-in", password).await
    }

    async fn sign_out(&self, session: &str) {
        let (status, body) = self.post("/auth/sign-out", Some(session), json!({})).await;
        assert_eq!(status, StatusCode::OK, "sign-out: {body}");
    }

    /// How an operation answers a Session.
    async fn as_session(&self, session: &str) -> StatusCode {
        let path = "/api/v1/operations/system_info";
        self.post(path, Some(session), json!({})).await.0
    }

    /// No answer, log line, metric, database row or file but the key's own holds a secret.
    async fn assert_nowhere(&self, session: &str, secrets: &[&str]) {
        let path = "/api/v1/operations/event_list";
        let (status, body) = self.post(path, Some(session), json!({"limit": 500})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let metrics = self.http.get(format!("{}/metrics", self.url));
        let metrics = metrics
            .bearer_auth(session)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(!self.log.lock().unwrap().is_empty(), "no log was captured");
        let mut found: Vec<String> = Vec::new();
        let mut check = |place: &dyn Fn() -> String, text: &str| {
            for secret in secrets {
                if text.contains(secret) {
                    found.push(format!("{secret} in {}", place()));
                }
            }
        };
        for body in self.answers.lock().unwrap().iter() {
            check(&|| format!("the answer {body}"), body);
        }
        for line in self.log.lock().unwrap().iter() {
            check(&|| format!("the log line {line}"), line);
        }
        check(&|| "/metrics".to_owned(), &metrics);
        let db = rusqlite::Connection::open_with_flags(
            self.dir.join("config/bowerbird.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let tables: Vec<String> = db
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        for table in tables {
            let mut select = db.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
            let columns = select.column_count();
            let mut rows = select.query([]).unwrap();
            while let Some(row) = rows.next().unwrap() {
                for column in 0..columns {
                    let text = match row.get_ref(column).unwrap() {
                        rusqlite::types::ValueRef::Text(bytes)
                        | rusqlite::types::ValueRef::Blob(bytes) => {
                            String::from_utf8_lossy(bytes).into_owned()
                        }
                        _ => continue,
                    };
                    check(&|| format!("table {table}"), &text);
                }
            }
        }
        let mut dirs = vec![self.dir.clone()];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if let Ok(bytes) = std::fs::read(&path) {
                    // A file can go between listing and reading, as the store's journal does.
                    let text = String::from_utf8_lossy(&bytes);
                    check(&|| path.display().to_string(), &text);
                }
            }
        }
        assert!(found.is_empty(), "{found:#?}");
    }
}

#[tokio::test]
async fn a_session_outlives_a_restart_and_ends_at_sign_out_or_a_new_password() {
    use base64::Engine as _;
    let dir = tempfile::tempdir().unwrap();
    let mut bowerbird = Bowerbird::start(dir.path()).await;
    bowerbird.session("/auth/setup", "first horse").await;
    let one = bowerbird.sign_in("first horse").await;
    let two = bowerbird.sign_in("first horse").await;
    assert_eq!(bowerbird.as_session(&one).await, StatusCode::OK);

    bowerbird.restart().await;
    assert_eq!(
        bowerbird.as_session(&one).await,
        StatusCode::OK,
        "restarted"
    );
    bowerbird.sign_out(&one).await;
    assert_eq!(bowerbird.as_session(&one).await, StatusCode::UNAUTHORIZED);
    assert_eq!(
        bowerbird.as_session(&two).await,
        StatusCode::OK,
        "the other"
    );

    let path = "/api/v1/operations/user_set";
    let new_password = json!({"password": "second horse", "current_password": "first horse"});
    let (status, body) = bowerbird.post(path, Some(&two), new_password).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bowerbird.as_session(&two).await, StatusCode::UNAUTHORIZED);
    let three = bowerbird.sign_in("second horse").await;
    assert_eq!(bowerbird.as_session(&three).await, StatusCode::OK);

    let set = "/api/v1/operations/settings_save";
    let input = json!({"secrets": {"tmdb.api_key": SECRET}});
    let (status, body) = bowerbird.post(set, Some(&three), input).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let list = "/api/v1/operations/secret_list";
    let (status, body) = bowerbird.post(list, Some(&three), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("tmdb.api_key"), "{body}");

    // The Session key as Bowerbird holds it, read the way it reads it.
    let secrets = bowerbird_secrets::Secrets::open(
        &dir.path().join("key"),
        &dir.path().join("config/secrets"),
    )
    .unwrap();
    let name = bowerbird_secrets::SecretName::try_new("auth.session_signing_key").unwrap();
    let base64 = secrets.peek(&name).unwrap().expose().to_owned();
    let key = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(&base64)
        .unwrap();
    let hex: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
    bowerbird
        .assert_nowhere(&three, &[&base64, &hex, &three, SECRET])
        .await;
}

/// Gets an agent a Token through MCP login: the test serves the agent's metadata document
/// on loopback and allows it as the person signed in with `session`.
async fn mcp_login(bowerbird: &Bowerbird, session: &str) -> String {
    use base64::Engine as _;
    use sha2::Digest as _;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client_id = format!("http://{}/client.json", listener.local_addr().unwrap());
    let document = json!({
        "client_id": client_id,
        "client_name": "agent",
        "redirect_uris": ["http://127.0.0.1/callback"],
    });
    let routes = axum::Router::new().route(
        "/client.json",
        axum::routing::get(move || async move { axum::Json(document) }),
    );
    tokio::spawn(async move { axum::serve(listener, routes).await });
    let verifier = "a-verifier-of-forty-three-or-more-characters-long";
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(sha2::Sha256::digest(verifier.as_bytes()));
    let redirect = "http://127.0.0.1:4567/callback";
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("response_type", "code")
        .append_pair("client_id", &client_id)
        .append_pair("redirect_uri", redirect)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("resource", &format!("{PUBLIC_URL}/mcp"))
        .finish();
    let consent = json!({"request": query, "allow": true, "scopes": ["read", "request", "manage"]});
    let (status, body) = bowerbird
        .post("/auth/consent", Some(session), consent)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let answer: Value = serde_json::from_str(&body).unwrap();
    let back = url::Url::parse(answer["redirect"].as_str().unwrap()).unwrap();
    let code = back
        .query_pairs()
        .find(|(name, _)| name == "code")
        .unwrap()
        .1;
    let form = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", "authorization_code")
        .append_pair("code", &code)
        .append_pair("client_id", &client_id)
        .append_pair("redirect_uri", redirect)
        .append_pair("code_verifier", verifier)
        .finish();
    let response = bowerbird
        .http
        .post(format!("{}/auth/token", bowerbird.url))
        .header("content-type", "application/x-www-form-urlencoded")
        .body(form)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK, "the token endpoint");
    let issued: Value = response.json().await.unwrap();
    issued["access_token"].as_str().unwrap().to_owned()
}

/// A `tools/call` of `system_info` over MCP: its status and `WWW-Authenticate`.
async fn mcp_call(bowerbird: &Bowerbird, token: &str) -> (StatusCode, String) {
    let call = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "system_info", "arguments": {}, "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
        }},
    });
    let response = bowerbird
        .http
        .post(format!("{}/mcp", bowerbird.url))
        .bearer_auth(token)
        .header("accept", "application/json, text/event-stream")
        .header("mcp-protocol-version", "2026-07-28")
        .header("mcp-method", "tools/call")
        .header("mcp-name", "system_info")
        .json(&call)
        .send()
        .await
        .unwrap();
    let status = response.status();
    let challenge = response
        .headers()
        .get(reqwest::header::WWW_AUTHENTICATE)
        .map(|value| value.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let body = response.text().await.unwrap();
    if status == StatusCode::OK {
        assert!(body.contains(r#""isError":false"#), "{body}");
    }
    (status, challenge)
}

#[tokio::test]
async fn a_token_from_mcp_login_outlives_a_restart_and_ends_at_revoke() {
    let dir = tempfile::tempdir().unwrap();
    let mut bowerbird = Bowerbird::start(dir.path()).await;
    let session = bowerbird.session("/auth/setup", "first horse").await;
    let (status, challenge) = mcp_call(&bowerbird, "").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(
        challenge.contains(&format!(
            r#"resource_metadata="{PUBLIC_URL}/.well-known/oauth-protected-resource/mcp""#
        )),
        "{challenge}"
    );
    let token = mcp_login(&bowerbird, &session).await;
    assert_eq!(mcp_call(&bowerbird, &token).await.0, StatusCode::OK);

    bowerbird.restart().await;
    assert_eq!(
        mcp_call(&bowerbird, &token).await.0,
        StatusCode::OK,
        "restarted"
    );
    assert_eq!(
        bowerbird.as_session(&token).await,
        StatusCode::OK,
        "REST too"
    );

    let (status, body) = bowerbird
        .post("/api/v1/operations/token_list", Some(&session), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let listed: Value = serde_json::from_str(&body).unwrap();
    let id = listed["tokens"][0]["id"].clone();
    let path = "/api/v1/operations/token_remove";
    let (status, body) = bowerbird
        .post(path, Some(&session), json!({"token_id": id}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        mcp_call(&bowerbird, &token).await.0,
        StatusCode::UNAUTHORIZED,
        "revoked"
    );
    bowerbird.assert_nowhere(&session, &[&token]).await;
}

/// Activity names a revoked Token's earlier Events by its name, not its id.
#[tokio::test]
async fn a_revoked_tokens_events_keep_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let bowerbird = Bowerbird::start(dir.path()).await;
    let session = bowerbird.session("/auth/setup", "first horse").await;
    let token = mcp_login(&bowerbird, &session).await;
    let set = json!({"secrets": {"spare.agent": "x"}});
    let (status, body) = bowerbird
        .post("/api/v1/operations/settings_save", Some(&token), set)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, body) = bowerbird
        .post("/api/v1/operations/token_list", Some(&session), json!({}))
        .await;
    let id = serde_json::from_str::<Value>(&body).unwrap()["tokens"][0]["id"].clone();
    let (status, body) = bowerbird
        .post(
            "/api/v1/operations/token_remove",
            Some(&session),
            json!({"token_id": id}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let list = json!({"names": ["secret.saved"]});
    let (status, body) = bowerbird
        .post("/api/v1/operations/event_list", Some(&session), list)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let listed: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(listed["items"][0]["by"], id, "{body}");
    let by = id.as_str().unwrap();
    assert_eq!(
        listed["callers"][by],
        json!({"name": "agent", "removed": true}),
        "{body}"
    );
}

#[tokio::test]
async fn a_user_and_a_token_read_back_the_same_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let mut bowerbird = Bowerbird::start(dir.path()).await;
    let session = bowerbird.session("/auth/setup", "first horse").await;
    mcp_login(&bowerbird, &session).await;
    let users = "/api/v1/operations/user_list";
    let tokens = "/api/v1/operations/token_list";
    let (_, users_before) = bowerbird.post(users, Some(&session), json!({})).await;
    let (_, tokens_before) = bowerbird.post(tokens, Some(&session), json!({})).await;
    let listed: Value = serde_json::from_str(&tokens_before).unwrap();
    assert_eq!(listed["tokens"][0]["user"], json!(EMAIL), "{tokens_before}");

    bowerbird.restart().await;
    let (status, users_after) = bowerbird.post(users, Some(&session), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{users_after}");
    assert_eq!(users_after, users_before);
    let (_, tokens_after) = bowerbird.post(tokens, Some(&session), json!({})).await;
    assert_eq!(tokens_after, tokens_before);
}

/// A save that needs a restart runs the binary again in place after the hold; the
/// new process answers another `started_at`, and the Session still works.
#[tokio::test]
async fn a_saved_setting_restarts_the_binary_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let mut bowerbird = Bowerbird::start(dir.path()).await;
    let session = bowerbird.session("/auth/setup", "first horse").await;
    let info = "/api/v1/operations/system_info";
    let (status, body) = bowerbird.post(info, Some(&session), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let before: Value = serde_json::from_str(&body).unwrap();

    let set = json!({"values": {"server.mode": "shadow"}});
    let (status, body) = bowerbird
        .post("/api/v1/operations/settings_save", Some(&session), set)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let answer: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(answer["restarting"], true, "{body}");
    assert_eq!(answer["restart_in"], 3, "{body}");

    bowerbird.served_again().await;
    let (status, body) = bowerbird.post(info, Some(&session), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let after: Value = serde_json::from_str(&body).unwrap();
    let started_at = |info: &Value| info["started_at"].as_str().unwrap().to_owned();
    assert!(
        started_at(&after) > started_at(&before),
        "{before} then {after}"
    );
}

/// An environment variable for a Secret field is left out at start, logged by its
/// key, and raises the `unknown_key` Warning; the start goes on. A client secret sealed
/// before keeps OIDC on with no variable for it, and its field reads not pinned
/// though the environment pins the rest of the group.
#[tokio::test]
async fn the_environment_sets_no_secret_and_one_sealed_before_keeps_working() {
    const TYPED: &str = "typed-into-the-environment-c0ffee";
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), &format!(", public_url: '{PUBLIC_URL}'"));
    let folder = dir.path().join("config/secrets");
    std::fs::create_dir(&folder).unwrap();
    let secrets = bowerbird_secrets::Secrets::open(&dir.path().join("key"), &folder).unwrap();
    let name = bowerbird_secrets::SecretName::try_new("auth.oidc.client_secret").unwrap();
    let value = bowerbird_secrets::Plaintext::new(SECRET.to_owned());
    secrets.set_blocking(&name, &value).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_bowerbird"));
    command.envs([
        ("BOWERBIRD_AUTH__PROVIDER", "oidc"),
        ("BOWERBIRD_AUTH__OIDC__ISSUER", "http://127.0.0.1:9"),
        ("BOWERBIRD_AUTH__OIDC__CLIENT_ID", "bowerbird"),
        ("BOWERBIRD_TMDB__API_KEY", TYPED),
    ]);
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let (child, url, serving) = serve(command, dir.path(), &log).await;
    let bowerbird = Bowerbird {
        child,
        url,
        serving,
        http: reqwest::Client::new(),
        dir: dir.path().to_owned(),
        log,
        answers: Mutex::default(),
    };
    let state = bowerbird
        .http
        .get(format!("{}/auth/session", bowerbird.url));
    let state: Value = state.send().await.unwrap().json().await.unwrap();
    assert_eq!(state["oidc"], json!("single sign-on"), "{state}");

    let warned = bowerbird.log.lock().unwrap().iter().any(|line| {
        line.contains("left out")
            && line.contains("tmdb.api_key")
            && line.contains("BOWERBIRD_TMDB__API_KEY")
    });
    assert!(warned, "no WARN line names tmdb.api_key");
    let session = bowerbird.session("/auth/setup", "first horse").await;
    let path = "/api/v1/operations/warning_list";
    let (status, body) = bowerbird.post(path, Some(&session), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let warnings: Value = serde_json::from_str(&body).unwrap();
    let reasons: Vec<&Value> = (warnings["items"].as_array().unwrap().iter())
        .filter(|warning| warning["kind"] == "unknown_key")
        .map(|warning| &warning["reason"])
        .collect();
    assert_eq!(reasons, [&json!("environment: tmdb.api_key")], "{body}");

    let path = "/api/v1/operations/settings_get";
    let (status, body) = bowerbird.post(path, Some(&session), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let view: Value = serde_json::from_str(&body).unwrap();
    let mut pinned = Vec::new();
    pinned_keys(&view["fields"], &mut pinned);
    assert!(
        pinned.contains(&"auth.oidc.issuer".to_owned()),
        "{pinned:?}"
    );
    assert!(
        !pinned
            .iter()
            .any(|key| key.contains("secret") || key == "tmdb.api_key"),
        "{pinned:?}"
    );
    assert_eq!(
        view["values"]["auth"]["oidc"]["client_secret"],
        json!("auth.oidc.client_secret")
    );
    assert!(view["values"]["tmdb"]["api_key"].is_null(), "{body}");
    bowerbird.assert_nowhere(&session, &[TYPED, SECRET]).await;
}

/// Every Field key under `fields` that reads pinned.
fn pinned_keys(fields: &Value, out: &mut Vec<String>) {
    for field in fields.as_array().into_iter().flatten() {
        if !field["pinned"].is_null() {
            out.push(field["key"].as_str().unwrap().to_owned());
        }
        pinned_keys(&field["fields"], out);
    }
}

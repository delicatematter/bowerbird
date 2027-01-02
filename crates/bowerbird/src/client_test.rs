//! `settings_save` with `test_client`: asks the download client with the values of the save, and
//! stores nothing. The save's own refusals come first, so a stored Secret goes to no new address.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use bowerbird_config::config::{ClientTest, Joint, JointCheck, JointSave};
use bowerbird_core::OperationError;
use bowerbird_core::plugin::{ClientState, DownloadClientKind};
use bowerbird_download_clients::REFUSED_FOR;
use bowerbird_download_clients::qbittorrent::QbittorrentSettings;
use bowerbird_http::HttpClient;
use bowerbird_secrets::{Plaintext, Secrets, hashed};
use serde_json::{Map, Value};

use crate::download_client::{chosen_in, kind, section};

/// The last sign-in refused, as a hash: qBittorrent bans an address after five wrong passwords,
/// and each test is a client of its own, which remembers none.
struct Refused {
    at: Instant,
    sign_in: String,
    test: ClientTest,
}

type LastRefused = Arc<Mutex<Option<Refused>>>;

pub(crate) fn joint_check(http: HttpClient, secrets: Secrets) -> JointCheck {
    let last = LastRefused::default();
    Arc::new(move |save: JointSave| {
        let (http, secrets, last) = (http.clone(), secrets.clone(), Arc::clone(&last));
        Box::pin(async move {
            let mut joint = Joint::default();
            if save.test_client && !save.refused {
                let secrets = secrets.with_given(save.secrets);
                joint.client = Some(test(&save.after, http, secrets, &last).await?);
            }
            Ok(joint)
        })
    })
}

async fn test(
    values: &Map<String, Value>,
    http: HttpClient,
    secrets: Secrets,
    last: &LastRefused,
) -> Result<ClientTest, OperationError> {
    let sign_in = password_sign_in(values, &secrets);
    if let Some(sign_in) = sign_in.clone() {
        let last = Arc::clone(last);
        let known = bowerbird_core::blocking(move || known(&last, &sign_in)).await?;
        if let Some(test) = known {
            return Ok(test);
        }
    }
    let Some(client) = chosen_in(values, http, secrets)? else {
        return Ok(ClientTest {
            state: ClientState::Off,
            error: None,
        });
    };
    let error = client.list().await.err();
    let test = ClientTest {
        state: error.as_ref().map_or(ClientState::Ready, ClientState::of),
        error: error.map(|error| error.message),
    };
    if let Some(sign_in) = sign_in.filter(|_| test.state == ClientState::Refused) {
        let hash = bowerbird_core::blocking(move || hashed::hash(sign_in.expose())).await?;
        // Without a hash the next test only asks again.
        if let Ok(sign_in) = hash {
            *last.lock().unwrap_or_else(PoisonError::into_inner) = Some(Refused {
                at: Instant::now(),
                sign_in,
                test: test.clone(),
            });
        }
    }
    Ok(test)
}

/// What a test of `sign_in` answered while that refusal is still believed.
fn known(last: &LastRefused, sign_in: &Plaintext) -> Option<ClientTest> {
    let last = last.lock().unwrap_or_else(PoisonError::into_inner);
    (last.as_ref())
        .filter(|last| {
            last.at.elapsed() < REFUSED_FOR && hashed::verify(sign_in.expose(), &last.sign_in)
        })
        .map(|last| last.test.clone())
}

/// The address, user name and password as one text; `None` for what bans nobody: an API key, or
/// Transmission, whose limit is off by default and 100 wrong passwords when on, Deluge or
/// rTorrent.
fn password_sign_in(values: &Map<String, Value>, secrets: &Secrets) -> Option<Plaintext> {
    let settings: QbittorrentSettings = section(values);
    if kind(values) != DownloadClientKind::Qbittorrent || settings.api_key.is_some() {
        return None;
    }
    let password = (settings.password.as_ref()).and_then(|name| secrets.peek(name));
    let password = password.as_ref().map(|password| password.expose());
    let of = (settings.url.as_deref(), settings.username.as_deref());
    Some(Plaintext::new(format!("{of:?} {password:?}")))
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests read their own files")]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::sync::atomic::Ordering;

    use axum::response::IntoResponse as _;
    use serde_json::{Value, json};

    use crate::settings_save::{STAND_IN_PASSWORD, stand_in};
    use crate::testing::call;

    fn typed(url: &str, password: &str) -> Value {
        json!({
            "values": {"qbittorrent.url": url, "qbittorrent.username": "admin",
                "qbittorrent.password": "qbittorrent.password"},
            "secrets": {"qbittorrent.password": password},
        })
    }

    async fn test(app: &crate::App, mut input: Value) -> Value {
        input["test_client"] = json!(true);
        call(app, "settings_save", input).await
    }

    /// Each settings and Secret file under `dir`, with its bytes.
    fn files(dir: &Path, found: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).expect("folder") {
            let path = entry.expect("entry").path();
            let name = path.display().to_string();
            if path.is_dir() {
                files(&path, found);
            } else if name.ends_with(".yaml") || name.contains("secret") {
                found.insert(name, std::fs::read(&path).expect("file"));
            }
        }
    }

    /// The typed values are asked, over what is saved, and neither they nor the password stay.
    #[tokio::test]
    async fn a_client_test_asks_with_the_typed_values_and_stores_nothing() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = crate::app_offline(dir.path());
        let (_a, saved) = stand_in().await;
        let (b, other) = stand_in().await;
        let state = async || {
            // First: it uses the saved password, which secret_list then says.
            let client = call(&app, "download_list", json!({})).await["client"].clone();
            let mut found = BTreeMap::new();
            files(dir.path(), &mut found);
            let settings = call(&app, "settings_get", json!({})).await["values"].clone();
            let secrets = call(&app, "secret_list", json!({})).await;
            let events = call(&app, "event_list", json!({})).await["items"].clone();
            (found, settings, secrets, events, client)
        };
        let before = state().await;
        assert_eq!(before.4, "off");
        let answer = test(&app, typed(&saved, STAND_IN_PASSWORD)).await;
        assert_eq!(answer["client"]["state"], "ready", "{answer}");
        assert_eq!(answer["plan"], true, "{answer}");
        assert!(!answer.to_string().contains(STAND_IN_PASSWORD), "{answer}");
        assert_eq!(state().await, before);

        call(&app, "settings_save", typed(&saved, STAND_IN_PASSWORD)).await;
        let before = state().await;
        for (url, password, said) in [
            (other.as_str(), STAND_IN_PASSWORD, "ready"),
            (other.as_str(), "not-the-password", "refused"),
            ("http://127.0.0.1:1/", STAND_IN_PASSWORD, "down"),
        ] {
            let answer = test(&app, typed(url, password)).await;
            assert_eq!(answer["client"]["state"], said, "{answer}");
            assert_eq!(state().await, before, "{said}");
        }
        assert_eq!(b.refused.load(Ordering::SeqCst), 1);
    }

    /// The client typed is the one asked, while the saved one stays the chosen one.
    #[tokio::test]
    async fn a_client_test_asks_the_client_picked_and_leaves_the_saved_one() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = crate::app_offline(dir.path());
        let (_saved, url) = stand_in().await;
        call(&app, "settings_save", typed(&url, STAND_IN_PASSWORD)).await;
        let transmission = axum::Router::new().route(
            "/transmission/rpc",
            axum::routing::post(|headers: axum::http::HeaderMap| async move {
                // admin:right
                if headers
                    .get("authorization")
                    .is_none_or(|sent| sent != "Basic YWRtaW46cmlnaHQ=")
                {
                    return axum::http::StatusCode::UNAUTHORIZED.into_response();
                }
                let arguments = json!({"rpc-version": 17, "torrents": []});
                axum::Json(json!({"result": "success", "arguments": arguments})).into_response()
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let address = listener.local_addr().expect("address");
        tokio::spawn(async move { axum::serve(listener, transmission).await });
        for (password, said) in [
            ("wrong", "refused"),
            ("right", "ready"),
            ("wrong", "refused"),
        ] {
            let answer = test(
                &app,
                json!({
                    "values": {"downloads.client": "transmission",
                        "transmission.url": format!("http://{address}"),
                        "transmission.username": "admin",
                        "transmission.password": "transmission.password"},
                    "secrets": {"transmission.password": password},
                }),
            )
            .await;
            assert_eq!(answer["client"]["state"], said, "{answer}");
        }
        let values = call(&app, "settings_get", json!({})).await["values"].clone();
        assert_eq!(values["downloads"]["client"], "qbittorrent");
        assert_eq!(values["transmission"]["url"], Value::Null);
        let client = call(&app, "download_list", json!({})).await["client"].clone();
        assert_eq!(client, "ready");
    }

    /// The running client is signed in at the same address: its session answers for no other password.
    #[tokio::test]
    async fn a_wrong_password_fails_while_the_client_is_signed_in() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = crate::app_offline(dir.path());
        let (_a, url) = stand_in().await;
        call(&app, "settings_save", typed(&url, STAND_IN_PASSWORD)).await;
        let client = async || call(&app, "download_list", json!({})).await["client"].clone();
        assert_eq!(client().await, "ready");
        let secret = |password: &str| json!({"secrets": {"qbittorrent.password": password}});
        let answer = test(&app, secret("not-the-password")).await;
        assert_eq!(answer["client"]["state"], "refused", "{answer}");
        assert_eq!(client().await, "ready", "the saved one still works");
        // Saved all the same, it ends the session.
        call(&app, "settings_save", secret("not-the-password")).await;
        assert_eq!(client().await, "refused");
        let answer = test(&app, json!({})).await;
        assert_eq!(answer["client"]["state"], "refused", "{answer}");
    }

    /// The save refuses it, so the test sends the stored password nowhere.
    #[tokio::test]
    async fn a_client_test_sends_no_saved_password_to_a_new_address() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = crate::app_offline(dir.path());
        let (_a, saved) = stand_in().await;
        let (b, other) = stand_in().await;
        call(&app, "settings_save", typed(&saved, STAND_IN_PASSWORD)).await;
        let answer = test(&app, json!({"values": {"qbittorrent.url": other}})).await;
        assert_eq!(answer["errors"][0]["field"], "qbittorrent.password");
        assert_eq!(answer["client"], Value::Null, "{answer}");
        assert_eq!(b.logins.load(Ordering::SeqCst), 0);

        // At its own address the saved one is used.
        let same = json!({"values": {"qbittorrent.category": "films"}});
        let answer = test(&app, same).await;
        assert_eq!(answer["client"]["state"], "ready", "{answer}");
    }

    /// qBittorrent bans an address after five wrong passwords.
    #[tokio::test]
    async fn a_refused_password_tested_again_is_not_sent_again() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = crate::app_offline(dir.path());
        let (client, url) = stand_in().await;
        let first = test(&app, typed(&url, "wrong-one")).await;
        assert_eq!(first["client"]["state"], "refused", "{first}");
        for _ in 0..3 {
            let again = test(&app, typed(&url, "wrong-one")).await;
            assert_eq!(again["client"], first["client"]);
        }
        assert_eq!(client.refused.load(Ordering::SeqCst), 1);
        test(&app, typed(&url, "wrong-two")).await;
        assert_eq!(client.refused.load(Ordering::SeqCst), 2);
        let right = test(&app, typed(&url, STAND_IN_PASSWORD)).await;
        assert_eq!(right["client"]["state"], "ready", "{right}");
    }
}

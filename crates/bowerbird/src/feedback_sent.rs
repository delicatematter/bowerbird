//! `feedback_add` and `feedback_list` against a stand-in for the project's relay.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use bowerbird_core::Registry;
use serde_json::{Value, json};

use crate::test_router::{mcp_answer, router_with, session_of, token_of, tool};

type Answer = fn() -> Response;
/// Each report the relay got, with its version and install id.
type Got = Arc<Mutex<Vec<(Value, String, String)>>>;

struct Stand {
    router: Router,
    registry: Arc<Registry>,
    token: String,
    got: Got,
    answer: Arc<Mutex<Answer>>,
    relay: tokio::task::JoinHandle<()>,
    _dir: tempfile::TempDir,
}

type Relay = (Got, Arc<Mutex<Answer>>);

async fn relay(
    State((got, answer)): State<Relay>,
    uri: Uri,
    headers: HeaderMap,
    body: String,
) -> Response {
    assert_eq!(uri.path(), "/feedback");
    let header = |name: &str| headers[name].to_str().unwrap().to_owned();
    got.lock().unwrap().push((
        serde_json::from_str(&body).unwrap(),
        header(bowerbird_http::VERSION_HEADER),
        header(bowerbird_http::INSTALL_HEADER),
    ));
    let answer = *answer.lock().unwrap();
    answer()
}

async fn stand() -> Stand {
    let got = Arc::default();
    let answer: Arc<Mutex<Answer>> =
        Arc::new(Mutex::new(|| StatusCode::NO_CONTENT.into_response()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let served = Router::new()
        .fallback(relay)
        .with_state((Arc::clone(&got), Arc::clone(&answer)));
    let relay = tokio::spawn(async move {
        let _ = axum::serve(listener, served).await;
    });
    let dir = tempfile::tempdir().unwrap();
    let sources = crate::SourceConstants {
        project_relay: Some(url),
        ..Default::default()
    };
    let (router, registry) = router_with(&dir, sources);
    let session = session_of(&router, "you@example.com").await;
    let token = token_of(&router, &session).await;
    Stand {
        router,
        registry,
        token,
        got,
        answer,
        relay,
        _dir: dir,
    }
}

impl Stand {
    /// The relay goes away: its port refuses connections.
    async fn close(&mut self) {
        self.relay.abort();
        let _ = (&mut self.relay).await;
    }

    async fn add(&self, report: Value) -> Result<Value, Value> {
        let answer = tool(&self.router, &self.token, "feedback_add", report).await;
        answer.map_err(|error| serde_json::from_str(&error).unwrap())
    }

    async fn sent(&self) -> Vec<Value> {
        let list = tool(&self.router, &self.token, "feedback_list", json!({})).await;
        list.unwrap()["items"].as_array().unwrap().clone()
    }

    fn got(&self) -> usize {
        self.got.lock().unwrap().len()
    }

    async fn save(&self, values: Value) {
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let saved = self
            .registry
            .call(context, "settings_save", json!({"values": values}));
        assert_eq!(saved.await.unwrap()["errors"], json!([]));
    }

    async fn agent_is_told(&self) -> bool {
        let (_, answer) = mcp_answer(
            &self.router,
            &self.token,
            "server/discover",
            None,
            json!({}),
        )
        .await;
        let instructions = answer["result"]["instructions"].as_str().unwrap();
        instructions.contains("feedback_add")
    }
}

#[tokio::test]
async fn a_report_goes_to_the_relay_once_and_is_listed_as_sent() {
    let stand = stand().await;
    let first = json!({"about": "title_search", "kind": "show", "doing": "Looking for a season",
        "happened": "It said nothing", "expected": "A reason"});
    let mut spaced = first.clone();
    spaced["about"] = json!("  title_search\n");
    spaced["feedback"] = json!(" ");

    let added = stand.add(spaced).await.unwrap();
    let second = stand
        .add(json!({"feedback": "é".repeat(1000)}))
        .await
        .unwrap();
    let again = stand.add(first.clone()).await.unwrap();

    assert_eq!(again, json!({"change": null}));
    let got = stand.got.lock().unwrap().clone();
    assert_eq!(got.len(), 2, "the repeat is not sent");
    let (report, version, install) = &got[0];
    let mut numbered = first.clone();
    numbered["id"] = added["change"]["feedback_id"].clone();
    assert_eq!(report, &numbered);
    assert_eq!(version, bowerbird_core::build::version());
    let info = tool(&stand.router, &stand.token, "system_info", json!({})).await;
    assert_eq!(install, info.unwrap()["install_id"].as_str().unwrap());

    let sent = stand.sent().await;
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0]["id"], second["change"]["feedback_id"]);
    assert_eq!(sent[1]["id"], added["change"]["feedback_id"]);
    for (field, value) in first.as_object().unwrap() {
        assert_eq!(&sent[1][field], value);
    }
    assert!(sent[1].get("feedback").is_none());
}

#[tokio::test]
async fn an_empty_or_too_long_report_is_refused_and_never_sent() {
    let stand = stand().await;
    for (report, says) in [
        (json!({}), "the report is empty"),
        (json!({"about": " ", "feedback": ""}), "the report is empty"),
        (
            json!({"doing": "é".repeat(1001)}),
            "at most 1000 characters in all; this has 1001",
        ),
        (
            json!({"about": "x", "feedback": "é".repeat(1000)}),
            "at most 1000 characters in all; this has 1001",
        ),
        (json!({"feedback": "x", "email": "x"}), "email"),
    ] {
        let error = stand.add(report).await.unwrap_err();
        assert_eq!(error["kind"], "invalid_input", "{error}");
        assert!(error["message"].as_str().unwrap().contains(says), "{error}");
    }
    assert_eq!(stand.got(), 0);
}

/// Off, or with no lookup through the project's relay, nothing leaves the machine and no agent is
/// asked for reports.
#[tokio::test]
async fn nothing_is_sent_while_feedback_is_off_or_the_project_relay_is_not_used() {
    let stand = stand().await;
    assert!(stand.agent_is_told().await);
    let off = "feedback is turned off here";
    let elsewhere = "feedback goes only to the project's relay";
    let project = bowerbird_metadata::PROJECT_RELAY;
    for (values, says) in [
        (json!({"feedback.enabled": false}), off),
        (
            json!({"feedback.enabled": true, "metadata.relay_url": "http://127.0.0.1:9"}),
            elsewhere,
        ),
        (
            json!({"metadata.relay_url": project, "metadata.films": "tmdb", "metadata.shows": "tmdb"}),
            elsewhere,
        ),
    ] {
        stand.save(values).await;
        let error = stand.add(json!({"feedback": "x"})).await.unwrap_err();
        assert_eq!(error["kind"], "conflict", "{error}");
        assert!(
            error["message"].as_str().unwrap().starts_with(says),
            "{error}"
        );
        assert!(!stand.agent_is_told().await);
    }
    assert_eq!(stand.got(), 0);
    assert!(stand.sent().await.is_empty());

    // One Kind through it is enough.
    stand.save(json!({"metadata.shows": "relay"})).await;
    assert!(stand.agent_is_told().await);
    stand.add(json!({"feedback": "x"})).await.unwrap();
    assert_eq!(stand.got(), 1);
}

#[tokio::test]
async fn a_report_the_relay_does_not_take_says_why_and_is_not_kept() {
    let stand = stand().await;
    let answers: [(Answer, &str, &str); 6] = [
        (
            || limited("install_limit"),
            "unavailable",
            "this Bowerbird has sent all the reports the relay takes from it in a day; try again in 2 hrs",
        ),
        (
            || limited("daily_limit"),
            "unavailable",
            "the relay takes no more reports today; try again in 2 hrs",
        ),
        (
            || {
                (
                    StatusCode::NOT_FOUND,
                    axum::Json(json!({"error": "unknown_path"})),
                )
                    .into_response()
            },
            "unavailable",
            "the relay does not take feedback yet; try again another day",
        ),
        (
            || {
                (
                    StatusCode::BAD_REQUEST,
                    axum::Json(json!({"error": "field"})),
                )
                    .into_response()
            },
            "forbidden",
            "the relay refused the report: 400 field",
        ),
        (
            || (StatusCode::FORBIDDEN, "<html>a page</html>").into_response(),
            "forbidden",
            "the relay refused the report: 403",
        ),
        (
            || {
                (
                    StatusCode::UPGRADE_REQUIRED,
                    axum::Json(json!({"error": "client_too_old"})),
                )
                    .into_response()
            },
            "forbidden",
            "serves only a newer Bowerbird",
        ),
    ];
    let tries = answers.len();
    for (answer, kind, says) in answers {
        *stand.answer.lock().unwrap() = answer;
        let error = stand.add(json!({"feedback": "x"})).await.unwrap_err();
        assert_eq!(error["kind"], kind, "{error}");
        assert!(
            error["message"].as_str().unwrap().ends_with(says),
            "{error}"
        );
    }
    assert!(stand.sent().await.is_empty());

    *stand.answer.lock().unwrap() = || StatusCode::NO_CONTENT.into_response();
    stand.add(json!({"feedback": "x"})).await.unwrap();
    assert_eq!(stand.got(), tries + 1, "no refusal pauses the relay");
}

/// Sent again after a lost answer, a report keeps its id, by which the relay stores it once. Until
/// then the list says that it is not confirmed.
#[tokio::test]
async fn a_report_without_an_answer_is_listed_and_sent_again_under_its_id() {
    let answers: [(Answer, &str); 3] = [
        (
            || {
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    axum::Json(json!({"error": "feedback_unavailable"})),
                )
                    .into_response()
            },
            "send the same report again, word for word: it is stored once",
        ),
        (
            || {
                (
                    StatusCode::GATEWAY_TIMEOUT,
                    [("retry-after", "120")],
                    "<html>",
                )
                    .into_response()
            },
            "send the same report again in 2 mins, word for word: it is stored once",
        ),
        // The connection closes with no answer.
        (
            || panic!("a relay that breaks off"),
            "send the same report again, word for word: it is stored once",
        ),
    ];
    for (answer, says) in answers {
        let stand = stand().await;
        let report = json!({"feedback": "x"});
        *stand.answer.lock().unwrap() = answer;
        for _ in 0..2 {
            let error = stand.add(report.clone()).await.unwrap_err();
            assert_eq!(error["kind"], "unavailable", "{error}");
            assert!(
                error["message"].as_str().unwrap().ends_with(says),
                "{error}"
            );
        }
        let listed = stand.sent().await;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["unconfirmed"], json!(true));

        *stand.answer.lock().unwrap() = || StatusCode::NO_CONTENT.into_response();
        let added = stand.add(report.clone()).await.unwrap();
        assert_eq!(added["change"]["feedback_id"], listed[0]["id"]);
        assert_eq!(
            stand.add(report).await.unwrap(),
            json!({"change": null}),
            "stored already"
        );
        let got = stand.got.lock().unwrap().clone();
        assert_eq!(got.len(), 3);
        assert!(got.iter().all(|(sent, ..)| sent["id"] == listed[0]["id"]));
        let listed = stand.sent().await;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["unconfirmed"], json!(false));
    }
}

/// What never left is not listed; what an earlier try may have stored stays.
#[tokio::test]
async fn a_relay_that_cannot_be_reached_lists_no_new_report() {
    let mut stand = stand().await;
    let earlier = json!({"feedback": "sent before"});
    // Closed, so that no kept connection outlives the relay.
    *stand.answer.lock().unwrap() =
        || (StatusCode::BAD_GATEWAY, [("connection", "close")]).into_response();
    stand.add(earlier.clone()).await.unwrap_err();
    stand.close().await;

    for report in [json!({"feedback": "new"}), earlier] {
        let error = stand.add(report).await.unwrap_err();
        assert_eq!(
            error["message"],
            "the relay cannot be reached, so nothing was sent; try again in a few minutes"
        );
    }
    let listed = stand.sent().await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["feedback"], "sent before");
}

fn limited(reason: &str) -> Response {
    let body = axum::Json(json!({"error": reason}));
    (
        StatusCode::TOO_MANY_REQUESTS,
        [("retry-after", "7200")],
        body,
    )
        .into_response()
}

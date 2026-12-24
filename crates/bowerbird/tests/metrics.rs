//! `/metrics` through the built binary after a small run, and docs/metrics.md against the
//! names the code sets.
#![allow(
    clippy::disallowed_methods,
    reason = "tests set up and read their own files"
)]
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use reqwest::StatusCode;
use serde_json::{Value, json};

use crate::common;
use common::{serve, write_settings};

struct Client {
    http: reqwest::Client,
    url: String,
    session: String,
}

impl Client {
    async fn call(&self, name: &str, input: Value) -> (StatusCode, Value) {
        let response = self
            .http
            .post(format!("{}/api/v1/operations/{name}", self.url))
            .bearer_auth(&self.session)
            .json(&input)
            .send()
            .await
            .unwrap();
        let status = response.status();
        (status, response.json().await.unwrap())
    }
}

/// The sample of `series` exactly, e.g. `bowerbird_live_streams` or
/// `bowerbird_schedule_failing{schedule="pruning"}`.
fn value(scrape: &str, series: &str) -> f64 {
    scrape
        .lines()
        .find_map(|line| line.strip_prefix(series)?.strip_prefix(' ')?.parse().ok())
        .unwrap_or_else(|| panic!("no {series}\n{scrape}"))
}

/// The built binary serving from its own folder, with a Media path `films` and a Tracker `alpha`
/// whose one search has failed.
struct Run {
    child: std::process::Child,
    client: Client,
    url: String,
    media: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

impl Run {
    async fn scrape(mut self) -> String {
        let scrape = self
            .client
            .http
            .get(format!("{}/metrics", self.url))
            .bearer_auth(&self.client.session)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        let _ = self.child.kill();
        let _ = self.child.wait();
        scrape
    }
}

async fn small_run() -> Run {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "");
    let media = dir.path().join("films");
    std::fs::create_dir_all(&media).unwrap();
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let (child, url, _) = serve(
        Command::new(env!("CARGO_BIN_EXE_bowerbird")),
        dir.path(),
        &log,
    )
    .await;
    let http = reqwest::Client::new();
    let setup = http
        .post(format!("{url}/auth/setup"))
        .json(&json!({"email": "root@root.local", "password": "root horse"}))
        .send()
        .await
        .unwrap();
    let session: Value = setup.json().await.unwrap();
    let client = Client {
        http: http.clone(),
        url: url.clone(),
        session: session["session"].as_str().unwrap().to_owned(),
    };

    // An Indexer on a port nothing listens on: its one request fails without leaving the
    // machine. No Feed: its first poll runs beside the scrape and holds a call of the quota
    // until it fails.
    let library = json!({"kind": "library", "id": "library", "item": {
        "media_paths": [{"id": "films", "path": media, "placement": [{"kind": "film"}]}],
        "default_for_films": "films", "default_for_shows": "films",
    }});
    let indexer = json!({"kind": "tracker", "id": "alpha", "item": {
        "name": "Alpha", "adapter": "example-key", "variables": {"key_header": "X-Api-Key"},
        "url": "http://127.0.0.1:1/", "api_key": "tracker.alpha.api_key",
        "rate_limit": {"calls": "60/m", "at_once": 5, "daily": "100/d"},
        "check_new_releases": false,
    }});
    let secrets = json!({"tracker.alpha.api_key": "dummy"});
    let (status, answer) = client
        .call(
            "settings_save",
            json!({"config": [library, indexer], "secrets": secrets}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let query = json!({"kind": "show", "name": "Severance", "season": 2, "number": 5, "ids": {"tvdb_id": 371_980}});
    let (status, answer) = client
        .call(
            "indexer_test",
            json!({"indexer_id": "alpha", "query": query}),
        )
        .await;
    assert_ne!(status, StatusCode::OK, "nothing answers there: {answer}");
    Run {
        child,
        client,
        url,
        media,
        _dir: dir,
    }
}

/// Each name the issue added has a series, with a value the run makes true.
#[tokio::test]
async fn a_small_run_scrapes_every_new_name_with_a_true_value() {
    let run = small_run().await;
    let client = &run.client;
    let (http, url) = (&client.http, &run.url);

    let (_, schedules) = client.call("schedule_list", json!({})).await;
    let retention = schedules["schedules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "pruning")
        .unwrap()["id"]
        .clone();
    // A start runs what is due, so this one may be running already.
    let mut started = None;
    let mut ended = false;
    let mut every = tokio::time::interval(Duration::from_millis(100));
    for _ in 0..100 {
        every.tick().await;
        let Some(id) = &started else {
            let (status, run) = client
                .call("schedule_run", json!({"schedule_id": retention}))
                .await;
            if status == StatusCode::OK {
                started = Some(run["id"].clone());
            }
            continue;
        };
        let (_, listed) = client.call("schedule_list", json!({})).await;
        let runs = listed["schedules"].as_array().unwrap().iter();
        let mut runs = runs.flat_map(|s| s["runs"].as_array().unwrap());
        if runs.any(|run| run["id"] == *id && !run["finished_at"].is_null()) {
            ended = true;
            break;
        }
    }
    assert!(ended, "retention never ended");

    let live = http
        .get(format!("{url}/api/v1/live"))
        .bearer_auth(&client.session)
        .send()
        .await
        .unwrap();
    assert_eq!(live.status(), StatusCode::OK);

    let scrape = run.scrape().await;

    // This process states what the binary under test was compiled with.
    bowerbird_core::build::stamp(
        option_env!("BOWERBIRD_VERSION"),
        option_env!("BOWERBIRD_COMMIT"),
    );
    let version = bowerbird_core::build::version();
    assert_eq!(
        value(
            &scrape,
            &format!(r#"bowerbird_build_info{{version="{version}"}}"#)
        ),
        1.0
    );
    assert_eq!(value(&scrape, "bowerbird_live_streams"), 1.0);
    for stage in ["search", "decide", "fetch", "process", "place"] {
        let series = format!(r#"bowerbird_jobs_oldest_age_seconds{{stage="{stage}"}}"#);
        assert_eq!(value(&scrape, &series), 0.0, "no Job runs");
    }
    assert_eq!(value(&scrape, "bowerbird_want_placed_seconds_count"), 0.0);

    let failed = value(
        &scrape,
        r#"bowerbird_indexer_requests_total{indexer="alpha",purpose="search",outcome="failed"}"#,
    );
    assert!(failed >= 1.0, "{scrape}");
    assert_eq!(
        value(
            &scrape,
            r#"bowerbird_indexer_quota_remaining{indexer="alpha"}"#
        ),
        100.0,
        "a call that never connects spends no quota"
    );
    assert_eq!(
        value(&scrape, r#"bowerbird_indexer_quota_limit{indexer="alpha"}"#),
        100.0
    );
    assert_eq!(
        value(&scrape, r#"bowerbird_rate_limit_paused{service="alpha"}"#),
        0.0
    );
    assert!(
        !scrape.contains(r#"bowerbird_rate_limit_resumes_timestamp_seconds{service="alpha"}"#),
        "nothing to resume\n{scrape}"
    );
    let up =
        bowerbird_core::date::now_seconds() as f64 - value(&scrape, "process_start_time_seconds");
    assert!((0.0..300.0).contains(&up), "{scrape}");
    assert_eq!(
        value(
            &scrape,
            r#"bowerbird_indexer_sign_in_held{indexer="alpha"}"#
        ),
        0.0
    );

    let free = value(
        &scrape,
        r#"bowerbird_media_path_free_bytes{media_path="films"}"#,
    );
    assert!(free > 0.0, "{scrape}");
    assert!(value(&scrape, "bowerbird_store_bytes") > 0.0);
    assert!(value(&scrape, "bowerbird_event_log_events") > 0.0);
    let oldest = value(&scrape, "bowerbird_event_log_oldest_age_seconds");
    assert!((0.0..60.0).contains(&oldest), "{scrape}");
    let since = value(
        &scrape,
        r#"bowerbird_schedule_last_success_age_seconds{schedule="pruning"}"#,
    );
    assert!((0.0..60.0).contains(&since), "{scrape}");
    assert_eq!(
        value(&scrape, r#"bowerbird_schedule_failing{schedule="pruning"}"#),
        0.0
    );

    // Histograms, the operation duration with no label but `le`.
    let calls = value(
        &scrape,
        r#"bowerbird_operation_duration_seconds_bucket{le="+Inf"}"#,
    );
    assert!(calls >= 4.0, "{scrape}");
    assert!(
        scrape
            .contains(r#"bowerbird_http_request_duration_seconds_bucket{method="POST",le="+Inf"}"#),
        "{scrape}"
    );
    assert!(!scrape.contains("bowerbird_import_rate_limit_waits_total"));
    let mut typed = BTreeSet::new();
    for line in scrape.lines().filter(|l| l.starts_with("# TYPE ")) {
        assert!(typed.insert(line), "two recorders set {line}");
    }
}

/// Each label's name and value pairs in a Prometheus text line, `\"` and `\\` unescaped.
fn labels(line: &str) -> Vec<(String, String)> {
    let Some(open) = line.find('{') else {
        return Vec::new();
    };
    let mut pairs = Vec::new();
    let mut rest = &line[open + 1..];
    while let Some((name, after)) = rest.split_once("=\"") {
        let mut value = String::new();
        let mut chars = after.char_indices();
        let end = loop {
            match chars.next().unwrap() {
                (_, '\\') => value.push(chars.next().unwrap().1),
                (at, '"') => break at,
                (_, c) => value.push(c),
            }
        };
        pairs.push((name.trim_start_matches(',').to_owned(), value));
        rest = &after[end + 1..];
        if rest.starts_with('}') {
            break;
        }
    }
    pairs
}

/// observability.md, "Labels are fixed sets or Config names": text a caller or the
/// library chose reaches no label, even when it rides on a request that is counted.
#[tokio::test]
async fn every_label_is_a_fixed_word_or_a_config_name() {
    let run = small_run().await;
    let client = &run.client;
    let unknown = "Quiet Orchard 2019";
    let (status, _) = client.call(unknown, json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let brew = reqwest::Method::from_bytes(b"BREW").unwrap();
    let _ = client
        .http
        .request(brew, format!("{}/api/v1/operations/title_list", run.url))
        .send()
        .await
        .unwrap();
    let (_, settings) = client.call("settings_get", json!({})).await;
    let relay = settings["values"]["metadata"]["relay_url"]
        .as_str()
        .unwrap()
        .to_owned();
    let media = run.media.to_str().unwrap().to_owned();
    let scrape = run.scrape().await;

    for chosen in [unknown, "BREW", "Severance", media.as_str(), "127.0.0.1"] {
        assert!(!scrape.contains(chosen), "{chosen} in\n{scrape}");
    }
    bowerbird_core::build::stamp(
        option_env!("BOWERBIRD_VERSION"),
        option_env!("BOWERBIRD_COMMIT"),
    );
    let version = bowerbird_core::build::version();
    let config_names = ["alpha", "films", relay.as_str()];
    let words = [
        "answer",
        "cause",
        "direction",
        "event",
        "kind",
        "method",
        "operation",
        "outcome",
        "purpose",
        "reason",
        "schedule",
        "source",
        "stage",
        "state",
        "status",
    ];
    let word = |value: &str| {
        !value.is_empty() && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    let mut seen = 0;
    for line in scrape.lines().filter(|l| !l.starts_with('#')) {
        for (name, value) in labels(line) {
            seen += 1;
            let fits = match name.as_str() {
                "indexer" | "media_path" | "sink" => config_names.contains(&&*value),
                // A Tracker's name or the relay's address, or a Metadata source's fixed name.
                "service" => config_names.contains(&&*value) || word(&value),
                "version" => value == version,
                "le" => value == "+Inf" || value.parse::<f64>().is_ok(),
                name if words.contains(&name) => word(&value),
                _ => false,
            };
            assert!(fits, "{name}=\"{value}\" in {line}");
        }
    }
    assert!(seen > 20, "{scrape}");
}

/// Every name a `counter!`, `gauge!` or `histogram!` sets in crates/*/src, from one string
/// literal.
fn names_in_code(root: &Path) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut dirs = vec![root.join("crates")];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n != "target") {
                    dirs.push(path);
                }
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for macro_name in ["counter!(", "gauge!(", "histogram!("] {
                for (at, _) in text.match_indices(macro_name) {
                    let rest = text[at + macro_name.len()..].trim_start();
                    let Some(rest) = rest.strip_prefix('"') else {
                        continue;
                    };
                    let name = &rest[..rest.find('"').unwrap()];
                    if name.starts_with("bowerbird_") || name.starts_with("process_") {
                        names.insert(name.to_owned());
                    }
                }
            }
        }
    }
    names
}

/// Every `bowerbird_…` name in backticks in the first column of docs/metrics.md's table.
fn names_in_doc(root: &Path) -> BTreeSet<String> {
    let doc = std::fs::read_to_string(root.join("docs/metrics.md")).unwrap();
    let mut names = BTreeSet::new();
    for line in doc.lines().filter(|l| l.starts_with("| `")) {
        let first = line.split('|').nth(1).unwrap();
        for part in first.split('`').skip(1).step_by(2) {
            names.insert(part.to_owned());
        }
    }
    names
}

#[test]
fn the_doc_lists_every_name_the_code_sets() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let code = names_in_code(&root);
    assert!(code.len() > 30, "{code:?}");
    assert_eq!(names_in_doc(&root), code);
}

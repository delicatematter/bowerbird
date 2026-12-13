//! A newer build keeps the stored state: this binary starts on the folders an older one wrote
//! (`fixtures/kept_state`) and answers with it. Only through REST, so the test holds whatever
//! the Store's layout.
#![allow(
    clippy::disallowed_methods,
    reason = "the test copies its fixture into place"
)]
#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use std::path::Path;
use std::process::Child;
use std::sync::{Arc, Mutex};

use reqwest::StatusCode;
use serde_json::{Value, json};

#[allow(
    dead_code,
    reason = "write_settings: this test starts on the fixture's own settings.yaml"
)]
mod common;
use common::serve;

const EMAIL: &str = "kept-state@example.com";
const PASSWORD: &str = "kept across builds";

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

struct Bowerbird {
    child: Child,
    http: reqwest::Client,
    url: String,
    session: String,
}

impl Drop for Bowerbird {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Bowerbird {
    async fn call(&self, operation: &str, input: Value) -> Value {
        let response = self
            .http
            .post(format!("{}/api/v1/operations/{operation}", self.url))
            .bearer_auth(&self.session)
            .json(&input)
            .send()
            .await
            .unwrap();
        let status = response.status();
        let body = response.text().await.unwrap();
        assert_eq!(status, StatusCode::OK, "{operation}: {body}");
        serde_json::from_str(&body).unwrap()
    }
}

#[tokio::test]
async fn a_newer_build_keeps_the_stored_state() {
    let dir = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/kept_state");
    for folder in ["state", "secrets", "key"] {
        copy(&fixture.join(folder), &dir.path().join(folder));
    }
    let dump = std::fs::read_to_string(fixture.join("store.sql")).unwrap();
    rusqlite::Connection::open(dir.path().join("state/bowerbird.db"))
        .unwrap()
        .execute_batch(&dump)
        .unwrap();
    std::fs::create_dir_all(dir.path().join("cache")).unwrap();
    let _log = Arc::new(Mutex::new(Vec::new()));
    // Port 0: the fixture's settings.yaml sets no listen address. TMDB with no key refuses
    // before calling, so matching the fixture's Titles reaches no real metadata service.
    let envs = [
        ("BOWERBIRD_SERVE__LISTEN", "127.0.0.1:0"),
        ("BOWERBIRD_METADATA__FILMS", "tmdb"),
        ("BOWERBIRD_METADATA__SHOWS", "tmdb"),
    ];
    let (child, url) = serve(dir.path(), &envs, &_log).await;
    let http = reqwest::Client::new();
    let response = http
        .post(format!("{url}/auth/sign-in"))
        .json(&json!({"email": EMAIL, "password": PASSWORD}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK, "sign-in");
    let session: Value = response.json().await.unwrap();
    let session = session["session"].as_str().unwrap().to_owned();
    let bowerbird = Bowerbird {
        child,
        http,
        url,
        session,
    };

    // The fixture's library.yaml holds `holds` and `default_media_path`, which start rewrites.
    let media_paths = bowerbird.call("media_path_list", json!({})).await;
    let media_paths: Vec<(&str, &Value, &str)> = media_paths["media_paths"]
        .as_array()
        .unwrap()
        .iter()
        .map(|media_path| {
            let id = media_path["media_path_id"].as_str().unwrap();
            let path = media_path["path"].as_str().unwrap();
            (id, &media_path["placement"], path)
        })
        .collect();
    let base = "/tmp/bowerbird-kept-state/library";
    let standup = json!([
        {"kind": "film", "tags": ["standup"]},
        {"kind": "show", "tags": ["standup"]},
    ]);
    assert_eq!(
        media_paths,
        [
            ("standup", &standup, &*format!("{base}/standup")),
            (
                "series",
                &json!([{"kind": "show"}]),
                &*format!("{base}/series")
            ),
            (
                "movies",
                &json!([{"kind": "film"}]),
                &*format!("{base}/movies")
            ),
        ],
        "Media paths, in the order the old file chose them"
    );

    let titles = bowerbird.call("title_list", json!({"held": null})).await;
    let (mut held, mut placed) = (Vec::new(), Vec::new());
    for item in titles["items"].as_array().unwrap() {
        let id = item["title"]["id"].as_str().unwrap();
        let title = bowerbird
            .call("title_get", json!({"title_id": id, "held_or_wanted": true}))
            .await;
        let files: Vec<String> = title["media_files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|file| {
                let media_path = file["media_path_id"].as_str().unwrap();
                format!("{media_path}/{}", file["path"].as_str().unwrap())
            })
            .collect();
        held.push(json!([item["title"]["name"], files]));
        let explained = bowerbird
            .call("placement_explain", json!({"title_id": id}))
            .await;
        let choice = &explained["choice"];
        placed.push(json!([
            item["title"]["name"],
            choice["media_path_id"],
            choice["reason"]
        ]));
    }
    // Where the old file chose: films to movies, the show to series.
    assert_eq!(
        placed,
        [
            json!(["Arrival", "movies", "already_there"]),
            json!(["Dune", "movies", "rule"]),
            json!(["Heat", "movies", "already_there"]),
            json!(["Severance", "series", "already_there"]),
        ],
        "every Title goes where it went"
    );
    let dune = titles["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["title"]["name"] == "Dune")
        .map(|item| item["title"]["id"].clone())
        .unwrap();
    let tag = json!({"title_id": dune, "tag": "standup"});
    bowerbird.call("tag_add", tag).await;
    let explained = bowerbird
        .call("placement_explain", json!({"title_id": dune}))
        .await;
    assert_eq!(
        explained["choice"]["media_path_id"], "standup",
        "a stand-up film still goes to standup: {explained}"
    );
    assert_eq!(
        held,
        [
            json!([
                "Arrival",
                ["movies/Arrival (2016)/Arrival.2016.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP.mkv"]
            ]),
            json!(["Dune", []]),
            json!([
                "Heat",
                ["movies/Heat (1995)/Heat.1995.1080p.BluRay.x264-GRP.mkv"]
            ]),
            json!([
                "Severance",
                [
                    "series/Severance/Season 01/Severance.S01E01.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv",
                    "series/Severance/Season 01/Severance.S01E02.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv",
                ]
            ]),
        ],
        "Titles and their files"
    );

    let wants = bowerbird.call("want_list", json!({})).await;
    let wants: Vec<&str> = wants["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|want| want["title"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(wants, ["Dune"], "Wants");

    let schedules = bowerbird.call("schedule_list", json!({})).await;
    let scan = schedules["schedules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|schedule| schedule["name"] == "library_scan")
        .unwrap();
    assert_eq!(
        scan["when"],
        json!({"every": 7, "unit": "hours"}),
        "Schedule"
    );

    let indexers = bowerbird
        .call("config_list", json!({"kind": "indexer"}))
        .await;
    let indexer = &indexers["kinds"][0]["items"][0];
    assert_eq!(indexer["id"], "one", "Indexer: {indexers}");
    assert_eq!(indexer["errors"], json!([]), "Indexer: {indexer}");
    assert_eq!(indexer["item"]["script"], "tracker_one", "Indexer");
    assert_eq!(indexer["item"]["feed"], false, "Indexer");

    let settings = bowerbird.call("settings_get", json!({})).await;
    let kept = &settings["values"]["downloads"]["give_up_after_minutes"];
    assert_eq!(kept, &json!(90.0), "saved settings");

    let (mut offset, mut read, mut total) = (json!(0), 0, 0);
    while !offset.is_null() {
        let page = json!({"offset": offset, "limit": 500});
        let page = bowerbird.call("event_list", page).await;
        read += page["items"].as_array().unwrap().len();
        total = page["total"].as_u64().unwrap();
        offset = page["next_offset"].clone();
    }
    assert!(read > 0, "Events");
    assert_eq!(read as u64, total, "every Event decodes");
}

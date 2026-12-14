//! A newer build keeps the stored state: this binary starts on the folders an older one wrote
//! (`fixtures/kept_state`) and reads every row back through the operations pages use. Only
//! through REST, so the test holds whatever the Store's layout.
#![allow(
    clippy::disallowed_methods,
    reason = "the test copies its fixture into place"
)]
#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::{Arc, Mutex};

use bowerbird_core::{Kind, Numbering, Title};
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

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/kept_state")
}

fn fixture_store() -> rusqlite::Connection {
    let dump = std::fs::read_to_string(fixture().join("store.sql")).unwrap();
    let connection = rusqlite::Connection::open_in_memory().unwrap();
    connection.execute_batch(&dump).unwrap();
    connection
}

/// Every table some area's `tables.sql` makes.
fn tables() -> BTreeSet<String> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut tables = BTreeSet::new();
    for entry in std::fs::read_dir(crates).unwrap() {
        let Ok(sql) = std::fs::read_to_string(entry.unwrap().path().join("tables.sql")) else {
            continue;
        };
        for line in sql.lines() {
            if let Some(rest) = line.strip_prefix("CREATE TABLE IF NOT EXISTS ") {
                tables.insert(rest.split_whitespace().next().unwrap().to_owned());
            }
        }
    }
    assert!(tables.contains("event"), "no tables.sql found: {tables:?}");
    tables
}

/// Every Event kind, from `Event`'s schema: each variant's `name` constant.
fn event_kinds() -> BTreeSet<String> {
    let schema = serde_json::to_value(schemars::schema_for!(bowerbird_core::Event)).unwrap();
    let kinds: BTreeSet<String> = schema["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .map(|variant| {
            let name = variant["properties"]["name"]["const"].as_str();
            name.unwrap_or_else(|| panic!("an Event variant without a name const: {variant}"))
                .to_owned()
        })
        .collect();
    assert!(kinds.contains("want_added"), "Event kinds: {kinds:?}");
    kinds
}

#[test]
fn the_fixture_holds_every_table_and_event_kind() {
    let store = fixture_store();
    let empty: Vec<String> = tables()
        .into_iter()
        .filter(|table| {
            let rows: i64 = store
                .query_row(&format!("SELECT count(*) FROM \"{table}\""), [], |row| {
                    row.get(0)
                })
                .unwrap_or_else(|error| panic!("table {table}: {error}"));
            rows == 0
        })
        .collect();
    let logged: BTreeSet<String> = store
        .prepare("SELECT DISTINCT name FROM event")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let missing: Vec<String> = event_kinds().difference(&logged).cloned().collect();
    assert!(
        empty.is_empty() && missing.is_empty(),
        "the kept-state fixture has no row of tables {empty:?} and no Event of kinds \
         {missing:?}: add one, written by the build that adds it (fixtures/kept_state/README.md)"
    );
}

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
        assert_eq!(status, StatusCode::OK, "{operation} {input}: {body}");
        serde_json::from_str(&body).unwrap()
    }
}

fn count(store: &rusqlite::Connection, table: &str) -> usize {
    let sql = format!("SELECT count(*) FROM {table}");
    let rows: i64 = store.query_row(&sql, [], |row| row.get(0)).unwrap();
    usize::try_from(rows).unwrap()
}

/// The fixture's folders and store, as the older build left them.
fn fixture_copy() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for folder in ["state", "secrets", "key"] {
        copy(&fixture().join(folder), &dir.path().join(folder));
    }
    let dump = std::fs::read_to_string(fixture().join("store.sql")).unwrap();
    let db = rusqlite::Connection::open(dir.path().join("state/bowerbird.db")).unwrap();
    db.execute_batch(&dump).unwrap();
    // Overdue Schedules run at start and would add Jobs, Warnings and Events, or prune them,
    // as the fixture ages; this copy's never come due.
    db.execute(
        "UPDATE schedule SET body = json_set(body, '$.next_run_at', '2999-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    drop(db);
    std::fs::create_dir_all(dir.path().join("cache")).unwrap();
    dir
}

/// Starts this build on `dir` and signs in as the fixture's user.
async fn started(dir: &Path, log: &Arc<Mutex<Vec<String>>>) -> Bowerbird {
    // Port 0: the fixture's settings.yaml sets no listen address. TMDB with no key refuses
    // before calling, so matching the fixture's Titles reaches no real metadata service.
    let envs = [
        ("BOWERBIRD_SERVE__LISTEN", "127.0.0.1:0"),
        ("BOWERBIRD_METADATA__FILMS", "tmdb"),
        ("BOWERBIRD_METADATA__SHOWS", "tmdb"),
    ];
    let (child, url) = serve(dir, &envs, log).await;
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
    Bowerbird {
        child,
        http,
        url,
        session,
    }
}

/// A Title body in the fixture's shape, which the older build wrote.
fn old_title(id: &str, kind: &str, name: &str, tags: &str) -> String {
    format!(
        r#"{{"id":"{id}","kind":"{kind}","name":"{name}","year":null,"ids":{{"tmdb_id":null,"imdb_id":null,"tvdb_id":null}},"poster":null,"aliases":[],"show_type":null,"profile_id":null,"never_upgrade":false,"picked_media_path_id":null,"follow":false,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{tags}}}"#
    )
}

/// #930, #931: a Title of the removed Kind `daily_show` or `anime` starts as `show` with the
/// Tag, numbered and placed as its Kind had it; a logged Event of one reads the same.
#[tokio::test]
async fn old_kinds_start_as_show_with_the_tag() {
    let dir = fixture_copy();
    let store = rusqlite::Connection::open(dir.path().join("state/bowerbird.db")).unwrap();
    let old = [
        (
            "title_0Vdgmkd00000Daily",
            "daily_show",
            "The Nightly Desk",
            r#"{"daily":"classifier","show":"classifier"}"#,
        ),
        (
            "title_0Vdgmkd00000Anime",
            "anime",
            "Ember Blade",
            r#"{"anime":"removed","show":"classifier"}"#,
        ),
    ];
    for (id, kind, name, tags) in old {
        store
            .execute(
                "INSERT INTO title (id, body) VALUES (?1, ?2)",
                [id, &old_title(id, kind, name, tags)],
            )
            .unwrap();
    }
    // The fixture's first `want_added`, made a daily show's.
    let logged: String = store
        .query_row(
            "SELECT payload FROM event WHERE name = 'want_added' ORDER BY seq LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let mut logged: Value = serde_json::from_str(&logged).unwrap();
    logged["want"]["title"]["id"] = json!("title_0Vdgmkd00000Daily");
    logged["want"]["title"]["kind"] = json!("daily_show");
    logged["want"]["title"]["tags"] = json!(["show"]);
    store
        .execute(
            "INSERT INTO event (id, seq, happened_at, name, payload)
             VALUES ('event_0Vdgmkd00000Daily', 10000, '2026-12-13T21:00:00Z', 'want_added', ?1)",
            [logged.to_string()],
        )
        .unwrap();
    drop(store);
    let library = dir.path().join("state/config/library/library.yaml");
    let mut yaml = std::fs::read_to_string(&library).unwrap();
    for held in ["daily", "anime"] {
        yaml.push_str(&format!(
            "  {held}:\n    holds: {held}\n    path: /tmp/bowerbird-kept-state/library/{held}\n"
        ));
    }
    std::fs::write(&library, yaml).unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let bowerbird = started(dir.path(), &log).await;

    let rewritten: Vec<String> = log
        .lock()
        .unwrap()
        .iter()
        .filter(|line| line.contains("rewritten as show"))
        .cloned()
        .collect();
    assert_eq!(rewritten.len(), 1, "one line: {rewritten:?}");
    let line: Value = serde_json::from_str(&rewritten[0]).unwrap();
    assert_eq!(
        (&line["fields"]["daily"], &line["fields"]["anime"]),
        (&json!(1), &json!(1)),
        "{line}"
    );

    let events = bowerbird
        .call("event_list", json!({"title_id": "title_0Vdgmkd00000Daily"}))
        .await;
    let title = &events["items"][0]["want"]["title"];
    assert_eq!(
        (&title["kind"], &title["tags"]),
        (&json!("show"), &json!(["daily", "show"])),
        "{events}"
    );

    let mut found = Vec::new();
    for (id, _, _, _) in old {
        let title = bowerbird
            .call("title_get", json!({"title_id": id, "held_or_wanted": true}))
            .await;
        let title: Title = serde_json::from_value(title["title"].clone()).unwrap();
        let placed = bowerbird
            .call("placement_explain", json!({"title_id": id}))
            .await;
        found.push((
            title.kind,
            json!(title.tags),
            title.numbering(),
            placed["choice"]["media_path_id"].clone(),
        ));
    }
    assert_eq!(
        found,
        [
            (
                Kind::Show,
                json!(["daily", "show"]),
                Numbering::AirDate,
                json!("daily")
            ),
            // The Kind was the stronger word: its removed Tag is added back.
            (
                Kind::Show,
                json!(["anime", "show"]),
                Numbering::Absolute,
                json!("anime")
            ),
        ]
    );
}

#[tokio::test]
async fn a_newer_build_reads_every_kept_row() {
    let dir = fixture_copy();
    let log = Arc::new(Mutex::new(Vec::new()));
    let bowerbird = started(dir.path(), &log).await;
    let store = fixture_store();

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
    for media_path in ["movies", "series", "standup"] {
        bowerbird
            .call("library_unmatched", json!({"media_path_id": media_path}))
            .await;
    }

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
        bowerbird.call("tag_list", json!({"title_id": id})).await;
        bowerbird
            .call("refusal_list", json!({"title_id": id}))
            .await;
        bowerbird
            .call("match_attempt_list", json!({"title_id": id}))
            .await;
        bowerbird.call("job_list", json!({"title_id": id})).await;
    }
    // Where the old file chose: films to movies, the show to series.
    assert_eq!(
        placed,
        [
            json!(["Copper Fields", "movies", "rule"]),
            json!(["Glass Harbour", "series", "already_there"]),
            json!(["Harbour Lights", "movies", "already_there"]),
            json!(["Paper Lanterns", "movies", "already_there"]),
            json!(["The Quiet Orchard", "movies", "already_there"]),
            json!(["Salt Meridian", "movies", "rule"]),
        ],
        "every Title goes where it went"
    );
    let salt_meridian = titles["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["title"]["name"] == "Salt Meridian")
        .map(|item| item["title"]["id"].clone())
        .unwrap();
    let tag = json!({"title_id": salt_meridian, "tag": "standup"});
    bowerbird.call("tag_add", tag).await;
    let explained = bowerbird
        .call("placement_explain", json!({"title_id": salt_meridian}))
        .await;
    assert_eq!(
        explained["choice"]["media_path_id"], "standup",
        "a stand-up film still goes to standup: {explained}"
    );
    assert_eq!(
        held,
        [
            json!(["Copper Fields", []]),
            json!([
                "Glass Harbour",
                [
                    "series/Glass Harbour/Season 01/Glass.Harbour.S01E01.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv",
                    "series/Glass Harbour/Season 01/Glass.Harbour.S01E02.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv",
                ]
            ]),
            json!(["Harbour Lights", ["movies/clip.mkv"]]),
            json!([
                "Paper Lanterns",
                [
                    "movies/Paper Lanterns (2016)/Paper.Lanterns.2016.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP.mkv"
                ]
            ]),
            json!([
                "The Quiet Orchard",
                [
                    "movies/The Quiet Orchard (1995)/The.Quiet.Orchard.1995.1080p.BluRay.x264-GRP.mkv"
                ]
            ]),
            json!(["Salt Meridian", []]),
        ],
        "Titles and their files"
    );

    let wants = bowerbird.call("want_list", json!({})).await;
    let mut wanted = Vec::new();
    for item in wants["items"].as_array().unwrap() {
        wanted.push(item["title"]["name"].as_str().unwrap().to_owned());
        bowerbird
            .call("want_get", json!({"want_id": item["id"]}))
            .await;
    }
    assert_eq!(wanted, ["Salt Meridian"], "Wants");

    let jobs = bowerbird.call("job_list", json!({})).await;
    let jobs = jobs["items"].as_array().unwrap();
    assert_eq!(jobs.len(), count(&store, "job"), "every Job: {jobs:?}");
    for job in jobs {
        bowerbird
            .call("job_get", json!({"job_id": job["id"]}))
            .await;
    }
    bowerbird
        .call("job_list", json!({"state": "running"}))
        .await;

    let warnings = bowerbird.call("warning_list", json!({})).await;
    let warnings = warnings["items"].as_array().unwrap();
    assert_eq!(
        warnings.len(),
        count(&store, "warning"),
        "every Warning: {warnings:?}"
    );
    for warning in warnings {
        bowerbird
            .call("warning_get", json!({"warning_id": warning["id"]}))
            .await;
    }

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

    let config = bowerbird.call("config_list", json!({})).await;
    let mut items = Vec::new();
    for kind in config["kinds"].as_array().unwrap() {
        for item in kind["items"].as_array().unwrap() {
            assert_eq!(item["errors"], json!([]), "Config: {item}");
            items.push(format!(
                "{}/{}",
                kind["kind"].as_str().unwrap(),
                item["id"].as_str().unwrap()
            ));
        }
    }
    items.sort();
    assert_eq!(
        items,
        [
            "indexer/one",
            "indexer/example",
            "indexer_script/example",
            "jellyfin_sink/home",
            "library/library",
            "profile/kept-hd",
        ],
        "Config items; the old build's webhook_sinks/hook.yaml is dropped at load (#915)"
    );

    // Its one saved setting, `downloads.give_up_after_minutes`, went with #1055: the file
    // still starts, and the settings that replaced it read their defaults.
    let settings = bowerbird.call("settings_get", json!({})).await;
    let downloads = &settings["values"]["downloads"];
    assert!(
        downloads.get("give_up_after_minutes").is_none(),
        "{settings}"
    );
    assert_eq!(downloads["replace_not_started_after_days"], json!(1.0));
    assert_eq!(downloads["replace_stalled_after_days"], json!(7.0));

    let users = bowerbird.call("user_list", json!({})).await;
    assert_eq!(
        users["users"].as_array().unwrap().len(),
        2,
        "Users: {users}"
    );
    let tokens = bowerbird.call("token_list", json!({})).await;
    assert_eq!(
        tokens["tokens"].as_array().unwrap().len(),
        1,
        "Tokens: {tokens}"
    );
    for (operation, input) in [
        ("feed_list", json!({})),
        ("indexer_list", json!({})),
        ("sink_list", json!({})),
        ("secret_list", json!({})),
        ("profile_list", json!({})),
        ("onboarding_get", json!({})),
        ("match_attempt_list", json!({"needs_pick": true})),
        ("match_attempt_list", json!({"not_found": true})),
    ] {
        bowerbird.call(operation, input).await;
    }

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

    let log = log.lock().unwrap();
    let unread: Vec<&String> = log
        .iter()
        // The Store's (store.rs), the Event log's (event_log.rs) and a Rate limit's
        // (rate_limiter.rs) messages for a row they cannot read.
        .filter(|line| {
            [
                "the store needs a wipe",
                "does not decode",
                "stored Rate limit cannot be read",
            ]
            .iter()
            .any(|message| line.contains(message))
        })
        .collect();
    assert!(
        unread.is_empty(),
        "rows this build cannot read: {unread:#?}"
    );
}

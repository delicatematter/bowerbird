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
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};

use bowerbird_core::{Kind, Numbering, Title};
use bowerbird_upstream::metadata_types::date;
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

/// Every `tables.sql` under `folder`.
fn table_files(folder: &Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            table_files(&path, found);
        } else if path.file_name().is_some_and(|name| name == "tables.sql") {
            found.push(path);
        }
    }
}

/// Every table some area's `tables.sql` makes.
fn tables() -> BTreeSet<String> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    table_files(&crates, &mut files);
    let mut tables = BTreeSet::new();
    for file in files {
        let sql = std::fs::read_to_string(file).unwrap();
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

/// The fixture's kinds, a renamed one (#1344) by its new name.
fn logged_kinds(store: &rusqlite::Connection) -> BTreeSet<String> {
    store
        .prepare("SELECT DISTINCT name FROM event")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|name| match name.unwrap().as_str() {
            "want_cancelled" => "want_canceled".to_owned(),
            name => name.to_owned(),
        })
        .collect()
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
    let missing: Vec<String> = event_kinds()
        .difference(&logged_kinds(&store))
        .cloned()
        .collect();
    assert!(
        empty.is_empty() && missing.is_empty(),
        "the kept-state fixture has no row of tables {empty:?} and no Event of kinds \
         {missing:?}: add one, written by the build that adds it (fixtures/kept_state/README.md)"
    );
}

#[test]
fn every_kept_compare_record_decodes() {
    let store = fixture_store();
    for source in [
        bowerbird_compare::import::ImportSource::Sonarr,
        bowerbird_compare::import::ImportSource::Radarr,
    ] {
        let kept = bowerbird_compare::list(&store, source).unwrap();
        assert_eq!(kept.len(), 1, "{source:?}: {kept:?}");
    }
}

#[test]
fn every_kept_compare_search_decodes() {
    let store = fixture_store();
    let kept = bowerbird_compare::searches(&store, bowerbird_compare::import::ImportSource::Radarr);
    assert_eq!(kept.unwrap().len(), 1);
}

/// Through `feed_reject::for_title`, the read `compare_list` makes.
#[test]
fn every_kept_feed_reject_decodes() {
    let store = fixture_store();
    let title: bowerbird_core::id::TitleId = "title_0VdiXxYJJoSKKTmfK".parse().unwrap();
    let kept = bowerbird_core::store::feed_reject::for_title(&store, &title).unwrap();
    let names: Vec<&str> = kept.iter().map(|reject| reject.name.as_str()).collect();
    assert_eq!(names, ["Salt.Meridian.2021.720p.HDTV.x264-GRP"]);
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

/// The fixture's folders and store, as the older build left them, with the hand edits of
/// [`hand_edited`].
fn fixture_copy() -> tempfile::TempDir {
    let dir = old_names_copy();
    hand_edited(dir.path());
    shadow_ids(dir.path());
    dir
}

/// The Shadow capture stamped `matched_at` with a test helper and no id, which no source's
/// match leaves; with no id a Want is not matched (#2870). Each gets an id, so its rows still
/// read in the states the capture made.
fn shadow_ids(dir: &Path) {
    let store = rusqlite::Connection::open(dir.join("state/bowerbird.db")).unwrap();
    for (tmdb_id, name) in [
        (900_101, "Lantern Harbor"),
        (900_102, "Quiet Meadow"),
        (900_103, "Ember Road"),
    ] {
        let changed = store
            .execute(
                "UPDATE title SET body = json_set(body, '$.ids.tmdb_id', ?1)
                 WHERE json_extract(body, '$.name') = ?2",
                (tmdb_id, name),
            )
            .unwrap();
        assert_eq!(changed, 1, "{name}");
    }
}

/// The hand edits an operator makes at the deploy that renames a Tracker script to an
/// Adapter (#1812, which has no migration): a Tracker's `script:` is `adapter:`, and
/// `config/tracker_scripts/` is `config/adapters/`. A Tracker still in `config/indexers/`
/// (#1217 moves it at the start) takes the same edit. So does the move of each `site`,
/// `site.access` and `searching` entry to a key of the Tracker.
fn hand_edited(dir: &Path) {
    let config = dir.join("state/config");
    for folder in ["indexers", "trackers"] {
        let Ok(entries) = std::fs::read_dir(config.join(folder)) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            let yaml = std::fs::read_to_string(&path).unwrap();
            let mut sectioned = false;
            let edited: Vec<String> = (yaml.lines())
                .filter_map(|line| {
                    if !line.starts_with(' ') {
                        sectioned = matches!(line, "site:" | "searching:");
                    }
                    match line.strip_prefix("script:") {
                        Some(id) => Some(format!("adapter:{id}")),
                        None if !sectioned => Some(line.to_owned()),
                        None if line.ends_with(':') => None,
                        None => Some(line.trim_start().to_owned()),
                    }
                })
                .collect();
            std::fs::write(&path, edited.join("\n") + "\n").unwrap();
        }
    }
    let old = config.join("tracker_scripts");
    if old.exists() {
        std::fs::rename(old, config.join("adapters")).unwrap();
    }
}

/// The fixture's folders and store, as the older build left them.
fn old_names_copy() -> tempfile::TempDir {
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
    // A run ended 30 days before is pruned at start; this copy's never ages.
    db.execute_batch(
        "UPDATE task SET body = json_set(body, '$.ended_at', '2999-01-01T00:00:00Z');
         UPDATE task_counts SET ended_at = 32472144000;",
    )
    .unwrap();
    drop(db);
    std::fs::create_dir_all(dir.path().join("cache")).unwrap();
    seal_moved_secrets(dir.path());
    dir
}

/// The fixture's Secrets are sealed with age, which this build does not read: the operator
/// moves them by hand (secrets.md), under the names their Config holds after its first start.
fn seal_moved_secrets(dir: &Path) {
    let secrets = bowerbird_secrets::Secrets::open(&dir.join("key"), &dir.join("secrets")).unwrap();
    for name in [
        "tracker.one.access.api_key",
        "tracker.example.access.username",
        "tracker.example.access.password",
        "jellyfin_sink.home.api_key",
        "webhook_sink.hook.secret",
    ] {
        let name = bowerbird_secrets::SecretName::try_new(name).unwrap();
        let value = bowerbird_secrets::Plaintext::new("moved".to_owned());
        secrets.set_blocking(&name, &value).unwrap();
    }
}

/// Starts this build on `dir` and signs in as the fixture's user.
async fn started(dir: &Path, log: &Arc<Mutex<Vec<String>>>) -> Bowerbird {
    started_with(dir, log, &[]).await
}

/// [`started`], with `envs` too.
async fn started_with(
    dir: &Path,
    log: &Arc<Mutex<Vec<String>>>,
    envs: &[(&str, &str)],
) -> Bowerbird {
    // Port 0: the fixture's settings.yaml sets no listen address. TMDB with no key refuses
    // before calling, so matching the fixture's Titles reaches no real metadata service.
    let mut all = vec![
        ("BOWERBIRD_SERVE__LISTEN", "127.0.0.1:0"),
        ("BOWERBIRD_METADATA__FILMS", "tmdb"),
        ("BOWERBIRD_METADATA__SHOWS", "tmdb"),
    ];
    all.extend_from_slice(envs);
    let mut command = Command::new(env!("CARGO_BIN_EXE_bowerbird"));
    command.envs(all);
    let (child, url, _) = serve(command, dir, log).await;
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
        (&line["daily"], &line["anime"]),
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

/// Each Title's Want id and stored body, by Title name.
fn stored_wants(store: &rusqlite::Connection) -> Vec<(String, String, Value)> {
    let mut statement = store
        .prepare(
            "SELECT json_extract(title.body, '$.name'), want.id, want.body
             FROM want JOIN title ON title.id = want.title_id ORDER BY 1",
        )
        .unwrap();
    let rows = statement.query_map([], |row| {
        let body: String = row.get(2)?;
        Ok((
            row.get(0)?,
            row.get(1)?,
            serde_json::from_str(&body).unwrap(),
        ))
    });
    rows.unwrap().map(Result::unwrap).collect()
}

/// Every Event and Job as stored, each with its table.
fn stored_rows(store: &rusqlite::Connection) -> Vec<(String, String)> {
    let sql = "SELECT 'event', payload FROM event UNION ALL SELECT 'job', body FROM job";
    let mut statement = store.prepare(sql).unwrap();
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
    rows.unwrap().collect::<Result<_, _>>().unwrap()
}

/// #1344: a start rewrites the older build's `want_cancelled` and `cancelled` once.
#[tokio::test]
async fn a_start_spells_cancelled_as_canceled_once() {
    let dir = fixture_copy();
    // The older build's snapshot of a canceled Want reads its state too.
    let store = rusqlite::Connection::open(dir.path().join("state/bowerbird.db")).unwrap();
    store
        .execute_batch(
            "DROP TRIGGER event_no_update;
             UPDATE event SET payload = json_set(payload, '$.want.state', 'cancelled')
             WHERE name = 'want_cancelled';",
        )
        .unwrap();
    drop(store);
    let log = Arc::new(Mutex::new(Vec::new()));
    let bowerbird = started(dir.path(), &log).await;
    let canceled = bowerbird
        .call("event_list", json!({"names": ["want_canceled"]}))
        .await;
    let wants: Vec<(&Value, &Value)> = (canceled["items"].as_array().unwrap().iter())
        .map(|event| (&event["want"]["title"]["name"], &event["want"]["state"]))
        .collect();
    assert_eq!(
        wants,
        [(&json!("Copper Fields"), &json!("canceled"))],
        "{canceled}"
    );
    let job = bowerbird
        .call("job_get", json!({"job_id": "job_0VdnWzbn4aAZ2APcZ"}))
        .await;
    assert_eq!(job["job"]["state"], "canceled", "{job}");
    drop(bowerbird);

    let store = rusqlite::Connection::open(dir.path().join("state/bowerbird.db")).unwrap();
    let rows = stored_rows(&store);
    let old: Vec<&(String, String)> = (rows.iter())
        .filter(|(_, body)| body.contains("cancelled\""))
        .collect();
    assert!(old.is_empty(), "{old:?}");
    let refused = store.execute("UPDATE event SET name = name", []);
    assert!(refused.is_err(), "the log refuses updates again");
    drop(store);

    drop(started(dir.path(), &log).await);
    let store = rusqlite::Connection::open(dir.path().join("state/bowerbird.db")).unwrap();
    // Events only: the engine's round may move a Job on.
    let again = stored_rows(&store);
    let logged = |(table, _): &&(String, String)| table == "event";
    assert!(
        rows.iter().filter(logged).all(|row| again.contains(row)),
        "a second start rewrites no Event"
    );
}

/// #1062: the first start gives each Title of the older store its one Want or none, by the
/// table in #1057, and a second start changes nothing.
#[tokio::test]
async fn the_first_start_gives_each_title_one_want_or_none() {
    let dir = fixture_copy();
    let store = rusqlite::Connection::open(dir.path().join("state/bowerbird.db")).unwrap();
    // A matched, held film a fulfilled Want left with a Profile, which the fixture lacks.
    store
        .execute(
            "UPDATE title SET body = json_set(body, '$.profile_id', '1080p',
                 '$.metadata_at', '2026-12-13T20:46:00Z', '$.ids.tmdb_id', 900104)
             WHERE json_extract(body, '$.name') = 'Paper Lanterns'",
            [],
        )
        .unwrap();
    // A followed show with an open Want, written before `future` moved onto the Want.
    let lantern_row = "title_0Vdgmkd0000Follow";
    let mut body: Value =
        serde_json::from_str(&old_title(lantern_row, "show", "Lantern Row", "{}")).unwrap();
    body["follow"] = json!(true);
    body["profile_id"] = json!("1080p");
    store
        .execute(
            "INSERT INTO title (id, body) VALUES (?1, ?2)",
            [lantern_row, &body.to_string()],
        )
        .unwrap();
    store
        .execute(
            "INSERT INTO want (id, title_id, body) VALUES ('want_0Vdgmkd0000Follow', ?1, ?2)",
            [
                lantern_row,
                &json!({"id": "want_0Vdgmkd0000Follow", "title_id": lantern_row,
                    "selection": "all", "specials": false, "matched_at": null,
                    "kept_at": null, "added_at": "2026-12-13T21:00:00Z"})
                .to_string(),
            ],
        )
        .unwrap();
    let before = stored_wants(&store);
    let last_seq: i64 = store
        .query_row("SELECT max(seq) FROM event", [], |row| row.get(0))
        .unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let bowerbird = started(dir.path(), &log).await;
    // An Active start drops Lantern Harbor's Shadow pick at its first round, and the search
    // after it finds nothing: no Tracker answers.
    after_a_round(&bowerbird).await;

    let wants = stored_wants(&store);
    let mut found = Vec::new();
    for (name, id, body) in &wants {
        let got = bowerbird.call("want_get", json!({"want_id": id})).await;
        let want = &got["want"];
        found.push(json!([
            name,
            want["state"],
            want["scope"],
            body["done_at"].is_string()
        ]));
    }
    let parts = json!([{"season": 1, "number": 1}, {"season": 1, "number": 2}]);
    let nothing = json!({"selection": {"seasons": [], "parts": []}, "future": false});
    assert_eq!(
        found,
        [
            // No Want, a Profile, its last Want canceled: canceled.
            json!(["Copper Fields", "canceled", nothing, false]),
            // The Shadow state's (fixtures/kept_state/README.md).
            // Fulfilled by files off their Level's target (#2142).
            json!(["Ember Road", "off_target", {"selection": "all", "future": false}, true]),
            // No Want, a Profile, followed: its held episodes and new ones.
            json!([
                "Glass Harbour",
                "not_matched",
                {"selection": {"seasons": [], "parts": parts}, "future": true},
                false
            ]),
            json!(["Lantern Harbor", "missing", {"selection": "all", "future": false}, false]),
            // A Want: `future` from `follow`.
            json!([
                "Lantern Row",
                "not_matched",
                {"selection": "all", "future": true},
                false
            ]),
            // No Want, a Profile, held: done at once.
            json!([
                "Paper Lanterns",
                "available",
                {"selection": "all", "future": false},
                true
            ]),
            json!(["Quiet Meadow", "off_target", {"selection": "all", "future": false}, true]),
            json!([
                "Salt Meridian",
                "needs_help",
                {"selection": "all", "future": false},
                false
            ]),
        ],
        "no Profile (Harbour Lights, The Quiet Orchard) or removed (Night Ferry): no Want"
    );
    let kept: Vec<(&String, &String)> = before.iter().map(|(name, id, _)| (name, id)).collect();
    for (name, id) in kept {
        assert!(
            wants.iter().any(|(n, i, _)| n == name && i == id),
            "{name} keeps its Want"
        );
    }

    let added: Vec<(String, Value)> = {
        let mut statement = store
            .prepare(
                "SELECT json_extract(payload, '$.want.title.name'), payload FROM event
                 WHERE name = 'want_added' AND seq > ?1 ORDER BY seq",
            )
            .unwrap();
        let rows = statement.query_map([last_seq], |row| {
            let payload: String = row.get(1)?;
            Ok((row.get(0)?, serde_json::from_str(&payload).unwrap()))
        });
        rows.unwrap().map(Result::unwrap).collect()
    };
    let added: Vec<(&str, &Value)> = added
        .iter()
        .map(|(name, payload)| (name.as_str(), &payload["by"]))
        .collect();
    assert_eq!(
        added,
        [
            ("Paper Lanterns", &Value::Null),
            ("Glass Harbour", &Value::Null),
            ("Copper Fields", &Value::Null),
        ],
        "want_added with no by, in Title id order"
    );
    let fulfilled: i64 = store
        .query_row(
            "SELECT count(*) FROM event WHERE name = 'want_fulfilled' AND seq > ?1",
            [last_seq],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(fulfilled, 0, "a Want done at once logs no want_fulfilled");
    let follow: i64 = store
        .query_row(
            "SELECT count(*) FROM title WHERE json_type(body, '$.follow') IS NOT NULL",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(follow, 0, "every Title's follow is gone");

    // A due run the first process had not begun is owed to the second, which logs its
    // `schedule_ran`.
    schedules_settled(&bowerbird).await;
    drop(bowerbird);
    let events: i64 = store
        .query_row("SELECT count(*) FROM event", [], |row| row.get(0))
        .unwrap();
    let again = started(dir.path(), &log).await;
    assert_eq!(
        stored_wants(&store),
        wants,
        "a second start changes no Want"
    );
    let after: i64 = store
        .query_row("SELECT count(*) FROM event", [], |row| row.get(0))
        .unwrap();
    assert_eq!(after, events, "and logs nothing");
    drop(again);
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
            json!(["Ember Road", "movies", "already_there"]),
            json!(["Glass Harbour", "series", "already_there"]),
            json!(["Harbour Lights", "movies", "already_there"]),
            json!(["Lantern Harbor", "movies", "rule"]),
            json!(["Paper Lanterns", "movies", "already_there"]),
            json!(["Quiet Meadow", "movies", "already_there"]),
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
                "Ember Road",
                ["movies/Ember Road (2018)/Ember.Road.2018.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv"]
            ]),
            json!([
                "Glass Harbour",
                [
                    "series/Glass Harbour/Season 01/Glass.Harbour.S01E01.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv",
                    "series/Glass Harbour/Season 01/Glass.Harbour.S01E02.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv",
                ]
            ]),
            json!(["Harbour Lights", ["movies/clip.mkv"]]),
            json!(["Lantern Harbor", []]),
            json!([
                "Paper Lanterns",
                [
                    "movies/Paper Lanterns (2016)/Paper.Lanterns.2016.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP.mkv"
                ]
            ]),
            json!([
                "Quiet Meadow",
                ["movies/Quiet Meadow (2019)/Quiet.Meadow.2019.720p.HDTV.x264-GRP.mkv"]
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

    let mut wanted = Vec::new();
    // Off target is fulfilled, so not in the default (#2469).
    for input in [json!({}), json!({"states": ["off_target"]})] {
        let wants = bowerbird.call("want_list", input).await;
        for item in wants["items"].as_array().unwrap() {
            wanted.push(item["title"]["name"].as_str().unwrap().to_owned());
            bowerbird
                .call("want_get", json!({"want_id": item["id"]}))
                .await;
        }
    }
    // Glass Harbour: the first start gave the followed show its Want (#1062). Lantern Harbor:
    // its Want stays open, its Shadow pick waiting or dropped.
    assert_eq!(
        wanted,
        [
            "Glass Harbour",
            "Salt Meridian",
            "Lantern Harbor",
            "Quiet Meadow",
            "Ember Road"
        ],
        "Wants"
    );

    let jobs = bowerbird.call("job_list", json!({})).await;
    let jobs = jobs["items"].as_array().unwrap();
    // The backlog search may start one more: Glass Harbour's empty files meet no Level, so its open
    // Want searches for better.
    let listed: Vec<&str> = jobs.iter().filter_map(|job| job["id"].as_str()).collect();
    let mut kept = store.prepare("SELECT id FROM job").unwrap();
    let kept: Vec<String> = kept
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(!kept.is_empty());
    assert!(jobs.len() <= kept.len() + 1, "{jobs:?}");
    for id in &kept {
        assert!(listed.contains(&id.as_str()), "Job {id}: {jobs:?}");
    }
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
    // Plus those this start raised: settings.yaml keeps a key #1055 removed (#1805), and
    // one.yaml a key #3083 renamed.
    let dropped: Vec<&Value> = (warnings.iter())
        .filter(|warning| warning["kind"] == "unknown_key")
        .collect();
    assert_eq!(
        dropped
            .iter()
            .map(|warning| &warning["reason"])
            .collect::<Vec<_>>(),
        [
            "settings.yaml: downloads.give_up_after_minutes",
            "trackers/one.yaml: feed"
        ],
        "unknown keys"
    );
    assert_eq!(
        warnings.len(),
        count(&store, "warning") + dropped.len(),
        "every Warning: {warnings:?}"
    );
    for warning in warnings {
        bowerbird
            .call("warning_get", json!({"warning_id": warning["id"]}))
            .await;
    }

    let schedules = bowerbird.call("schedule_list", json!({})).await;
    let feeds: Vec<&Value> = (schedules["schedules"].as_array().unwrap().iter())
        .filter(|schedule| schedule["name"] == "new_releases")
        .map(|schedule| &schedule["id"])
        .collect();
    assert_eq!(
        feeds,
        ["schedule_0VdiXwsR4M03zYMwF"],
        "a Schedule stored as new_releases"
    );
    let scan = schedules["schedules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|schedule| schedule["name"] == "library_scan")
        .unwrap();
    assert_eq!(scan["when"], "7h", "a Schedule stored as every and unit");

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
            "adapter/example",
            "jellyfin_sink/home",
            "library/library",
            "profile/kept-hd",
            "tracker/one",
            "tracker/example",
        ],
        "Config items; the old build's webhook_sinks/hook.yaml is dropped at load (#915)"
    );
    let fixtures = json!({"adapter": "example"});
    let fixtures = bowerbird.call("adapter_fixture_list", fixtures).await;
    let fixture = &fixtures["fixtures"][0];
    assert_eq!(fixture["name"], "feed-signed-out", "{fixtures}");
    assert_eq!(
        fixture["expect"],
        json!({"failure": "signed_out"}),
        "{fixtures}"
    );
    assert!(fixture["by"]["name"].is_string(), "its keeper: {fixtures}");
    // #2697: its one Task's kind word, `move`, has no handler: it is ignored.
    let tasks = bowerbird.call("task_list", json!({})).await;
    assert_eq!(
        (&tasks["total"], &tasks["items"]),
        (&json!(0), &json!([])),
        "{tasks}"
    );
    let profile = config["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|kind| kind["kind"] == "profile")
        .unwrap();
    assert_eq!(
        profile["items"][0]["item"]["levels"],
        json!([{"resolution": "1080p", "min": "2.5GB/h", "max": "10GB/h", "target": "5GB/h"}]),
        "a Profile written with min_gb_per_hour and the like (#1213)"
    );

    // Its one saved setting, `downloads.give_up_after_minutes`, went with #1055: the file
    // still starts, and the settings that replaced it read their defaults.
    let settings = bowerbird.call("settings_get", json!({})).await;
    let downloads = &settings["values"]["downloads"];
    assert!(
        downloads.get("give_up_after_minutes").is_none(),
        "{settings}"
    );
    assert_eq!(downloads["replace_not_started_after"], "1d");
    assert_eq!(downloads["replace_stalled_after"], "7d");
    // Invariant 7: a store from before the mode runs Active.
    assert_eq!(settings["values"]["server"]["mode"], "active", "{settings}");
    let info = bowerbird.call("system_info", json!({})).await;
    assert_eq!(info["mode"], "active", "{info}");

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
        ("tracker_list", json!({})),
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
    let retimed = json!({"names": ["schedule_changed"]});
    let retimed = bowerbird.call("event_list", retimed).await;
    assert_eq!(
        retimed["items"][0]["when"], "7h",
        "an Event stored as every and unit: {retimed}"
    );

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

/// #2642: `4k-preferred` became `4k-web` with no alias. A Title stored on the old id still
/// reads with it, and `title_set` moves it to `4k-web`.
#[tokio::test]
async fn a_title_on_4k_preferred_reads_and_moves_to_4k_web() {
    let dir = fixture_copy();
    let log = Arc::new(Mutex::new(Vec::new()));
    let bowerbird = started(dir.path(), &log).await;
    let titles = bowerbird.call("title_list", json!({"held": null})).await;
    let id = (titles["items"].as_array().unwrap().iter())
        .find(|item| item["title"]["name"] == "Lantern Harbor")
        .map(|item| item["title"]["id"].clone())
        .unwrap();
    let read = json!({"title_id": id, "held_or_wanted": true});
    let title = bowerbird.call("title_get", read.clone()).await;
    assert_eq!(title["title"]["profile_id"], "4k-preferred", "{title}");
    let moved = json!({"title_id": id, "profile_id": "4k-web"});
    bowerbird.call("title_set", moved).await;
    let title = bowerbird.call("title_get", read).await;
    assert_eq!(title["title"]["profile_id"], "4k-web", "{title}");
}

/// Waits until the worker has finished a round since this start.
async fn after_a_round(bowerbird: &Bowerbird) {
    let mut every = tokio::time::interval(std::time::Duration::from_millis(100));
    for _ in 0..300 {
        every.tick().await;
        let metrics = bowerbird.http.get(format!("{}/metrics", bowerbird.url));
        let text = metrics.send().await.unwrap().text().await.unwrap();
        let rounds = text
            .lines()
            .find_map(|line| line.strip_prefix("bowerbird_worker_rounds_total "));
        if rounds.is_some_and(|rounds| rounds != "0") {
            return;
        }
    }
    panic!("no worker round in 30 s");
}

/// Waits until no Schedule is running or due.
async fn schedules_settled(bowerbird: &Bowerbird) {
    let mut every = tokio::time::interval(std::time::Duration::from_millis(100));
    for _ in 0..300 {
        every.tick().await;
        let listed = bowerbird.call("schedule_list", json!({})).await;
        let now = date::now_seconds();
        let settled = listed["schedules"]
            .as_array()
            .unwrap()
            .iter()
            .all(|schedule| {
                let next = schedule["next_run_at"].as_str().and_then(date::seconds);
                schedule["running_since"].is_null()
                    && (schedule["on"] != true || next.is_none_or(|at| at > now))
            });
        if settled {
            return;
        }
    }
    panic!("a Schedule still running or due after 30 s");
}

/// Each `release_shadowed` as (Release, the pick it replaces), and each running Job as
/// (Release, `shadowed_at`).
async fn shadow_state(bowerbird: &Bowerbird) -> (Vec<Value>, Vec<Value>) {
    let input = json!({"names": ["release_shadowed"], "limit": 500});
    let events = bowerbird.call("event_list", input).await;
    let picks = (events["items"].as_array().unwrap().iter())
        .map(|pick| json!([pick["release_name"], pick["replaces"]]))
        .collect();
    let jobs = bowerbird
        .call("job_list", json!({"state": "running"}))
        .await;
    let mut waiting: Vec<Value> = (jobs["items"].as_array().unwrap().iter())
        .map(|job| json!([job["release_name"], job["shadowed_at"]]))
        .collect();
    waiting.sort_by_key(Value::to_string);
    (picks, waiting)
}

/// #1292: what Shadow recorded, written by the build that added it, waits across a restart in
/// Shadow with nothing recorded twice; a start in Active then decides each pick afresh and
/// keeps what was recorded.
#[tokio::test]
async fn shadow_picks_wait_across_restarts_and_active_decides_afresh() {
    let dir = fixture_copy();
    // No Tracker: a waiting pick asks none, and searches that wait on a Rate limit would hold
    // up the rounds this test waits for.
    for trackers in ["indexers", "indexer_scripts"] {
        std::fs::remove_dir_all(dir.path().join("state/config").join(trackers)).unwrap();
    }
    let log = Arc::new(Mutex::new(Vec::new()));
    let shadow = [("BOWERBIRD_SERVE__MODE", "shadow")];
    let lantern_harbor = "Lantern.Harbor.2022.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP";
    let quiet_meadow = "Quiet.Meadow.2019.1080p.BluRay.x264-GRP";
    let mut kept = None;
    for _ in 0..2 {
        let bowerbird = started_with(dir.path(), &log, &shadow).await;
        let info = bowerbird.call("system_info", json!({})).await;
        assert_eq!(info["mode"], "shadow", "{info}");
        after_a_round(&bowerbird).await;
        let state = shadow_state(&bowerbird).await;
        if let Some(kept) = &kept {
            assert_eq!(&state, kept, "a restart records nothing again");
        }
        kept = Some(state);
    }
    let (picks, waiting) = kept.unwrap();
    // #1236's one, then the Shadow state's four.
    assert_eq!(picks.len(), 5, "{picks:?}");
    assert!(
        picks.contains(&json!([
            lantern_harbor,
            "Lantern.Harbor.2022.1080p.WEB-DL.DDP5.1.H.264-GRP"
        ])),
        "{picks:?}"
    );
    let waiting: Vec<&Value> = waiting.iter().map(|job| &job[0]).collect();
    assert_eq!(waiting, [lantern_harbor, quiet_meadow]);

    let bowerbird = started(dir.path(), &log).await;
    after_a_round(&bowerbird).await;
    let (after, _) = shadow_state(&bowerbird).await;
    assert_eq!(after, picks, "every pick stays recorded");
    let jobs = bowerbird.call("job_list", json!({})).await;
    for job in jobs["items"].as_array().unwrap() {
        if job["release_name"] != lantern_harbor && job["release_name"] != quiet_meadow {
            continue;
        }
        let got = bowerbird
            .call("job_get", json!({"job_id": job["id"]}))
            .await;
        let dropped = (got["steps"].as_array().unwrap().iter())
            .any(|step| step["step"] == "shadow" && step["reason"] == "Shadow pick dropped");
        assert!(dropped, "{got}");
    }
}

/// The copy with counts per time as the old build wrote them (#1281): `settings.yaml`'s
/// `indexers` and `tmdb` sections, and a `rate_limit` on the old Tracker and its Adapter.
fn with_old_counts(dir: &Path) {
    let append = |path: &str, text: &str| {
        let path = dir.join(path);
        let mut yaml = std::fs::read_to_string(&path).unwrap();
        yaml.push_str(text);
        std::fs::write(&path, yaml).unwrap();
    };
    append(
        "state/settings.yaml",
        "indexers:\n  comb_per_hour: 2\ntmdb:\n  rate_limit: {per_minute: 40, burst: 8}\n",
    );
    append(
        "state/config/indexers/example.yaml",
        "rate_limit: {per_minute: 6, burst: 2, per_day: 100}\n",
    );
    append(
        "state/config/indexer_scripts/example.yaml",
        "rate_limit: {per_minute: 12, burst: 3, per_day: null}\n",
    );
}

/// Each file of Config, `settings.yaml` and the Secrets, by path.
fn kept_files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    fn walk(path: &Path, found: &mut Vec<(PathBuf, Vec<u8>)>) {
        if path.is_dir() {
            for entry in std::fs::read_dir(path).unwrap() {
                walk(&entry.unwrap().path(), found);
            }
        } else if path.exists() {
            found.push((path.to_owned(), std::fs::read(path).unwrap()));
        }
    }
    let mut found = Vec::new();
    for path in ["state/config", "state/settings.yaml", "secrets"] {
        walk(&dir.join(path), &mut found);
    }
    found.sort();
    found
}

/// #1224: starts on `dir`, which then holds the old build's Indexers as Trackers alone, each
/// loaded with its Secrets.
async fn starts_with_trackers(dir: &Path) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let bowerbird = started(dir, &log).await;
    for old in ["state/config/indexers", "state/config/indexer_scripts"] {
        assert!(!dir.join(old).exists(), "{old} is left");
    }
    for kept in ["trackers/example.yaml", "adapters/example.yaml"] {
        assert!(
            dir.join("state/config").join(kept).exists(),
            "{kept} is gone"
        );
    }
    let old_secrets: Vec<String> = std::fs::read_dir(dir.join("secrets"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("indexer."))
        .collect();
    assert_eq!(old_secrets, Vec::<String>::new(), "old Secret files");

    let config = bowerbird.call("config_list", json!({})).await;
    let mut trackers = Vec::new();
    for kind in config["kinds"].as_array().unwrap() {
        let name = kind["kind"].as_str().unwrap();
        for item in kind["items"].as_array().unwrap() {
            if name == "tracker" || name == "adapter" {
                assert_eq!(item["errors"], json!([]), "Config: {item}");
                trackers.push(format!("{name}/{}", item["id"].as_str().unwrap()));
            }
        }
    }
    trackers.sort();
    assert_eq!(
        trackers,
        ["adapter/example", "tracker/one", "tracker/example"],
        "Trackers in Config"
    );

    let secrets = bowerbird.call("secret_list", json!({})).await;
    let names: BTreeSet<&str> = secrets["secrets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|secret| secret["name"].as_str().unwrap())
        .collect();
    for name in [
        "tracker.one.access.api_key",
        "tracker.example.access.username",
        "tracker.example.access.password",
    ] {
        assert!(names.contains(name), "{name} in {secrets}");
    }

    let item = |kind: &str| {
        let kinds = config["kinds"].as_array().unwrap();
        let kind = kinds.iter().find(|each| each["kind"] == kind).unwrap();
        let items = kind["items"].as_array().unwrap();
        items.iter().find(|each| each["id"] == "example").unwrap()["item"].clone()
    };
    assert_eq!(
        item("tracker")["rate_limit"],
        json!({"calls": "6/m", "at_once": 2, "daily": "100/d"}),
        "{config}"
    );
    assert_eq!(
        item("adapter")["rate_limit"],
        json!({"calls": "12/m", "at_once": 3}),
        "{config}"
    );

    let settings = bowerbird.call("settings_get", json!({})).await;
    let values = &settings["values"];
    // A key no Field names is dropped, not rewritten (#1807).
    assert!(values["trackers"]["comb_per_hour"].is_null(), "{settings}");
    assert_eq!(
        values["tmdb"]["rate_limit"],
        json!({"calls": "40/m", "at_once": 8}),
        "{settings}"
    );
}

#[tokio::test]
async fn the_first_start_renames_indexers_to_trackers_once() {
    let dir = fixture_copy();
    with_old_counts(dir.path());
    starts_with_trackers(dir.path()).await;
    let renamed = kept_files(dir.path());
    starts_with_trackers(dir.path()).await;
    assert!(
        kept_files(dir.path()) == renamed,
        "a second start changed a file"
    );
}

/// A start that stopped after renaming the Secrets is finished by the next.
#[tokio::test]
async fn a_start_after_only_the_secrets_were_renamed_ends_up_the_same() {
    let dir = fixture_copy();
    with_old_counts(dir.path());
    let secrets = dir.path().join("secrets");
    for entry in std::fs::read_dir(&secrets).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if let Some(rest) = name.strip_prefix("indexer.") {
            std::fs::rename(&path, secrets.join(format!("tracker.{rest}"))).unwrap();
        }
    }
    starts_with_trackers(dir.path()).await;
}

#[tokio::test]
async fn an_old_and_a_new_tracker_of_one_id_stop_the_start_naming_both() {
    let dir = fixture_copy();
    let trackers = dir.path().join("state/config/trackers");
    std::fs::create_dir_all(&trackers).unwrap();
    std::fs::write(
        trackers.join("one.yaml"),
        "adapter: tracker_one\nurl: http://127.0.0.1:9/\n",
    )
    .unwrap();
    let stderr = refused_start(dir.path(), &[]);
    for path in ["config/indexers/one.yaml", "config/trackers/one.yaml"] {
        assert!(stderr.contains(path), "{path} named in: {stderr}");
    }
}

/// The fixture as a build between #1217 and #1812 leaves it: Trackers in `config/trackers/`
/// naming their `script`, Adapters in `config/tracker_scripts/`, Secrets under `tracker.`.
fn tracker_script_copy() -> tempfile::TempDir {
    let dir = old_names_copy();
    let config = dir.path().join("state/config");
    std::fs::rename(config.join("indexers"), config.join("trackers")).unwrap();
    for entry in std::fs::read_dir(config.join("trackers")).unwrap() {
        let path = entry.unwrap().path();
        let yaml = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, yaml.replace(": indexer.", ": tracker.")).unwrap();
    }
    std::fs::rename(
        config.join("indexer_scripts"),
        config.join("tracker_scripts"),
    )
    .unwrap();
    // `seal_moved_secrets` wrote each under its `tracker.` name.
    for entry in std::fs::read_dir(dir.path().join("secrets")).unwrap() {
        let path = entry.unwrap().path();
        if path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("indexer.")
        {
            std::fs::remove_file(path).unwrap();
        }
    }
    dir
}

/// Each Config item of a kind, by id, with its refusals.
fn config_items(config: &Value, kind: &str) -> Vec<(String, Value)> {
    let kinds = config["kinds"].as_array().unwrap();
    let Some(kind) = kinds.iter().find(|each| each["kind"] == kind) else {
        return Vec::new();
    };
    (kind["items"].as_array().unwrap().iter())
        .map(|item| {
            (
                item["id"].as_str().unwrap().to_owned(),
                item["errors"].clone(),
            )
        })
        .collect()
}

/// #1812: a store with the names before the Adapter rename starts and refuses each Tracker
/// by its `script`, which no Secret is named after, with a Warning for each other key it no
/// longer reads.
#[tokio::test]
async fn a_store_with_tracker_script_names_refuses_its_trackers_by_key() {
    let dir = tracker_script_copy();
    let log = Arc::new(Mutex::new(Vec::new()));
    let bowerbird = started(dir.path(), &log).await;
    let config = bowerbird.call("config_list", json!({})).await;
    assert_eq!(config_items(&config, "adapter"), [], "{config}");
    let trackers = config_items(&config, "tracker");
    assert_eq!(trackers.len(), 2, "{config}");
    for (id, errors) in trackers {
        let fields: Vec<&Value> = errors
            .as_array()
            .unwrap()
            .iter()
            .map(|e| &e["field"])
            .collect();
        assert_eq!(fields, ["script", "url", "adapter"], "{id}: {errors}");
    }
    let warnings = bowerbird.call("warning_list", json!({})).await;
    let mut dropped: Vec<&str> = (warnings["items"].as_array().unwrap().iter())
        .filter(|warning| warning["kind"] == "unknown_key")
        .map(|warning| warning["reason"].as_str().unwrap())
        .collect();
    dropped.sort_unstable();
    assert_eq!(
        dropped,
        [
            "settings.yaml: downloads.give_up_after_minutes",
            "trackers/one.yaml: searching",
            "trackers/one.yaml: site",
            "trackers/example.yaml: site",
        ]
    );
}

/// The fixture's Site session sealed again, as [`seal_moved_secrets`] seals the Secrets:
/// under this copy's key and the moved Access, with no cookies. The fixture's own opens
/// under neither, so the engine's first search of the Tracker deletes it, then writes a new
/// one as it signs in: a kill between the two left no row (#2547).
fn seal_moved_session(dir: &Path) {
    use base64::Engine as _;
    let secrets = bowerbird_secrets::Secrets::open(&dir.join("key"), &dir.join("secrets")).unwrap();
    let access = bowerbird_core::Access::default()
        .with("password", "moved")
        .with("username", "moved");
    // What `DaysSignIns::seal` binds a session to.
    let associated = format!("indexer_site_session\0example\0{}", access.hash_input());
    let no_cookies = bowerbird_secrets::Plaintext::new("{}".to_owned());
    let sealed = secrets
        .seal_value(associated.as_bytes(), &no_cookies)
        .unwrap();
    let body = json!({
        "indexer_id": "example",
        "sealed": base64::engine::general_purpose::STANDARD.encode(sealed),
    });
    let store = rusqlite::Connection::open(dir.join("state/bowerbird.db")).unwrap();
    let sealed_again = store
        .execute(
            "UPDATE indexer_site_session SET body = ?1 WHERE indexer_id = 'example'",
            [body.to_string()],
        )
        .unwrap();
    assert_eq!(sealed_again, 1, "the fixture holds one Site session");
}

/// #1812: the same store after [`hand_edited`] keeps its Trackers, their Adapter,
/// Secrets and Site session. The fixture's Sign-in hold is for the old password, which
/// [`seal_moved_secrets`] replaces, so it reads cleared.
#[tokio::test]
async fn the_hand_edits_keep_the_trackers_secrets_and_sessions() {
    let dir = tracker_script_copy();
    hand_edited(dir.path());
    seal_moved_session(dir.path());
    let log = Arc::new(Mutex::new(Vec::new()));
    let bowerbird = started(dir.path(), &log).await;
    let config = bowerbird.call("config_list", json!({})).await;
    let clean = |kind| {
        let items = config_items(&config, kind);
        assert!(
            items.iter().all(|(_, errors)| errors == &json!([])),
            "{config}"
        );
        items.into_iter().map(|(id, _)| id).collect::<Vec<_>>()
    };
    assert_eq!(clean("adapter"), ["example"]);
    assert_eq!(clean("tracker"), ["one", "example"]);

    let secrets = bowerbird.call("secret_list", json!({})).await;
    let names: BTreeSet<&str> = (secrets["secrets"].as_array().unwrap().iter())
        .map(|secret| secret["name"].as_str().unwrap())
        .collect();
    for name in [
        "tracker.one.access.api_key",
        "tracker.example.access.username",
        "tracker.example.access.password",
    ] {
        assert!(names.contains(name), "{name} in {secrets}");
    }

    let listed = bowerbird.call("tracker_list", json!({})).await;
    let standings: Vec<&Value> = (listed["trackers"].as_array().unwrap().iter())
        .map(|tracker| &tracker["standing"])
        .collect();
    assert_eq!(standings, ["none", "none"], "{listed}");

    // Its only save is an `indexer_script` Event, which no build reads as an Adapter's.
    let adapters = bowerbird.call("adapter_list", json!({})).await;
    let example = (adapters["adapters"].as_array().unwrap().iter())
        .find(|adapter| adapter["id"] == "example")
        .unwrap();
    assert_eq!(example["origin"], "added", "{adapters}");
    assert!(example.get("by").is_none(), "{adapters}");
    assert!(example.get("saved_at").is_none(), "{adapters}");
    drop(bowerbird);

    let store = rusqlite::Connection::open(dir.path().join("state/bowerbird.db")).unwrap();
    assert_eq!(count(&store, "indexer_site_session"), 1, "the Site session");
}

/// #1227: what each mix of the old `downloads` seeding settings becomes on every Tracker, as
/// #1217's first-start table says. A Tracker that states its own rule keeps it.
/// A YAML `2` reads back as an integer, a saved `2.0` as a float.
fn as_rule(rule: Value) -> bowerbird_core::SeedingRule {
    serde_json::from_value(rule).unwrap()
}

#[tokio::test]
async fn the_first_start_moves_the_downloads_seeding_settings_onto_each_tracker() {
    let rows = [
        ("after_placing: keep\n", None),
        (
            "after_placing: remove\n  remove_at_ratio: 2\n",
            Some(json!({"managed": true, "seed_time": "0s"})),
        ),
        (
            "remove_at_ratio: 2\n",
            Some(json!({"managed": true, "ratio": 2.0})),
        ),
        (
            "remove_after_days: 1.5\n",
            Some(json!({"managed": true, "seed_time": "1d12h"})),
        ),
        (
            "after_placing: keep\n  remove_at_ratio: 2\n  remove_after_days: 3\n",
            Some(json!({"managed": true, "ratio": 2.0, "seed_time": "3d"})),
        ),
    ];
    let own = json!({"managed": true, "ratio": 5.0});
    for (keys, seeding) in rows {
        let dir = fixture_copy();
        let settings = dir.path().join("state/settings.yaml");
        let mut yaml = std::fs::read_to_string(&settings).unwrap();
        yaml.push_str(&format!("  {keys}"));
        std::fs::write(&settings, yaml).unwrap();
        let example = dir.path().join("state/config/indexers/example.yaml");
        let mut item = std::fs::read_to_string(&example).unwrap();
        item.push_str("seeding:\n  managed: true\n  ratio: 5\n");
        std::fs::write(&example, item).unwrap();

        let log = Arc::new(Mutex::new(Vec::new()));
        let bowerbird = started(dir.path(), &log).await;
        let config = bowerbird
            .call("config_list", json!({"kind": "tracker"}))
            .await;
        let items = config["kinds"][0]["items"].as_array().unwrap();
        let rule = |id: &str| {
            let item = items.iter().find(|item| item["id"] == id).unwrap();
            assert_eq!(item["errors"], json!([]), "{keys}: {item}");
            (item["item"].get("seeding").cloned()).map(as_rule)
        };
        assert_eq!(rule("one"), seeding.map(as_rule), "{keys}");
        assert_eq!(
            rule("example"),
            Some(as_rule(own.clone())),
            "{keys}: its own"
        );

        let view = bowerbird.call("settings_get", json!({})).await;
        let downloads = view["values"]["downloads"].as_object().unwrap();
        for key in ["after_placing", "remove_at_ratio", "remove_after_days"] {
            assert!(!downloads.contains_key(key), "{keys}: {view}");
            let logged = log.lock().unwrap().iter().any(|line| line.contains(key));
            assert!(!logged, "{keys}: {key} logged");
        }
        let yaml = std::fs::read_to_string(&settings).unwrap();
        assert!(
            !yaml.contains("remove_") && !yaml.contains("after_placing"),
            "{yaml}"
        );
    }
}

#[test]
fn a_removed_seeding_setting_in_the_environment_stops_the_start_naming_it() {
    let dir = fixture_copy();
    let name = "BOWERBIRD_DOWNLOADS__AFTER_PLACING";
    let stderr = refused_start(dir.path(), &[(name, "remove")]);
    assert!(stderr.contains(name), "{stderr}");
}

/// Starts this build on `dir` under `envs`, which must stop it: what it wrote to stderr.
fn refused_start(dir: &Path, envs: &[(&str, &str)]) -> String {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_bowerbird"));
    for folder in common::FOLDERS {
        command
            .arg(format!("--{folder}-folder"))
            .arg(dir.join(folder));
    }
    let mut child = command
        .env("BOWERBIRD_SERVE__LISTEN", "127.0.0.1:0")
        .envs(envs.iter().copied())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let (sent, read) = std::sync::mpsc::channel();
    // Until the pipe closes, which is when the process exits.
    std::thread::spawn(move || {
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut stderr, &mut text);
        let _ = sent.send(text);
    });
    let Ok(stderr) = read.recv_timeout(std::time::Duration::from_secs(20)) else {
        child.kill().unwrap();
        panic!("Bowerbird started");
    };
    assert!(!child.wait().unwrap().success(), "{stderr}");
    stderr
}

/// Salt Meridian's Job, whose steps hold the words #2678 retired, in f35596956's shape.
const RETIRED_WORDS_JOB: &str = "job_0VdiYHxQU2XywSZjz";

/// #2682: decisions stored before the points ranking read, their retired words served raw,
/// through `job_get`, `job_list`, `compare_list`, `release_explain` and `release_rank`.
///
/// Mutation: `Word` refusing a word its enum does not know: `job_get` leaves out the steps
/// that hold one.
#[tokio::test]
async fn decisions_stored_before_the_points_ranking_read() {
    let dir = fixture_copy();
    let log = Arc::new(Mutex::new(Vec::new()));
    let bowerbird = started(dir.path(), &log).await;

    let job = bowerbird
        .call("job_get", json!({"job_id": RETIRED_WORDS_JOB}))
        .await;
    let steps = job["steps"].as_array().unwrap();
    let reasons: Vec<&Value> = (steps.iter())
        .filter_map(|step| step["detail"]["compared"].as_array())
        .flatten()
        .map(|comparison| &comparison["reason"])
        .collect();
    assert_eq!(
        reasons,
        ["hdr_loss", "hdr_gain", "nearer_target", "not_nearer_target"],
        "{job}"
    );
    let decided: Vec<&Value> = (steps.iter())
        .filter_map(|step| step["detail"].get("decided_by"))
        .collect();
    assert_eq!(decided, ["level", "distance"], "{job}");

    let jobs = bowerbird.call("job_list", json!({})).await;
    let listed = jobs["items"].as_array().unwrap().iter();
    assert!(
        listed.clone().any(|item| item["id"] == RETIRED_WORDS_JOB),
        "{jobs}"
    );

    let compared = bowerbird
        .call("compare_list", json!({"since": "2026-12-01T00:00:00Z"}))
        .await;
    let lines = (compared["items"].as_array().unwrap().iter())
        .flat_map(|item| item["bowerbird"]["lines"].as_array().unwrap());
    let reasons: Vec<&Value> = lines
        .filter(|line| line["job_id"] == RETIRED_WORDS_JOB)
        .flat_map(|line| line["compared"].as_array().unwrap())
        .map(|comparison| &comparison["reason"])
        .collect();
    assert_eq!(reasons, ["hdr_loss"], "{compared}");

    let title_id = job["job"]["title_id"].as_str().unwrap();
    let explain = json!({
        "profile_id": "1080p",
        "title_id": title_id,
        "releases": [{"name": "Salt.Meridian.2021.1080p.WEB-DL-GRP", "bytes": 8_000_000_000_u64}],
    });
    bowerbird.call("release_explain", explain).await;

    // #2839: its kept Tuner search is newer than the Job's, so `release_rank` ranks it.
    let ranked = bowerbird
        .call("release_rank", json!({"title_id": title_id}))
        .await;
    assert_eq!(ranked["searched_at"], "2026-12-15T00:00:00Z", "{ranked}");
    assert_eq!(
        ranked["releases"][0]["name"], "Salt.Meridian.2021.2160p.WEB-DL-GRP",
        "{ranked}"
    );
}

/// #2685, #2697: a store from before a move was a Task per file: its done move Task holds
/// `files` with no `placed`, under the old kind word `move`. Its kind has no handler, so
/// nothing lists or counts it, its row stays as it was, and a move of that Title still plans.
///
/// Mutation: `newest_run` without `handled`: the old run is served, counting its Task.
#[tokio::test]
async fn tasks_stored_under_an_old_kind_word_are_ignored_and_a_move_still_plans() {
    let dir = fixture_copy();
    let db = rusqlite::Connection::open(dir.path().join("state/bowerbird.db")).unwrap();
    let body = |db: &rusqlite::Connection| -> String {
        db.query_row("SELECT body FROM task", [], |row| row.get(0))
            .unwrap()
    };
    let stored = body(&db);
    drop(db);
    let log = Arc::new(Mutex::new(Vec::new()));
    let bowerbird = started(dir.path(), &log).await;

    let tasks = bowerbird.call("task_list", json!({"titles": true})).await;
    assert_eq!(
        (&tasks["total"], &tasks["items"], &tasks["titles"]),
        (&json!(0), &json!([]), &json!([])),
        "{tasks}"
    );
    let plan = json!({"title_id": "title_0VdiXxKILCbPcajs5", "media_path_id": "standup",
        "plan": true});
    let plan = bowerbird.call("title_move", plan).await;
    assert_eq!(plan["to"], "standup", "{plan}");
    let db = rusqlite::Connection::open(dir.path().join("state/bowerbird.db")).unwrap();
    assert_eq!(body(&db), stored);
}

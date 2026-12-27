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

use crate::common;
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

/// The fixture's kinds, a renamed one by its new name.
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
/// match leaves; with no id a Want is not matched. Each gets an id, so its rows still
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
/// Adapter (which has no migration): a Tracker's `script:` is `adapter:`, and
/// `config/tracker_scripts/` is `config/adapters/`. A Tracker still in `config/indexers/`
/// (`tracker_rename` moves it at the start) takes the same edit. So does the move of each `site`,
/// `site.access` and `searching` entry to a key of the Tracker. A key this build does not know
/// refuses the start, so `feed` and the removed keys go too.
fn hand_edited(dir: &Path) {
    let settings = dir.join("state/settings.yaml");
    let yaml = std::fs::read_to_string(&settings).unwrap();
    let yaml = yaml.replace("downloads:\n  give_up_after_minutes: 90\n", "");
    std::fs::write(&settings, yaml).unwrap();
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
                        None if line.trim_start().starts_with("feed:") => None,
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
    db.execute_batch(&moved_library(dir.path(), &dump)).unwrap();
    let library = dir.path().join("state/config/library/library.yaml");
    let yaml = std::fs::read_to_string(&library).unwrap();
    // A setting since removed: its file still loads.
    let yaml = format!("ask_when_missing_more_than: 25%\n{yaml}");
    std::fs::write(&library, moved_library(dir.path(), &yaml)).unwrap();
    lay_out(dir.path(), &db);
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

/// `text` with the fixture's Library in `dir`.
fn moved_library(dir: &Path, text: &str) -> String {
    let library = dir.join("library");
    text.replace(
        "/tmp/bowerbird-kept-state/library",
        library.to_str().unwrap(),
    )
}

/// The Library's disk: every live media file, empty.
fn lay_out(dir: &Path, db: &rusqlite::Connection) {
    let mut live = db
        .prepare(
            "SELECT media_path_id || '/' || path FROM media_file
             WHERE json_extract(body, '$.gone_at') IS NULL
               AND json_extract(body, '$.replaced_by') IS NULL",
        )
        .unwrap();
    let live = live.query_map([], |row| row.get::<_, String>(0)).unwrap();
    for file in live {
        let file = dir.join("library").join(file.unwrap());
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, b"").unwrap();
    }
}

/// The fixture's Secrets are sealed with age, which this build does not read: a person
/// moves them by hand (secrets.md), under the names their Config holds after its first start.
fn seal_moved_secrets(dir: &Path) {
    let secrets = bowerbird_secrets::Secrets::open(&dir.join("key"), &dir.join("secrets")).unwrap();
    for name in [
        "tracker.alpha.access.api_key",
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

/// A Title of the removed Kind `daily_show` or `anime` starts as `show` with the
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
            .call(
                "title_read",
                json!({"title_id": id, "held_or_wanted": true}),
            )
            .await;
        let title: Title = serde_json::from_value(title["title"].clone()).unwrap();
        let placed = bowerbird
            .call("title_explain_placement", json!({"title_id": id}))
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

/// A start rewrites the older build's `want_cancelled` and `cancelled` once.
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

/// The first start gives each Title of the older store its one Want or none, by the
/// rules of `first_start`, and a second start changes nothing.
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
    body["profile_id"] = json!("1080p-web");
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
        let got = bowerbird.call("title_read", json!({"want_id": id})).await;
        let want = &got["want"];
        found.push(json!([
            name,
            want["state"],
            want["scope"],
            body["done_at"].is_string()
        ]));
    }
    let nothing = json!({"selection": {"seasons": []}, "future": false});
    assert_eq!(
        found,
        [
            // No Want, a Profile, its last Want canceled: canceled.
            json!(["Copper Fields", "canceled", nothing, false]),
            // The Shadow state's (fixtures/kept_state/README.md).
            // Fulfilled by files off their Level's target.
            json!(["Ember Road", "off_target", {"selection": "all", "future": false}, true]),
            // No Want, a Profile, followed: new episodes. Unmatched, no season is known whole.
            json!([
                "Glass Harbour",
                "not_matched",
                {"selection": {"seasons": []}, "future": true},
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
                "missing",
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
    // So is the end of a `scan_refused` Warning: the first scan may look before start made the folder.
    // A scan still queued refuses this one.
    tasks_settled(&bowerbird).await;
    bowerbird
        .call("library_scan", json!({"media_path_id": "standup"}))
        .await;
    tasks_settled(&bowerbird).await;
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
    let media_paths: Vec<(&str, Value, &str)> = media_paths["media_paths"]
        .as_array()
        .unwrap()
        .iter()
        .map(|media_path| {
            let id = media_path["media_path_id"].as_str().unwrap();
            let path = media_path["path"].as_str().unwrap();
            let takes = json!([media_path["films"], media_path["shows"], media_path["tags"]]);
            (id, takes, path)
        })
        .collect();
    let base = dir.path().join("library").display().to_string();
    assert_eq!(
        media_paths,
        [
            (
                "standup",
                json!([true, true, [["standup"]]]),
                &*format!("{base}/standup")
            ),
            (
                "series",
                json!([false, true, []]),
                &*format!("{base}/series")
            ),
            (
                "movies",
                json!([true, false, []]),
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
            .call(
                "title_read",
                json!({"title_id": id, "held_or_wanted": true}),
            )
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
            .call("title_explain_placement", json!({"title_id": id}))
            .await;
        let choice = &explained["choice"];
        placed.push(json!([
            item["title"]["name"],
            choice["media_path_id"],
            choice["reason"]
        ]));
        bowerbird
            .call("title_list_tags", json!({"title_id": id}))
            .await;
        bowerbird
            .call("title_list_refusals", json!({"title_id": id}))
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
            json!(["Copper Fields", "movies", "default"]),
            json!(["Ember Road", "movies", "already_there"]),
            json!(["Glass Harbour", "series", "already_there"]),
            json!(["Harbour Lights", "movies", "already_there"]),
            json!(["Lantern Harbor", "movies", "default"]),
            json!(["Paper Lanterns", "movies", "already_there"]),
            json!(["Quiet Meadow", "movies", "already_there"]),
            json!(["The Quiet Orchard", "movies", "already_there"]),
            json!(["Salt Meridian", "movies", "default"]),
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
    let tag = json!({"title_id": salt_meridian, "tags_added": ["standup"]});
    bowerbird.call("title_update", tag).await;
    let explained = bowerbird
        .call(
            "title_explain_placement",
            json!({"title_id": salt_meridian}),
        )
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
    // Off target is fulfilled, so not in the default.
    for input in [json!({}), json!({"states": ["off_target"]})] {
        let wants = bowerbird.call("title_list_wanted", input).await;
        for item in wants["items"].as_array().unwrap() {
            wanted.push(item["title"]["name"].as_str().unwrap().to_owned());
            bowerbird
                .call("title_read", json!({"want_id": item["id"]}))
                .await;
        }
    }
    // Glass Harbour: the first start gave the followed show its Want. Lantern Harbor:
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
    // The worker may start one more: Glass Harbour's empty files meet no Level, so its open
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

    // One goes: the start creates the folder of the Media path kept as not loaded, then scans it.
    let warnings = scan_refusal_closed(&bowerbird).await;
    assert_eq!(
        warnings.len() + 1,
        count(&store, "warning"),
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
            let (kind, id) = (kind["kind"].as_str().unwrap(), item["id"].as_str().unwrap());
            if !placed_at_start(kind, id) {
                items.push(format!("{kind}/{id}"));
            }
        }
    }
    items.sort();
    assert_eq!(
        items,
        [
            "adapter/example",
            "adapter/keyed",
            "jellyfin_sink/home",
            "library/library",
            "profile/1080p-bluray",
            "profile/1080p-web",
            "profile/4k-bluray",
            "profile/4k-web",
            "profile/any",
            "profile/kept-hd",
            "tag_rule_set/built-in",
            "tracker/alpha",
            "tracker/example",
        ],
        "Config items; the old build's webhook_sinks/hook.yaml is dropped at load"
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
    // Its one Task's kind word, `move`, has no handler: only the start's scan and the look-up
    // of the Want not matched are listed.
    let tasks = bowerbird
        .call("task_list", json!({"without_background": true}))
        .await;
    let mut kinds: Vec<&Value> = (tasks["items"].as_array().unwrap().iter())
        .map(|task| &task["change"]["kind"])
        .collect();
    kinds.sort_by_key(|kind| kind.as_str());
    assert_eq!(kinds, ["media_path.scan", "title.lookup"], "{tasks}");
    let profile = config["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|kind| kind["kind"] == "profile")
        .unwrap();
    let kept = (profile["items"].as_array().unwrap().iter())
        .find(|item| item["id"] == "kept-hd")
        .unwrap();
    assert_eq!(
        kept["item"]["levels"],
        json!([{"resolution": "1080p", "min": "2.5GB/h", "max": "10GB/h", "target": "5GB/h"}]),
        "a Profile written with min_gb_per_hour and the like"
    );

    // Its one saved setting, `downloads.give_up_after_minutes`, is gone: the file
    // still starts, and the settings there now read their defaults.
    let settings = bowerbird.call("settings_get", json!({})).await;
    let downloads = &settings["values"]["downloads"];
    assert!(
        downloads.get("give_up_after_minutes").is_none(),
        "{settings}"
    );
    assert_eq!(downloads["stuck_after"], "7d");
    assert_eq!(downloads["least_daily_progress"], "1%");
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
    let read: Vec<_> = tokens["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|token| (&token["name"], &token["metrics_only"], &token["expires_at"]))
        .collect();
    assert_eq!(
        read,
        [
            (
                &json!("Example scraper with an end"),
                &json!(true),
                &json!("2100-01-01T00:00:00Z")
            ),
            (&json!("Example scraper"), &json!(true), &json!(null)),
            (
                &json!("Example agent"),
                &json!(false),
                &json!("2027-12-13T20:46:39Z")
            ),
        ],
        "Tokens"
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

    let import = bowerbird.call("import_get", json!({})).await;
    let read = (&import["counts"]["films"], &import["counts"]["shows"]);
    assert_eq!(read, (&json!(2), &json!(1)), "the import goes on: {import}");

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
        // (rate_limiter.rs) messages for a row they cannot read, and main.rs's for an import's.
        .filter(|line| {
            [
                "the store needs a wipe",
                "does not decode",
                "stored Rate limit cannot be read",
                "the import a restart stopped cannot go on",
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

/// `4k-preferred` became `4k-web` with no alias. A Title stored on the old id still
/// reads with it, and `title_set_profile` moves it to `4k-web`.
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
    let title = bowerbird.call("title_read", read.clone()).await;
    assert_eq!(title["title"]["profile_id"], "4k-preferred", "{title}");
    let moved = json!({"title_id": id, "profile_id": "4k-web"});
    bowerbird.call("title_set_profile", moved).await;
    let title = bowerbird.call("title_read", read).await;
    assert_eq!(title["title"]["profile_id"], "4k-web", "{title}");
}

/// Waits until the worker has finished a round since this start.
async fn after_a_round(bowerbird: &Bowerbird) {
    let mut every = tokio::time::interval(std::time::Duration::from_millis(100));
    for _ in 0..300 {
        every.tick().await;
        let metrics = bowerbird.http.get(format!("{}/metrics", bowerbird.url));
        let metrics = metrics.bearer_auth(&bowerbird.session);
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
                    && (schedule["enabled"] != true || next.is_none_or(|at| at > now))
            });
        if settled {
            return;
        }
    }
    panic!("a Schedule still running or due after 30 s");
}

/// The open Warnings once no Media path's scan is refused: the start queues that scan only after
/// its probes, so no Task at first does not mean it ran.
async fn scan_refusal_closed(bowerbird: &Bowerbird) -> Vec<Value> {
    let mut every = tokio::time::interval(std::time::Duration::from_millis(100));
    for _ in 0..300 {
        every.tick().await;
        let warnings = bowerbird.call("warning_list", json!({})).await;
        let warnings = warnings["items"].as_array().unwrap();
        if warnings.iter().all(|open| open["kind"] != "scan_refused") {
            return warnings.clone();
        }
    }
    panic!("a scan still refused after 30 s");
}

/// Waits until no Task is queued or running, but a look-up put off since no source answers here.
async fn tasks_settled(bowerbird: &Bowerbird) {
    let mut every = tokio::time::interval(std::time::Duration::from_millis(100));
    for _ in 0..300 {
        every.tick().await;
        let tasks = bowerbird
            .call("task_list", json!({"without_background": true}))
            .await;
        let put_off = (tasks["items"].as_array().unwrap().iter())
            .filter(|task| task["change"]["kind"] == "title.lookup" && !task["reason"].is_null())
            .count();
        if tasks["queued"] == put_off && tasks["running"] == json!([]) {
            return;
        }
    }
    panic!("a Task still queued or running after 30 s");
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

/// What Shadow recorded, written by the build that added it, waits across a restart in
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
    // The older one, then the Shadow state's four.
    assert_eq!(picks.len(), 5, "{picks:?}");
    assert!(
        picks.contains(&json!([
            lantern_harbor,
            "Lantern.Harbor.2022.1080p.WEB-DL.DDP5.1.H.264-GRP"
        ])),
        "{picks:?}"
    );
    // The other running Job has a real Download, and waits for a client to be set.
    let waiting: Vec<&Value> = (waiting.iter())
        .filter(|job| !job[1].is_null())
        .map(|job| &job[0])
        .collect();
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

/// The copy with counts per time as the old build wrote them: `settings.yaml`'s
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
        "tmdb:\n  rate_limit: {per_minute: 40, burst: 8}\n",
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

/// Starts on `dir`, which then holds the old build's Indexers as Trackers alone, each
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
                let id = item["id"].as_str().unwrap();
                if !placed_at_start(name, id) {
                    trackers.push(format!("{name}/{id}"));
                }
            }
        }
    }
    trackers.sort();
    assert_eq!(
        trackers,
        [
            "adapter/example",
            "adapter/keyed",
            "tracker/alpha",
            "tracker/example"
        ],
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
        "tracker.alpha.access.api_key",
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
        trackers.join("alpha.yaml"),
        "adapter: keyed\nurl: http://127.0.0.1:9/\n",
    )
    .unwrap();
    let stderr = refused_start(dir.path(), &[]);
    for path in ["config/indexers/alpha.yaml", "config/trackers/alpha.yaml"] {
        assert!(stderr.contains(path), "{path} named in: {stderr}");
    }
}

/// The fixture as a later build, still with `script`, leaves it: Trackers in `config/trackers/`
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

/// Whether it is an Adapter this build ships, which a start adds beside those kept.
fn placed_at_start(kind: &str, id: &str) -> bool {
    kind == "adapter" && (bowerbird_indexers::SHIPPED.iter()).any(|(shipped, _)| *shipped == id)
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

/// A store with the names before the Adapter rename refuses the start, naming every
/// key it no longer reads and its file.
#[test]
fn a_store_with_old_names_refuses_the_start_naming_each_key() {
    let dir = tracker_script_copy();
    let settings = dir.path().join("state/settings.yaml");
    let stderr = refused_start(dir.path(), &[]);
    let named = format!(
        "file {}: unknown key `downloads.give_up_after_minutes`",
        settings.display()
    );
    assert!(stderr.contains(&named), "{named} in: {stderr}");

    std::fs::write(&settings, "").unwrap();
    let stderr = refused_start(dir.path(), &[]);
    let named = |file: &str, key: &str| {
        let file = dir.path().join("state/config/trackers").join(file);
        let named = format!("file {}: unknown key `{key}`", file.display());
        assert!(stderr.contains(&named), "{named} in: {stderr}");
    };
    named("alpha.yaml", "searching");
    named("alpha.yaml", "site");
    named("example.yaml", "site");
}

/// The fixture's Site session sealed again, as [`seal_moved_secrets`] seals the Secrets:
/// under this copy's key and the moved Access, with no cookies. The fixture's own opens
/// under neither, so the engine's first search of the Tracker deletes it, then writes a new
/// one as it signs in: a kill between the two left no row.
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

/// The same store after [`hand_edited`] keeps its Trackers, their Adapter,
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
    let mut adapters = clean("adapter");
    adapters.retain(|id| !placed_at_start("adapter", id));
    assert_eq!(adapters, ["example", "keyed"]);
    assert_eq!(clean("tracker"), ["alpha", "example"]);

    let secrets = bowerbird.call("secret_list", json!({})).await;
    let names: BTreeSet<&str> = (secrets["secrets"].as_array().unwrap().iter())
        .map(|secret| secret["name"].as_str().unwrap())
        .collect();
    for name in [
        "tracker.alpha.access.api_key",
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
    assert!(example.get("by").is_none(), "{adapters}");
    assert!(example.get("saved_at").is_none(), "{adapters}");
    drop(bowerbird);

    let store = rusqlite::Connection::open(dir.path().join("state/bowerbird.db")).unwrap();
    assert_eq!(count(&store, "indexer_site_session"), 1, "the Site session");
}

/// What each mix of the old `downloads` seeding settings becomes on every Tracker, as
/// `tracker_rename` does it. A Tracker that states its own rule keeps it.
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
            Some(json!({"enabled": true, "seed_time": "0s"})),
        ),
        (
            "remove_at_ratio: 2\n",
            Some(json!({"enabled": true, "ratio": 2.0})),
        ),
        (
            "remove_after_days: 1.5\n",
            Some(json!({"enabled": true, "seed_time": "1d12h"})),
        ),
        (
            "after_placing: keep\n  remove_at_ratio: 2\n  remove_after_days: 3\n",
            Some(json!({"enabled": true, "ratio": 2.0, "seed_time": "3d"})),
        ),
    ];
    let own = json!({"enabled": true, "ratio": 5.0});
    for (keys, seeding) in rows {
        let dir = fixture_copy();
        let settings = dir.path().join("state/settings.yaml");
        let mut yaml = std::fs::read_to_string(&settings).unwrap();
        yaml.push_str(&format!("downloads:\n  {keys}"));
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
        assert_eq!(rule("alpha"), seeding.map(as_rule), "{keys}");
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

/// Salt Meridian's Job, whose steps hold retired words, in 3f9ee31e's shape.
const RETIRED_WORDS_JOB: &str = "job_0VdiYHxQU2XywSZjz";

/// Decisions stored before the points ranking read, their retired words served raw,
/// through `job_get`, `job_list`, `compare_list`, `release_explain` and `release_rank`.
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
        "profile_id": "1080p-web",
        "title_id": title_id,
        "releases": [{"name": "Salt.Meridian.2021.1080p.WEB-DL-GRP", "bytes": 8_000_000_000_u64}],
    });
    bowerbird.call("release_explain", explain).await;

    // `release_rank` ranks its last search, never the Job's steps.
    let ranked = bowerbird
        .call("release_rank", json!({"title_id": title_id}))
        .await;
    assert_eq!(ranked["searched_at"], "2026-12-15T00:00:00Z", "{ranked}");
    assert_eq!(
        ranked["releases"][0]["name"], "Salt.Meridian.2021.2160p.WEB-DL-GRP",
        "{ranked}"
    );
    let search = bowerbird
        .call("library_search_get", json!({"rows": true}))
        .await;
    assert_eq!(
        (&search["state"], &search["not_searched"][0]["reason"]),
        (&json!("searched"), &json!("example did not answer")),
        "{search}"
    );
}

/// A store from before a move was a Task per file: its done move Task holds
/// `files` with no `placed`, under the old kind word `move`. Its kind has no handler, so
/// nothing lists or counts it, its row stays as it was, and a move of that Title still plans.
#[tokio::test]
async fn tasks_stored_under_an_old_kind_word_are_ignored_and_a_move_still_plans() {
    let dir = fixture_copy();
    let db = rusqlite::Connection::open(dir.path().join("state/bowerbird.db")).unwrap();
    let id: String = (db.query_row("SELECT id FROM task", [], |row| row.get(0))).unwrap();
    let body = |db: &rusqlite::Connection| -> String {
        db.query_row("SELECT body FROM task WHERE id = ?1", [&id], |row| {
            row.get(0)
        })
        .unwrap()
    };
    let stored = body(&db);
    drop(db);
    let log = Arc::new(Mutex::new(Vec::new()));
    let bowerbird = started(dir.path(), &log).await;

    // The start's own scan of the Media path kept as not loaded may be listed, and the look-up of
    // the Want not matched.
    let tasks = bowerbird
        .call(
            "task_list",
            json!({"titles": true, "without_background": true}),
        )
        .await;
    let items = tasks["items"].as_array().unwrap();
    let started = |task: &Value| {
        ["media_path.scan", "title.lookup"]
            .contains(&task["change"]["kind"].as_str().unwrap_or_default())
    };
    assert!(items.iter().all(started), "{tasks}");
    assert_eq!(tasks["total"], items.len(), "{tasks}");
    let plan = json!({"title_id": "title_0VdiXxKILCbPcajs5", "media_path_id": "standup",
        "plan": true});
    let plan = bowerbird.call("title_move", plan).await;
    assert_eq!(plan["to"], "standup", "{plan}");
    let db = rusqlite::Connection::open(dir.path().join("state/bowerbird.db")).unwrap();
    assert_eq!(body(&db), stored);
}

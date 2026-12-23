//! Onboarding's library step (BEHAVIORS.md 8.12) and removing a Media path (8.13), through
//! the registry.

use std::path::Path;

use bowerbird_core::date;
use bowerbird_core::{CallContext, Caller, Registry};
use serde_json::{Value, json};

async fn call(registry: &Registry, name: &str, input: Value) -> Value {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    match registry.call(context, name, input).await {
        Ok(output) => output,
        Err(error) => panic!("{name}: {error:?}"),
    }
}

fn touch(media_path: &Path, path: &str) {
    let path = media_path.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"video").unwrap();
}

/// [`crate::app_in`] with one Media path, `media`: want_add is refused without one.
pub(crate) async fn app_with_a_media_path(dir: &Path) -> crate::App {
    let app = crate::app_in(dir);
    let media = dir.join("media");
    std::fs::create_dir_all(&media).unwrap();
    save_media_paths(&app.registry, &[("media", &media)]).await;
    app
}

/// `settings_save` of the Library with these Media paths, asserting it gives no errors.
pub(crate) async fn save_media_paths(registry: &Registry, media_paths: &[(&str, &Path)]) {
    let media_paths: Vec<Value> = media_paths
        .iter()
        .map(|(id, path)| json!({"id": id, "path": path}))
        .collect();
    let saved = call(
        registry,
        "settings_save",
        json!({"config": [{"kind": "library", "id": "library", "item": {
            "media_paths": media_paths,
            "default_for_films": media_paths[0]["id"], "default_for_shows": media_paths[0]["id"],
        }}]}),
    )
    .await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
}

/// The Library's Titles by name, sorted.
async fn library(registry: &Registry) -> Vec<String> {
    let listed = call(registry, "title_list", json!({})).await;
    let mut names: Vec<String> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|summary| summary["title"]["name"].as_str().unwrap().to_owned())
        .collect();
    names.sort();
    names
}

/// What the last scan of each Media path found that no Title has.
async fn found(registry: &Registry) -> Vec<Value> {
    let listed = call(
        registry,
        "library_unmatched",
        json!({"reasons": ["not_imported"]}),
    )
    .await;
    listed["items"].as_array().unwrap().clone()
}

/// `library_adopt` of all of it, as the names on disk say.
async fn import_found(registry: &Registry) {
    for row in found(registry).await {
        let read = &row["found"];
        let input = json!({"media_path_id": row["media_path_id"], "path": row["path"],
            "profile_id": "1080p-compressed", "kind": read["kind"], "name": read["name"],
            "year": read["year"]});
        call(registry, "library_adopt", input).await;
    }
}

/// Each file under `folder` with its size and modified time; a folder's own time is left out,
/// as a probe's file coming and going changes it.
fn files_under(folder: &Path) -> Vec<(std::path::PathBuf, u64, std::time::SystemTime)> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(files_under(&path));
        } else {
            let meta = std::fs::metadata(&path).unwrap();
            files.push((path, meta.len(), meta.modified().unwrap()));
        }
    }
    files.sort();
    files
}

/// Onboarding's "A scan only reads the folder." Adding a Media path over a folder of
/// files, its check and its first scan leave each file's name, size and modified time as they
/// were, in Shadow and in Active.
#[tokio::test]
async fn adding_a_folder_and_its_first_scan_change_no_file_in_it() {
    for mode in ["active", "shadow"] {
        let dir = tempfile::tempdir().unwrap();
        let state = crate::Folders::under(dir.path()).state;
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(
            state.join("settings.yaml"),
            format!("server:\n  mode: {mode}\n"),
        )
        .unwrap();
        let app = crate::app_offline(dir.path());
        let registry = &app.registry;
        let media = dir.path().join("media");
        touch(&media, "Paper Lanterns (2019)/Paper Lanterns (2019).mkv");
        touch(&media, "Paper Lanterns (2019)/movie.nfo");
        touch(&media, "loose clip.mkv");
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000);
        for (path, _, _) in files_under(&media) {
            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(old)
                .unwrap();
        }
        let before = files_under(&media);

        let checked = call(registry, "media_path_check", json!({"path": &media})).await;
        assert_eq!(checked["folder"], true, "{mode}: {checked}");
        let probed = checked.get("found").is_some();
        assert_eq!(probed, mode == "active", "only Active probes: {checked}");
        save_media_paths(registry, &[("media", &media)]).await;
        let set = json!({"schedule_id": "library_scan", "on": true, "when": "2h"});
        call(registry, "schedule_set", set).await;
        app.schedules
            .run_due_at(date::now_seconds() + 7_200 + 60)
            .await
            .unwrap();
        app.engine.run_tasks().await;

        assert_eq!(found(registry).await.len(), 1, "{mode}: scanned");
        assert_eq!(files_under(&media), before, "{mode}");
    }
}

/// The Library scan runs as often as its Schedule says. No worker runs here, so the
/// save itself scans nothing.
#[tokio::test]
async fn the_library_is_scanned_when_onboarding_timed_it() {
    let dir = tempfile::tempdir().unwrap();
    let app = crate::app_offline(dir.path());
    let registry = &app.registry;
    let media = dir.path().join("media");
    touch(&media, "Paper Lanterns (2019)/Paper Lanterns (2019).mkv");

    let state = call(registry, "onboarding_get", json!({})).await;
    assert_eq!(
        (&state["unfinished"], &state["media_paths"]),
        (&json!(true), &json!(0)),
        "a fresh Bowerbird asks where the media is: {state}"
    );
    save_media_paths(registry, &[("media", &media)]).await;
    let state = call(registry, "onboarding_get", json!({})).await;
    assert_eq!(state["unfinished"], false, "{state}");

    let set = json!({"schedule_id": "library_scan", "on": true,
        "when": "2h"});
    call(registry, "schedule_set", set).await;
    let now = date::now_seconds();
    app.schedules.run_due_at(now + 7_200 - 60).await.unwrap();
    app.engine.run_tasks().await;
    assert_eq!(found(registry).await.len(), 0, "before it is due");
    app.schedules.run_due_at(now + 7_200 + 60).await.unwrap();
    app.engine.run_tasks().await;
    assert_eq!(found(registry).await.len(), 1);
}

/// Setup asks until a person ends it: a saved Media path is not its end, and what waits for
/// import is a Warning only from then on. An install that already had one is never asked.
#[tokio::test]
async fn onboarding_goes_on_past_the_media_paths_until_it_is_ended() {
    for began in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let app = crate::app_offline(dir.path());
        let registry = &app.registry;
        let media = dir.path().join("media");
        touch(&media, "Paper Lanterns (2019)/Paper Lanterns (2019).mkv");
        if began {
            app.engine.begin_onboarding().await;
        }
        save_media_paths(registry, &[("media", &media)]).await;
        app.engine.begin_onboarding().await;
        call(registry, "library_scan", json!({})).await;
        app.engine.run_tasks().await;
        let unfinished =
            || async { call(registry, "onboarding_get", json!({})).await["unfinished"].clone() };
        let waits = || async {
            let open = warnings(registry).await;
            open.iter().any(|(kind, _)| kind == "not_imported")
        };
        assert_eq!(unfinished().await, began);
        assert_eq!(waits().await, !began);
        call(registry, "onboarding_skip", json!({})).await;
        assert_eq!(unfinished().await, false);
        assert!(waits().await, "began: {began}");
    }
}

/// With no Media path a skip is refused and onboarding stays unfinished; with
/// one it is skipped once.
#[tokio::test]
async fn onboarding_is_skipped_only_once_a_media_path_exists() {
    let dir = tempfile::tempdir().unwrap();
    let registry = &crate::app_offline(dir.path()).registry;
    let media = dir.path().join("media");
    std::fs::create_dir_all(&media).unwrap();

    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let refused = registry
        .call(context, "onboarding_skip", json!({}))
        .await
        .expect_err("no Media path yet");
    assert_eq!(
        refused.kind,
        bowerbird_core::ErrorKind::Conflict,
        "{refused}"
    );
    let state = call(registry, "onboarding_get", json!({})).await;
    assert_eq!(
        (&state["skipped"], &state["unfinished"]),
        (&json!(false), &json!(true)),
        "{state}"
    );

    save_media_paths(registry, &[("media", &media)]).await;
    let skipped = call(registry, "onboarding_skip", json!({})).await;
    assert_eq!(
        (
            &skipped["change"],
            &skipped["skipped"],
            &skipped["unfinished"]
        ),
        (&json!("skipped"), &json!(true), &json!(false)),
        "{skipped}"
    );
    let again = call(registry, "onboarding_skip", json!({})).await;
    assert_eq!(again["change"], Value::Null, "{again}");
}

/// The steps gone on from are kept over a restart, and passing every one ends nothing by itself.
#[tokio::test]
async fn a_step_gone_on_from_stays_passed_and_does_not_end_setup() {
    let dir = tempfile::tempdir().unwrap();
    {
        let app = crate::app_offline(dir.path());
        app.engine.begin_onboarding().await;
        let pass = || {
            call(
                &app.registry,
                "onboarding_skip",
                json!({ "step": "tracker" }),
            )
        };
        assert_eq!(pass().await["change"], "passed");
        assert_eq!(pass().await["change"], Value::Null);
        // Setup had this step once.
        let old = "INSERT INTO onboarding_step_passed (step) VALUES ('agent')";
        (app.store.call(move |c| Ok(c.execute(old, [])?)))
            .await
            .unwrap();
    }
    let app = crate::app_offline(dir.path());
    app.engine.begin_onboarding().await;
    let state = call(&app.registry, "onboarding_get", json!({})).await;
    assert_eq!(
        (&state["passed"], &state["skipped"], &state["unfinished"]),
        (&json!(["tracker"]), &json!(false), &json!(true)),
        "{state}"
    );
}

/// An install that ended setup, or never had one, before steps were recorded: a start leaves it open.
#[tokio::test]
async fn an_install_already_set_up_never_goes_back_to_setup() {
    for ended in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("media");
        std::fs::create_dir_all(&media).unwrap();
        {
            let app = crate::app_offline(dir.path());
            if ended {
                app.engine.begin_onboarding().await;
            }
            save_media_paths(&app.registry, &[("media", &media)]).await;
            if ended {
                call(&app.registry, "onboarding_skip", json!({})).await;
            }
        }
        let app = crate::app_offline(dir.path());
        app.engine.begin_onboarding().await;
        let state = call(&app.registry, "onboarding_get", json!({})).await;
        assert_eq!(
            (&state["unfinished"], &state["passed"]),
            (&json!(false), &json!([])),
            "ended: {ended}, {state}"
        );
    }
}

/// Every Profile's Levels, by resolution and compression.
async fn levels(registry: &Registry) -> Value {
    let listed = call(registry, "profile_list", json!({})).await;
    let read = |profile: &Value| {
        let levels: Vec<String> = (profile["levels"].as_array().unwrap().iter())
            .map(|level| {
                let compression = level["compression"].as_str().unwrap_or("both");
                format!("{} {compression}", level["resolution"].as_str().unwrap())
            })
            .collect();
        (profile["id"].as_str().unwrap().to_owned(), json!(levels))
    };
    Value::Object(
        (listed["profiles"].as_array().unwrap().iter())
            .map(read)
            .collect(),
    )
}

/// Setup writes the Profiles once, each with the resolution below allowed until answered, and a
/// Profile a person edited is theirs.
#[tokio::test]
async fn setup_writes_the_profiles_from_its_answers() {
    let dir = tempfile::tempdir().unwrap();
    let app = crate::app_offline(dir.path());
    let registry = &app.registry;
    let own = json!({
        "1080p-compressed": ["1080p compressed"], "1080p-lossless": ["1080p lossless"],
        "2160p-compressed": ["2160p compressed"], "2160p-lossless": ["2160p lossless"],
        "any": ["any both"],
    });
    let lower = json!({
        "1080p-compressed": ["1080p compressed", "720p both"],
        "1080p-lossless": ["1080p lossless", "1080p compressed", "720p both"],
        "2160p-compressed": ["2160p compressed", "1080p both"],
        "2160p-lossless": ["2160p lossless", "2160p compressed", "1080p lossless"],
        "any": ["any both"],
    });
    assert_eq!(levels(registry).await, lower, "allowed until answered");
    let state = call(registry, "onboarding_get", json!({})).await;
    assert_eq!(state["profiles_answered"], false, "{state}");
    let allowed = |state: &Value| -> Vec<Value> {
        (state["profiles"].as_array().unwrap().iter())
            .map(|profile| profile["allow_lower"].clone())
            .collect()
    };
    assert_eq!(allowed(&state), [true; 4], "{state}");

    let all = [
        "2160p-lossless",
        "2160p-compressed",
        "1080p-lossless",
        "1080p-compressed",
    ];
    let yes = json!({ "allow_lower": all });
    let answered = call(registry, "onboarding_profiles", yes.clone()).await;
    assert_eq!(answered["change"], Value::Null, "as it was");
    assert_eq!(answered["profiles_answered"], true);
    assert_eq!(levels(registry).await, lower);

    let answered = call(registry, "onboarding_profiles", json!({})).await;
    assert_eq!(answered["change"], json!(all), "all no");
    assert_eq!(levels(registry).await, own);
    // An install set up before the default changed has this on disk.
    drop(app);
    let app = crate::app_offline(dir.path());
    let registry = &app.registry;
    let state = call(registry, "onboarding_get", json!({})).await;
    assert_eq!(allowed(&state), [false; 4], "a start changes none: {state}");
    let answered = call(registry, "onboarding_profiles", yes.clone()).await;
    assert_eq!(answered["change"], json!(all));
    assert_eq!(levels(registry).await, lower);

    let mine = json!({"config": [{"kind": "profile", "id": "1080p-compressed",
        "item": {"levels": [{"resolution": "sd"}]}}]});
    call(registry, "settings_save", mine).await;
    let state = call(registry, "onboarding_get", json!({})).await;
    let asked: Vec<&Value> = (state["profiles"].as_array().unwrap().iter())
        .map(|profile| &profile["id"])
        .collect();
    assert_eq!(asked, all[..3], "an edited one is not asked about");
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let refused = registry.call(context, "onboarding_profiles", yes).await;
    let refused = refused.expect_err("one is a person's own").to_string();
    assert!(refused.contains("1080p-compressed"), "{refused}");
    call(registry, "onboarding_profiles", json!({})).await;
    let left = levels(registry).await;
    assert_eq!(left["1080p-compressed"], json!(["sd both"]), "{left}");
    assert_eq!(
        left["2160p-lossless"], own["2160p-lossless"],
        "a no after a yes"
    );
}

/// `onboarding_get` counts the Trackers that load: a saved one counts, a file Config ignores
/// does not.
#[tokio::test]
async fn onboarding_says_whether_a_tracker_is_set() {
    let dir = tempfile::tempdir().unwrap();
    let registry = &crate::app_offline(dir.path()).registry;
    let state = call(registry, "onboarding_get", json!({})).await;
    assert_eq!(state["trackers"], 0, "{state}");

    let access = json!({"username": "tracker.ok.username", "password": "tracker.ok.password"});
    let saved = call(
        registry,
        "settings_save",
        json!({
            "config": [{"kind": "tracker", "id": "ok", "item": {
                "adapter": "example-form", "url": "http://127.0.0.1:9/", "username": access["username"], "password": access["password"],
            }}],
            "secrets": {"tracker.ok.username": "x", "tracker.ok.password": "x"},
        }),
    )
    .await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    std::fs::write(
        dir.path().join("state/config/trackers/broken.yaml"),
        "adapter: [",
    )
    .unwrap();
    let state = call(registry, "onboarding_get", json!({})).await;
    assert_eq!(state["trackers"], 1, "only the one that loads: {state}");
}

/// A removed Media path's films, shows and files stay on disk and in the Library, and a
/// scan no longer looks there: a file added is not taken in, one deleted is not gone.
#[tokio::test]
async fn a_removed_media_path_keeps_its_titles_and_files_and_is_not_scanned() {
    let dir = tempfile::tempdir().unwrap();
    let app = crate::app_offline(dir.path());
    let registry = &app.registry;
    let films = dir.path().join("films");
    touch(&films, "Paper Lanterns (2019)/Paper Lanterns (2019).mkv");
    let shows = dir.path().join("shows");
    let both = ["Harbour Lights", "Paper Lanterns"];
    let episode = "Harbour Lights/Season 01/Harbour.Lights.S01E01.720p.mkv";
    touch(&shows, episode);
    touch(
        &shows,
        "Harbour Lights/Season 01/Harbour.Lights.S01E02.720p.mkv",
    );
    save_media_paths(registry, &[("films", &films), ("shows", &shows)]).await;
    let scan = json!({"schedule_id": "library_scan"});
    let started = call(registry, "schedule_run", scan.clone()).await;
    crate::ended(&app, &started).await;
    import_found(registry).await;
    assert_eq!(library(registry).await, both);

    save_media_paths(registry, &[("films", &films)]).await;
    assert!(shows.join(episode).is_file(), "nothing is deleted");
    assert_eq!(library(registry).await, both);

    touch(
        &shows,
        "Quiet Orchard/Season 01/Quiet.Orchard.S01E01.720p.mkv",
    );
    bowerbird_core::confined::remove_file(&shows, &shows.join(episode)).unwrap();
    assert!(!shows.join(episode).exists());
    let started = call(registry, "schedule_run", scan).await;
    let run = crate::ended(&app, &started).await;
    assert_eq!(run["outcome"], "1 Media path queued", "{run}");
    assert_eq!(library(registry).await, both);
    let listed = call(registry, "media_path_list", json!({})).await;
    assert_eq!(
        (&listed["held"]["titles"], &listed["held"]["files"]),
        (&json!(1), &json!(1)),
        "only the films are counted: {listed}"
    );
}

/// A removed Media path's Titles are under no Media path. The Library's tabs, its header
/// and a Media path's Remove count them the same way: in the Library, in no tab.
#[tokio::test]
async fn a_removed_media_paths_titles_are_under_no_tab_and_every_count_agrees() {
    let dir = tempfile::tempdir().unwrap();
    let app = crate::app_offline(dir.path());
    let registry = &app.registry;
    let films = dir.path().join("films");
    touch(&films, "Paper Lanterns (2019)/Paper Lanterns (2019).mkv");
    let standup = dir.path().join("standup");
    touch(&standup, "Quiet Orchard (2021)/Quiet Orchard (2021).mkv");
    save_media_paths(registry, &[("films", &films), ("standup", &standup)]).await;
    let started = call(
        registry,
        "schedule_run",
        json!({"schedule_id": "library_scan"}),
    )
    .await;
    crate::ended(&app, &started).await;
    import_found(registry).await;

    save_media_paths(registry, &[("films", &films)]).await;
    let tabs = call(registry, "title_list", json!({"limit": 1})).await;
    let listed = call(registry, "media_path_list", json!({})).await;
    assert_eq!(
        (
            &tabs["media_paths"],
            &tabs["all"],
            &listed["media_paths"][0]["held"]["titles"],
            &listed["held"]["titles"],
        ),
        (
            &json!([{"media_path_id": "films", "titles": 1}]),
            &json!(2),
            &json!(1),
            &json!(1),
        ),
        "{tabs} {listed}"
    );
}

/// A Media path saved with only an id and a folder takes nothing new. The page's Add starts from the same save.
#[tokio::test]
async fn a_media_path_saved_with_only_an_id_and_a_folder_takes_nothing_new() {
    let dir = tempfile::tempdir().unwrap();
    let registry = &crate::app_offline(dir.path()).registry;
    let films = dir.path().join("films");
    let standup = dir.path().join("standup");
    std::fs::create_dir_all(&films).unwrap();
    std::fs::create_dir_all(&standup).unwrap();
    save_media_paths(registry, &[("films", &films), ("standup", &standup)]).await;
    let listed = call(registry, "media_path_list", json!({})).await;
    let takes = |at: usize| {
        let status = &listed["media_paths"][at];
        (
            status["media_path_id"].clone(),
            status["placement"].clone(),
            status["default_for"].clone(),
        )
    };
    assert_eq!(
        [takes(0), takes(1)],
        [
            (json!("films"), json!([]), json!(["film", "show"])),
            (json!("standup"), json!([]), json!([])),
        ],
        "{listed}"
    );
}

/// The download client step saves through `settings_save`, its password a Secret that
/// settings.yaml only names. `download_list` is its Test: refused with a wrong password,
/// answering with the right one.
#[tokio::test]
async fn the_download_client_step_saves_a_secret_and_its_test_answers() {
    let dir = tempfile::tempdir().unwrap();
    let registry = &crate::app_offline(dir.path()).registry;
    let (_client, url) = crate::settings_save::stand_in().await;
    let test = || call(registry, "download_list", json!({"limit": 1}));
    assert_eq!(test().await["client"], "off");

    let save = |password: &str| {
        call(
            registry,
            "settings_save",
            json!({
                "values": {"qbittorrent.url": url, "qbittorrent.username": "admin",
                    "qbittorrent.password": "qbittorrent.password"},
                "secrets": {"qbittorrent.password": password},
            }),
        )
    };
    let saved = save("not-the-password").await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let refused = test().await;
    assert_eq!(refused["client"], "refused", "{refused}");
    assert!(refused["error"].is_string(), "the cause is said: {refused}");

    save(crate::settings_save::STAND_IN_PASSWORD).await;
    assert_eq!(test().await["client"], "ready");
    let file = dir
        .path()
        .join("state")
        .join(bowerbird_settings::SETTINGS_FILE);
    let written = std::fs::read_to_string(file).unwrap();
    assert!(
        written.contains("qbittorrent.password")
            && !written.contains(crate::settings_save::STAND_IN_PASSWORD),
        "{written}"
    );
}

/// A save is never refused because the client does not answer. The address is kept, and
/// its test reads `down`.
#[tokio::test]
async fn a_client_address_saves_whether_or_not_it_answers_and_its_test_says_which() {
    let dir = tempfile::tempdir().unwrap();
    let registry = &crate::app_offline(dir.path()).registry;
    let (_client, answering) = crate::settings_save::stand_in().await;
    let save_and_test = |url: String| async move {
        let saved = call(
            registry,
            "settings_save",
            json!({
                "values": {"qbittorrent.url": url, "qbittorrent.username": "admin",
                    "qbittorrent.password": "qbittorrent.password"},
                "secrets": {"qbittorrent.password": crate::settings_save::STAND_IN_PASSWORD},
            }),
        )
        .await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
        call(registry, "download_list", json!({"limit": 1})).await["client"].clone()
    };
    // Port 1 is closed: nothing answers there.
    assert_eq!(
        save_and_test("http://127.0.0.1:1/".to_owned()).await,
        "down"
    );
    let kept = call(registry, "settings_get", json!({})).await;
    assert_eq!(
        kept["values"]["qbittorrent"]["url"], "http://127.0.0.1:1/",
        "{kept}"
    );
    assert_eq!(save_and_test(answering).await, "ready");
}

/// Ended without the client step, onboarding sets no download client.
#[tokio::test]
async fn an_onboarding_ended_without_a_download_client_leaves_it_off() {
    let dir = tempfile::tempdir().unwrap();
    let registry = &crate::app_offline(dir.path()).registry;
    let media = dir.path().join("media");
    std::fs::create_dir_all(&media).unwrap();
    save_media_paths(registry, &[("media", &media)]).await;
    let listed = call(registry, "download_list", json!({"limit": 1})).await;
    assert_eq!(listed["client"], "off", "{listed}");
}

/// The open Warnings' kinds, each with when it was raised.
async fn warnings(registry: &Registry) -> Vec<(String, i64)> {
    let listed = call(registry, "warning_list", json!({})).await;
    let items = listed["items"].as_array().cloned().unwrap_or_default();
    items
        .iter()
        .map(|w| {
            let raised = date::seconds(w["raised_at"].as_str().unwrap()).unwrap();
            (w["kind"].as_str().unwrap().to_owned(), raised)
        })
        .collect()
}

async fn hard_errors(registry: &Registry) -> Vec<String> {
    let info = call(registry, "system_info", json!({})).await;
    let errors = info["hard_errors"].as_array().unwrap();
    errors
        .iter()
        .map(|e| e["kind"].as_str().unwrap().to_owned())
        .collect()
}

/// Unfinished Onboarding has not reached the client, the Media paths or a Tracker: none is a
/// Warning or a Hard error until it ends, and the Warning is dated from then.
#[tokio::test]
async fn what_onboarding_has_not_set_up_waits_for_it_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let app = crate::app_offline(dir.path());
    let registry = &app.registry;
    let start = date::now_seconds();
    app.engine.check_client_configured().await;
    app.engine.round_at(start).await.unwrap();
    assert_eq!(warnings(registry).await, []);
    assert_eq!(hard_errors(registry).await, Vec::<String>::new());

    let ended = date::now_seconds();
    let media = dir.path().join("media");
    std::fs::create_dir_all(&media).unwrap();
    save_media_paths(registry, &[("media", &media)]).await;
    app.engine.round_at(ended).await.unwrap();
    let open = warnings(registry).await;
    assert_eq!(open.len(), 1, "{open:?}");
    assert_eq!(open[0].0, "client_unavailable");
    assert!(open[0].1 >= ended, "its Since is not before the end");
    assert_eq!(hard_errors(registry).await, ["download_client", "trackers"]);
}

/// Onboarding's folder check answers what `media_path_list`'s probe would, for a folder
/// that is no Media path yet, and leaves the folder and the Library as they were.
#[tokio::test]
async fn the_folder_check_probes_a_folder_and_records_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let registry = &crate::app_offline(dir.path()).registry;
    let films = dir.path().join("films");
    std::fs::create_dir_all(&films).unwrap();
    let check = |path: &Path| call(registry, "media_path_check", json!({"path": path}));

    let found = check(&films).await;
    assert_eq!(found["folder"], true, "{found}");
    assert_eq!(found["found"]["read_only"], false, "{found}");
    let methods = found["found"]["methods"].as_array().unwrap();
    assert!(methods.contains(&json!("hardlink")), "{found}");
    assert_eq!(
        std::fs::read_dir(&films).unwrap().count(),
        0,
        "the probe's files are gone"
    );
    let listed = call(registry, "media_path_list", json!({})).await;
    assert_eq!(listed["media_paths"], json!([]), "{listed}");

    let missing = check(&dir.path().join("shows")).await;
    assert_eq!(missing["folder"], false, "{missing}");
    assert_eq!(missing["error"], "no folder there", "{missing}");
    assert!(missing.get("found").is_none(), "{missing}");
    assert!(
        !dir.path().join("shows").exists(),
        "a missing folder is not made"
    );
}

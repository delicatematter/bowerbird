//! `docs/adapters.md`, followed step by step: every example block is sent to the
//! operation its step names, against a site of the test's own, so the page cannot drift
//! from what Bowerbird does. The worked example of `ADD_TRACKER.md` is run too.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::routing::get;
use bowerbird_core::plugin::{FetchedLink, TrackerProtocol};
use bowerbird_core::{CallContext, Caller};
use serde_json::{Value, json};

const PAGE: &str = include_str!("../../../docs/adapters.md");

const ADD_TRACKER: &str = include_str!("../../../ADD_TRACKER.md");

/// The page's own address for the site, which a live step swaps for the test's site.
const SITE: &str = "https://tracker.example/";

fn block(label: &str) -> &'static str {
    block_of(PAGE, label)
}

/// The fenced block after `<!-- example: <label> -->`.
fn block_of(page: &'static str, label: &str) -> &'static str {
    let marker = format!("<!-- example: {label} -->\n");
    assert_eq!(
        page.matches(&marker).count(),
        1,
        "one block labeled {label}"
    );
    let start = page.find(&marker).expect("the page has the block") + marker.len();
    let fenced = &page[start..];
    let body = &fenced[fenced.find('\n').expect("a fence line") + 1..];
    &body[..body.find("\n```").expect("a closing fence") + 1]
}

/// A JSON block with `ADAPTER` filled in and the site at `site`.
fn input(label: &str, adapter: &Value, site: &str) -> Value {
    let text = block(label)
        .replace("ADAPTER", &adapter.to_string())
        .replace(SITE, site);
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{label}: {error}"))
}

/// Whether `answer` holds everything `shown` does; a list holds as many entries.
fn holds(answer: &Value, shown: &Value) -> bool {
    match (answer, shown) {
        (Value::Object(answer), Value::Object(shown)) => shown
            .iter()
            .all(|(key, value)| answer.get(key).is_some_and(|a| holds(a, value))),
        (Value::Array(answer), Value::Array(shown)) => {
            answer.len() == shown.len() && answer.iter().zip(shown).all(|(a, s)| holds(a, s))
        }
        _ => answer == shown,
    }
}

async fn call(app: &crate::App, name: &str, input: Value) -> Value {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    match app.registry.call(context, name, input).await {
        Ok(answer) => answer,
        Err(error) => panic!("{name}: {error:?}"),
    }
}

#[tokio::test]
async fn the_example_of_add_tracker_reads_its_pages() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = crate::app_in(dir.path());
    let adapter: Value =
        serde_saphyr::from_str(block_of(ADD_TRACKER, "adapter")).expect("the adapter is YAML");
    let recorded = block_of(ADD_TRACKER, "adapter_check").replace("ADAPTER", &adapter.to_string());
    let recorded = serde_json::from_str(&recorded).expect("the input is JSON");
    let answer = call(&app, "adapter_check", recorded).await;
    let shown = serde_json::from_str(block_of(ADD_TRACKER, "adapter_check answer"))
        .expect("the answer is JSON");
    assert!(holds(&answer, &shown), "{answer:#}");
}

/// Example Harbor as a site only a person can sign in to: its example Adapter with the
/// guide's cookie blocks in place of the form.
fn cookie_adapter() -> Value {
    let mut adapter: Value =
        serde_saphyr::from_str(block_of(ADD_TRACKER, "adapter")).expect("the adapter is YAML");
    let variable: Value = serde_json::from_str(block_of(ADD_TRACKER, "cookie variable"))
        .expect("the variable is JSON");
    adapter["variables"] = json!([variable]);
    let fields = adapter.as_object_mut().expect("an object");
    fields.remove("sign_in");
    fields.remove("session_cookie");
    let source = adapter["source"].as_str().expect("source");
    let state = "state: #{ page: page, feed: words == \"\" },";
    let stranger = "throw signed_out(\"the site sent its sign-in page\");";
    for part in [state, stranger] {
        assert_eq!(source.matches(part).count(), 1, "{part}");
    }
    let source = source
        .replace(
            state,
            &format!("{state}\n{}", block_of(ADD_TRACKER, "cookie header")),
        )
        .replace(stranger, block_of(ADD_TRACKER, "cookie expired"));
    adapter["source"] = json!(source);
    adapter
}

/// The guide's way for a site with a CAPTCHA at every sign-in: the cookie a person pastes goes
/// with the list, a search and the torrent file, is never shown, and once it expires the
/// Tracker is refused with the Adapter's words until a new one is saved.
#[tokio::test]
async fn a_cookie_a_person_pastes_reads_a_site_until_it_expires() {
    const FIRST: &str = "made-up-cookie-one";
    const SECOND: &str = "made-up-cookie-two";
    let recorded = block_of(ADD_TRACKER, "adapter_check").replace("ADAPTER", "null");
    let recorded: Value = serde_json::from_str(&recorded).expect("the input is JSON");
    let list = recorded["responses"][1]["response"]["body"].as_str();
    let list = list.expect("a body").replace("berths?page=2", "berths");
    let good = Arc::new(Mutex::new(FIRST));
    let site = Arc::clone(&good);
    let answer = move |headers: HeaderMap, uri: Uri| async move {
        let good = *site.lock().expect("not poisoned");
        let cookie = headers.get("cookie").and_then(|value| value.to_str().ok());
        if cookie != Some(format!("harbor={good}").as_str()) {
            let to = [("location", "/sign-in")];
            return (StatusCode::FOUND, to, String::new());
        }
        let body = if uri.path() == "/haul" {
            "d8:announce0:e".to_owned()
        } else {
            // The site repeats the cookie, and gives a key in a link.
            format!(
                "{list}<i data-session='{good}'></i><a href='/haul?id=1&key=made-up-link-key'></a>"
            )
        };
        (StatusCode::OK, [("location", "")], body)
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a port");
    let url = format!("http://{}/", listener.local_addr().expect("its address"));
    let site = Router::new().fallback(get(answer));
    tokio::spawn(async move { axum::serve(listener, site).await });

    let dir = tempfile::tempdir().expect("temp dir");
    let app = crate::app_in(dir.path());
    let saved = call(
        &app,
        "settings_save",
        json!({
            "config": [
                {"kind": "adapter", "id": "harbor", "item": cookie_adapter()},
                {"kind": "tracker", "id": "harbor", "item": {
                    "name": "Harbor", "adapter": "harbor", "url": url, "cookie": "tracker.harbor.cookie",
                    "rate_limit": {"calls": "6000/m", "at_once": 100}, "pages_per_search": 1,
                }},
            ],
            "secrets": {"tracker.harbor.cookie": FIRST},
        }),
    )
    .await;
    assert_eq!(saved["errors"], json!([]), "{saved}");

    let query = json!({"kind": "show", "name": "Made Up Show", "ids": {}, "season": 1});
    for asked in [json!({"feed": true}), json!({"query": query})] {
        let mut input = asked;
        input["tracker_id"] = json!("harbor");
        let tested = call(&app, "tracker_test", input).await;
        assert!(
            !tested["releases"].as_array().expect("releases").is_empty(),
            "{tested}"
        );
        assert_eq!(tested["dropped"], json!({}), "{tested}");
    }
    let held = call(&app, "tracker_response", json!({"tracker_id": "harbor"})).await;
    let held = held.to_string();
    assert!(held.contains("harbor=⟦access:cookie⟧"), "{held}");
    assert!(held.contains("data-session='⟦access:cookie⟧'"), "{held}");
    assert!(!held.contains(FIRST), "{held}");

    // The torrent file asks for the cookie too.
    let id = bowerbird_core::id::TrackerId::new("harbor");
    let built = app
        .trackers
        .adapter_tracker(&id, &app.trackers.get(&id).expect("the tracker"))
        .expect("it is built");
    let page = built.feed_page(None).await.expect("a page");
    let file = built.fetch_link(&page.releases[0]).await;
    assert!(matches!(file, Ok(FetchedLink::Torrent(_))), "{file:?}");

    let poll = async || {
        let started = call(&app, "schedule_run", json!({"schedule_id": "new_releases"})).await;
        crate::ended(&app, &started).await["failed"].clone()
    };
    let shown = async || {
        let trackers = call(&app, "tracker_list", json!({})).await;
        let warnings = call(&app, "warning_list", json!({})).await;
        let warnings = warnings["items"].as_array().expect("items").clone();
        let failing = (warnings.into_iter()).find(|one| one["kind"] == "tracker_failing");
        (trackers["trackers"][0]["standing"].clone(), failing)
    };
    assert_eq!(poll().await, false);
    assert_eq!(shown().await, (json!("working"), None));

    *good.lock().expect("not poisoned") = SECOND;
    poll().await;
    let (standing, warning) = shown().await;
    assert_eq!(standing, "refused");
    let warning = warning.expect("a warning");
    let words = bowerbird_core::words::UNAUTHORIZED;
    assert_eq!(warning["reason"], words);
    assert_eq!(warning["message"], format!("harbor: {words}"));
    let feeds = call(&app, "feed_list", json!({})).await;
    assert_eq!(feeds["feeds"][0]["error"], words, "{feeds}");

    let secrets = json!({"secrets": {"tracker.harbor.cookie": SECOND}});
    let saved = call(&app, "settings_save", secrets).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    assert_eq!(poll().await, false);
    assert_eq!(shown().await, (json!("working"), None));
}

#[tokio::test]
async fn the_page_adds_a_working_tracker() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = crate::app_in(dir.path());

    // 1. An Adapter placed at setup, asked for by id.
    let contract = call(&app, "adapter_contract", json!({})).await;
    let listed = contract["shipped"].as_array().expect("shipped");
    for shipped in ["example-form", "example-key"] {
        assert!(
            listed.iter().any(|s| s["id"] == shipped),
            "{shipped} is listed"
        );
        let answer = call(&app, "adapter_contract", json!({"adapter": shipped})).await;
        assert!(
            answer["adapter"]["item"]["source"].is_string(),
            "{shipped}'s item"
        );
    }

    // 2. and 3. The Adapter on step 3's Feed page.
    let adapter: Value = serde_saphyr::from_str(block("adapter")).expect("the adapter is YAML");
    let recorded = input("adapter_check", &adapter, SITE);
    let answer = call(&app, "adapter_check", recorded.clone()).await;
    let shown = input("adapter_check answer", &adapter, SITE);
    assert!(holds(&answer, &shown), "{answer:#}");

    // 4. The Secret, before the live test can name it.
    let secrets = input("settings_save secrets", &adapter, SITE);
    let saved = call(&app, "settings_save", secrets.clone()).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");

    // 5. Live, against a site serving the recorded page to the key set. First each page's look,
    // with no Adapter saved.
    let body = recorded["responses"][0]["response"]["body"]
        .as_str()
        .expect("a body");
    let key = secrets["secrets"]["tracker.example.api_key"]
        .as_str()
        .expect("the key");
    let (url, _) = stand_in(body.to_owned(), key.to_owned()).await;
    let looks = [
        input("tracker_test look", &adapter, &url),
        serde_json::from_str(
            &block_of(ADD_TRACKER, "look").replace("https://harbor.example/", &url),
        )
        .expect("the guide's look is JSON"),
    ];
    for look in looks {
        call(&app, "tracker_test", look.clone()).await;
        let mut part = input("tracker_response part", &adapter, &url);
        part["tracker_id"] = look["tracker_id"].clone();
        let seen = call(&app, "tracker_response", part).await;
        let seen = seen["responses"].as_array().expect("responses");
        assert_eq!(seen.len(), 1, "{seen:?}");
        assert_eq!(seen[0]["request"]["url"], url, "{seen:?}");
    }
    let live = call(
        &app,
        "tracker_test",
        input("tracker_test live", &adapter, &url),
    )
    .await;
    assert!(live.get("errors").is_none(), "{live}");
    assert_eq!(live["releases"].as_array().map(Vec::len), Some(2), "{live}");
    let kept = call(
        &app,
        "tracker_response",
        input("tracker_response", &adapter, &url),
    )
    .await;
    let request = kept["responses"][0]["request"].to_string();
    assert!(request.contains("⟦access:api_key⟧"), "{request}");
    assert!(!request.contains(key), "{request}");

    // 6. Saved.
    let saved = call(
        &app,
        "settings_save",
        input("settings_save", &adapter, &url),
    )
    .await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let listed = call(&app, "adapter_list", json!({})).await;
    let added = (listed["adapters"].as_array().expect("adapters").iter())
        .find(|s| s["id"] == "example")
        .expect("the adapter is listed");
    assert_eq!(added["used_by"], json!(["example"]), "{added}");
    let fixture = call(
        &app,
        "adapter_fixture_keep",
        input("adapter_fixture_keep", &adapter, &url),
    )
    .await;
    assert_eq!(fixture["expect"], json!({"at_least": 2}), "{fixture}");
    let checked = call(
        &app,
        "adapter_check",
        input("adapter_check saved", &adapter, &url),
    )
    .await;
    assert_eq!(checked["passes"], true, "{checked}");

    // 7. The first Feed poll.
    let started = call(&app, "schedule_run", input("schedule_run", &adapter, &url)).await;
    let run = crate::ended(&app, &started).await;
    assert_eq!(run["failed"], false, "{run}");
    let feeds = call(&app, "feed_list", json!({})).await;
    let shown = input("feed_list answer", &adapter, &url);
    assert!(holds(&feeds, &shown), "{feeds:#}");
}

/// A Tracker switched off keeps its item and Secret, is listed, and is never called;
/// switched on again it is polled with nothing typed again.
#[tokio::test]
async fn a_tracker_switched_off_is_never_called_and_on_again_is() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = crate::app_in(dir.path());
    let adapter: Value = serde_saphyr::from_str(block("adapter")).expect("the adapter is YAML");
    let recorded = input("adapter_check", &adapter, SITE);
    let secrets = input("settings_save secrets", &adapter, SITE);
    let saved = call(&app, "settings_save", secrets.clone()).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let body = recorded["responses"][0]["response"]["body"].as_str();
    let key = secrets["secrets"]["tracker.example.api_key"].as_str();
    let (url, asked) = stand_in(
        body.expect("a body").to_owned(),
        key.expect("the key").to_owned(),
    )
    .await;
    let mut save = input("settings_save", &adapter, &url);
    let switch = async |save: &mut Value, on: bool| {
        save["config"][1]["item"]["enabled"] = json!(on);
        let saved = call(&app, "settings_save", save.clone()).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
    };
    let poll = input("schedule_run", &adapter, &url);

    switch(&mut save, false).await;
    let started = call(&app, "schedule_run", poll.clone()).await;
    let run = crate::ended(&app, &started).await;
    assert_eq!(run["failed"], false, "{run}");
    assert!(asked.lock().expect("not poisoned").is_empty());
    let listed = call(&app, "tracker_list", json!({})).await;
    assert_eq!(listed["trackers"][0]["id"], "example", "{listed}");
    // Pages name a Tracker by its Adapter's site name.
    assert_eq!(listed["trackers"][0]["name"], "Example", "{listed}");
    let feeds = call(&app, "feed_list", json!({})).await;
    assert_eq!(feeds["feeds"], json!([]), "{feeds}");

    switch(&mut save, true).await;
    let started = call(&app, "schedule_run", poll).await;
    let run = crate::ended(&app, &started).await;
    assert_eq!(run["failed"], false, "{run}");
    assert_eq!(asked.lock().expect("not poisoned").len(), 1);
}

/// A Tracker added to a running instance has its Feed read at once, not at the next
/// `new_releases`; a start reads it again.
#[tokio::test]
async fn a_new_trackers_feed_is_read_at_once() {
    let dir = tempfile::tempdir().expect("temp dir");
    let now = bowerbird_core::date::now_seconds();
    let app = crate::app_in(dir.path());
    let adapter: Value = serde_saphyr::from_str(block("adapter")).expect("the adapter is YAML");
    let recorded = input("adapter_check", &adapter, SITE);
    let secrets = input("settings_save secrets", &adapter, SITE);
    let body = recorded["responses"][0]["response"]["body"].as_str();
    let key = secrets["secrets"]["tracker.example.api_key"].as_str();
    let (url, asked) = stand_in(
        body.expect("a body").to_owned(),
        key.expect("the key").to_owned(),
    )
    .await;
    let reads = || asked.lock().expect("not poisoned").len();
    app.schedules.run_due_at(now).await.expect("runs");

    let saved = call(&app, "settings_save", secrets).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let mut save = input("settings_save", &adapter, &url);
    // A restart charges calls ahead: a fast limit keeps the start's read from waiting.
    save["config"][1]["item"]["rate_limit"] = json!({"calls": "600/m", "at_once": 5});
    let saved = call(&app, "settings_save", save).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    app.schedules.run_due_at(now + 60).await.expect("runs");
    assert_eq!(reads(), 1, "read at once");
    app.schedules.run_due_at(now + 120).await.expect("runs");
    assert_eq!(reads(), 1, "once");
    drop(app);

    let app = crate::app_in(dir.path());
    app.schedules.run_due_at(now + 180).await.expect("runs");
    assert_eq!(reads(), 2, "a start reads it");
}

/// A saved key ends what the old one came to: the Feed, the Warning and the banner read clean with
/// no call, and the Feed is read at once. Another edit does neither.
#[tokio::test]
async fn a_corrected_key_ends_the_trackers_failure_and_reads_its_feed_at_once() {
    let dir = tempfile::tempdir().expect("temp dir");
    let mut now = bowerbird_core::date::now_seconds();
    let app = crate::app_in(dir.path());
    let adapter: Value = serde_saphyr::from_str(block("adapter")).expect("the adapter is YAML");
    let recorded = input("adapter_check", &adapter, SITE);
    let body = recorded["responses"][0]["response"]["body"].as_str();
    let key = "made-up-right-key";
    let (url, asked) = stand_in(body.expect("a body").to_owned(), key.to_owned()).await;
    let reads = || asked.lock().expect("not poisoned").len();
    let mut tracker = input("settings_save", &adapter, &url);
    tracker["config"][1]["item"]["rate_limit"] = json!({"calls": "6000/m", "at_once": 100});
    let save = async |config: &Value, key: Option<&str>| {
        let mut save = json!({"config": config["config"]});
        if let Some(key) = key {
            save["secrets"] = json!({"tracker.example.api_key": key});
        }
        let saved = call(&app, "settings_save", save).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
    };
    let state = async || {
        let feeds = call(&app, "feed_list", json!({})).await;
        let feed = &feeds["feeds"][0];
        let info = call(&app, "system_info", json!({})).await;
        let banner = (info["hard_errors"].as_array().expect("errors").iter())
            .any(|error| error["kind"] == "trackers");
        let trackers = call(&app, "tracker_list", json!({})).await;
        (
            feed["error"].clone(),
            feed["failing"].clone(),
            banner,
            trackers["trackers"][0]["standing"].clone(),
        )
    };
    let schedule = async |enabled: bool| {
        let input = json!({"schedule_id": "new_releases", "enabled": enabled});
        call(&app, "schedule_set", input).await;
    };
    let refused = json!("Unauthorized");
    let failing = (refused.clone(), refused, true, json!("refused"));
    let clean = (Value::Null, Value::Null, false, json!("none"));

    save(&tracker, Some("made-up-wrong-key")).await;
    app.schedules.run_due_at(now).await.expect("runs");
    assert_eq!(state().await, failing, "the wrong key");

    // Off, nothing reads the Feed: the save alone clears.
    schedule(false).await;
    tracker["config"][1]["item"]["pages_per_search"] = json!(2);
    save(&tracker, None).await;
    settle(&app, &mut now).await;
    assert_eq!(state().await, failing, "another edit");
    save(&json!({"config": []}), Some(key)).await;
    until("the right key", async || state().await == clean).await;
    assert_eq!(reads(), 0, "no call");

    schedule(true).await;
    // At the same `now`: the new key makes it due, not the time.
    until("read once it is on", async || {
        app.schedules.run_due_at(now).await.expect("runs");
        reads() > 0
    })
    .await;
    let before = reads();
    tracker["config"][1]["item"]["pages_per_search"] = json!(3);
    save(&tracker, None).await;
    settle(&app, &mut now).await;
    assert_eq!(reads(), before, "another edit reads nothing");
    save(&json!({"config": []}), Some("made-up-wrong-key")).await;
    until("read at once with the new key", async || {
        app.schedules.run_due_at(now).await.expect("runs");
        state().await == failing
    })
    .await;
    save(&json!({"config": []}), Some(key)).await;
    until("read at once", async || {
        app.schedules.run_due_at(now).await.expect("runs");
        reads() > before
    })
    .await;
    assert_eq!(reads(), before + 1, "once");
    assert_eq!(state().await.0, Value::Null);
}

/// Waits until `done`, and fails after a minute.
async fn until(what: &str, done: impl AsyncFn() -> bool) {
    let waits = async {
        while !done().await {
            tokio::task::yield_now().await;
        }
    };
    let limit = std::time::Duration::from_secs(60);
    tokio::time::timeout(limit, waits).await.expect(what);
}

/// Gives what follows a save time for what it must not do, then runs what is due a second later.
async fn settle(app: &crate::App, now: &mut i64) {
    for _ in 0..50 {
        // A store call: what waits on the store before it is done when it answers.
        app.store.call(|_| Ok(())).await.expect("the store answers");
        tokio::task::yield_now().await;
    }
    *now += 1;
    app.schedules.run_due_at(*now).await.expect("runs");
}

/// BEHAVIORS.md 3.2: a Tracker removed and added again is an added one, so everything missing is
/// searched for again. One switched off and on is not.
#[tokio::test]
async fn a_tracker_removed_and_added_again_starts_the_search_of_what_is_missing() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (_relay, sources) = crate::relay_source::project_relay().await;
    let app = crate::app_with_sources(dir.path(), sources);
    let films = dir.path().join("films");
    std::fs::create_dir_all(&films).expect("films folder");
    crate::onboarding_steps::save_media_paths(&app.registry, &[("films", &films)]).await;
    let film = json!({"kind": "film", "name": "Made Up Film", "ids": {"tmdb_id": 9300001}});
    let want = call(&app, "title_create", film).await;
    let matching = json!({"title_id": want["title"]["id"]});
    call(&app, "title_refresh", matching).await;
    // Missing as an import leaves it, so no first search of its own is due.
    let found_missing = app.store.call(|c| {
        let ids: Vec<bowerbird_core::id::PartId> = c
            .prepare("SELECT id FROM part")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        bowerbird_titles::want::found_missing(c, &ids)
    });
    found_missing.await.expect("stored");

    let adapter: Value = serde_saphyr::from_str(block("adapter")).expect("the adapter is YAML");
    let recorded = input("adapter_check", &adapter, SITE);
    let secrets = input("settings_save secrets", &adapter, SITE);
    let body = recorded["responses"][0]["response"]["body"].as_str();
    let key = secrets["secrets"]["tracker.example.api_key"].as_str();
    let (url, _) = stand_in(
        body.expect("a body").to_owned(),
        key.expect("the key").to_owned(),
    )
    .await;
    let mut added = input("settings_save", &adapter, &url);
    added["secrets"] = secrets["secrets"].clone();
    added["config"][1]["item"]["rate_limit"] = json!({"calls": "6000/m", "at_once": 100});
    let mut off = added.clone();
    off["config"][1]["item"]["enabled"] = json!(false);
    let removed = json!({"config": [{"kind": "tracker", "id": "example", "item": null}]});
    let mut now = bowerbird_core::date::now_seconds();
    for (step, save, searches) in [
        ("added", &added, 1),
        ("switched off", &off, 0),
        ("switched on", &added, 0),
        ("removed", &removed, 0),
        ("added again", &added, 1),
    ] {
        let saved = call(&app, "settings_save", save.clone()).await;
        assert_eq!(saved["errors"], json!([]), "{step}: {saved}");
        now += 60;
        app.schedules.run_due_at(now).await.expect("runs");
        let listed = call(&app, "task_list", json!({})).await;
        let queued: Vec<&Value> = (listed["items"].as_array().expect("tasks").iter())
            .filter(|task| {
                task["change"]["kind"] == "title.search_missing" && task["state"] == "queued"
            })
            .collect();
        assert_eq!(queued.len(), searches, "{step}: {listed:#}");
        for task in queued {
            call(&app, "task_cancel", json!({"task_id": task["id"]})).await;
        }
    }
}

/// The sign-in section: its `login` on a page with a CAPTCHA, and on the redirect a good
/// sign-in answers.
#[tokio::test]
async fn the_pages_login_throws_challenge_on_a_captcha() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = crate::app_in(dir.path());
    let mut adapter: Value = serde_saphyr::from_str(block("adapter")).expect("the adapter is YAML");
    adapter["sign_in"] = json!(["form"]);
    adapter["session_cookie"] = json!("sid");
    let source = format!(
        "{}\n{}",
        adapter["source"].as_str().expect("source"),
        block("login")
    );
    adapter["source"] = json!(source);
    let answer = |status: u16, body: &str| {
        json!({"function": "login", "response": {
            "status": status, "url": format!("{SITE}login"), "headers": {}, "body": body,
            "state": null,
        }})
    };
    let tested = call(
        &app,
        "adapter_check",
        json!({"adapter": adapter, "responses": [
            answer(200, r#"<form><div id="captcha"></div></form>"#),
            answer(302, ""),
        ]}),
    )
    .await;
    assert_eq!(
        tested["responses"][0]["yields"],
        json!({"failure": "challenge"})
    );
    assert_eq!(tested["responses"][1]["yields"], json!({"request": null}));
}

/// `adapter_contract` answers this page and the contract, or one Adapter: its YAML, its
/// fixtures, its problems and who uses it. `text` is the same as one document.
#[tokio::test]
async fn an_adapters_source_comes_without_the_guide_and_the_contract() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = crate::app_in(dir.path());
    let adapter: Value = serde_saphyr::from_str(block("adapter")).expect("the adapter is YAML");
    let secrets = input("settings_save secrets", &adapter, SITE);
    let saved = call(&app, "settings_save", secrets).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let saved = call(
        &app,
        "settings_save",
        input("settings_save", &adapter, SITE),
    )
    .await;
    assert_eq!(saved["errors"], json!([]), "{saved}");

    let source_line = |source: &str| -> String {
        let line = source.lines().map(str::trim).find(|line| line.len() > 20);
        line.expect("a line of source").to_owned()
    };
    let cases = [
        ("example", "Used by: example.", "None.\n"),
        ("example-form", "Used by: none.", "- feed\n"),
    ];
    for (id, used_by, fixture) in cases {
        let answer = call(
            &app,
            "adapter_contract",
            json!({"adapter": id, "text": true}),
        )
        .await;
        let keys: Vec<&String> = answer.as_object().expect("an object").keys().collect();
        assert_eq!(keys, ["text"], "{id}: only the text");
        let text = answer["text"].as_str().expect("text");
        let structured = call(&app, "adapter_contract", json!({"adapter": id})).await;
        let source = structured["adapter"]["item"].clone();
        // An agent copies it, edits it and saves it back.
        serde_json::from_value::<bowerbird_trackers::Adapter>(source.clone())
            .unwrap_or_else(|error| panic!("{id}: its item is an adapter: {error}"));
        let answered: Vec<&String> = (structured.as_object().expect("an object"))
            .keys()
            .collect();
        assert_eq!(answered, ["adapter"], "{id}: only the adapter");
        let line = source_line(source["source"].as_str().expect("source"));
        // Each part after the one before it.
        let title = format!("# The adapter {id}\n");
        assert!(text.starts_with(&title), "{id}: nothing before the adapter");
        let mut rest = &text[title.len()..];
        let parts = [
            used_by.to_owned(),
            line,
            "\n## Fixtures\n".to_owned(),
            fixture.to_owned(),
            "\n## Problems\n".to_owned(),
        ];
        for part in parts {
            let at = rest.find(&part);
            let at = at.unwrap_or_else(|| panic!("{id}: {part:?} follows in the text"));
            rest = &rest[at + part.len()..];
        }
    }

    // An agent reads the guide and the contract in one call. `text` counts the document, not
    // its JSON escaping.
    let contract = call(&app, "adapter_contract", json!({})).await;
    let answer = call(&app, "adapter_contract", json!({"text": true})).await;
    let text = answer["text"].as_str().expect("text");
    let rest = text.strip_prefix(PAGE).expect("the guide comes first");
    assert!(rest.starts_with("\n# The contract\n"), "then the contract");
    for (form, bytes) in [("JSON", contract.to_string().len()), ("text", text.len())] {
        assert!(bytes <= 56 * 1024, "{form}: {bytes} bytes");
    }
}

/// The page's site: step 3's Feed page for the key step 4 sets, 401 for any other. It keeps
/// the query of every call it answers.
async fn stand_in(body: String, key: String) -> (String, Arc<Mutex<Vec<String>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&asked);
    let torrents = move |headers: HeaderMap, uri: Uri| async move {
        if headers.get("x-api-key").and_then(|v| v.to_str().ok()) != Some(key.as_str()) {
            return (StatusCode::UNAUTHORIZED, String::new());
        }
        let query = uri.query().unwrap_or_default().to_owned();
        kept.lock().expect("not poisoned").push(query);
        (StatusCode::OK, body.clone())
    };
    let app = Router::new().route("/api/torrents", get(torrents));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a port");
    let url = format!("http://{}/", listener.local_addr().expect("its address"));
    tokio::spawn(async move { axum::serve(listener, app).await });
    (url, asked)
}

/// An agent with only a Token adds a Tracker for a site Bowerbird ships
/// no Adapter for, through MCP alone, and a Want is searched on it.
#[tokio::test]
async fn an_agent_adds_a_tracker_through_mcp_and_a_want_is_searched_on_it() {
    use crate::test_router::{
        AGENT, PUBLIC_URL_SETTING, router_of, session_of, token_of, tool, until,
    };

    let dir = tempfile::tempdir().expect("temp dir");
    crate::testing::write_settings(dir.path(), PUBLIC_URL_SETTING);
    // The relay's TMDB knows the film; its title search finds nothing.
    let (_relay, sources) = crate::relay_source::project_relay().await;
    let app = crate::app_with_sources(dir.path(), sources);
    let engine = app.engine.clone();
    let (router, _) = router_of(app);
    let session = session_of(&router, "ada@example.com").await;
    let token = token_of(&router, &session).await;
    let mcp = async |name: &str, arguments: Value| {
        tool(&router, &token, name, arguments).await.expect(name)
    };

    // The contract, then the Adapter tested on a recorded answer and live on the site.
    let contract = mcp("adapter_contract", json!({})).await;
    let functions = contract["functions"].to_string();
    for function in ["feed_request", "search_request", "parse"] {
        assert!(functions.contains(function), "{function}: {functions}");
    }
    let adapter: Value = serde_saphyr::from_str(block("adapter")).expect("the adapter is YAML");
    let recorded = input("adapter_check", &adapter, SITE);
    let tested = mcp("adapter_check", recorded.clone()).await;
    let shown = input("adapter_check answer", &adapter, SITE);
    assert!(holds(&tested, &shown), "{tested:#}");
    let secrets = input("settings_save secrets", &adapter, SITE);
    let saved = mcp("settings_save", secrets.clone()).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let body = recorded["responses"][0]["response"]["body"].as_str();
    let key = secrets["secrets"]["tracker.example.api_key"].as_str();
    let (url, asked) = stand_in(
        body.expect("a body").to_owned(),
        key.expect("the key").to_owned(),
    )
    .await;
    let live = mcp("tracker_test", input("tracker_test live", &adapter, &url)).await;
    assert_eq!(live["releases"].as_array().map(Vec::len), Some(2), "{live}");

    // Saved, and listed as added by the agent.
    let saved = mcp("settings_save", input("settings_save", &adapter, &url)).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let listed = mcp("adapter_list", json!({})).await;
    let added = (listed["adapters"].as_array().expect("adapters").iter())
        .find(|s| s["id"] == "example")
        .expect("the adapter is listed");
    assert_eq!(added["by"], json!({"name": AGENT, "removed": false}));
    let trackers = mcp("tracker_list", json!({})).await;
    let listed = trackers["trackers"].as_array().expect("trackers");
    assert!(listed.iter().any(|t| t["id"] == "example"), "{trackers}");

    // A Want for a film, placeable, and matched by its TMDB id.
    let films = dir.path().join("films");
    std::fs::create_dir_all(&films).expect("films folder");
    let library = json!({"media_paths": [{"id": "films", "path": films, "download_folder": crate::testing::DOWNLOADS, "films": true}]});
    let saved = mcp(
        "settings_save",
        json!({"config": [{"kind": "library", "id": "library", "item": library}]}),
    )
    .await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let want = mcp(
        "title_create",
        json!({"kind": "film", "name": "Made Up Film", "ids": {"tmdb_id": 9300001}}),
    )
    .await;
    let title_id = want["title"]["id"].clone();
    mcp("title_refresh", json!({"title_id": title_id})).await;
    let matched = mcp("title_read", json!({"title_id": title_id})).await;
    let imdb_id = matched["title"]["ids"]["imdb_id"].as_str();
    let searched_for = format!("imdb={}&page=1", imdb_id.expect("an IMDb id"));

    // Searched on the site, under the Job the search started. Asked before the worker
    // starts: its first round searches the new Part itself, and title_search then leaves
    // out a Part a running Job holds.
    let searched = mcp("title_search", json!({ "title_id": title_id })).await;
    let job_id = searched["jobs"][0]["id"].clone();
    assert!(job_id.is_string(), "{searched}");
    engine.start();
    until("the site is searched for the want", async || {
        let asked = asked.lock().expect("not poisoned");
        asked.contains(&searched_for).then_some(())
    })
    .await;
    let step = until("the job has read the site", async || {
        let job = mcp("job_get", json!({ "job_id": job_id })).await;
        let steps = job["steps"].as_array()?.clone();
        steps
            .into_iter()
            .find(|step| step["detail"]["name"] == "searched")
    })
    .await;
    assert_eq!(step["detail"]["tracker_ids"], json!(["example"]), "{step}");
    assert_eq!(step["detail"]["releases"], 2, "{step}");
}

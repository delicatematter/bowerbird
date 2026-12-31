//! A Prowlarr connection through the registry (BEHAVIORS.md 3.44), against a stand-in with
//! made-up answers in the form of Prowlarr's API and of Torznab.

use std::path::Path;
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::http::StatusCode;
use axum::response::IntoResponse as _;
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{CallContext, Caller, id::TokenId, id::UserId};
use bowerbird_http::testing::{Answer, Call, replay};
use bowerbird_secrets::{Plaintext, SecretName, Secrets};
use serde_json::{Value, json};

use crate::App;
use crate::testing::call;

const KEY: &str = "made-up-prowlarr-key-7731";

struct Prowlarr {
    key: String,
    indexers: Value,
    /// Instead of the list.
    broken: Option<StatusCode>,
    /// Each Torznab call: its path and `t`.
    asked: Vec<(String, String)>,
}

type Shared = Arc<Mutex<Prowlarr>>;

fn indexer(id: u32, name: &str) -> Value {
    json!({"id": id, "name": name, "enable": true, "protocol": "torrent", "supportsRss": true,
        "capabilities": {"categories": [{"id": 2000}, {"id": 5000}],
            "movieSearchParams": ["q", "imdbId"], "tvSearchParams": ["q", "season", "ep"]}})
}

/// `AT` is its own address, as Prowlarr builds each download link.
const FEED: &str = r#"<?xml version="1.0"?><rss version="2.0"><channel><item>
<title>Harbor.Film.2000.1080p.WEB-DL.H.264-MADEUP</title><guid>made-up-1</guid>
<pubDate>Wed, 23 Dec 2026 10:00:00 +0000</pubDate><size>4000000000</size>
<enclosure url="http://AT/2/download?apikey=made-up-prowlarr-key-7731&amp;link=abc"
 length="4000000000" type="application/x-bittorrent"/>
</item></channel></rss>"#;

async fn stand_in(dir: &Path) -> (String, Shared) {
    let shared = Arc::new(Mutex::new(Prowlarr {
        key: KEY.to_owned(),
        indexers: json!([indexer(1, "Harbor"), indexer(2, "Lantern")]),
        broken: None,
        asked: Vec::new(),
    }));
    let state = Arc::clone(&shared);
    let empty = dir.join("no-recordings");
    std::fs::create_dir_all(&empty).unwrap();
    let url = replay(empty, move |call: &Call| {
        let mut state = state.lock().unwrap();
        let key = call.headers.get("x-api-key").and_then(|k| k.to_str().ok());
        if key != Some(state.key.as_str()) {
            return Answer::Made(StatusCode::UNAUTHORIZED.into_response());
        }
        Answer::Made(match call.path.as_str() {
            "/api/v1/system/status" => Json(json!({"appName": "Prowlarr"})).into_response(),
            "/api/v1/indexer" => match state.broken {
                Some(status) => {
                    (status, [("location", "/elsewhere")], "{\"half\": ").into_response()
                }
                None => Json(state.indexers.clone()).into_response(),
            },
            path => {
                let t = call.query.get("t").cloned().unwrap_or_default();
                state.asked.push((path.to_owned(), t));
                let at = call.headers["host"].to_str().unwrap();
                FEED.replace("AT", at).into_response()
            }
        })
    });
    (url.await.unwrap(), shared)
}

async fn save(app: &App, input: Value) {
    let saved = call(app, "settings_save", input).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
}

fn connection(url: &str, key: &str) -> Value {
    json!({
        "values": {"prowlarr.url": url, "prowlarr.api_key": "prowlarr.api_key"},
        "secrets": {"prowlarr.api_key": key},
    })
}

/// The newest run of `prowlarr_sync` once it ended: a save started it, so it is listed.
async fn synced(app: &App) -> Value {
    let listed = call(app, "schedule_list", json!({})).await;
    let schedules = listed["schedules"].as_array().unwrap();
    let ours = schedules.iter().find(|s| s["name"] == "prowlarr_sync");
    crate::ended(app, &ours.unwrap()["runs"][0]).await
}

async fn sync(app: &App) -> Value {
    let input = json!({"schedule_id": "prowlarr_sync"});
    let started = call(app, "schedule_run", input).await;
    crate::ended(app, &started).await
}

async fn trackers(app: &App) -> Vec<String> {
    let listed = call(app, "tracker_list", json!({})).await;
    let trackers = listed["trackers"].as_array().unwrap();
    trackers
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect()
}

/// A Test of the saved Tracker that passes clears what its poll recorded, and closes the Warning,
/// before the next poll. One that fails records nothing, and one of an unsaved Tracker or a look
/// proves nothing.
#[tokio::test]
async fn a_passed_test_of_a_saved_tracker_clears_its_polls_failure() {
    let dir = tempfile::tempdir().unwrap();
    let (url, prowlarr) = stand_in(dir.path()).await;
    let app = crate::app_offline(dir.path());
    save(&app, connection(&url, KEY)).await;
    synced(&app).await;
    let held = async || {
        let feeds = call(&app, "feed_list", json!({})).await;
        let feeds = feeds["feeds"].as_array().unwrap().clone();
        let ours = feeds.into_iter().find(|f| f["indexer_id"] == "lantern");
        let warnings = call(&app, "warning_list", json!({})).await;
        let about = |w: &&Value| w["indexer_id"] == "lantern";
        let open = warnings["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(about)
            .count();
        let ours = ours.unwrap_or_default();
        (ours["failing"].clone(), ours["error"].clone(), open)
    };
    let test = async |input: Value| {
        let mut input = input;
        input["indexer_id"] = json!("lantern");
        let caller = Caller::User(UserId::generate());
        (app.registry
            .call(CallContext { caller }, "indexer_test", input)
            .await)
            .map_err(|e| e.message)
    };

    prowlarr.lock().unwrap().key = "made-up-second-key".to_owned();
    let refused = test(json!({"feed": true})).await;
    assert_eq!(refused.unwrap_err(), UNAUTHORIZED);
    assert_eq!(
        held().await,
        (Value::Null, Value::Null, 0),
        "a failed test is no failed poll"
    );

    let polled = call(&app, "schedule_run", json!({"schedule_id": "new_releases"})).await;
    crate::ended(&app, &polled).await;
    let failing = (json!(UNAUTHORIZED), json!(UNAUTHORIZED), 1);
    assert_eq!(held().await, failing);
    test(json!({"feed": true})).await.unwrap_err();
    assert_eq!(held().await, failing);

    prowlarr.lock().unwrap().key = KEY.to_owned();
    let listed = call(&app, "config_list", json!({"kind": "tracker"})).await;
    let items = listed["kinds"][0]["items"].as_array().unwrap();
    let saved = &items.iter().find(|i| i["id"] == "lantern").unwrap()["item"];
    test(json!({"feed": true, "tracker": saved})).await.unwrap();
    test(json!({"look": ""})).await.unwrap();
    assert_eq!(held().await, failing);
    test(json!({"feed": true})).await.unwrap();
    assert_eq!(held().await, (Value::Null, Value::Null, 0));
}

/// A Test of typed values uses the typed key and keeps nothing: the saved Tracker still has its own.
#[tokio::test]
async fn a_test_of_a_trackers_typed_values_stores_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (url, prowlarr) = stand_in(dir.path()).await;
    let app = crate::app_offline(dir.path());
    save(&app, connection(&url, KEY)).await;
    synced(&app).await;
    let test = async |input: Value| {
        let caller = Caller::User(UserId::generate());
        (app.registry
            .call(CallContext { caller }, "indexer_test", input)
            .await)
            .map_err(|e| e.message)
    };
    let saved_one = json!({"indexer_id": "lantern", "feed": true});
    let typed_key = "made-up-second-key";
    prowlarr.lock().unwrap().key = typed_key.to_owned();
    test(saved_one.clone()).await.unwrap_err();
    let state = async || {
        (
            call(&app, "config_list", json!({"kind": "tracker"})).await,
            call(&app, "secret_list", json!({})).await,
        )
    };
    let before = state().await;
    let items = before.0["kinds"][0]["items"].as_array().unwrap().clone();
    let mut typed = items.into_iter().find(|i| i["id"] == "lantern").unwrap()["item"].clone();
    typed["name"] = json!("Typed name");
    let input = json!({"indexer_id": "lantern", "feed": true, "tracker": typed,
        "secrets": {"tracker.lantern.api_key": typed_key}});
    let answer = test(input).await.unwrap();
    assert_eq!(answer["releases"].as_array().unwrap().len(), 1, "{answer}");
    assert_eq!(state().await, before);
    assert_eq!(test(saved_one).await.unwrap_err(), UNAUTHORIZED);
}

/// A Test of a typed connection stores nothing, and the stored key goes to no typed address.
#[tokio::test]
async fn a_test_of_a_typed_prowlarr_stores_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (url, _prowlarr) = stand_in(dir.path()).await;
    let app = crate::app_offline(dir.path());
    let test = async |input: Value| {
        let caller = Caller::User(UserId::generate());
        (app.registry
            .call(CallContext { caller }, "prowlarr_test", input)
            .await)
            .map_err(|e| e.message)
    };
    let typed = |key: &str| json!({"url": format!("{url}/"), "api_key": key});
    assert_eq!(test(typed(KEY)).await.unwrap()["prowlarr"], "ready");
    assert_eq!(test(typed("other")).await.unwrap()["prowlarr"], "refused");
    assert_eq!(test(json!({})).await.unwrap()["prowlarr"], Value::Null);
    let secrets = call(&app, "secret_list", json!({})).await.to_string();
    assert!(!secrets.contains("prowlarr"), "{secrets}");
    assert_eq!(trackers(&app).await, Vec::<String>::new());

    save(&app, connection(&url, KEY)).await;
    let half = test(json!({"url": url})).await;
    assert_eq!(half.unwrap_err(), "give `url` and `api_key` together");
}

/// A start without the address, which the environment set before, is no removal: the Trackers stay.
#[tokio::test]
async fn half_a_connection_removes_no_tracker() {
    let dir = tempfile::tempdir().unwrap();
    let (url, _prowlarr) = stand_in(dir.path()).await;
    let app = crate::app_offline(dir.path());
    save(&app, connection(&url, KEY)).await;
    synced(&app).await;
    drop(app);
    let file = dir.path().join("state/settings.yaml");
    std::fs::write(file, "prowlarr: {api_key: prowlarr.api_key}\n").unwrap();
    let app = crate::app_offline(dir.path());
    let run = sync(&app).await;
    assert_eq!(run["failed"], true, "{run}");
    assert_eq!(trackers(&app).await, ["Harbor", "Lantern"]);
}

/// From the connection to its removal; each step reads the state the last one left.
#[tokio::test]
async fn trackers_follow_the_prowlarr_connected() {
    let dir = tempfile::tempdir().unwrap();
    let (url, prowlarr) = stand_in(dir.path()).await;
    let app = crate::app_offline(dir.path());
    let test = || call(&app, "prowlarr_test", json!({}));
    assert_eq!(test().await["prowlarr"], Value::Null, "none stored");

    save(&app, connection(&url, KEY)).await;
    let run = synced(&app).await;
    assert_eq!(run["cause"], "prowlarr_saved", "{run}");
    assert_eq!(run["outcome"], "2 trackers, 2 added", "{run}");
    assert_eq!(trackers(&app).await, ["Harbor", "Lantern"]);
    assert_eq!(test().await["prowlarr"], "ready");

    // Its newest Releases and a search go to that indexer alone, and no answer has the key.
    let input = json!({"indexer_id": "lantern", "feed": true});
    let feed = call(&app, "indexer_test", input).await;
    let film = json!({"kind": "film", "name": "Harbor Film", "ids": {"imdb_id": "tt0000009"}});
    let input = json!({"indexer_id": "lantern", "query": film});
    let search = call(&app, "indexer_test", input).await;
    for answer in [&feed, &search] {
        assert_eq!(answer["releases"].as_array().unwrap().len(), 1, "{answer}");
        assert!(!answer.to_string().contains(KEY), "{answer}");
    }
    let asked = std::mem::take(&mut prowlarr.lock().unwrap().asked);
    let to = |t: &str| ("/2/api".to_owned(), t.to_owned());
    assert_eq!(asked, [to("search"), to("caps"), to("movie")]);

    // A Prowlarr in trouble says nothing about its indexers.
    for (broken, said) in [
        (StatusCode::NOT_FOUND, "404"),
        (StatusCode::OK, "cannot read"),
        // Followed, the key would go along.
        (StatusCode::TEMPORARY_REDIRECT, "307"),
    ] {
        prowlarr.lock().unwrap().broken = Some(broken);
        let run = sync(&app).await;
        assert_eq!(run["failed"], true, "{run}");
        assert!(run["outcome"].as_str().unwrap().contains(said), "{run}");
        assert_eq!(test().await["prowlarr"], "down", "{said}");
        assert_eq!(trackers(&app).await, ["Harbor", "Lantern"]);
    }
    prowlarr.lock().unwrap().broken = None;

    // A new key there is refused here until it is given, and then reaches each Tracker.
    prowlarr.lock().unwrap().key = "made-up-second-key".to_owned();
    assert_eq!(sync(&app).await["failed"], true);
    assert_eq!(test().await["prowlarr"], "refused");
    assert_eq!(trackers(&app).await, ["Harbor", "Lantern"]);
    let secrets = json!({"secrets": {"prowlarr.api_key": "made-up-second-key"}});
    save(&app, secrets).await;
    assert_eq!(synced(&app).await["outcome"], "2 trackers");
    let input = json!({"indexer_id": "harbor", "feed": true});
    call(&app, "indexer_test", input).await;

    // A site that goes and comes back is no added Tracker (BEHAVIORS.md 3.2): its feed stays read.
    let read = "INSERT OR REPLACE INTO feed (indexer_id, body) VALUES ('harbor', '{}')";
    let stored = app.store.call(move |c| Ok(c.execute(read, [])?));
    assert_eq!(stored.await.unwrap(), 1);
    let mut news = indexer(4, "News");
    news["protocol"] = json!("usenet");
    prowlarr.lock().unwrap().indexers = json!([indexer(2, "Lantern"), indexer(3, "Quay"), news]);
    // Setup names each site before it comes in, and why one does not.
    let other = |name: &str, why: Value| json!({"name": name, "url": null, "left_out": why});
    let others = json!([other("Quay", Value::Null), other("News", json!("usenet"))]);
    assert_eq!(test().await["others"], others);
    let run = sync(&app).await;
    assert_eq!(run["outcome"], "2 trackers, 1 added, 1 removed", "{run}");
    assert_eq!(trackers(&app).await, ["Lantern", "Quay"]);
    let left_out = async || call(&app, "tracker_list", json!({})).await["left_out"].clone();
    let news = json!([{"name": "News", "left_out": "usenet"}]);
    assert_eq!(left_out().await, news);
    prowlarr.lock().unwrap().broken = Some(StatusCode::NOT_FOUND);
    assert_eq!(sync(&app).await["failed"], true);
    assert_eq!(left_out().await, news, "no list says nothing");
    prowlarr.lock().unwrap().broken = None;
    let kept = "SELECT count(*) FROM feed WHERE indexer_id = 'harbor'";
    let kept = (app.store).call(move |c| Ok(c.query_row(kept, [], |r| r.get::<_, u32>(0))?));
    assert_eq!(kept.await.unwrap(), 1);
    let secrets = || async {
        let listed = call(&app, "secret_list", json!({})).await;
        let listed = listed["secrets"].as_array().cloned().unwrap();
        listed
            .iter()
            .map(|s| s["name"].as_str().unwrap().to_owned())
            // Without Bowerbird's own.
            .filter(|name| !name.starts_with("auth.") && name != "webhook.signing_key")
            .collect::<Vec<_>>()
    };
    let named = [
        "prowlarr.api_key",
        "tracker.lantern.api_key",
        "tracker.quay.api_key",
    ];
    assert_eq!(secrets().await, named);

    save(
        &app,
        json!({"values": {"prowlarr.url": null, "prowlarr.api_key": null}}),
    )
    .await;
    assert_eq!(synced(&app).await["outcome"], "0 trackers, 2 removed");
    assert_eq!(left_out().await, json!([]));
    assert_eq!(trackers(&app).await, Vec::<String>::new());
    assert_eq!(secrets().await, Vec::<String>::new());
}

/// Off Prowlarr site by site: the Tracker is offered its own Adapter, keeps its id and what the
/// person set, takes the key Prowlarr has, and stays when Prowlarr goes.
#[tokio::test]
async fn a_tracker_imported_from_prowlarr_reads_its_site_without_it() {
    let dir = tempfile::tempdir().unwrap();
    let (url, prowlarr) = stand_in(dir.path()).await;
    let app = crate::app_offline(dir.path());
    let mut harbor = indexer(1, "Harbor");
    harbor["implementation"] = json!("Cardigann");
    harbor["indexerUrls"] = json!(["https://harbor.example/"]);
    harbor["fields"] = json!([{"name": "apikey", "value": "made-up-site-key"}]);
    harbor["capabilities"]["categories"] = json!([{"id": 2000}, {"id": 5000},
        {"id": 100_001, "name": "Movie"}, {"id": 100_002, "name": "TV Show"}, {"id": 100_006, "name": "Anime"}]);
    prowlarr.lock().unwrap().indexers = json!([harbor, indexer(2, "Lantern")]);
    let direct = json!({"adapter": "unit3d", "url": "https://harbor.example/",
        "variables": {"film_categories": "1", "show_categories": "2,6"}, "keys": ["api_key"]});

    let typed = json!({"url": url, "api_key": KEY});
    let tested = call(&app, "prowlarr_test", typed).await;
    let named = json!([{"prowlarr": 1, "name": "Harbor", "search_for": [], "direct": direct}]);
    assert_eq!(tested["direct"], named);
    assert!(!tested.to_string().contains("made-up-site-key"));

    save(&app, connection(&url, KEY)).await;
    synced(&app).await;
    let listed = call(&app, "tracker_list", json!({})).await;
    let offered = |id: &str| {
        let trackers = listed["trackers"].as_array().unwrap();
        trackers.iter().find(|t| t["id"] == id).unwrap()["direct"].clone()
    };
    assert_eq!(offered("harbor"), direct);
    assert_eq!(offered("lantern"), Value::Null);

    let items = call(&app, "config_list", json!({"kind": "tracker"})).await;
    let items = items["kinds"][0]["items"].as_array().unwrap();
    let was = items.iter().find(|i| i["id"] == "harbor").unwrap()["item"].clone();
    let mut item = was.clone();
    item.as_object_mut().unwrap().remove("prowlarr");
    for key in ["adapter", "url", "variables"] {
        item[key] = direct[key].clone();
    }
    item["film_points"] = json!(7);
    item["rss_key"] = json!("tracker.harbor.rss_key");
    let import = |key: Value| {
        json!({
            "config": [{"kind": "tracker", "id": "harbor", "item": item, "was": was}],
            "secrets": {"tracker.harbor.api_key": key, "tracker.harbor.rss_key": "made-up-rss-key"},
        })
    };
    let user = UserId::generate();
    let person = Caller::User(user.clone());
    let agent = Caller::Token {
        user,
        token: TokenId::generate(),
        scopes: bowerbird_core::TokenScope::ALL.iter().copied().collect(),
    };
    for (case, caller, key, said) in [
        ("a token", &agent, json!({"prowlarr": 1}), "only a person"),
        (
            "the stored key elsewhere",
            &person,
            json!({"prowlarr": 1, "url": url}),
            "together",
        ),
        (
            "another Prowlarr",
            &person,
            json!({"prowlarr": 1, "url": url, "api_key": "other"}),
            "Prowlarr: Unauthorized",
        ),
    ] {
        let context = CallContext {
            caller: caller.clone(),
        };
        let refused = app
            .registry
            .call(context, "settings_save", import(key))
            .await;
        let message = refused.unwrap_err().message;
        assert!(message.contains(said), "{case}: {message}");
    }
    // Without its name, the reason would read as the site's.
    prowlarr.lock().unwrap().broken = Some(StatusCode::BAD_GATEWAY);
    let context = CallContext {
        caller: person.clone(),
    };
    let down = import(json!({"prowlarr": 1}));
    let refused = app.registry.call(context, "settings_save", down).await;
    let message = refused.unwrap_err().message;
    assert!(message.starts_with("Prowlarr: "), "{message}");
    prowlarr.lock().unwrap().broken = None;
    let without = call(&app, "settings_save", import(json!({"prowlarr": 2}))).await;
    let errors = without["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 1, "{without}");
    assert_eq!(
        (&errors[0]["id"], &errors[0]["field"]),
        (&json!("harbor"), &json!("api_key"))
    );
    let saved = call(&app, "settings_save", import(json!({"prowlarr": 1}))).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    assert!(!saved.to_string().contains("made-up-site-key"), "{saved}");
    let name = SecretName::try_new("tracker.harbor.api_key").unwrap();
    let folders = crate::Folders::under(dir.path());
    let secrets = Secrets::open(&folders.key, &folders.secrets).unwrap();
    let sealed = secrets.peek(&name).unwrap();
    assert!(sealed == Plaintext::new("made-up-site-key".to_owned()));
    assert_eq!(sync(&app).await["outcome"], "1 tracker");
    let held = async || {
        let items = call(&app, "config_list", json!({"kind": "tracker"})).await;
        let items = items["kinds"][0]["items"].as_array().unwrap().clone();
        items
            .into_iter()
            .map(|i| (i["id"].clone(), i["item"].clone()))
            .collect::<Vec<_>>()
    };
    let after = held().await;
    assert_eq!(after.len(), 2, "{after:?}");
    assert!(
        after.contains(&(json!("harbor"), item.clone())),
        "{after:?}"
    );

    let gone = json!({"values": {"prowlarr.url": null, "prowlarr.api_key": null}});
    save(&app, gone).await;
    synced(&app).await;
    assert_eq!(held().await, [(json!("harbor"), item)]);
}

/// A site of a Prowlarr whose sites share hosts: how it is read there, its address, and its name.
const SHARED: [(&str, &str, &str); 8] = [
    ("Cardigann", "https://harbor.example/", "Harbor"),
    ("Cardigann", "https://cedar.harbor.example/", "Cedar"),
    ("Cardigann", "https://lantern.example/", "Lantern"),
    (
        "TorrentRssIndexer",
        "https://harbor.example/rss?films",
        "Films feed",
    ),
    (
        "TorrentRssIndexer",
        "https://harbor.example/rss?shows",
        "Shows feed",
    ),
    ("Torznab", "http://quay.example:9117/skiff", "Skiff"),
    ("Torznab", "http://quay.example:9117/heron", "Heron"),
    ("Cardigann", "https://nexusphp.example/", "Buoy"),
];

fn shared() -> Value {
    let of = |((implementation, url, name), number): (&(&str, &str, &str), u32)| {
        let mut one = indexer(number, name);
        one["implementation"] = json!(implementation);
        one["fields"] = json!([{"name": "baseUrl", "value": url}]);
        one
    };
    SHARED.iter().zip(1..).map(of).collect()
}

/// A Tracker `id` on `adapter`, with its Secrets, as the page saves it.
fn own(id: &str, adapter: &str, name: &str, url: &str) -> (String, Value, Value) {
    let (mut item, mut secrets) = (
        json!({"adapter": adapter, "name": name, "url": url}),
        json!({}),
    );
    let keys: &[&str] = match adapter {
        "unit3d" => &["api_key", "rss_key"],
        "nexusphp" => &["api_key", "passkey"],
        "rss" => &["feed", "key"],
        _ => &["api_key"],
    };
    for key in keys {
        let secret = format!("tracker.{id}.{key}");
        item[key] = json!(secret);
        secrets[secret] = json!("made-up");
    }
    (id.to_owned(), item, secrets)
}

/// What setup lists is what the next reading adds, and one move ends with the same Trackers in
/// setup and in Settings, through each later step.
#[tokio::test]
async fn what_is_listed_from_prowlarr_is_what_comes_in() {
    const BESIDE: &str = "a site at another address of it";
    type Tracker = (String, Value, Value);
    let feed = |id: &str, name: &str, of: Option<&str>, address: &str| -> Tracker {
        let mut own = own(id, "rss", name, "https://harbor.example/");
        if let Some(of) = of {
            own.1["prowlarr_feed"] = json!(of);
        }
        own.2[format!("tracker.{id}.feed")] = json!(address);
        own
    };
    let harbor = || own("harbor", "unit3d", "Harbor", "https://harbor.example/");
    let skiff = |url: &str| own("skiff", "torznab", "Skiff", url);
    // `moved`: the Trackers are moves, which Settings can do too, and not from Radarr or Sonarr.
    let rows: Vec<(&str, bool, Vec<Tracker>, &[&str])> = vec![
        ("nothing", true, vec![], &[]),
        (
            "a site with feeds and a site under it",
            true,
            vec![harbor()],
            &["Harbor"],
        ),
        (
            "the site under it",
            true,
            vec![own(
                "cedar",
                "unit3d",
                "Cedar",
                "https://cedar.harbor.example/",
            )],
            &["Cedar"],
        ),
        (
            "both",
            true,
            vec![
                harbor(),
                own("cedar", "unit3d", "Cedar", "https://cedar.harbor.example/"),
            ],
            &["Cedar", "Harbor"],
        ),
        (
            BESIDE,
            true,
            vec![own(
                "harbor",
                "unit3d",
                "Mine",
                "https://api.harbor.example/",
            )],
            &["Harbor"],
        ),
        (
            "a feed, renamed and at another address",
            true,
            vec![feed("films-feed", "Mine", Some("Films feed"), "new?films")],
            &["Films feed"],
        ),
        (
            "a feed named as the other",
            true,
            vec![feed(
                "films-feed",
                "Shows feed",
                Some("Films feed"),
                "new?films",
            )],
            &["Films feed"],
        ),
        (
            "a site and its feed",
            true,
            vec![
                harbor(),
                feed("shows-feed", "Shows feed", Some("Shows feed"), "rss?shows"),
            ],
            &["Harbor", "Shows feed"],
        ),
        (
            "one Torznab site of a server",
            true,
            vec![skiff("http://quay.example:9117/skiff/")],
            &["Skiff"],
        ),
        (
            "a Torznab site at another server",
            true,
            vec![skiff("http://quay.example:9118/skiff/")],
            &[],
        ),
        (
            "Radarr's, at the site under it alone",
            false,
            vec![own(
                "mine",
                "unit3d",
                "Mine",
                "https://cedar.harbor.example/",
            )],
            &["Cedar"],
        ),
        (
            "Sonarr's feed, at its address",
            false,
            vec![feed("mine", "Mine", None, "rss?films")],
            &["Films feed"],
        ),
        (
            "Sonarr's feed, at another",
            false,
            vec![feed("mine", "Mine", None, "rss?new")],
            &[],
        ),
        (
            "Radarr's Torznab site",
            false,
            vec![own(
                "mine",
                "torznab",
                "Mine",
                "http://quay.example:9117/heron",
            )],
            &["Heron"],
        ),
    ];
    let dir = tempfile::tempdir().unwrap();
    let (url, prowlarr) = stand_in(dir.path()).await;
    prowlarr.lock().unwrap().indexers = shared();
    let input = |own: &[Tracker], was: &dyn Fn(&str) -> Value| {
        let config = own.iter().map(
            |(id, item, _)| json!({"kind": "tracker", "id": id, "item": item, "was": was(id)}),
        );
        let secrets = own
            .iter()
            .flat_map(|(.., secrets)| secrets.as_object().unwrap());
        let secrets: serde_json::Map<_, _> = secrets.map(|(k, v)| (k.clone(), v.clone())).collect();
        json!({"config": config.collect::<Vec<_>>(), "secrets": secrets})
    };
    let items = async |app: &App| {
        let listed = call(app, "config_list", json!({"kind": "tracker"})).await;
        listed["kinds"][0]["items"].as_array().unwrap().clone()
    };
    // By name, those through Prowlarr.
    let through = async |app: &App| {
        let through = |one: &Value| {
            let item = &one["item"];
            (item["prowlarr"].is_u64()).then(|| item["name"].as_str().unwrap().to_owned())
        };
        let mut names: Vec<_> = items(app).await.iter().filter_map(through).collect();
        names.sort();
        names
    };
    let gone = || json!({"values": {"prowlarr.url": null, "prowlarr.api_key": null}});
    for (case, moved, own, read) in rows {
        let folder = tempfile::tempdir().unwrap();
        let app = crate::app_offline(folder.path());
        let mut expected: Vec<&str> = (SHARED.iter().map(|(.., name)| *name))
            .filter(|name| !read.contains(name))
            .collect();
        expected.sort_unstable();
        let all: Vec<&str> = {
            let mut all: Vec<&str> = SHARED.iter().map(|(.., name)| *name).collect();
            all.sort_unstable();
            all
        };
        let lines = |left_out: Vec<Value>| -> Vec<Value> {
            let line = |s: &Value| json!([s["name"], s["left_out"], s["tracker"]]);
            left_out.iter().map(line).collect()
        };
        let said = if case == BESIDE {
            vec![json!(["Harbor", "tracker", "Mine"])]
        } else {
            Vec::new()
        };
        // `unsaved` as the page gives them.
        let listed = async |unsaved: bool| {
            let mut test = json!({"url": url, "api_key": KEY});
            if unsaved {
                test["trackers"] = own.iter().map(|(_, item, _)| item.clone()).collect();
                test["secrets"] = input(&own, &|_| Value::Null)["secrets"].clone();
            }
            let answer = call(&app, "prowlarr_test", test).await;
            let of = |key: &str| answer[key].as_array().unwrap().clone();
            let (left_out, others): (Vec<_>, _) =
                (of("others").into_iter()).partition(|s| !s["left_out"].is_null());
            assert_eq!(lines(left_out), said, "{case}: left out");
            let sites = of("direct").into_iter().chain(others);
            let mut names: Vec<_> = sites
                .map(|s| s["name"].as_str().unwrap().to_owned())
                .collect();
            names.sort();
            names
        };
        assert_eq!(listed(true).await, expected, "{case}: listed before Next");
        let mut next = input(&own, &|_| Value::Null);
        next["values"] = connection(&url, KEY)["values"].clone();
        next["secrets"]["prowlarr.api_key"] = json!(KEY);
        save(&app, next).await;
        synced(&app).await;
        assert_eq!(through(&app).await, expected, "{case}: after Next");
        let left_out = call(&app, "tracker_list", json!({})).await["left_out"].clone();
        let left_out = lines(left_out.as_array().unwrap().clone());
        assert_eq!(left_out, said, "{case}: left out after Next");
        assert_eq!(
            listed(false).await,
            Vec::<String>::new(),
            "{case}: nothing more comes"
        );
        let count = own.len() + expected.len();
        sync(&app).await;
        assert_eq!(through(&app).await, expected, "{case}: read again");
        assert_eq!(items(&app).await.len(), count, "{case}: read again");

        save(&app, gone()).await;
        synced(&app).await;
        assert_eq!(items(&app).await.len(), own.len(), "{case}: disconnected");
        assert_eq!(listed(false).await, expected, "{case}: listed once saved");
        save(&app, connection(&url, KEY)).await;
        synced(&app).await;
        assert_eq!(through(&app).await, expected, "{case}: connected again");

        for one in items(&app).await {
            if one["item"]["prowlarr"].is_null() {
                let (id, was) = (&one["id"], &one["item"]);
                let remove =
                    json!({"config": [{"kind": "tracker", "id": id, "item": null, "was": was}]});
                save(&app, remove).await;
            }
        }
        sync(&app).await;
        assert_eq!(through(&app).await, all, "{case}: the trackers deleted");
        if !moved {
            continue;
        }

        // Settings now, with every site here through Prowlarr, each under its own id again.
        save(&app, gone()).await;
        synced(&app).await;
        save(&app, connection(&url, KEY)).await;
        synced(&app).await;
        let before = items(&app).await;
        let was = |id: &str| before.iter().find(|one| one["id"] == id).unwrap()["item"].clone();
        save(&app, input(&own, &was)).await;
        for step in ["moved in Settings", "that read again"] {
            sync(&app).await;
            assert_eq!(through(&app).await, expected, "{case}: {step}");
            assert_eq!(items(&app).await.len(), count, "{case}: {step}");
        }
    }
}

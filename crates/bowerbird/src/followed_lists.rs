//! Lists through the registry (BEHAVIORS.md, "Lists"), against a stand-in with made-up answers in
//! the form of Plex's watchlist, of Trakt's API, of a public MDBList list, and of the lists
//! Radarr and Sonarr keep.

use std::path::Path;
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::http::StatusCode;
use axum::response::IntoResponse as _;
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{CallContext, Caller, id::UserId};
use bowerbird_http::testing::{Answer, Call, replay};
use serde_json::{Value, json};

use crate::App;
use crate::testing::call;

const TOKEN: &str = "made-up-plex-token-5519";
/// Another token of the same account.
const TOKEN_TWO: &str = "made-up-plex-token-5520";
/// A token of another account.
const TOKEN_OTHER: &str = "made-up-plex-token-7731";
const CLIENT_ID: &str = "made-up-trakt-client-3307";
const ARR_KEY: &str = "made-up-arr-key-8842";

struct Sites {
    /// What `/mine/json` answers.
    address: Value,
    radarr: Value,
    sonarr: Value,
    /// Each call: its path and the page or start it asks for.
    asked: Vec<String>,
}

type Shared = Arc<Mutex<Sites>>;

/// An entry of a public MDBList list.
fn listed(kind: &str, n: u64, name: &str) -> Value {
    json!({"id": 900_000 + n, "rank": n, "adult": 0, "title": name, "mediatype": kind,
        "imdb_id": format!("tt9{n:06}"), "tvdbid": (kind == "show").then_some(800_000 + n),
        "release_year": 2000})
}

/// The watchlist: 101 films over two pages, the second page's one with no ids of its own.
fn plex(call: &Call) -> axum::response::Response {
    let token = call
        .headers
        .get("x-plex-token")
        .and_then(|t| t.to_str().ok());
    if ![Some(TOKEN), Some(TOKEN_TWO), Some(TOKEN_OTHER)].contains(&token) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let film = |n: u64, ids: Value| {
        json!({"ratingKey": format!("key-{n}"), "type": "movie", "title": format!("Harbor {n}"),
            "year": 2001, "Guid": ids})
    };
    let ids = |n: u64| json!([{"id": format!("tmdb://{}", 910_000 + n)}, {"id": "imdb://tt0"}]);
    let other = token == Some(TOKEN_OTHER);
    match call.path.as_str() {
        "/plex/library/sections/watchlist/all" if other => {
            let entries = [film(0, ids(0))];
            Json(json!({"MediaContainer": {"totalSize": 1, "Metadata": entries}})).into_response()
        }
        "/plex/library/sections/watchlist/all" => {
            let start = call.query.get("X-Plex-Container-Start").unwrap();
            let entries: Vec<Value> = match start.as_str() {
                "0" => (0..100).map(|n| film(n, ids(n))).collect(),
                "100" => vec![film(100, json!([]))],
                _ => Vec::new(),
            };
            Json(json!({"MediaContainer": {"totalSize": 101, "Metadata": entries}})).into_response()
        }
        "/plex/library/metadata/key-100" => {
            Json(json!({"MediaContainer": {"Metadata": [film(100, ids(100))]}})).into_response()
        }
        "/account/api/v2/user" => {
            let uuid = if other {
                "another-account"
            } else {
                "made-up-account"
            };
            Json(json!({"id": 1, "uuid": uuid})).into_response()
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// One list over two pages, and one of a user who has none.
fn trakt(call: &Call) -> axum::response::Response {
    let header = |name: &str| call.headers.get(name).and_then(|v| v.to_str().ok());
    if header("trakt-api-key") != Some(CLIENT_ID) || header("trakt-api-version") != Some("2") {
        return StatusCode::FORBIDDEN.into_response();
    }
    let film = json!({"rank": 1, "type": "movie", "movie":
        {"title": "Quay", "year": 1999, "ids": {"trakt": 1, "slug": "quay", "imdb": "tt9200001", "tmdb": 920_001}}});
    let show = json!({"rank": 2, "type": "show", "show":
        {"title": "Pier", "year": 2010, "ids": {"trakt": 2, "slug": "pier", "imdb": null, "tmdb": null, "tvdb": 820_002}}});
    match call.path.as_str() {
        "/trakt/users/harbor/lists/sunday-films/items/movie,show" => {
            let page = call.query["page"].as_str();
            let entries = if page == "1" {
                json!([film])
            } else {
                json!([show])
            };
            let headers = [
                ("x-pagination-page-count", "2"),
                ("x-pagination-item-count", "2"),
            ];
            (headers, Json(entries)).into_response()
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

fn arr(call: &Call, lists: &Value, source: &str) -> axum::response::Response {
    if call.headers.get("x-api-key").and_then(|k| k.to_str().ok()) != Some(ARR_KEY) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let endpoint = call.path.rsplit('/').next().unwrap_or_default();
    Json(match (source, endpoint) {
        (_, "importlist") => lists.clone(),
        ("radarr", "exclusions") => {
            json!([{"id": 1, "tmdbId": 900_003, "movieTitle": "Kept Out", "movieYear": 2000}])
        }
        ("sonarr", "importlistexclusion") => {
            json!([{"id": 1, "tvdbId": 800_004, "title": "Kept Out Too"}])
        }
        (_, "tag") => json!([{"id": 7, "label": source}]),
        (_, "qualityprofile") => {
            json!([{"id": 4, "name": "HD-1080p"}, {"id": 5, "name": "Ultra-HD"}])
        }
        (_, "naming") => json!({}),
        _ => json!([]),
    })
    .into_response()
}

async fn stand_in(dir: &Path) -> (String, Shared) {
    let shared = Arc::new(Mutex::new(Sites {
        address: json!([
            listed("movie", 1, "Harbor Film"),
            listed("show", 2, "Lantern Show"),
            {"title": "No Ids", "mediatype": "movie"},
        ]),
        radarr: json!([]),
        sonarr: json!([]),
        asked: Vec::new(),
    }));
    let state = Arc::clone(&shared);
    let empty = dir.join("no-recordings");
    std::fs::create_dir_all(&empty).unwrap();
    let url = replay(empty, move |call: &Call| {
        let mut state = state.lock().unwrap();
        state.asked.push(call.path.clone());
        let site = call.path.split('/').nth(1).unwrap_or_default();
        Answer::Made(match site {
            "plex" | "account" => plex(call),
            "trakt" => trakt(call),
            "radarr" => arr(call, &state.radarr, "radarr"),
            "sonarr" => arr(call, &state.sonarr, "sonarr"),
            "mine" => Json(state.address.clone()).into_response(),
            "page" => "<html>not JSON</html>".into_response(),
            _ => StatusCode::NOT_FOUND.into_response(),
        })
    });
    (url.await.unwrap(), shared)
}

/// An app whose Plex and Trakt are the stand-in, with no other source.
fn app_at(dir: &Path, url: &str) -> App {
    let closed = "http://127.0.0.1:9".to_owned();
    let sources = crate::SourceConstants {
        tmdb_url: Some(closed.clone()),
        tvdb_url: Some(closed),
        lists: Some(bowerbird_lists::Addresses {
            plex: format!("{url}/plex"),
            plex_account: format!("{url}/account"),
            trakt: format!("{url}/trakt"),
        }),
        ..Default::default()
    };
    crate::app_with_sources(dir, sources)
}

async fn with_a_media_path(dir: &Path, url: &str) -> App {
    let app = app_at(dir, url);
    let media = dir.join("media");
    std::fs::create_dir_all(&media).unwrap();
    crate::onboarding_steps::save_media_paths(&app.registry, &[("media", &media)]).await;
    app
}

async fn save(app: &App, input: Value) {
    let saved = call(app, "settings_save", input).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
}

fn list(id: &str, item: Value) -> Value {
    json!({"config": [{"kind": "list", "id": id, "item": item}]})
}

fn at_address(url: &str) -> Value {
    json!({"kind": "address", "url": format!("{url}/mine/json"), "profile": "1080p-compressed", "tags": ["from-list"]})
}

fn plex_list(id: &str) -> Value {
    json!({"config": [{"kind": "list", "id": id, "item":
            {"kind": "plex_watchlist", "token": format!("list.{id}.token"), "profile": "2160p-compressed"}}],
        "secrets": {format!("list.{id}.token"): TOKEN}})
}

/// The run a save of a List started, once it ended.
async fn read(app: &App) -> Value {
    let listed = call(app, "schedule_list", json!({})).await;
    let schedules = listed["schedules"].as_array().unwrap();
    let ours = schedules.iter().find(|s| s["name"] == "list_sync");
    crate::ended(app, &ours.unwrap()["runs"][0]).await
}

async fn read_again(app: &App) -> Value {
    let started = call(app, "schedule_run", json!({"schedule_id": "list_sync"})).await;
    crate::ended(app, &started).await
}

/// Every Title by name, whatever its state.
async fn titles(app: &App) -> std::collections::BTreeMap<String, Value> {
    let all = call(app, "title_list", json!({"held": null, "limit": 200})).await;
    (all["items"].as_array().unwrap().iter())
        .map(|item| {
            (
                item["title"]["name"].as_str().unwrap().to_owned(),
                item.clone(),
            )
        })
        .collect()
}

async fn names(app: &App) -> Vec<String> {
    titles(app).await.into_keys().collect()
}

async fn refusal(app: &App, name: &str, input: Value) -> bowerbird_core::OperationError {
    let caller = Caller::User(UserId::generate());
    (app.registry.call(CallContext { caller }, name, input).await).unwrap_err()
}

/// A saved List is read at once: what it holds is wanted under its Profile and Tags, a show whole
/// with its new episodes. One already here is left alone, and one with no id is passed over.
#[tokio::test]
async fn a_saved_list_asks_for_what_is_new_on_it_and_leaves_the_rest_alone() {
    let dir = tempfile::tempdir().unwrap();
    let (url, _) = stand_in(dir.path()).await;
    let app = with_a_media_path(dir.path(), &url).await;
    let film = json!({"kind": "film", "name": "Harbor Film", "year": 2000, "ids": {"imdb_id": "tt9000001"},
        "profile_id": "2160p-lossless"});
    call(&app, "title_create", film).await;

    save(&app, list("friends", at_address(&url))).await;
    let run = read(&app).await;

    assert_eq!(run["cause"], "list_saved", "{run}");
    assert_eq!(run["outcome"], "1 List read, 1 Title wanted", "{run}");
    let titles = titles(&app).await;
    assert_eq!(
        titles.keys().collect::<Vec<_>>(),
        ["Harbor Film", "Lantern Show"]
    );
    assert_eq!(
        titles["Harbor Film"]["title"]["profile_id"],
        "2160p-lossless"
    );
    let show = &titles["Lantern Show"]["title"];
    assert_eq!(show["profile_id"], "1080p-compressed", "{show}");
    assert_eq!(show["ids"]["tvdb_id"], 800_002, "{show}");
    let got = call(&app, "title_read", json!({"title_id": show["id"]})).await;
    let tags: Vec<&Value> = got["title"]["tags"].as_array().unwrap().iter().collect();
    assert!(
        got["title"]["tags"].to_string().contains("from-list"),
        "{tags:?}"
    );
    let whole = json!({"selection": "all", "future": true});
    assert_eq!(got["want"]["scope"], whole, "{got}");
    let run = read_again(&app).await;
    assert_eq!(run["outcome"], "1 List read, 0 Titles wanted", "{run}");
}

/// A Title canceled or removed here stays away while the List still holds it, and one taken off
/// the List stays wanted.
#[tokio::test]
async fn a_list_only_adds_and_never_brings_back_what_a_person_took_away() {
    let dir = tempfile::tempdir().unwrap();
    let (url, sites) = stand_in(dir.path()).await;
    let app = with_a_media_path(dir.path(), &url).await;
    save(&app, list("friends", at_address(&url))).await;
    read(&app).await;
    let before = titles(&app).await;
    let id = |name: &str| before[name]["title"]["id"].clone();
    call(&app, "title_cancel", json!({"title_id": id("Harbor Film")})).await;
    let input = json!({"list_id": "friends", "list": at_address(&url)});
    let counts = call(&app, "list_preview", input).await["counts"].clone();
    assert_eq!(
        counts,
        json!({"total": 3, "known": 1, "away": 1, "barred": 0, "unidentified": 1, "wanted": 0})
    );

    sites.lock().unwrap().address = json!([listed("movie", 1, "Harbor Film")]);
    let run = read_again(&app).await;

    assert_eq!(run["outcome"], "1 List read, 0 Titles wanted", "{run}");
    let after = titles(&app).await;
    assert_eq!(
        after["Lantern Show"]["want_state"],
        before["Lantern Show"]["want_state"]
    );
    assert_eq!(after["Harbor Film"]["want_state"], "canceled", "{after:?}");
}

/// Preview counts what a List typed but not saved would ask for, and keeps nothing of it: no
/// List, no Secret, no Title.
#[tokio::test]
async fn a_preview_counts_and_saves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (url, _) = stand_in(dir.path()).await;
    let app = with_a_media_path(dir.path(), &url).await;
    let typed = json!({"list_id": "ours", "list":
        {"kind": "plex_watchlist", "token": "list.ours.token", "profile": "1080p-compressed"},
        "secrets": {"list.ours.token": TOKEN}});

    let counted = call(&app, "list_preview", typed.clone()).await;

    assert_eq!(counted["counts"]["total"], 101, "{counted}");
    assert_eq!(counted["counts"]["wanted"], 101, "{counted}");
    assert_eq!(names(&app).await, [""; 0]);
    let config = call(&app, "config_list", json!({"kind": "list"})).await;
    assert!(!config.to_string().contains("ours"), "{config}");
    let secrets = call(&app, "secret_list", json!({})).await;
    assert!(!secrets.to_string().contains("list.ours"), "{secrets}");

    let mut wrong = typed.clone();
    wrong["secrets"]["list.ours.token"] = json!("another");
    assert_eq!(
        refusal(&app, "list_preview", wrong).await.message,
        UNAUTHORIZED
    );
    let mut other = typed;
    other["list"]["token"] = json!("list.theirs.token");
    other["list"]["profile"] = json!("gone");
    let refused = call(&app, "list_preview", other).await;
    let fields: Vec<&Value> = (refused["errors"].as_array().unwrap().iter())
        .map(|e| &e["field"])
        .collect();
    assert_eq!(
        (fields, &refused["counts"]),
        (vec![&json!("token"), &json!("profile")], &Value::Null)
    );
}

/// A Plex watchlist and a Trakt list are read page by page, and a Plex entry with no ids is asked
/// for its own. One List that does not answer changes nothing and stops no other.
#[tokio::test]
async fn plex_and_trakt_are_read_whole_and_one_that_fails_stops_no_other() {
    let dir = tempfile::tempdir().unwrap();
    let (url, sites) = stand_in(dir.path()).await;
    let app = with_a_media_path(dir.path(), &url).await;
    save(&app, plex_list("ours")).await;
    assert_eq!(
        read(&app).await["outcome"],
        "1 List read, 101 Titles wanted"
    );
    let trakt = |id: &str, user: &str| {
        json!({"config": [{"kind": "list", "id": id, "item": {"kind": "trakt", "profile": "1080p-compressed",
                "client_id": format!("list.{id}.client_id"), "user": user, "list": "sunday-films"}}],
            "secrets": {format!("list.{id}.client_id"): CLIENT_ID}})
    };
    save(&app, trakt("sunday", "harbor")).await;
    assert_eq!(read(&app).await["outcome"], "2 Lists read, 2 Titles wanted");
    save(&app, trakt("nobody", "nobody")).await;
    let page =
        json!({"kind": "address", "url": format!("{url}/page"), "profile": "1080p-compressed"});
    save(&app, list("page", page)).await;
    read(&app).await;

    let run = read_again(&app).await;

    assert_eq!(
        run["outcome"], "2 Lists read, 0 Titles wanted, 2 failed: nobody, page",
        "{run}"
    );
    let found = titles(&app).await;
    assert_eq!(found.len(), 103);
    assert_eq!(found["Harbor 100"]["title"]["ids"]["tmdb_id"], 910_100);
    assert_eq!(found["Pier"]["title"]["ids"]["tvdb_id"], 820_002);
    let asks = |path: &str| {
        sites
            .lock()
            .unwrap()
            .asked
            .iter()
            .filter(|one| *one == path)
            .count()
    };
    assert_eq!(
        asks("/plex/library/metadata/key-100"),
        1,
        "its ids are kept"
    );
    let tested = call(&app, "list_test", json!({})).await;
    let answers = &tested["lists"];
    assert_eq!(
        answers["ours"],
        json!({"titles": 101, "error": null}),
        "{tested}"
    );
    assert_eq!(
        answers["sunday"],
        json!({"titles": 2, "error": null}),
        "{tested}"
    );
    assert_eq!(
        answers["nobody"],
        json!({"titles": null, "error": "No such list"}),
        "{tested}"
    );
    assert_eq!(answers["page"]["titles"], Value::Null, "{tested}");
    assert_eq!(
        asks("/plex/library/sections/watchlist/all"),
        2 * 5 + 1,
        "two pages a run, one a test"
    );
}

/// A List's Profile is one that exists: one a List names is renamed there too, and not removed.
#[tokio::test]
async fn a_lists_profile_is_renamed_with_it_and_not_removed() {
    let dir = tempfile::tempdir().unwrap();
    let (url, _) = stand_in(dir.path()).await;
    let app = with_a_media_path(dir.path(), &url).await;
    let mut item = at_address(&url);
    item["profile"] = json!("gone");
    let refused = call(&app, "settings_save", list("friends", item.clone())).await;
    assert_eq!(refused["errors"][0]["field"], "profile", "{refused}");
    item["profile"] = json!("1080p-lossless");
    item["enabled"] = json!(false);
    save(&app, list("friends", item)).await;
    let held = async |kind: &str, id: &str| {
        let kinds = call(&app, "config_list", json!({"kind": kind})).await;
        let items = kinds["kinds"][0]["items"].as_array().unwrap().clone();
        items.into_iter().find(|one| one["id"] == id).unwrap()["item"].clone()
    };
    let profile = held("profile", "1080p-lossless").await;
    let removed = json!({"config": [{"kind": "profile", "id": "1080p-lossless", "item": null}]});
    let refused = call(&app, "settings_save", removed).await;
    assert_ne!(refused["errors"], json!([]), "{refused}");

    let renamed = json!({"config": [{"kind": "profile", "id": "disc", "item": profile, "renamed_from": "1080p-lossless"}]});
    save(&app, renamed).await;

    assert_eq!(held("list", "friends").await["profile"], "disc");
}

fn import_list(name: &str, implementation: &str, fields: Value, more: Value) -> Value {
    let fields: Vec<Value> = (fields.as_object().unwrap().iter())
        .map(|(name, value)| json!({"name": name, "value": value}))
        .collect();
    let mut one = json!({"name": name, "implementation": implementation,
        "implementationName": format!("{implementation} by name"), "fields": fields,
        "tags": [7], "qualityProfileId": 4});
    one.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    one
}

fn both(url: &str, more: Value) -> Value {
    let mut input = json!({"radarr_url": format!("{url}/radarr"), "radarr_api_key": ARR_KEY,
        "sonarr_url": format!("{url}/sonarr"), "sonarr_api_key": ARR_KEY, "keep_only": true});
    input
        .as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    input
}

/// Radarr's and Sonarr's lists come over as ticked: one both follow is one List with the Tags of
/// both, one that does not add by itself comes in off, a Trakt list waits for its Client ID, and
/// one of another kind is named and stays out. The Plex token is a Secret, and shown to no one.
#[tokio::test]
async fn an_import_brings_the_ticked_lists_and_one_both_follow_once() {
    let dir = tempfile::tempdir().unwrap();
    let (url, sites) = stand_in(dir.path()).await;
    let auto = json!({"enabled": true, "enableAuto": true, "monitor": "movieOnly"});
    let adds =
        json!({"enableAutomaticAdd": true, "shouldMonitor": "all", "monitorNewItems": "all"});
    {
        let mut sites = sites.lock().unwrap();
        sites.radarr = json!([
            import_list(
                "Our Plex",
                "PlexImport",
                json!({"accessToken": TOKEN}),
                auto.clone()
            ),
            import_list(
                "Friends",
                "RadarrListImport",
                json!({"url": format!("{url}/mine/json")}),
                auto.clone()
            ),
            import_list(
                "Sunday",
                "TraktListImport",
                json!({"username": "harbor", "listname": "Sunday Films"}),
                auto.clone()
            ),
            import_list(
                "Top",
                "IMDbListImport",
                json!({"listId": "ls000000001"}),
                auto.clone()
            ),
            import_list(
                "By hand",
                "RadarrListImport",
                json!({"url": format!("{url}/hand/json")}),
                json!({"enabled": true, "enableAuto": false})
            ),
        ]);
        sites.sonarr = json!([
            import_list(
                "Plex",
                "PlexImport",
                json!({"accessToken": TOKEN_TWO}),
                adds.clone()
            ),
            import_list(
                "Shared",
                "MDBListImport",
                json!({"listId": format!("{url}/mine")}),
                adds
            ),
            import_list(
                "First season",
                "CustomImport",
                json!({"baseUrl": format!("{url}/pilot/json")}),
                json!({"enableAutomaticAdd": true, "shouldMonitor": "firstSeason", "monitorNewItems": "all"})
            ),
        ]);
    }
    let app = with_a_media_path(dir.path(), &url).await;

    let found = call(&app, "import_check", both(&url, json!({}))).await;
    let of = |source: &str, field: &str| -> Vec<Value> {
        let lists = found[source]["lists"].as_array().unwrap();
        lists.iter().map(|one| one[field].clone()).collect()
    };
    assert_eq!(
        of("radarr", "left_out"),
        [
            json!(null),
            json!(null),
            json!(null),
            json!("kind"),
            json!(null)
        ]
    );
    assert_eq!(of("radarr", "their_kind")[3], "IMDbListImport by name");
    assert_eq!(
        of("radarr", "off"),
        [false, false, false, false, true].map(Value::from)
    );
    assert_eq!(
        of("radarr", "needs_key"),
        [false, false, true, false, false].map(Value::from)
    );
    assert_eq!(of("sonarr", "off"), [false, false, true].map(Value::from));
    assert_eq!(of("radarr", "reads")[1], of("sonarr", "reads")[1]);
    assert!(!found.to_string().contains(TOKEN) && !found.to_string().contains(TOKEN_TWO));

    let ticked = json!({"radarr_lists": ["Our Plex", "Friends", "Sunday", "By hand"],
        "sonarr_lists": ["Plex", "Shared", "First season"]});
    let other = json!({"sonarr_profiles": {"HD-1080p": "2160p-lossless"}});
    let mut two_profiles = both(&url, ticked.clone());
    two_profiles
        .as_object_mut()
        .unwrap()
        .extend(other.as_object().unwrap().clone());
    let refused = refusal(&app, "import_run", two_profiles).await;
    assert!(
        refused
            .message
            .contains("Our Plex of Radarr and Plex of Sonarr"),
        "{refused}"
    );
    let brought = async || {
        let kinds = call(&app, "config_list", json!({"kind": "list"})).await;
        let items = kinds["kinds"][0]["items"].as_array().unwrap().clone();
        let each = items
            .into_iter()
            .map(|one| (one["id"].as_str().unwrap().to_owned(), one["item"].clone()));
        each.collect::<std::collections::BTreeMap<_, _>>()
    };
    assert!(brought().await.is_empty(), "a refused import saves no List");

    let same = json!({"sonarr_profiles": {"HD-1080p": "1080p-compressed"}});
    let mut input = both(&url, ticked);
    input
        .as_object_mut()
        .unwrap()
        .extend(same.as_object().unwrap().clone());
    call(&app, "import_run", input.clone()).await;

    let lists = brought().await;
    let ids: Vec<&String> = lists.keys().collect();
    assert_eq!(
        ids,
        ["by-hand", "first-season", "friends", "our-plex", "sunday"]
    );
    let on = |id: &str| lists[id]["enabled"].clone();
    assert_eq!(
        ["friends", "our-plex"].map(on),
        [true, true].map(Value::from)
    );
    assert_eq!(
        ["by-hand", "first-season", "sunday"].map(on),
        [false; 3].map(Value::from)
    );
    assert_eq!(lists["friends"]["tags"], json!(["radarr", "sonarr"]));
    assert_eq!(lists["friends"]["profile"], "1080p-compressed");
    assert_eq!(lists["sunday"]["list"], "sunday-films");
    assert_eq!(lists["our-plex"]["token"], "list.our-plex.token");
    call(&app, "import_run", input).await;
    assert_eq!(brought().await, lists, "again it brings nothing twice");
    let found = call(&app, "import_check", both(&url, json!({}))).await;
    assert_eq!(found["radarr"]["lists"][1]["here"], true, "{found}");
}

/// A list left out at Next comes in later by its name alone, from the connection setup saved: the
/// page has no key to give again. What setup read then says it is here.
#[tokio::test]
async fn a_list_left_out_comes_in_later_from_the_saved_connection() {
    let dir = tempfile::tempdir().unwrap();
    let (url, sites) = stand_in(dir.path()).await;
    let at = |path: &str| json!({"url": format!("{url}/{path}/json")});
    let mut friends = import_list("Friends", "RadarrListImport", at("mine"), json!({}));
    friends["rootFolderPath"] = json!("/data/kids");
    let later = import_list("Later", "RadarrListImport", at("later"), json!({}));
    sites.lock().unwrap().radarr = json!([friends, later]);
    let app = app_at(dir.path(), &url);
    app.engine.begin_onboarding().await;
    let radarr = json!({"radarr_url": format!("{url}/radarr"), "radarr_api_key": ARR_KEY});
    let mut first = radarr.clone();
    first["radarr_lists"] = json!(["Friends"]);
    first["keep_only"] = json!(true);
    let later = json!({"radarr_lists": ["Later"], "keep_only": true});
    call(&app, "import_run", first).await;
    let none = refusal(&app, "import_run", later.clone()).await;
    assert_eq!(none.message, "radarr_url: no Radarr is saved");
    let saved = json!({"values": {"compare.radarr.url": format!("{url}/radarr"),
            "compare.radarr.api_key": "compare.radarr.api_key"},
        "secrets": {"compare.radarr.api_key": ARR_KEY}});
    save(&app, saved).await;
    call(&app, "import_run", radarr).await;
    let here = async || {
        for _ in 0..1000 {
            let state = call(&app, "import_get", json!({})).await;
            if state["running"] == false {
                let lists = state["found"]["radarr"]["lists"].as_array().unwrap();
                return lists.iter().map(|one| one["here"].clone()).collect();
            }
            tokio::task::yield_now().await;
        }
        Vec::<Value>::new()
    };
    assert_eq!(here().await, [true, false].map(Value::from));
    let state = call(&app, "import_get", json!({})).await;
    assert_eq!(
        state["found"]["radarr"]["lists"][0]["root_folder"],
        "/data/kids"
    );

    call(&app, "import_run", later).await;

    let config = call(&app, "config_list", json!({"kind": "list"})).await;
    let ids: Vec<&Value> = (config["kinds"][0]["items"].as_array().unwrap().iter())
        .map(|one| &one["id"])
        .collect();
    assert_eq!(ids, ["friends", "later"]);
    assert_eq!(here().await, [true, true].map(Value::from));
}

/// A Title is on the list it was read from, not on another one that has its id by now: one at
/// another address, turned on or not, one added after a delete, and another account's watchlist.
#[tokio::test]
async fn a_title_is_not_on_another_list_that_takes_an_id() {
    let dir = tempfile::tempdir().unwrap();
    let (url, sites) = stand_in(dir.path()).await;
    let app = with_a_media_path(dir.path(), &url).await;
    let on = async || {
        let titles = titles(&app).await;
        let had = (app.store)
            .call(|connection| bowerbird_wants::listed::HadByIds::read(connection))
            .await
            .unwrap();
        let on = |item: &Value| {
            let ids = serde_json::from_value(item["title"]["ids"].clone()).unwrap();
            let kind = serde_json::from_value(item["title"]["kind"].clone()).unwrap();
            had.get(kind, &ids).is_some_and(|had| !had.lists.is_empty())
        };
        let on = titles.iter().filter(|(_, item)| on(item));
        on.map(|(name, _)| name.clone()).collect::<Vec<_>>()
    };
    save(&app, list("friends", at_address(&url))).await;
    read(&app).await;
    assert_eq!(on().await, ["Harbor Film", "Lantern Show"]);

    sites.lock().unwrap().address = json!([listed("movie", 1, "Harbor Film")]);
    read_again(&app).await;
    assert_eq!(on().await, ["Harbor Film", "Lantern Show"], "it only adds");
    let mut moved = at_address(&format!("{url}/elsewhere"));
    moved["enabled"] = json!(false);
    save(&app, list("friends", moved)).await;
    assert_eq!(on().await, [""; 0], "it reads another address");

    save(&app, list("friends", at_address(&url))).await;
    read(&app).await;
    assert_eq!(on().await, ["Harbor Film"]);
    save(&app, list("friends", Value::Null)).await;
    assert_eq!(on().await, ["Harbor Film"], "a delete changes no Title");
    save(&app, plex_list("friends")).await;
    read(&app).await;
    let watched = on().await;
    assert_eq!(watched.len(), 101);
    assert!(!watched.contains(&"Harbor Film".to_owned()));

    let token = |token: &str| {
        let mut input = plex_list("friends");
        input["secrets"]["list.friends.token"] = json!(token);
        input
    };
    save(&app, token(TOKEN_TWO)).await;
    read(&app).await;
    assert_eq!(on().await.len(), 101, "a new token of the same account");
    save(&app, token(TOKEN_OTHER)).await;
    read(&app).await;
    assert_eq!(on().await, ["Harbor 0"], "another account's");
}

/// A Title the person kept Radarr's or Sonarr's lists from is asked for by no List here, and by
/// the person still.
#[tokio::test]
async fn what_their_lists_were_kept_from_no_list_here_asks_for() {
    let dir = tempfile::tempdir().unwrap();
    let (url, sites) = stand_in(dir.path()).await;
    sites.lock().unwrap().address = json!([
        listed("movie", 3, "Kept Out"),
        listed("show", 4, "Kept Out Too"),
        listed("show", 3, "Another Kind"),
    ]);
    let app = with_a_media_path(dir.path(), &url).await;
    let mut input = both(&url, json!({}));
    input["keep_only"] = json!(false);
    call(&app, "import_run", input).await;
    for _ in 0..1000 {
        if call(&app, "import_get", json!({})).await["running"] == false {
            break;
        }
        tokio::task::yield_now().await;
    }
    let state = call(&app, "import_get", json!({})).await;
    assert_eq!(
        (&state["running"], &state["error"]),
        (&json!(false), &Value::Null),
        "{state}"
    );

    save(&app, list("friends", at_address(&url))).await;
    let run = read(&app).await;

    assert_eq!(run["outcome"], "1 List read, 1 Title wanted", "{run}");
    assert_eq!(names(&app).await, ["Another Kind"]);
    let film = json!({"kind": "film", "name": "Kept Out", "ids": {"tmdb_id": 900_003}});
    call(&app, "title_create", film).await;
    assert_eq!(names(&app).await, ["Another Kind", "Kept Out"]);
}

/// While setup is not finished no List is read: nothing is asked for before the person is done.
#[tokio::test]
async fn no_list_is_read_before_setup_ends() {
    let dir = tempfile::tempdir().unwrap();
    let (url, _) = stand_in(dir.path()).await;
    let app = app_at(dir.path(), &url);
    app.engine.begin_onboarding().await;
    let media = dir.path().join("media");
    std::fs::create_dir_all(&media).unwrap();
    crate::onboarding_steps::save_media_paths(&app.registry, &[("media", &media)]).await;
    save(&app, list("friends", at_address(&url))).await;
    read(&app).await;
    assert_eq!(names(&app).await, [""; 0]);

    call(&app, "onboarding_skip", json!({})).await;
    let run = read_again(&app).await;

    assert_eq!(run["outcome"], "1 List read, 2 Titles wanted", "{run}");
}

//! Asking for a film or a show end to end, as the web UI asks over REST and an agent
//! over MCP, through the project's relay in front of the stand-in TMDB and TheTVDB.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use serde_json::{Value, json};

use crate::relay_source::{TestRelay, project_relay};
use crate::test_router::{router_with, send, session_of, token_of, tool};

/// The router with the sources a fresh install asks, and a Library of `films`, `more` (films
/// too) and `shows`. Its Session, and the relay to keep.
async fn started(dir: &tempfile::TempDir) -> (Router, String, TestRelay) {
    let (relay, sources) = project_relay().await;
    let (router, _) = router_with(dir, sources);
    let session = session_of(&router, "ada@example.com").await;
    let folder = |name: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(&path).expect("folder");
        path
    };
    let library = json!({"kind": "library", "id": "library", "item": {"media_paths": [
        {"id": "more", "path": folder("more"), "download_folder": crate::testing::DOWNLOADS, "films": true, "tags": [["anime"]]},
        {"id": "films", "path": folder("films"), "download_folder": crate::testing::DOWNLOADS, "films": true},
        {"id": "shows", "path": folder("shows"), "download_folder": crate::testing::DOWNLOADS, "shows": true},
    ]}});
    let saved = rest(
        &router,
        &session,
        "settings_save",
        json!({"config": [library]}),
    )
    .await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    (router, session, relay)
}

/// An operation over REST, as the web UI calls it.
async fn rest(router: &Router, session: &str, name: &str, input: Value) -> Value {
    let request = Request::post(format!("{}/{name}", bowerbird_http::rest::OPERATIONS_PATH))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {session}"))
        .body(Body::from(input.to_string()))
        .expect("request");
    let (status, body) = send(router, request).await;
    assert_eq!(status, StatusCode::OK, "{name}: {body}");
    serde_json::from_str(&body).expect("JSON")
}

/// Statement 1.1 from the web UI: the search finds the film, the preview says where it would
/// go and offers the other place that takes films, and the Want takes the Profile and the
/// place picked. Asked for, it is what the search field finds first (1.9).
#[tokio::test]
async fn a_person_asks_from_the_web_ui_for_a_film_in_another_place() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (router, session, _relay) = started(&dir).await;
    let known = json!({"local": true, "name": "Velvet Quarry", "year": 2021});
    let nothing = rest(&router, &session, "metadata_search", known.clone()).await;
    assert_eq!(nothing["titles"], json!([]), "Bowerbird knows nothing yet");
    let found = rest(
        &router,
        &session,
        "metadata_search",
        json!({"kind": "film", "name": "Velvet Quarry", "year": 2021}),
    )
    .await;
    let quarry = found["titles"][0]["title"].clone();
    assert_eq!(
        (&quarry["name"], &quarry["year"]),
        (&json!("Velvet Quarry"), &json!(2021))
    );
    assert_eq!(found["titles"][0]["known"], Value::Null);
    let typed = json!({"local": true, "name": "ve"});
    let remembered = rest(&router, &session, "metadata_search", typed.clone()).await;
    assert_eq!(
        remembered["titles"][0]["title"]["ids"], quarry["ids"],
        "the source's answer is known at the next key: {remembered}"
    );

    let lookup = json!({"kind": "film", "ids": quarry["ids"]});
    let preview = rest(&router, &session, "metadata_lookup", lookup.clone()).await;
    assert_eq!(preview["media_path_choice"]["media_path_id"], "films");
    assert_eq!(
        preview["media_paths"],
        json!([
            {"media_path_id": "films", "read_only": false},
            {"media_path_id": "more", "read_only": false},
        ]),
        "a show's place is not offered for a film"
    );

    let input = json!({"kind": "film", "name": "Velvet Quarry", "year": 2021, "ids": quarry["ids"],
        "profile_id": "1080p-compressed", "media_path_id": "more"});
    let added = rest(&router, &session, "title_create", input).await;
    let want_id = added["id"].clone();
    let matching = json!({"title_id": added["title"]["id"]});
    rest(&router, &session, "title_refresh", matching).await;

    let asked = rest(&router, &session, "title_read", json!({"want_id": want_id})).await;
    assert_eq!(asked["want"]["matched"], true, "{asked}");
    assert_eq!(
        asked["want"]["title"]["profile_id"], "1080p-compressed",
        "{asked}"
    );
    assert_eq!(
        asked["seasons"][0]["parts"].as_array().map(Vec::len),
        Some(1)
    );
    let now = rest(&router, &session, "metadata_lookup", lookup).await;
    assert_eq!(
        (
            &now["media_path_choice"]["media_path_id"],
            &now["media_path_choice"]["reason"]
        ),
        (&json!("more"), &json!("picked")),
        "{now}"
    );
    let first = rest(&router, &session, "metadata_search", typed).await;
    let known = &first["titles"][0]["known"];
    assert_eq!(
        (&known["want_id"], &known["held"]),
        (&want_id, &json!(false)),
        "opens its Want: {first}"
    );
    let listed = rest(&router, &session, "profile_list", json!({})).await;
    assert_eq!(
        listed["new_want_profile_id"], "2160p-compressed",
        "an ask naming a Profile leaves the default"
    );
}

/// Statements 1.1 and 1.2 from an agent: a show asked by its id is matched at once; a film
/// whose name fits two is left needing a match, searches nothing meanwhile, and takes the one the
/// agent picks.
#[tokio::test]
async fn an_agent_asks_over_mcp_and_picks_when_the_name_is_unclear() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (router, session, _relay) = started(&dir).await;
    let token = token_of(&router, &session).await;
    let call = async |name: &str, input: Value| tool(&router, &token, name, input).await;

    let found = call(
        "metadata_search",
        json!({"kind": "show", "name": "Harbor Lights"}),
    )
    .await
    .expect("found");
    let show = found["titles"][0]["title"].clone();
    assert_eq!(show["name"], "Harbor Lights", "{found}");
    let preview = call(
        "metadata_lookup",
        json!({"kind": "show", "ids": show["ids"]}),
    )
    .await
    .expect("looked up");
    assert_eq!(preview["media_path_choice"]["media_path_id"], "shows");
    let input = json!({"kind": "show", "name": show["name"], "year": show["year"],
        "ids": show["ids"], "profile_id": "2160p-compressed",
        "scope": {"selection": {"seasons": [1]}, "future": false}});
    let added = call("title_create", input).await.expect("added");
    let title = json!({"title_id": added["title"]["id"]});
    (call("title_refresh", title.clone()).await).expect("matched");
    let matched = call("title_read", title).await.expect("got");
    assert_eq!(matched["want"]["matched"], true, "{matched}");
    assert_eq!(matched["want"]["title"]["profile_id"], "2160p-compressed");

    let added = call(
        "title_create",
        json!({"kind": "film", "name": "The Glass Orchard"}),
    )
    .await
    .expect("added");
    let want_id = added["id"].clone();
    let title_id = added["title"]["id"].clone();
    let refused = call("title_refresh", json!({"title_id": title_id}))
        .await
        .expect_err("two films share the name");
    assert!(refused.contains("The Glass Orchard"), "{refused}");
    let waiting = call("title_read", json!({"want_id": want_id}))
        .await
        .expect("got");
    assert_eq!(waiting["want"]["matched"], false, "{waiting}");
    assert_eq!(waiting["want"]["title"]["needs_pick"], true, "{waiting}");
    assert_eq!(
        waiting["seasons"],
        json!([]),
        "no Part, so nothing to search"
    );

    let found = call(
        "metadata_search",
        json!({"kind": "film", "name": "The Glass Orchard"}),
    )
    .await
    .expect("found");
    let first_two = |field: &str| [0, 1].map(|n| found["titles"][n]["title"][field].clone());
    assert_eq!(
        first_two("name"),
        [json!("The Glass Orchard"), json!("The Glass Orchard")]
    );
    assert_eq!(first_two("year"), [json!(1988), json!(2016)]);
    let picked = found["titles"][1]["title"]["ids"]["tmdb_id"].clone();
    let pick = json!({"title_id": title_id, "match_ids": {"tmdb_id": picked}});
    let matched = call("title_update", pick).await.expect("matched");
    let title = &matched["title"];
    assert_eq!(
        (&title["year"], &title["needs_pick"]),
        (&json!(2016), &json!(false)),
        "{matched}"
    );
}

/// A removed film is found as removed, by name and from the source, with no Want to
/// open, so search offers Add; asked for again, it is the film it was.
#[tokio::test]
async fn a_removed_film_is_found_as_removed_and_asked_for_again() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (router, session, _relay) = started(&dir).await;
    let source = json!({"kind": "film", "name": "Velvet Quarry", "year": 2021});
    let found = rest(&router, &session, "metadata_search", source.clone()).await;
    let quarry = found["titles"][0]["title"].clone();
    let ask = json!({"kind": "film", "name": "Velvet Quarry", "year": 2021, "ids": quarry["ids"]});
    let added = rest(&router, &session, "title_create", ask.clone()).await;
    let title_id = added["title"]["id"].clone();
    rest(
        &router,
        &session,
        "title_refresh",
        json!({"title_id": title_id}),
    )
    .await;
    let remove = json!({"title_id": title_id, "deletes_files": true});
    rest(&router, &session, "title_delete", remove).await;

    let typed = json!({"local": true, "name": "ve"});
    for answer in [
        rest(&router, &session, "metadata_search", typed.clone()).await,
        rest(&router, &session, "metadata_search", source).await,
    ] {
        let known = &answer["titles"][0]["known"];
        assert_eq!(
            (&known["title_id"], &known["removed"], &known["want_id"]),
            (&title_id, &json!(true), &Value::Null),
            "{answer}"
        );
    }

    let again = rest(&router, &session, "title_create", ask).await;
    assert_eq!(again["title"]["id"], title_id, "the same Title comes back");
    let first = rest(&router, &session, "metadata_search", typed).await;
    let known = &first["titles"][0]["known"];
    assert_eq!(
        (&known["removed"], &known["want_id"]),
        (&json!(false), &again["id"]),
        "{first}"
    );
}

/// A stand-up special as TMDB answers it is tagged `standup` from its keyword
/// `stand-up comedy`, and keeps TMDB's score.
#[tokio::test]
async fn a_stand_up_special_from_tmdb_is_tagged_standup() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (router, session, _relay) = started(&dir).await;
    let lookup = json!({"kind": "film", "tmdb_id": 9_300_006});
    let special = rest(&router, &session, "metadata_lookup", lookup).await;
    let tags = special["tags"].as_array().expect("tags");
    assert!(tags.contains(&json!("standup")), "{special}");
    assert_eq!(special["title"]["facts"]["rating"], 8.1, "{special}");
}

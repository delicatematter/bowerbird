//! #1720: shows come from TheTVDB once `tvdb.api_key` is set, with their episode ids and
//! other orders, and from Skyhook without it. Neither key nor token reaches a log or an
//! answer.

use bowerbird_core::{CallContext, Caller};
use bowerbird_tvdb::testing::{KEY, TOKEN};
use serde_json::{Value, json};

use crate::logs::Logs;

async fn call(app: &crate::App, name: &str, input: Value) -> Result<Value, String> {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    app.registry
        .call(context, name, input)
        .await
        .map_err(|error| format!("{error:?}"))
}

async fn ok(app: &crate::App, name: &str, input: Value) -> Value {
    call(app, name, input)
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

async fn first_show(app: &crate::App, name: &str) -> Value {
    let found = ok(app, "title_search", json!({"kind": "show", "name": name})).await;
    found["titles"][0]["title"].clone()
}

#[tokio::test]
async fn shows_come_from_thetvdb_with_the_key_and_their_orders_join_by_episode_id() {
    let dir = tempfile::tempdir().expect("temp dir");
    crate::folders::Folders::under(dir.path());
    let mut sources = crate::SourceConstants::default();
    sources.skyhook.url = bowerbird_skyhook::testing::serve().await;
    sources.tvdb_url = Some(bowerbird_tvdb::testing::serve().await);
    let logs = Logs::capture_at(tracing::Level::DEBUG);
    let app = crate::app_with_sources(dir.path(), sources);
    let shows = dir.path().join("shows");
    std::fs::create_dir_all(&shows).expect("folder");
    let library = json!({"kind": "library", "id": "library", "item": {"media_paths": [
        {"id": "shows", "path": shows, "placement": [{"kind": "show"}]},
    ], "default_for_films": "shows", "default_for_shows": "shows"}});
    let skyhook = json!({"config": [library], "values": {"metadata.shows": "skyhook"}});
    let saved = ok(&app, "settings_save", skyhook).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");

    let futurama = first_show(&app, "Futurama").await;
    assert_eq!(futurama["name"], "Futurama", "Skyhook without a key");

    let keyed =
        json!({"secrets": {"tvdb.api_key": KEY}, "values": {"tvdb.api_key": "tvdb.api_key"}});
    let saved = ok(&app, "settings_save", keyed).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let show = first_show(&app, "Harbor Lights").await;
    assert_eq!(
        (&show["name"], &show["ids"]["tvdb_id"]),
        (&json!("Harbor Lights"), &json!(900001)),
        "{show}"
    );
    let input = json!({"kind": "show", "name": show["name"], "year": show["year"],
        "ids": show["ids"], "profile_id": "4k"});
    let added = ok(&app, "want_add", input).await;
    let matched = json!({"want_id": added["id"], "tvdb_id": 900001});
    let matched = ok(&app, "want_match", matched).await;
    assert_eq!(matched["want"]["matched"], true, "{matched}");
    let title_id = matched["want"]["title"]["id"].clone();

    let got = ok(
        &app,
        "title_get",
        json!({"title_id": title_id, "seasons": [1, 2]}),
    )
    .await;
    let parts: Vec<&Value> = got["seasons"]
        .as_array()
        .expect("seasons")
        .iter()
        .flat_map(|season| season["parts"].as_array().into_iter().flatten())
        .collect();
    let aired_s01e03 = parts
        .iter()
        .find(|part| part["season"] == 1 && part["number"] == 3)
        .expect("S01E03");
    let episode_id = aired_s01e03["tvdb_id"].clone();
    assert_eq!(episode_id, 9100013, "{aired_s01e03}");
    let alternate = got["orders"]
        .as_array()
        .expect("orders")
        .iter()
        .find(|order| order["order"] == "alternate")
        .expect("the alternate order");
    let placed = alternate["episodes"]
        .as_array()
        .expect("episodes")
        .iter()
        .find(|episode| episode["tvdb_id"] == episode_id)
        .expect("joined by episode id");
    assert_eq!(
        (&placed["season"], &placed["number"]),
        (&json!(2), &json!(1))
    );
    let names: Vec<&Value> = got["orders"]
        .as_array()
        .expect("orders")
        .iter()
        .map(|order| &order["order"])
        .collect();
    assert_eq!(
        names,
        [&json!("alternate"), &json!("dvd")],
        "only the ones it has"
    );

    let wrong = json!({"secrets": {"tvdb.api_key": "made-up-wrong-key"}});
    let saved = ok(&app, "settings_save", wrong).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let refused = call(
        &app,
        "title_search",
        json!({"kind": "show", "name": "Copper Hollow"}),
    )
    .await
    .expect_err("a wrong key is refused");
    assert!(refused.contains("TheTVDB"), "{refused}");
    let warnings = ok(&app, "warning_list", json!({})).await;
    let unavailable = warnings["items"]
        .as_array()
        .expect("warnings")
        .iter()
        .find(|warning| warning["kind"] == "metadata_unavailable")
        .unwrap_or_else(|| panic!("no Warning: {warnings}"));
    assert_eq!(unavailable["metadata_source"], "tvdb", "{unavailable}");

    // #1723: shows go back to Skyhook, so TheTVDB never answers to close it. Remove writes
    // null: a reset would take the Secret set under the key again (#1852).
    let removed = json!({"values": {"tvdb.api_key": null}});
    let cleared = ok(&app, "settings_save", removed).await;
    assert_eq!(cleared["errors"], json!([]), "{cleared}");
    crate::test_router::until("the Warning closes", async || {
        let warnings = ok(&app, "warning_list", json!({})).await;
        let items = warnings["items"].as_array().cloned().unwrap_or_default();
        (!items.iter().any(|w| w["kind"] == "metadata_unavailable")).then_some(())
    })
    .await;
    let futurama = first_show(&app, "Futurama").await;
    assert_eq!(futurama["name"], "Futurama", "Skyhook again");

    let logged = logs.finish();
    let mut answered = String::new();
    for name in ["settings_get", "secret_list", "event_list", "warning_list"] {
        answered.push_str(&ok(&app, name, json!({})).await.to_string());
    }
    answered.push_str(&refused);
    for secret in [KEY, TOKEN, "made-up-wrong-key"] {
        assert!(!logged.contains(secret), "{secret} logged: {logged}");
        assert!(!answered.contains(secret), "{secret} answered: {answered}");
    }
}

/// #2225: `system_info` names the source each kind is asked, so a page tells Skyhook from
/// TheTVDB under `metadata.shows: skyhook`.
#[tokio::test]
async fn system_info_names_the_source_each_kind_is_asked() {
    let (_dir, app) = crate::test_app();
    let asked = async || {
        let info = ok(&app, "system_info", json!({})).await;
        (info["films_source"].clone(), info["shows_source"].clone())
    };
    assert_eq!(asked().await, (json!("relay"), json!("relay")));

    let keyless =
        json!({"values": {"metadata.films": "radarr_metadata", "metadata.shows": "skyhook"}});
    let saved = ok(&app, "settings_save", keyless).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    assert_eq!(asked().await, (json!("radarr_metadata"), json!("skyhook")));

    let keyed =
        json!({"secrets": {"tvdb.api_key": KEY}, "values": {"tvdb.api_key": "tvdb.api_key"}});
    let saved = ok(&app, "settings_save", keyed).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    assert_eq!(asked().await, (json!("radarr_metadata"), json!("tvdb")));
}

//! What each way in takes and keeps: ids and names from a caller or a source, and the values of
//! settings and Config items.

use std::path::Path;

use serde_json::{Value, json};

use crate::relay_answers::own_keys;
use crate::relay_source::{app, call, ok, save, tmdb};

const LONG: usize = 1_000;

/// A Bowerbird with a Media path for films.
async fn app_with_films(dir: &Path) -> crate::App {
    let app = crate::app_in(dir);
    let films = dir.join("films");
    std::fs::create_dir_all(&films).expect("folder");
    let library = json!({"kind": "library", "id": "library", "item": {"media_paths": [
        {"id": "films", "path": films, "download_folder": crate::testing::DOWNLOADS, "films": true},
    ]}});
    save(&app, json!({"config": [library]})).await;
    app
}

#[tokio::test]
async fn a_callers_id_is_kept_in_one_form_or_refused() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = app_with_films(dir.path()).await;
    let film = |ids: &Value| json!({"kind": "film", "name": "Harbor", "ids": ids, "profile_id": "2160p-compressed"});
    let first = ok(&app, "title_create", film(&json!({"imdb_id": "42"}))).await;
    assert_eq!(first["title"]["ids"]["imdb_id"], "tt0000042");
    for same in [
        "tt0000042",
        " TT42 ",
        "https://www.imdb.com/title/tt0000042/",
    ] {
        let again = ok(&app, "title_create", film(&json!({"imdb_id": same}))).await;
        assert_eq!(again["title"]["id"], first["title"]["id"], "{same}");
    }

    let release = "Harbor.2020.1080p.BluRay.x264-GROUP";
    for ids in [
        json!({"imdb_id": "../x"}),
        json!({"imdb_id": ""}),
        json!({"imdb_id": "tt0"}),
        json!({"tmdb_id": 0}),
        json!({"tmdb_id": 42, "imdb_id": "nm0000001"}),
        json!({"tvdb_id": 10_000_000_000_u64}),
    ] {
        let title_id = &first["title"]["id"];
        for (operation, input) in [
            ("title_create", film(&ids)),
            (
                "library_adopt",
                json!({"kind": "film", "media_path_id": "films", "path": "Harbor", "name": "Harbor", "ids": ids}),
            ),
            ("metadata_lookup", json!({"kind": "film", "ids": ids})),
            (
                "title_update",
                json!({"title_id": title_id, "match_ids": ids}),
            ),
            (
                "title_list_releases",
                json!({"kind": "film", "name": "Harbor", "ids": ids}),
            ),
            (
                "release_explain",
                json!({"name": "Harbor", "kind": "film", "releases": [{"name": release, "ids": ids}]}),
            ),
        ] {
            let refused = call(&app, operation, input).await.expect_err(operation);
            assert!(
                refused.contains("InvalidInput") && refused.contains("_id: a"),
                "{operation} {ids}: {refused}"
            );
        }
    }
    let flat = json!({"kind": "film", "imdb_id": "../x", "tmdb_id": 42});
    let refused = call(&app, "metadata_lookup", flat).await.expect_err("flat");
    assert!(refused.contains("imdb_id: a"), "{refused}");
}

#[tokio::test]
async fn a_callers_long_or_broken_name_is_cut_and_cleaned_to_one_title() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = app_with_films(dir.path()).await;
    let film = |name: &str| json!({"kind": "film", "name": name, "year": 2020, "profile_id": "2160p-compressed"});
    let long = "é".repeat(LONG + 1);
    let kept = ok(&app, "title_create", film(&long)).await;
    assert_eq!(kept["title"]["name"], "é".repeat(LONG));
    let again = ok(&app, "title_create", film(&long)).await;
    assert_eq!(again["title"]["id"], kept["title"]["id"]);

    let cleaned = ok(&app, "title_create", film(" Har\u{200b}bor\nLights\t")).await;
    assert_eq!(cleaned["title"]["name"], "Harbor Lights");
    for empty in ["\n", "\u{200b}"] {
        assert!(call(&app, "title_create", film(empty)).await.is_err());
    }
}

/// The stand-in's film 700002 has a name over the limit, a line break in another, and an IMDb
/// id that is none.
#[tokio::test]
async fn a_sources_names_are_cut_and_cleaned_and_its_broken_id_ignored() {
    let (tmdb, _) = tmdb().await;
    let tvdb = bowerbird_metadata::tvdb::testing::serve().await;
    let dir = tempfile::tempdir().expect("temp dir");
    let app = app(dir.path(), &tmdb, &tvdb).await;
    save(&app, own_keys()).await;
    let lookup = json!({"kind": "film", "tmdb_id": 700002});
    let title = &ok(&app, "metadata_lookup", lookup).await["title"];
    assert_eq!(title["name"], "a".repeat(LONG));
    assert_eq!(title["original_name"], "Velvet Quarry");
    assert_eq!(
        (&title["ids"]["tmdb_id"], &title["ids"]["imdb_id"]),
        (&json!(700002), &Value::Null)
    );
}

fn refusals(answer: &Value) -> Vec<(&str, &str)> {
    let errors = answer["errors"].as_array().expect("errors");
    (errors.iter())
        .map(|error| {
            (
                error["field"].as_str().unwrap_or(""),
                error["message"].as_str().unwrap_or(""),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_save_refuses_a_setting_that_is_no_category_mapping_or_line() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = crate::app_in(dir.path());
    let mapping =
        |client: &str, here: &str| json!([{"path_in_client": client, "path_in_bowerbird": here}]);
    let mut cases: Vec<(String, Value, String)> = Vec::new();
    for client in ["qbittorrent", "transmission", "deluge", "rtorrent"] {
        let key = |rest: &str| format!("{client}.{rest}");
        for empty in ["", "  "] {
            cases.push((key("category"), json!(empty), key("category")));
        }
        cases.push((key("category"), json!("a\nb"), key("category")));
        cases.push((
            key("category"),
            json!("a".repeat(LONG + 1)),
            key("category"),
        ));
        cases.push((
            key("path_mappings"),
            mapping("downloads", "/data"),
            key("path_mappings.0.path_in_client"),
        ));
        cases.push((
            key("path_mappings"),
            mapping("/downloads", "/data/../etc"),
            key("path_mappings.0.path_in_bowerbird"),
        ));
    }
    for (key, value, refused) in cases {
        let answer = ok(&app, "settings_save", json!({"values": {&key: value}})).await;
        let fields: Vec<&str> = refusals(&answer).iter().map(|(field, _)| *field).collect();
        assert_eq!(fields, [refused], "{key} {value}: {answer}");
    }
    let view = ok(&app, "settings_get", json!({})).await;
    assert_eq!(view["values"]["qbittorrent"]["category"], "bowerbird");
    let taken = json!({"values": {
        "qbittorrent.category": "a".repeat(LONG),
        "qbittorrent.path_mappings": mapping(r"D:\torrents", "/data"),
    }});
    save(&app, taken).await;
}

#[tokio::test]
async fn an_items_text_is_one_line_and_its_script_is_not() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = crate::app_in(dir.path());
    let script = format!("fn run(event) {{\n\t[]\n}}\n// {}\n", "a".repeat(LONG));
    let automation = |name: &str| {
        let item = json!({"name": name, "triggers": ["title.metadata_refreshed"], "code": script});
        json!({"config": [{"kind": "automation", "id": "own", "item": item}]})
    };
    for (name, message) in [
        ("two\nlines".to_owned(), "one line of text"),
        ("a".repeat(LONG + 1), "at most 1,000 characters"),
    ] {
        let answer = ok(&app, "settings_save", automation(&name)).await;
        assert_eq!(refusals(&answer), [("name", message)], "{answer}");
    }
    save(&app, automation("Own")).await;
}

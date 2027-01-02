//! A read given the id or name of something Bowerbird does not have refuses it: an empty list
//! would say that nothing is there. A new read that takes one of these fields is held to it.

use bowerbird_core::id::{TitleId, UserId, WantId};
use bowerbird_core::{CallContext, Caller, ErrorKind};
use serde_json::{Value, json};

use crate::testing::{DOWNLOADS, call};

/// What a read asks for beside the field.
fn rest(tool: &str) -> Value {
    match tool {
        "profile_check" => json!({"release_name": "Amber.Field.2019.1080p.WEB-DL-GRP"}),
        "release_explain" => json!({"profile_id": "any", "releases": []}),
        "title_list_releases" => json!({"kind": "film", "ids": {"tmdb_id": 7}}),
        _ => json!({}),
    }
}

#[tokio::test]
async fn a_read_refuses_a_name_it_does_not_know() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = crate::app_in(dir.path());
    let films = dir.path().join("films");
    std::fs::create_dir_all(&films).expect("films folder");
    let library = json!({"kind": "library", "id": "library", "item": {
        "media_paths": [{"id": "films", "path": films, "download_folder": DOWNLOADS, "films": true}]}});
    let saved = call(&app, "settings_save", json!({"config": [library]})).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let film = json!({"kind": "film", "name": "Amber Field", "year": 2019,
        "ids": {"tmdb_id": 7}, "tags": ["classic"]});
    let want = call(&app, "title_create", film).await;
    let want = want.get("want").unwrap_or(&want).clone();

    // Each field with one nobody has and one there is, which the refusal of a name lists.
    let fields = [
        (
            "title_id",
            json!(TitleId::generate()),
            want["title"]["id"].clone(),
            false,
        ),
        (
            "want_id",
            json!(WantId::generate()),
            want["id"].clone(),
            false,
        ),
        ("profile_id", json!("hdd"), json!("any"), true),
        ("media_path_id", json!("filns"), json!("films"), true),
        ("tags", json!(["clasic"]), json!(["classic"]), true),
        (
            "names",
            json!(["title.place"]),
            json!(["title.placed"]),
            true,
        ),
    ];
    let mut wrong = Vec::new();
    let mut lists = 0;
    for spec in app.registry.iter().filter(|spec| spec.read_only) {
        let has = |field| {
            spec.input_schema
                .get("properties")
                .is_some_and(|all| all.get(field).is_some())
        };
        for (field, unknown, known, listed) in &fields {
            // `tags` elsewhere are those of a title to be.
            if !has(*field) || (*field == "tags" && spec.name != "title_list") {
                continue;
            }
            let ask = async |value: &Value| {
                let mut input = rest(spec.name);
                input[*field] = value.clone();
                let caller = Caller::User(UserId::generate());
                app.registry
                    .call(CallContext { caller }, spec.name, input)
                    .await
            };
            let name = known.as_str().or(known[0].as_str()).expect("a name");
            match ask(unknown).await {
                Err(error)
                    if matches!(error.kind, ErrorKind::NotFound | ErrorKind::InvalidInput)
                        && (!listed || error.hint.as_ref().is_some_and(|h| h.contains(name))) => {}
                answer => wrong.push(format!("{} {field}: {answer:?}", spec.name)),
            }
            if spec.name.ends_with("_list") {
                lists += 1;
                if let Err(error) = ask(known).await {
                    wrong.push(format!("{} {field} {name}: {error:?}", spec.name));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(lists > 5, "{lists} fields of a list asked");
}

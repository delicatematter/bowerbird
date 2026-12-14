//! The Library page's tabs: a Title is under the Media path `media_path_choice::choose` gives it.
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::id::{LibraryId, MediaPathId, ProfileId};
use bowerbird_core::{CallContext, Caller, ExternalIds, Kind, Library, Scope, Tag, TagOrigin};
use bowerbird_library::MediaPathChooser;
use bowerbird_store::{tag, want};
use common::World;
use serde_json::{Value, json};
use tokio::sync::watch;

/// Four Media paths, plus a catch-all for films.
fn library() -> Arc<BTreeMap<LibraryId, Library>> {
    let library: Library = serde_json::from_value(json!({"media_paths": [
        {"id": "comedy-horror", "path": "/comedy-horror",
            "placement": [{"kind": "film", "tags": ["comedy", "horror"]}]},
        {"id": "standup", "path": "/standup",
            "placement": [{"kind": "film", "tags": ["standup"]},
                {"kind": "film", "tags": ["comedy", "special"]}]},
        {"id": "anime", "path": "/anime", "placement": [{"kind": "show", "tags": ["anime"]}]},
        {"id": "series", "path": "/series", "placement": [{"kind": "show"}]},
        {"id": "movies", "path": "/movies", "placement": [{"kind": "film"}]},
    ]}))
    .unwrap();
    Arc::new(BTreeMap::from([(LibraryId::new(Library::ID), library)]))
}

/// A Title of `kind` with `tags`, its one file in `file_in`, `picked` at want_add.
struct Made {
    name: &'static str,
    kind: Kind,
    tags: &'static [&'static str],
    file_in: Option<&'static str>,
    picked: Option<&'static str>,
}

async fn call(world: &World, input: Value) -> Value {
    let engine = world.engine(world.settings(), world.plugins());
    let registry = world.registry_with(&common::profiles(json!({})), &engine);
    let caller = Caller::User(bowerbird_core::id::UserId::generate());
    registry
        .call(CallContext { caller }, "title_list", input)
        .await
        .unwrap()
}

/// Under its files' Media path, else its pick, else the first with a rule it matches; one in a
/// Media path no longer in Config, or picked for one, goes by rule.
#[tokio::test]
async fn a_title_is_under_the_media_path_it_belongs_to() {
    let mut world = World::new();
    world.placement = MediaPathChooser::new(watch::channel(library()).1);
    let made = [
        Made {
            name: "Animals",
            kind: Kind::Film,
            tags: &["standup"],
            file_in: None,
            picked: None,
        },
        Made {
            name: "Dune",
            kind: Kind::Film,
            tags: &[],
            file_in: None,
            picked: None,
        },
        Made {
            name: "Tamborine",
            kind: Kind::Film,
            tags: &["standup"],
            file_in: Some("movies"),
            picked: None,
        },
        Made {
            name: "Gaslight",
            kind: Kind::Film,
            tags: &[],
            file_in: None,
            picked: Some("standup"),
        },
        Made {
            name: "Severance",
            kind: Kind::Show,
            tags: &[],
            file_in: None,
            picked: None,
        },
        Made {
            name: "Lost",
            kind: Kind::Film,
            tags: &[],
            file_in: Some("gone"),
            picked: Some("gone"),
        },
    ];
    let bus = world.bus.clone();
    world
        .store
        .call(move |c| {
            for (n, made) in made.into_iter().enumerate() {
                let new = want::NewWant {
                    kind: made.kind,
                    name: made.name.to_owned(),
                    year: None,
                    ids: ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                };
                let title = want::add(c, &bus, new, "local")?.title.id;
                for name in made.tags {
                    tag::set(c, &title, &Tag::new(name).unwrap(), TagOrigin::Added)?;
                }
                if let Some(picked) = made.picked {
                    want::pick_media_path_unless_picked(c, &title, &MediaPathId::new(picked))?;
                }
                let Some(media_path) = made.file_in else {
                    continue;
                };
                let part = want::film_part(c, &title)?;
                c.execute(
                    "INSERT INTO media_file (id, part_id, media_path_id, path, body)
                     VALUES (?1, ?2, ?3, ?1, '{}')",
                    (format!("file_{n}"), &part, media_path),
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let names = |listed: &Value| -> Vec<String> {
        listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["title"]["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let mut under = Vec::new();
    for media_path in ["comedy-horror", "standup", "anime", "series", "movies"] {
        let listed = call(&world, json!({"held": null, "media_path_id": media_path})).await;
        under.push((media_path, names(&listed)));
    }
    assert_eq!(
        under,
        [
            ("comedy-horror", vec![]),
            ("standup", vec!["Animals".to_owned(), "Gaslight".to_owned()]),
            ("anime", vec![]),
            ("series", vec!["Severance".to_owned()]),
            (
                "movies",
                vec!["Dune".to_owned(), "Lost".to_owned(), "Tamborine".to_owned()]
            ),
        ]
    );
    let listed = call(&world, json!({"held": null, "media_path_id": "series"})).await;
    assert_eq!(
        (
            listed["media_paths"].clone(),
            listed["all"].clone(),
            listed["total"].clone()
        ),
        (
            json!([
                {"media_path_id": "comedy-horror", "titles": 0},
                {"media_path_id": "standup", "titles": 2},
                {"media_path_id": "anime", "titles": 0},
                {"media_path_id": "series", "titles": 1},
                {"media_path_id": "movies", "titles": 3},
            ]),
            json!(6),
            json!(1),
        ),
        "every Media path counted, whichever is asked for"
    );
}

//! The Library page's tabs: a Title is under the Media path `media_path_choice::choose` gives it.
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::id::{LibraryId, MediaPathId, ProfileId};
use bowerbird_core::{
    CallContext, Caller, ExternalIds, FileNumbering, Kind, Library, LibraryPath, PartNumber,
    PartState, Quality, Resolution, Revision, Scope, Tag, TagOrigin,
};
use bowerbird_library::LibraryConfig;
use bowerbird_library::media_file::{self, NewMediaFile};
use bowerbird_wants::{tag, want};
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
    world.library_config = LibraryConfig::new(watch::channel(library()).1);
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

/// A held Title with one file of `bytes` at `resolution`.
struct Held {
    name: &'static str,
    kind: Kind,
    year: u16,
    tags: &'static [&'static str],
    media_path: &'static str,
    bytes: u64,
    resolution: Option<Resolution>,
}

/// Statement 1.11: the Library narrows by every filter the page offers, as it asks
/// `title_list`, and sorts by name, year, arrival and size. A Title with no file is not in it.
#[tokio::test]
async fn the_library_narrows_by_every_filter_together_and_sorts_four_ways() {
    let mut world = World::new();
    let library: Library = serde_json::from_value(json!({"media_paths": [
        {"id": "films", "path": "/films", "placement": [{"kind": "film"}]},
        {"id": "shows", "path": "/shows", "placement": [{"kind": "show"}]},
    ]}))
    .unwrap();
    let library = Arc::new(BTreeMap::from([(LibraryId::new(Library::ID), library)]));
    world.library_config = LibraryConfig::new(watch::channel(library).1);
    // In the order their files arrive.
    let held = [
        Held {
            name: "Bravo",
            kind: Kind::Film,
            year: 1985,
            tags: &[],
            media_path: "films",
            bytes: 50,
            resolution: Some(Resolution::P1080),
        },
        Held {
            name: "Delta",
            kind: Kind::Show,
            year: 2017,
            tags: &[],
            media_path: "shows",
            bytes: 20,
            resolution: None,
        },
        Held {
            name: "Alpha",
            kind: Kind::Film,
            year: 1979,
            tags: &["horror"],
            media_path: "films",
            bytes: 30,
            resolution: Some(Resolution::P2160),
        },
        Held {
            name: "Charlie",
            kind: Kind::Film,
            year: 1997,
            tags: &["horror"],
            media_path: "films",
            bytes: 10,
            resolution: Some(Resolution::P720),
        },
    ];
    let bus = world.bus.clone();
    world
        .store
        .call(move |c| {
            for held in held {
                let ids = ExternalIds::default();
                let (title, _) =
                    want::title_for(c, held.kind, held.name, Some(held.year), &ids)?.unwrap();
                // Bravo is Never upgrade; Alpha upgrades with 4k.
                let change = match held.name {
                    "Bravo" => want::TitleChange {
                        never_upgrade: Some(true),
                        ..want::TitleChange::default()
                    },
                    name => want::TitleChange {
                        profile_id: Some(ProfileId::new(if name == "Alpha" { "4k" } else { "hd" })),
                        ..want::TitleChange::default()
                    },
                };
                want::set_title_in(c, &title, &change)?;
                for name in held.tags {
                    tag::set(c, &title, &Tag::new(name).unwrap(), TagOrigin::Added)?;
                }
                let part_id = match held.kind {
                    Kind::Film => want::film_part(c, &title)?,
                    Kind::Show => {
                        let first = PartNumber {
                            season: 1,
                            number: 1,
                        };
                        want::show_part(c, &title, &FileNumbering::Numbered(first))?
                    }
                };
                let file = NewMediaFile {
                    part_id: part_id.clone(),
                    media_path_id: MediaPathId::new(held.media_path),
                    path: LibraryPath::new(format!("{0}/{0}.mkv", held.name)),
                    bytes: held.bytes,
                    quality: Quality {
                        resolution: held.resolution,
                        ..Quality::default()
                    },
                    revision: Revision::default(),
                    unchecked: None,
                    judged_bytes: None,
                    header: Default::default(),
                    piece: None,
                };
                media_file::record(c, &file)?;
                want::set_part_state(c, &part_id, PartState::Available)?;
                // Delta misses its second episode and has a Warning.
                if held.name == "Delta" {
                    let second = PartNumber {
                        season: 1,
                        number: 2,
                    };
                    let part = want::show_part(c, &title, &FileNumbering::Numbered(second))?;
                    c.execute(
                        "UPDATE part SET body = json_set(body, '$.state', 'missing') WHERE id = ?1",
                        [&part],
                    )?;
                    c.execute(
                        "INSERT INTO warning (id, title_id, body) VALUES ('warning_1', ?1, '{}')",
                        [&title],
                    )?;
                }
            }
            let wanted = want::NewWant {
                kind: Kind::Film,
                name: "Echo".to_owned(),
                year: Some(2001),
                ids: ExternalIds::default(),
                scope: Scope::default(),
                profile_id: ProfileId::new("hd"),
            };
            want::add(c, &bus, wanted, "local")?;
            Ok(())
        })
        .await
        .unwrap();
    let names = async |input: Value| -> Vec<String> {
        let listed = call(&world, input).await;
        (listed["items"].as_array().unwrap().iter())
            .map(|item| item["title"]["name"].as_str().unwrap().to_owned())
            .collect()
    };

    let every = ["Alpha", "Bravo", "Charlie", "Delta"];
    assert_eq!(names(json!({})).await, every, "Echo has no file");
    assert_eq!(names(json!({"name": "RAV"})).await, ["Bravo"]);
    assert_eq!(names(json!({"media_path_id": "shows"})).await, ["Delta"]);
    assert_eq!(
        names(json!({"tags": ["horror"]})).await,
        ["Alpha", "Charlie"]
    );
    let quality = [
        (json!({"min_resolution": "1080p"}), vec!["Alpha", "Bravo"]),
        (json!({"min_resolution": "2160p"}), vec!["Alpha"]),
        (
            json!({"below_resolution": "1080p"}),
            vec!["Charlie", "Delta"],
        ),
        (json!({"resolution_unknown": true}), vec!["Delta"]),
    ];
    for (input, held) in quality {
        assert_eq!(names(input.clone()).await, held, "{input}");
    }
    assert_eq!(
        names(json!({"tags": ["horror"], "min_resolution": "1080p"})).await,
        ["Alpha"],
        "filters narrow together"
    );
    let more = [
        (json!({"kinds": ["show"]}), vec!["Delta"]),
        (json!({"profile_id": "4k"}), vec!["Alpha"]),
        (json!({"min_year": 1980, "max_year": 1989}), vec!["Bravo"]),
        (json!({"min_year": 1997}), vec!["Charlie", "Delta"]),
        (json!({"never_upgrade": true}), vec!["Bravo"]),
        (json!({"warned": true}), vec!["Delta"]),
        (json!({"complete": false}), vec!["Delta"]),
        (json!({"complete": true}), vec!["Alpha", "Bravo", "Charlie"]),
        (
            json!({"profile_id": "hd", "min_year": 1990, "complete": true}),
            vec!["Charlie"],
        ),
    ];
    for (input, listed) in more {
        assert_eq!(names(input.clone()).await, listed, "{input}");
    }
    let sorts = [
        ("name", every),
        ("year", ["Delta", "Charlie", "Bravo", "Alpha"]),
        // MediaFileId::generate is monotonic within a process, so arrival order is fixed.
        ("added", ["Charlie", "Alpha", "Delta", "Bravo"]),
        ("size", ["Bravo", "Alpha", "Delta", "Charlie"]),
    ];
    for (sort, sorted) in sorts {
        assert_eq!(names(json!({"sort": sort})).await, sorted, "{sort}");
    }
}

/// Statement 1.26: a name filter reads past punctuation and case, on both sides.
#[tokio::test]
async fn a_name_filter_reads_past_punctuation_and_case() {
    let world = World::new();
    world
        .store
        .call(|c| {
            for name in [
                "P.J. Hollow: Live",
                "Who's Afraid of Fernhollow?",
                "Quiet Harbor",
            ] {
                want::title_for(c, Kind::Film, name, Some(2001), &ExternalIds::default())?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let cases = [
        ("pj hollow", vec!["P.J. Hollow: Live"]),
        ("whos afraid", vec!["Who's Afraid of Fernhollow?"]),
        ("WHO'S-AFRAID!", vec!["Who's Afraid of Fernhollow?"]),
        (
            "hollow",
            vec!["P.J. Hollow: Live", "Who's Afraid of Fernhollow?"],
        ),
        ("harbour", vec![]),
    ];
    for (typed, found) in cases {
        let answer = call(&world, json!({"name": typed, "held": null})).await;
        let names: Vec<&str> = answer["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|summary| summary["title"]["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, found, "{typed}");
    }
}

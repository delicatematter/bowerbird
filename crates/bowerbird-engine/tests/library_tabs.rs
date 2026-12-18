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

/// Under its files' Media path, else its pick, else the first with a rule it matches; one picked
/// for a Media path no longer in Config goes by rule. One whose files are in such a Media path is
/// under none (#2604).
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
        Made {
            name: "Found",
            kind: Kind::Film,
            tags: &[],
            file_in: None,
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
                common::hold(c, &part, media_path, &format!("file_{n}"), 1, "{}")?;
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
                vec![
                    "Dune".to_owned(),
                    "Found".to_owned(),
                    "Tamborine".to_owned()
                ]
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
            json!(7),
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
                    tracks: None,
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

/// #2644: `title_list` serves each Title's rating, and a lowest rating lists only the Titles
/// at or above it; one with no rating is left out.
#[tokio::test]
async fn a_lowest_rating_lists_only_titles_at_or_above_it() {
    let world = World::new();
    world
        .store
        .call(|c| {
            for (name, rating) in [
                ("Harbor Lights", Some(8.3)),
                ("Pier Nine", Some(8.0)),
                ("Quay Road", Some(7.9)),
                ("Dock Song", None),
            ] {
                let (id, _) =
                    want::title_for(c, Kind::Film, name, Some(2001), &ExternalIds::default())?
                        .unwrap();
                if let Some(rating) = rating {
                    c.execute(
                        "UPDATE title SET body = json_set(body, '$.rating', ?2) WHERE id = ?1",
                        (&id, rating),
                    )?;
                }
            }
            Ok(())
        })
        .await
        .unwrap();
    let listed = async |input: Value| -> Vec<(String, Value)> {
        let answer = call(&world, input).await;
        (answer["items"].as_array().unwrap().iter())
            .map(|item| {
                let title = &item["title"];
                (
                    title["name"].as_str().unwrap().to_owned(),
                    title["rating"].clone(),
                )
            })
            .collect()
    };
    let named = |rows: &[(&str, Value)]| -> Vec<(String, Value)> {
        rows.iter()
            .map(|(n, r)| ((*n).to_owned(), r.clone()))
            .collect()
    };

    assert_eq!(
        listed(json!({"held": null, "min_rating": 8.0})).await,
        named(&[("Harbor Lights", json!(8.3)), ("Pier Nine", json!(8.0))])
    );
    assert_eq!(
        listed(json!({"held": null, "min_rating": 8.3})).await,
        named(&[("Harbor Lights", json!(8.3))]),
        "at the rating itself"
    );
    assert_eq!(
        listed(json!({"held": null})).await.len(),
        4,
        "no lowest rating: every Title, unrated too"
    );
    assert_eq!(
        listed(json!({"held": null, "min_rating": 0})).await.len(),
        3,
        "an unrated Title is below every rating"
    );
}

/// One episode of a held show: its stored state, its air date and whether a file holds it.
#[derive(Clone)]
struct Episode {
    season: u32,
    number: u32,
    state: PartState,
    air: &'static str,
    held: bool,
}

const AIRED: &str = "2001-01-01";
const TO_COME: &str = "2999-01-01";

/// `count` episodes of season 1 from `from`, all alike.
fn episodes(
    from: u32,
    count: u32,
    state: PartState,
    air: &'static str,
    held: bool,
) -> Vec<Episode> {
    (from..from + count)
        .map(|number| Episode {
            season: 1,
            number,
            state,
            air,
            held,
        })
        .collect()
}

/// #2022, statement 1.11: Complete is the card's count, every Part out held: a show's every
/// episode out, wanted or not. A show nobody asked more of, holding 7 of 20 aired episodes, is
/// Incomplete, though its unheld episodes are `skipped`.
#[tokio::test]
async fn complete_is_every_part_out_held_wanted_or_not() {
    use PartState::{Available, Missing, Skipped, Unreleased};
    let mut world = World::new();
    let library: Library = serde_json::from_value(json!({"media_paths": [
        {"id": "shows", "path": "/shows", "placement": [{"kind": "show"}]},
    ]}))
    .unwrap();
    let library = Arc::new(BTreeMap::from([(LibraryId::new(Library::ID), library)]));
    world.library_config = LibraryConfig::new(watch::channel(library).1);
    let shows: [(&str, Vec<Episode>); 4] = [
        // Held by a scan with no Want: 4 `available`, 3 held under a `skipped` state (#2014).
        (
            "Kestrel Bay",
            [
                episodes(1, 4, Available, AIRED, true),
                episodes(5, 3, Skipped, AIRED, true),
                episodes(8, 13, Skipped, AIRED, false),
            ]
            .concat(),
        ),
        // Every aired episode held; two to come and an aired special nobody wants.
        (
            "Marrow Lane",
            [
                episodes(1, 3, Available, AIRED, true),
                episodes(4, 2, Skipped, TO_COME, false),
                vec![Episode {
                    season: 0,
                    number: 1,
                    state: Skipped,
                    air: AIRED,
                    held: false,
                }],
            ]
            .concat(),
        ),
        // Wanted: every aired episode held, one still to come.
        (
            "Pine Hollow",
            [
                episodes(1, 2, Available, AIRED, true),
                episodes(3, 1, Unreleased, TO_COME, false),
            ]
            .concat(),
        ),
        // Wanted: one aired episode still missing.
        (
            "Rook Hill",
            [
                episodes(1, 2, Available, AIRED, true),
                episodes(3, 1, Missing, AIRED, false),
            ]
            .concat(),
        ),
    ];
    world
        .store
        .call(move |c| {
            for (name, episodes) in shows {
                let ids = ExternalIds::default();
                let (title, _) = want::title_for(c, Kind::Show, name, Some(2001), &ids)?.unwrap();
                for episode in episodes {
                    let at = PartNumber {
                        season: episode.season,
                        number: episode.number,
                    };
                    let part = want::show_part(c, &title, &FileNumbering::Numbered(at))?;
                    want::set_part_state(c, &part, episode.state)?;
                    c.execute(
                        "UPDATE part SET body = json_set(body, '$.release_dates.air', ?2)
                         WHERE id = ?1",
                        (&part, episode.air),
                    )?;
                    if !episode.held {
                        continue;
                    }
                    let file = NewMediaFile {
                        part_id: part,
                        media_path_id: MediaPathId::new("shows"),
                        path: LibraryPath::new(format!("{name}/{}x{}.mkv", at.season, at.number)),
                        bytes: 10,
                        quality: Quality::default(),
                        revision: Revision::default(),
                        unchecked: None,
                        judged_bytes: None,
                        header: Default::default(),
                        tracks: None,
                        piece: None,
                    };
                    media_file::record(c, &file)?;
                }
            }
            Ok(())
        })
        .await
        .unwrap();
    let listed = async |input: Value| -> (Vec<(String, Value, Value)>, Value) {
        let listed = call(&world, input).await;
        let items = (listed["items"].as_array().unwrap().iter())
            .map(|item| {
                let name = item["title"]["name"].as_str().unwrap().to_owned();
                (
                    name,
                    item["parts_available"].clone(),
                    item["parts_out_all"].clone(),
                )
            })
            .collect();
        (items, listed["total"].clone())
    };
    let counted = |name: &str, held: u32, out: u32| (name.to_owned(), json!(held), json!(out));

    assert_eq!(
        listed(json!({"complete": false})).await,
        (
            vec![counted("Kestrel Bay", 7, 20), counted("Rook Hill", 2, 3)],
            json!(2)
        ),
        "held short of every episode out"
    );
    assert_eq!(
        listed(json!({"complete": true})).await,
        (
            vec![counted("Marrow Lane", 3, 3), counted("Pine Hollow", 2, 2)],
            json!(2)
        ),
        "held every episode out"
    );
}

/// #2658: `released` sorts newest first by the day a Title first came out, a show by its first
/// episode however new its latest, a special aside; a Title with no date last.
///
/// Mutation: the latest day in place of the earliest: the show, its newest episode this year,
/// sorts first.
#[tokio::test]
async fn released_sorts_by_the_first_day_out() {
    let world = World::new();
    let dated = |title: &str, season: Option<u32>, number: Option<u32>, day: &str| {
        let (title, day) = (title.to_owned(), day.to_owned());
        world.store.call(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.release_dates.air', ?3)
                 WHERE title_id = (SELECT id FROM title WHERE json_extract(body, '$.name') = ?1)
                   AND json_extract(body, '$.season') IS ?2
                   AND coalesce(json_extract(body, '$.number'), 0) = coalesce(?4, 0)",
                rusqlite::params![title, season, day, number],
            )?;
            Ok(())
        })
    };
    for name in ["Copper Film", "Early Film", "Undated Film"] {
        world
            .matched_film(name, 2023, "hd", PartState::Missing, Some(120))
            .await;
    }
    world
        .matched_show(
            "Lantern Show",
            2023,
            "hd",
            &[(0, 1), (1, 1), (1, 2)],
            Some(45),
        )
        .await;
    dated("Copper Film", None, None, "2023-03-01")
        .await
        .unwrap();
    dated("Early Film", None, None, "2023-01-10").await.unwrap();
    dated("Lantern Show", Some(0), Some(1), "2001-01-01")
        .await
        .unwrap();
    dated("Lantern Show", Some(1), Some(1), "2023-02-01")
        .await
        .unwrap();
    dated("Lantern Show", Some(1), Some(2), "2026-12-01")
        .await
        .unwrap();

    let listed = call(&world, json!({"held": null, "sort": "released"})).await;
    let names: Vec<&str> = (listed["items"].as_array().unwrap().iter())
        .map(|item| item["title"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["Copper Film", "Lantern Show", "Early Film", "Undated Film"]
    );
}

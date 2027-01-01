//! Every page serves a Want's one word, worked out with what only a read for a page knows:
//! the Indexers, the Media paths and the held files.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, LibraryId, MediaPathId, WantId};
use bowerbird_core::plugin::{IndexerProtocol, StorageProbe};
use bowerbird_core::{EventBus, Library, PartState, Registry, WantState, WarningKind};
use bowerbird_engine::{Indexers, Plugins};
use bowerbird_library::{LibraryConfig, media_path_storage};
use bowerbird_profiles::Profiles;
use bowerbird_wants::{want, warning};
use common::{World, call, levels};
use serde_json::{Value, json};

fn profiles() -> Profiles {
    common::profiles(json!({ "hd": levels(&["1080p"]), "up": levels(&["1080p", "720p"]) }))
}

/// A file below the top Level, a cam and a file meeting no Level want better. None keeps a
/// Want open.
#[tokio::test]
async fn title_read_counts_held_files_a_better_release_would_replace() {
    let world = World::new();
    let registry = every_registry(&world, removable(Arc::new(AtomicBool::new(false))));
    let show = world
        .matched_show(
            "Ferrowind",
            2021,
            "up",
            &[(1, 1), (1, 2), (1, 3), (1, 4)],
            None,
        )
        .await;
    set_state(&world, &show.id, PartState::Available).await;
    let title_id = show.title.id.clone();
    world
        .store
        .call(move |c| {
            let parts = want::parts(c, &title_id)?;
            for (part, source, resolution) in [
                (&parts[0], "web_dl", "1080p"),
                (&parts[1], "web_dl", "720p"),
                (&parts[2], "cam", "1080p"),
                (&parts[3], "web_dl", "480p"),
            ] {
                let quality = format!(
                    r#"{{"source":"{source}","resolution":"{resolution}","modifier":null,"three_d":false,"interlaced":false}}"#
                );
                let path = format!("Ferrowind/{}.mkv", part.id);
                common::hold(c, &part.id, "films", &path, 4, &quality)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let got = call(&registry, "title_read", json!({"want_id": show.id})).await;
    let progress = &got["want"]["progress"];
    assert_eq!(progress["available"], 4, "{got}");
    assert_eq!(progress["wants_better"], 3, "{got}");
    assert_eq!(got["want"]["state"], "may_return", "{got}");
}

/// Each listed Want's name and state.
async fn listed(registry: &Registry, input: Value) -> Vec<(String, String)> {
    let answer = call(registry, "title_list_wanted", input).await;
    let items = answer["items"].as_array().unwrap();
    assert_eq!(answer["total"], items.len(), "{answer}");
    items
        .iter()
        .map(|want| {
            let name = want["title"]["name"].as_str().unwrap().to_owned();
            (name, want["state"].as_str().unwrap().to_owned())
        })
        .collect()
}

async fn set_state(world: &World, want_id: &WantId, state: PartState) {
    let want_id = want_id.clone();
    world
        .store
        .call(move |c| {
            let title_id = want::get(c, &want_id)?.title.id;
            for part in want::parts(c, &title_id)? {
                want::set_part_state(c, &part.id, state)?;
            }
            want::fulfill(c, &title_id)?;
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn title_list_wanted_hides_done_and_canceled_unless_named() {
    let world = World::new();
    let registry = world.registry(&profiles());
    let mut ids = Vec::new();
    for (name, state) in [
        ("Quillon", PartState::Missing),
        ("Brasswick", PartState::Unreleased),
        ("Tollmere", PartState::Missing),
        ("Ostrava Nine", PartState::Missing),
    ] {
        let (want, _) = world.matched_film(name, 2019, "hd", state, None).await;
        ids.push(want.id);
    }
    set_state(&world, &ids[2], PartState::Available).await;
    let id = ids[3].clone();
    (world.store)
        .call(move |c| want::cancel(c, &EventBus::default(), &id, "local"))
        .await
        .unwrap();
    let show = world
        .matched_show("Ferrowind", 2021, "hd", &[(1, 1), (1, 2)], None)
        .await;
    set_state(&world, &show.id, PartState::Available).await;

    let open = [
        ("Quillon", "missing"),
        ("Brasswick", "unreleased"),
        ("Ferrowind", "may_return"),
    ];
    let owned = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        let pairs = pairs.iter();
        pairs
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect()
    };
    assert_eq!(listed(&registry, json!({})).await, owned(&open));
    let every = json!({"states": every_state()});
    let answer = call(&registry, "title_list_wanted", every.clone()).await;
    let counted: u64 = (answer["by_state"].as_array().unwrap().iter())
        .map(|row| row["wants"].as_u64().unwrap())
        .sum();
    assert_eq!(answer["total"], counted, "{answer}");
    let mut all = open.to_vec();
    all.extend([("Tollmere", "available"), ("Ostrava Nine", "canceled")]);
    assert_eq!(listed(&registry, every).await, owned(&all), "the order");
    let only = json!({"states": ["available"]});
    assert_eq!(
        listed(&registry, only).await,
        owned(&[("Tollmere", "available")])
    );
}

/// The Indexers in Config, the one fake taken away once `removed` is set.
fn removable(removed: Arc<AtomicBool>) -> Arc<Indexers> {
    let feed: Arc<dyn IndexerProtocol> = FakeFeed::finding(Vec::new());
    Arc::new(move || {
        let mut all = BTreeMap::new();
        if !removed.load(Ordering::SeqCst) {
            all.insert(IndexerId::new("fake"), Arc::clone(&feed));
        }
        all
    })
}

#[tokio::test]
async fn with_its_only_tracker_removed_a_want_reads_no_tracker_until_nothing_is_to_search() {
    let world = World::new();
    let removed = Arc::new(AtomicBool::new(false));
    let registry = every_registry(&world, removable(Arc::clone(&removed)));
    let show = world
        .matched_show("Ferrowind", 2021, "hd", &[(1, 1)], None)
        .await;
    let state = async || {
        let got = call(&registry, "title_read", json!({"want_id": show.id})).await;
        got["want"]["state"].as_str().unwrap().to_owned()
    };
    assert_eq!(state().await, "missing");
    removed.store(true, Ordering::SeqCst);
    assert_eq!(state().await, "no_tracker");
    set_state(&world, &show.id, PartState::Available).await;
    assert_eq!(state().await, "may_return", "nothing to search");
    let title_id = show.title.id.clone();
    world
        .store
        .call(move |c| {
            let part = &want::parts(c, &title_id)?[0];
            let quality = r#"{"source":"web_dl","resolution":"480p","modifier":null,"three_d":false,"interlaced":false}"#;
            common::hold(c, &part.id, "films", "Ferrowind/e1.mkv", 4, quality)?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(
        state().await,
        "no_tracker",
        "a file meeting no level is searched for"
    );
}

/// One per Release name, any case, and only those refused for a missing Part.
#[tokio::test]
async fn refusals_counts_names_refused_for_missing_parts() {
    let world = World::new();
    let show = world
        .matched_show("Ferrowind", 2021, "hd", &[(1, 1), (1, 2)], None)
        .await;
    let title_id = show.title.id.clone();
    let refusals = world
        .store
        .call(move |c| {
            let parts = want::parts(c, &title_id)?;
            want::set_part_state(c, &parts[1].id, PartState::Available)?;
            c.execute(
                "INSERT INTO job (id, title_id, body) VALUES ('job_1', ?1, '{}')",
                [&title_id],
            )?;
            for (id, part, name) in [
                ("refusal_1", &parts[0].id, "Ferrowind.S01E01.1080p-GRP"),
                ("refusal_2", &parts[0].id, "ferrowind.s01e01.1080p-grp"),
                ("refusal_3", &parts[1].id, "Ferrowind.S01E02.1080p-GRP"),
            ] {
                let body = json!({ "release_name": name }).to_string();
                c.execute(
                    "INSERT INTO refusal (id, part_id, job_id, body) VALUES (?1, ?2, 'job_1', ?3)",
                    (id, part, body),
                )?;
            }
            let mut wants = [bowerbird_core::WantDetail::from(
                want::of_title(c, &title_id)?.unwrap(),
            )];
            want::with_refusals(c, &mut wants)?;
            Ok(wants[0].refusals)
        })
        .await
        .unwrap();
    assert_eq!(refusals, 1);
}

/// `films` takes films and `vault` nothing: a show has no place, and a film goes to `vault`
/// only when picked there.
fn films_and_vault(world: &World) -> LibraryConfig {
    let library: Library = serde_json::from_value(json!({"media_paths": [
        {"id": "films", "path": world.path("films"), "films": true},
        {"id": "vault", "path": world.path("vault")},
    ]}))
    .unwrap();
    let libraries = Arc::new(BTreeMap::from([(LibraryId::new(Library::ID), library)]));
    LibraryConfig::new(tokio::sync::watch::channel(libraries).1)
}

/// Records a probe of `media_path` as the worker does.
async fn probed(world: &World, media_path: &str, read_only: bool) {
    let id = MediaPathId::new(media_path);
    let path = world.path(media_path);
    let probe = StorageProbe {
        filesystem: "zfs".into(),
        methods: Vec::new(),
        fell_back: Vec::new(),
        read_only,
        denied: None,
        cannot_move: None,
    };
    world
        .store
        .call(move |c| media_path_storage::record(c, &id, &path, &Ok(probe)))
        .await
        .unwrap();
}

/// The store's, the engine's and the metadata area's operations, as the binary has them.
fn every_registry(world: &World, indexers: Arc<Indexers>) -> Registry {
    let plugins = Plugins {
        indexers: Arc::clone(&indexers),
        profiles: profiles(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins.clone());
    let served = want::Served {
        unplaceable_of: media_path_storage::unplaceable_of(
            world.library_config.clone(),
            world.mode,
        ),
        has_indexer: bowerbird_engine::has_indexer(Arc::clone(&indexers)),
        is_searched: bowerbird_engine::is_searched(Arc::clone(&indexers)),
        judged_of: bowerbird_engine::judged_of(profiles()),
    };
    let mut registry = Registry::default();
    bowerbird_wants::register(
        &mut registry,
        &world.store,
        &world.bus,
        &profiles(),
        world.library_config.config(),
        &served,
        &bowerbird_engine::tracker_order_of(indexers),
        &bowerbird_wants::testing::default_languages(),
        &bowerbird_wants::testing::no_ask_again(),
        &bowerbird_wants::testing::no_match_at(),
        &bowerbird_wants::testing::no_search_at(),
        &bowerbird_library::media_file::adopt_kept_of(world.library_config.clone()),
        &bowerbird_wants::testing::no_picks(),
        &bowerbird_wants::testing::no_remove_refused(),
        &bowerbird_settings::testing::no_files(),
    )
    .unwrap();
    let config = bowerbird_settings::testing::no_config(&world.store);
    bowerbird_engine::register(&mut registry, &engine, &world.store, &config).unwrap();
    bowerbird_metadata::register(
        &mut registry,
        &plugins.metadata_source,
        &world.store,
        &world.bus,
        &world.library_config,
        &bowerbird_http::cache::Caches::new(world.path("cache")),
        &served,
        world.mode,
        &bowerbird_wants::testing::no_refresh_queue(),
    )
    .unwrap();
    registry
}

/// The word for `want` from title_list_wanted, title_read's Want by want_id and by title_id, title_list,
/// metadata_search, warning_list's and warning_get's `title_want` and title_create, in that order.
async fn words_of(registry: &Registry, want: &bowerbird_core::Want) -> Vec<Value> {
    let every = json!({"states": ["missing", "no_tracker", "read_only", "no_place", "available"]});
    let listed = call(registry, "title_list_wanted", every).await;
    let got = call(registry, "title_read", json!({"want_id": want.id})).await;
    let title = call(registry, "title_read", json!({"title_id": want.title.id})).await;
    let titles = call(registry, "title_list", json!({"held": null})).await;
    let search = json!({"name": want.title.name, "local": true});
    let found = call(registry, "metadata_search", search).await;
    let one = |items: &Value, id: &dyn Fn(&Value) -> &Value, of: &str| -> Value {
        let items = items.as_array().unwrap();
        items.iter().find(|item| id(item) == of).unwrap().clone()
    };
    let title_id = want.title.id.as_str();
    let warnings = call(registry, "warning_list", json!({})).await;
    let warning = one(&warnings["items"], &|item| &item["title"]["id"], title_id);
    let warned = call(
        registry,
        "warning_get",
        json!({"warning_id": warning["id"]}),
    )
    .await;
    let ask = json!({"kind": want.title.kind, "name": want.title.name, "year": want.title.year});
    // A write: title_create reopens a Canceled Want, so no Want here may be Canceled.
    let added = call(registry, "title_create", ask).await;
    vec![
        one(&listed["items"], &|item| &item["id"], want.id.as_str())["state"].clone(),
        got["want"]["state"].clone(),
        title["want"]["state"].clone(),
        title["want_state"].clone(),
        one(&titles["items"], &|item| &item["title"]["id"], title_id)["want_state"].clone(),
        one(
            &found["titles"],
            &|item| &item["known"]["title_id"],
            title_id,
        )["known"]["want_state"]
            .clone(),
        warning["title_want"]["state"].clone(),
        warned["title_want"]["state"].clone(),
        added["state"].clone(),
    ]
}

/// A Tracker with a Feed alone may still bring it, so it reads Missing, and says that nothing
/// is searched.
#[tokio::test]
async fn a_want_only_a_feed_brings_reads_missing_and_not_searched() {
    let world = World::new();
    let feed_only = Arc::new(FakeFeed {
        has_feed: true,
        feed_only: true,
        ..FakeFeed::default()
    });
    let registry = every_registry(&world, common::indexers(vec![("feed", feed_only as _)]));
    let (want, _) = world
        .matched_film("Quillon", 2019, "hd", PartState::Missing, None)
        .await;
    let got = call(&registry, "title_read", json!({"want_id": want.id})).await;
    let want = &got["want"];
    assert_eq!(want["state"], "missing", "{got:#}");
    assert_eq!(want["not_searched"], "no_tracker", "{got:#}");
}

/// A canceled Want's search result offers the Scope its page's Ask again asks for.
#[tokio::test]
async fn a_canceled_wants_search_result_offers_its_ask_again() {
    let world = World::new();
    let registry = every_registry(&world, removable(Arc::new(AtomicBool::new(false))));
    let show = world
        .matched_show("Ferrowind", 2021, "hd", &[(1, 1), (2, 1)], None)
        .await;
    call(
        &registry,
        "title_cancel",
        json!({"title_id": show.title.id}),
    )
    .await;
    let got = call(&registry, "title_read", json!({"want_id": show.id})).await;
    assert!(got["want"]["ask_again"].is_object(), "{got}");

    let search = json!({"name": "Ferrowind", "local": true});
    let found = call(&registry, "metadata_search", search).await;
    let known = &found["titles"][0]["known"];
    assert_eq!(known["want_state"], "canceled", "{found}");
    assert_eq!(known["ask_again"], got["want"]["ask_again"], "{found}");
}

/// The Title, Warning and title_create answers read the same word as title_list_wanted and title_read.
#[tokio::test]
async fn every_operation_serving_a_want_gives_it_the_same_word() {
    let mut world = World::with_media_paths(|dir| {
        vec![("films", dir.join("films")), ("vault", dir.join("vault"))]
    });
    world.library_config = films_and_vault(&world);
    let removed = Arc::new(AtomicBool::new(false));
    let registry = every_registry(&world, removable(Arc::clone(&removed)));
    probed(&world, "films", false).await;
    probed(&world, "vault", true).await;
    let mut wants = Vec::new();
    for name in ["Quillon", "Brasswick", "Tollmere"] {
        let (want, _) = world
            .matched_film(name, 2019, "hd", PartState::Missing, None)
            .await;
        wants.push(want);
    }
    set_state(&world, &wants[1].id, PartState::Available).await;
    let vaulted = wants[2].title.id.clone();
    world
        .store
        .call(move |c| want::pick_media_path_unless_picked(c, &vaulted, &MediaPathId::new("vault")))
        .await
        .unwrap();
    wants.push(
        world
            .matched_show("Ferrowind", 2021, "hd", &[(1, 1)], None)
            .await,
    );
    let titles: Vec<_> = wants.iter().map(|want| want.title.id.clone()).collect();
    world
        .store
        .call(move |c| {
            for title_id in titles {
                let part_ids = vec![want::parts(c, &title_id)?[0].id.clone()];
                let gone = warning::NewWarning {
                    part_ids,
                    ..warning::NewWarning::new(
                        WarningKind::FileGone,
                        warning::Subject::Title(title_id),
                        "gone".into(),
                    )
                };
                warning::raise(c, &gone)?;
            }
            Ok(())
        })
        .await
        .unwrap();

    let words = async |expected: [&str; 4]| {
        for (want, word) in wants.iter().zip(expected) {
            let name = &want.title.name;
            assert_eq!(
                words_of(&registry, want).await,
                vec![json!(word); 9],
                "{name}"
            );
        }
    };
    words(["missing", "available", "read_only", "no_place"]).await;
    let got = call(&registry, "title_read", json!({"want_id": wants[2].id})).await;
    let title = call(
        &registry,
        "title_read",
        json!({"title_id": wants[2].title.id}),
    )
    .await;
    assert_eq!(got["want"]["read_only_media_path"], "vault");
    assert_eq!(title["want"]["read_only_media_path"], "vault");

    removed.store(true, Ordering::SeqCst);
    words(["no_tracker", "available", "no_tracker", "no_tracker"]).await;
}

fn every_state() -> Vec<&'static str> {
    WantState::ALL.iter().map(|state| state.as_str()).collect()
}

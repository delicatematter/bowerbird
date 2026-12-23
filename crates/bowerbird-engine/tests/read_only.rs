//! A Media path the probe found read-only: nothing is added or searched for a Title placed there,
//! until a probe finds it writable again (#523). CI runs as media path, where a directory's mode
//! does not stop writes, so each test records the probe's result rather than running it.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bowerbird_core::LibraryPath;
use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{JobId, MediaPathId, ProfileId, TitleId, WarningId};
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadFile, IndexerProtocol, Placed, PlacementMethod,
    Placer, Retire, SourcePath, StorageProbe,
};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, Event, ExternalIds, Kind, OperationError, PartState, Registry,
    Release, Want, WarningAnswer, WarningKind,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_files::placer::PlacementError;
use bowerbird_library::media_file::{self, NewMediaFile};
use bowerbird_library::media_path_storage;
use bowerbird_wants::{want, warning};
use common::{World, release_from};
use futures::future::BoxFuture;
use serde_json::{Value, json};

fn probe(read_only: bool) -> StorageProbe {
    StorageProbe {
        filesystem: "zfs".into(),
        methods: if read_only {
            Vec::new()
        } else {
            vec![PlacementMethod::Copy]
        },
        fell_back: Vec::new(),
        read_only,
    }
}

/// Records what a probe of `media_path` at `path` found, as the worker does; returns the Events.
async fn probed(world: &World, media_path: &str, read_only: bool) -> Vec<Event> {
    let (id, path) = (MediaPathId::new(media_path), world.path(media_path));
    world
        .store
        .call(move |c| media_path_storage::record(c, &id, &path, &Ok(probe(read_only))))
        .await
        .unwrap()
        .into_iter()
        .map(|logged| logged.event)
        .collect()
}

fn hd() -> bowerbird_profiles::Profiles {
    common::profiles(json!({"hd": {
        "levels": [{"resolution": "1080p"}],
    }}))
}

fn engine(world: &World, feed: &Arc<FakeFeed>) -> Engine {
    let indexer: Arc<dyn IndexerProtocol> = feed.clone();
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", indexer)]),
        profiles: hd(),
        ..world.plugins()
    };
    world.engine(world.settings(), plugins)
}

async fn want_add(
    registry: &Registry,
    input: Value,
) -> Result<Value, bowerbird_core::OperationError> {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    registry.call(context, "want_add", input).await
}

#[tokio::test]
async fn a_want_for_a_read_only_media_path_is_refused_with_its_name() {
    let world = World::with_media_paths(|dir| {
        vec![("films", dir.join("films")), ("more", dir.join("more"))]
    });
    let registry = world.registry(&hd());
    probed(&world, "films", true).await;

    let refused = want_add(&registry, json!({"kind": "film", "name": "Dune"}))
        .await
        .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict);
    let films = world.path("films");
    assert!(
        refused.message.contains("media path films")
            && refused.message.contains(&*films.to_string_lossy()),
        "{refused:?}"
    );
    let wants = world
        .store
        .call(|c| {
            let served = bowerbird_wants::testing::served();
            bowerbird_wants::want::list(
                c,
                None,
                None,
                Default::default(),
                &served,
                &Default::default(),
                0,
                10,
            )
        })
        .await
        .unwrap();
    assert_eq!(wants.total, 0, "nothing was added");

    // Picked into a writable Media path it is added; moved by a later pick to the read-only one,
    // refused.
    want_add(
        &registry,
        json!({"kind": "film", "name": "Dune", "media_path_id": "more"}),
    )
    .await
    .unwrap();
    let moved = want_add(
        &registry,
        json!({"kind": "film", "name": "Dune", "media_path_id": "films"}),
    )
    .await
    .unwrap_err();
    assert!(moved.message.contains("media path films"), "{moved:?}");

    probed(&world, "films", false).await;
    want_add(
        &registry,
        json!({"kind": "film", "name": "Arrival", "year": 2016}),
    )
    .await
    .unwrap();
}

/// #2127: a default takes a Title no rule takes, and is refused read-only like any other.
#[tokio::test]
async fn a_want_for_a_read_only_default_is_refused_with_its_name() {
    let mut world = World::with_media_paths(|dir| {
        vec![("films", dir.join("films")), ("more", dir.join("more"))]
    });
    let mut items =
        (*common::library(&[("films", world.path("films")), ("more", world.path("more"))])).clone();
    for library in items.values_mut() {
        library.media_paths[0].placement = Vec::new();
        library.default_for_films = Some(MediaPathId::new("more"));
        library.default_for_shows = Some(MediaPathId::new("more"));
    }
    world.library_config =
        bowerbird_library::LibraryConfig::new(tokio::sync::watch::channel(Arc::new(items)).1);
    let registry = world.registry(&hd());
    probed(&world, "more", true).await;

    let refused = want_add(&registry, json!({"kind": "film", "name": "Paper Lanterns"}))
        .await
        .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict);
    assert!(refused.message.contains("media path more"), "{refused:?}");

    probed(&world, "more", false).await;
    want_add(&registry, json!({"kind": "film", "name": "Paper Lanterns"}))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_read_only_media_path_holds_back_jobs_until_a_probe_can_write() {
    let world = World::new();
    let feed = FakeFeed::new(false);
    let engine = engine(&world, &feed);
    let (want, _) = world
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    probed(&world, "films", true).await;

    let refused = engine.search(want.id.clone()).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict);
    assert!(refused.message.contains("media path films"), "{refused:?}");
    engine.pace_at(common::now()).await;
    engine.tick().await.unwrap();
    assert_eq!(feed.searches(), 0, "nothing was searched");
    let jobs: i64 = world
        .store
        .call(|c| Ok(c.query_row("SELECT count(*) FROM job", [], |r| r.get(0))?))
        .await
        .unwrap();
    assert_eq!(jobs, 0);
    let raised = world.open_warnings(WarningKind::ReadOnly).await;
    assert_eq!(
        raised.len(),
        1,
        "one per Media path, however often unplaceable"
    );
    assert_eq!(raised[0].media_path_id, Some(MediaPathId::new("films")));

    // Still read-only at the next probe: the Warning stays as it is.
    assert!(probed(&world, "films", true).await.is_empty());
    assert_eq!(world.open_warnings(WarningKind::ReadOnly).await.len(), 1);

    let closed = probed(&world, "films", false).await;
    assert!(
        matches!(&closed[..], [Event::WarningClosed { warning }] if warning.kind == WarningKind::ReadOnly),
        "{closed:?}"
    );
    assert!(world.open_warnings(WarningKind::ReadOnly).await.is_empty());
    engine.pace_at(common::now()).await;
    engine.tick().await.unwrap();
    assert_eq!(feed.searches(), 1, "it searches once writable");
}

#[tokio::test]
async fn each_read_only_media_path_has_its_warning_from_the_probe_and_a_read_raises_none() {
    let world = World::with_media_paths(|dir| {
        ["films", "shows", "standup"]
            .map(|media_path| (media_path, dir.join(media_path)))
            .to_vec()
    });
    let feed = FakeFeed::new(false);
    let engine = engine(&world, &feed);
    let mut registry = world.registry(&hd());
    bowerbird_engine::register(&mut registry, &engine, &world.store).unwrap();
    let (want, _) = world
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    for media_path in ["films", "shows", "standup"] {
        let raised = probed(&world, media_path, true).await;
        assert!(
            matches!(&raised[..], [Event::WarningRaised { warning }] if warning.media_path_id == Some(MediaPathId::new(media_path))),
            "{raised:?}"
        );
    }
    let open = world.open_warnings(WarningKind::ReadOnly).await;
    assert_eq!(open.len(), 3);
    // Kept, so a read that raised Warnings would raise it again.
    let films = open
        .iter()
        .find(|w| w.media_path_id == Some(MediaPathId::new("films")));
    let (bus, id) = (world.bus.clone(), films.unwrap().id.clone());
    world
        .store
        .call(move |c| {
            warning::answer(
                c,
                &bus,
                &id,
                WarningAnswer::Keep,
                None,
                bowerbird_profiles::Profiles::shipped().default_profile(),
                &want::all_placeable(),
                &media_path_storage::keep_read_only(),
                "someone",
            )
        })
        .await
        .unwrap();

    let mut events = world.bus.subscribe();
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let planned = registry
        .call(
            context,
            "want_search",
            json!({"want_id": want.id, "plan": true}),
        )
        .await
        .unwrap();
    // #766: a plan answers why it would search nothing, never a conflict a page must hide.
    assert_eq!(
        (&planned["part_ids"], &planned["not_searched"]),
        (&json!([]), &json!("read_only")),
        "{planned}"
    );
    assert!(events.try_recv().is_err(), "a plan logs nothing");
    assert_eq!(world.open_warnings(WarningKind::ReadOnly).await.len(), 2);
}

#[tokio::test]
async fn a_kept_read_only_warning_stays_closed_until_the_root_turns_read_only_again() {
    let world = World::new();
    probed(&world, "films", true).await;
    let open = world.open_warnings(WarningKind::ReadOnly).await;
    assert_eq!(open[0].answers, vec![WarningAnswer::Keep]);
    let bus = world.bus.clone();
    let id = open[0].id.clone();
    world
        .store
        .call(move |c| {
            warning::answer(
                c,
                &bus,
                &id,
                WarningAnswer::Keep,
                None,
                bowerbird_profiles::Profiles::shipped().default_profile(),
                &want::all_placeable(),
                &media_path_storage::keep_read_only(),
                "someone",
            )
        })
        .await
        .unwrap();
    assert!(world.open_warnings(WarningKind::ReadOnly).await.is_empty());

    // Probed again, as every ten minutes and at each start: still read-only, still kept.
    assert!(probed(&world, "films", true).await.is_empty());
    assert!(world.open_warnings(WarningKind::ReadOnly).await.is_empty());

    probed(&world, "films", false).await;
    probed(&world, "films", true).await;
    assert_eq!(world.open_warnings(WarningKind::ReadOnly).await.len(), 1);
}

async fn keep(world: &World) {
    let open = world.open_warnings(WarningKind::ReadOnly).await;
    let (bus, id) = (world.bus.clone(), open[0].id.clone());
    world
        .store
        .call(move |c| {
            warning::answer(
                c,
                &bus,
                &id,
                WarningAnswer::Keep,
                None,
                bowerbird_profiles::Profiles::shipped().default_profile(),
                &want::all_placeable(),
                &media_path_storage::keep_read_only(),
                "someone",
            )
        })
        .await
        .unwrap();
}

/// A mount that comes up late at boot fails the first probe; the `keep` outlives it (#799).
#[tokio::test]
async fn a_kept_read_only_warning_stays_closed_across_a_probe_error() {
    let world = World::new();
    probed(&world, "films", true).await;
    keep(&world).await;
    let (id, path) = (MediaPathId::new("films"), world.path("films"));
    let failed = world
        .store
        .call(move |c| media_path_storage::record(c, &id, &path, &Err("not mounted".into())))
        .await
        .unwrap();
    assert!(failed.is_empty(), "{failed:?}");
    assert!(probed(&world, "films", true).await.is_empty());
    assert!(world.open_warnings(WarningKind::ReadOnly).await.is_empty());
}

/// A store from before #793 holds a read-only probe and no Warning; so does a Media path
/// removed (its Warning closed) and added again. The next read-only probe raises one (#799).
#[tokio::test]
async fn a_read_only_media_path_with_no_warning_and_no_keep_gets_one() {
    let world = World::new();
    probed(&world, "films", true).await;
    world
        .store
        .call(|c| Ok(c.execute("DELETE FROM warning", [])?))
        .await
        .unwrap();
    let raised = probed(&world, "films", true).await;
    assert!(
        matches!(&raised[..], [Event::WarningRaised { .. }]),
        "{raised:?}"
    );
}

/// `(state, read_only_media_path)` as `want_list`, `want_get`, `title_get` and `title_list` give
/// them; `title_list` serves no Media path.
async fn want_words(registry: &Registry, want: &Want) -> Vec<(Value, Value)> {
    let call = |name: &'static str, input: Value| async move {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        registry.call(context, name, input).await.unwrap()
    };
    let listed = call("want_list", json!({})).await;
    let got = call("want_get", json!({"want_id": want.id})).await;
    let title = call("title_get", json!({"title_id": want.title.id})).await;
    let titles = call("title_list", json!({"held": null})).await;
    vec![
        (
            listed["items"][0]["state"].clone(),
            listed["items"][0]["read_only_media_path"].clone(),
        ),
        (
            got["want"]["state"].clone(),
            got["want"]["read_only_media_path"].clone(),
        ),
        (
            title["want"]["state"].clone(),
            title["read_only_media_path"].clone(),
        ),
        (titles["items"][0]["want_state"].clone(), Value::Null),
    ]
}

#[tokio::test]
async fn a_want_whose_media_path_turned_read_only_reads_read_only_until_it_can_write() {
    let world = World::new();
    let feed = FakeFeed::new(false);
    let engine = engine(&world, &feed);
    let mut registry = world.registry(&hd());
    bowerbird_library::register(
        &mut registry,
        &world.store,
        &world.bus,
        &world.library_config,
        engine.library_scan(),
        &Default::default(),
        &bowerbird_wants::testing::no_remove_refused(),
        &engine.facts_of(),
    )
    .unwrap();
    bowerbird_engine::register(&mut registry, &engine, &world.store).unwrap();
    let (want, _) = world
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    probed(&world, "films", false).await;
    let missing = (json!("missing"), Value::Null);
    assert_eq!(want_words(&registry, &want).await, vec![missing.clone(); 4]);

    probed(&world, "films", true).await;
    let read_only = (json!("read_only"), json!("films"));
    let mut expected = vec![read_only.clone(); 3];
    expected.push((json!("read_only"), Value::Null));
    assert_eq!(want_words(&registry, &want).await, expected);
    engine.pace_at(common::now()).await;
    engine.tick().await.unwrap();
    assert_eq!(feed.searches(), 0, "no Job for it");

    probed(&world, "films", false).await;
    assert_eq!(want_words(&registry, &want).await, vec![missing; 4]);
}

fn release(name: &str) -> Release {
    common::release_from("fake", name)
}

#[tokio::test]
async fn a_job_started_before_its_media_path_turned_read_only_downloads_nothing() {
    let world = World::new();
    let feed = FakeFeed::new(false);
    feed.find(vec![release("Dune.2021.1080p.WEB-DL.x264-GRP")]);
    let engine = engine(&world, &feed);
    let (want, _) = world
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    probed(&world, "films", false).await;
    engine.search(want.id.clone()).await.unwrap();

    probed(&world, "films", true).await;
    engine.tick().await.unwrap();
    assert_eq!(feed.searches(), 1);
    assert!(world.client.added().is_empty(), "no download started");

    probed(&world, "films", false).await;
    engine.tick().await.unwrap();
    assert_eq!(world.client.added().len(), 1);
}

/// A Title with no Want whose film file went from `media_path`, with its open `file_gone`
/// Warning.
async fn gone_from(world: &World, name: &str, media_path: &str) -> (TitleId, WarningId) {
    let (name, media_path) = (name.to_owned(), MediaPathId::new(media_path));
    world
        .store
        .call(move |c| {
            let (title_id, _) = want::title_for(
                c,
                Kind::Film,
                &name,
                Some(1988),
                &ExternalIds {
                    tmdb_id: Some(u64::from(name.as_bytes()[0])),
                    ..ExternalIds::default()
                },
            )?
            .unwrap();
            // Matched, so the Want an answer gives it is matched too (#2904).
            c.execute(
                "UPDATE title SET body = json_set(body, '$.metadata_at', '2026-12-14T00:00:00Z')
                 WHERE id = ?1",
                [&title_id],
            )?;
            let change = want::TitleChange {
                profile_id: Some(ProfileId::new("hd")),
                ..want::TitleChange::default()
            };
            want::set_title_in(c, &title_id, &change)?;
            let part_id = want::film_part(c, &title_id)?;
            let path = LibraryPath::new(format!("{name} (1988)/{name}.mkv"));
            media_file::record(
                c,
                &NewMediaFile::new(part_id.clone(), media_path.clone(), path.clone(), 1),
            )?;
            media_file::mark_gone(c, &media_path, &[path])?;
            want::set_part_state(c, &part_id, PartState::Skipped)?;
            let raised = warning::raise(
                c,
                &warning::NewWarning {
                    kind: WarningKind::FileGone,
                    subject: warning::Subject::Title(title_id.clone()),
                    want_id: None,
                    part_ids: vec![part_id],
                    paths: Vec::new(),
                    reason: None,
                    client: None,
                    release_id: None,
                    release_name: None,
                    message: "gone".into(),
                },
            )?;
            let Event::WarningRaised { warning } = raised.event else {
                unreachable!("raise logs warning_raised")
            };
            Ok((title_id, warning.id))
        })
        .await
        .unwrap()
}

async fn call(registry: &Registry, name: &str, input: Value) -> Result<Value, OperationError> {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    registry.call(context, name, input).await
}

/// #773: Die Hard's file was in writable `extra`; wanting it again must not send it to
/// read-only `films`.
#[tokio::test]
async fn a_gone_file_is_wanted_again_in_its_own_root_and_never_a_read_only_one() {
    let world = World::with_media_paths(|dir| {
        vec![("films", dir.join("films")), ("extra", dir.join("extra"))]
    });
    let feed = FakeFeed::new(false);
    let engine = engine(&world, &feed);
    let mut registry = world.registry(&hd());
    bowerbird_engine::register(&mut registry, &engine, &world.store).unwrap();
    probed(&world, "films", true).await;

    let (die_hard, asked) = gone_from(&world, "Die Hard", "extra").await;
    let answered = call(
        &registry,
        "warning_answer",
        json!({"warning_id": asked, "answer": "want"}),
    )
    .await
    .unwrap();
    // #868: the answer says the search it started.
    assert_eq!(answered["not_searched"], Value::Null, "{answered:#}");
    assert_eq!(
        answered["jobs"][0]["title_id"],
        json!(die_hard),
        "{answered:#}"
    );
    let wants = call(&registry, "want_list", json!({})).await.unwrap();
    assert_eq!(wants["items"][0]["title"]["id"], json!(die_hard));
    assert_ne!(wants["items"][0]["state"], "read_only", "{wants:#}");
    let picked = world
        .store
        .call(move |c| want::media_paths_of_title(c, &die_hard).map(|placed| placed.picked))
        .await
        .unwrap();
    assert_eq!(picked, Some(MediaPathId::new("extra")));

    let (heat, asked) = gone_from(&world, "Heat", "films").await;
    let refused = call(
        &registry,
        "warning_answer",
        json!({"warning_id": asked, "answer": "want"}),
    )
    .await
    .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict);
    assert!(
        refused.message.contains("media path films") && refused.message.contains("media_path_id"),
        "{refused:?}"
    );
    let heat_want = world
        .store
        .call(move |c| want::of_title(c, &heat))
        .await
        .unwrap();
    assert!(heat_want.is_none(), "no Want");
    let open = world.store.call(|c| warning::list(c)).await.unwrap();
    assert!(open.iter().any(|w| w.id == asked), "still open");
}

/// A Media path that refuses every write from the first placement on, as a disk remounted
/// read-only does; `folder` alone refuses it when the probe can still write.
struct TurnsReadOnly {
    refuses: std::io::ErrorKind,
    folder: bool,
    turned: AtomicBool,
}

impl Placer for TurnsReadOnly {
    fn place(
        &self,
        _: SourcePath,
        _: DestinationPath,
        _: &JobId,
        _: &[PlacementMethod],
        _: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        self.turned.store(true, Ordering::SeqCst);
        let error = PlacementError::Method {
            method: PlacementMethod::Copy,
            source: self.refuses.into(),
        };
        Box::pin(std::future::ready(Err(error.into())))
    }

    fn probe(&self, _: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        let read_only = self.turned.load(Ordering::SeqCst) && !self.folder;
        Box::pin(std::future::ready(Ok(probe(read_only))))
    }
}

/// A wanted film whose finished Download `placer` could not place: the World, its Registry, the
/// Want's state and why its Job failed.
async fn not_placed(placer: TurnsReadOnly) -> (World, Registry, Value, Value) {
    let world = World::new();
    probed(&world, "films", false).await;
    let feed = FakeFeed::finding(vec![release_from("fake", "Dune.2021.1080p.WEB-DL-GROUP")]);
    let indexer: Arc<dyn IndexerProtocol> = feed;
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", indexer)]),
        profiles: hd(),
        placer: Arc::new(placer),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    let job = engine.search(want.id.clone()).await.unwrap().remove(0);
    engine.tick().await.unwrap();
    let path = world.path("downloads/Dune.2021.1080p.WEB-DL-GROUP.mkv");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"the film").unwrap();
    let file = DownloadFile { path, bytes: 8 };
    (world.client).complete(&ClientDownloadId::new("fake-1"), vec![file]);
    engine.tick().await.unwrap();

    let registry = world.registry_with(&hd(), &engine);
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let got = registry
        .call(context, "want_get", json!({"want_id": want.id}))
        .await
        .unwrap();
    let output = world.job_output(&engine, &job).await;
    let step = (output["steps"].as_array().unwrap().iter())
        .find(|step| step["step"] == "placer")
        .unwrap()
        .clone();
    (world, registry, got["want"]["state"].clone(), step)
}

/// BEHAVIORS.md 5.6 holds from the first file the Media path refuses, with no restart.
#[tokio::test]
async fn a_media_path_that_turns_read_only_is_known_at_the_first_failed_placement() {
    for refuses in [
        std::io::ErrorKind::PermissionDenied,
        std::io::ErrorKind::ReadOnlyFilesystem,
    ] {
        let (world, registry, state, step) = not_placed(TurnsReadOnly {
            refuses,
            folder: false,
            turned: AtomicBool::new(false),
        })
        .await;
        assert_eq!(state, "read_only", "{refuses:?}");
        assert_eq!(world.open_warnings(WarningKind::ReadOnly).await.len(), 1);
        let refused = want_add(&registry, json!({"kind": "film", "name": "Arrival"}))
            .await
            .unwrap_err();
        assert_eq!(refused.kind, ErrorKind::Conflict, "{refused:?}");
        let reason = step["reason"].as_str().unwrap();
        assert!(reason.starts_with("read_only · "), "{step}");
        assert_eq!(step["detail"]["name"], "not_placed", "{step}");
    }
}

#[tokio::test]
async fn one_folder_refusing_a_file_does_not_make_its_media_path_read_only() {
    let (world, registry, state, step) = not_placed(TurnsReadOnly {
        refuses: std::io::ErrorKind::PermissionDenied,
        folder: true,
        turned: AtomicBool::new(false),
    })
    .await;
    assert_eq!(state, "missing");
    assert!(world.open_warnings(WarningKind::ReadOnly).await.is_empty());
    want_add(&registry, json!({"kind": "film", "name": "Arrival"}))
        .await
        .unwrap();
    let reason = step["reason"].as_str().unwrap();
    assert!(reason.starts_with("no_permission · "), "{step}");
}

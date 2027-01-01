//! A Media path the probe found read-only: nothing is added or searched for a Title placed there,
//! until a probe finds it writable again. CI runs as root, where a directory's mode
//! does not stop writes, so each test records the probe's result rather than running it.
//! Also a Media path that is full.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;
use crate::download_folders::{FILMS, film, own_folders};

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use bowerbird_core::LibraryPath;
use bowerbird_core::fake::{FakeFeed, FakeMetadataSource, torrent_of_files};
use bowerbird_core::id::{JobId, MediaPathId, ProfileId, TitleId, WarningId};
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadFigures, DownloadFile, DownloadState, Placed,
    PlacedAs, PlacementMethod, Placer, Processed, Processor, Retire, SourcePath, StorageProbe,
    UnpackLimits,
};
use bowerbird_core::{
    DiskFault, ErrorKind, Event, ExternalIds, Kind, Mode, OperationError, PartState, Release, Want,
    WarningAnswer, WarningKind,
};
use bowerbird_files::placer::{FilePlacer, PlacementError};
use bowerbird_library::media_file::{self, NewMediaFile};
use bowerbird_library::media_path_storage;
use bowerbird_wants::{want, warning};
use common::{Rig, World, hd, levels, now, release_from};
use futures::future::BoxFuture;
use serde_json::{Value, json};
use tokio::sync::Notify;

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
        denied: None,
        cannot_move: None,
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

/// Answers `media_path`'s open Warning with `keep`.
async fn keep(world: &World, media_path: &str) {
    let open = world.open_warnings(WarningKind::ReadOnly).await;
    let media_path = Some(MediaPathId::new(media_path));
    let asked = open.iter().find(|open| open.media_path_id == media_path);
    let (bus, id) = (world.bus.clone(), asked.unwrap().id.clone());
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

/// The Media paths `films`, taking every Title, and `more`.
fn films_and_more() -> World {
    World::with_media_paths(|dir| vec![("films", dir.join("films")), ("more", dir.join("more"))])
}

/// `world` with a Tracker that finds nothing.
fn with_tracker(world: World) -> Rig {
    Rig::with(world, hd(), |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", FakeFeed::new(false))]);
    })
}

#[tokio::test]
async fn a_want_for_a_read_only_media_path_is_refused_with_its_name() {
    let rig = Rig::with(films_and_more(), hd(), |_| {});
    probed(&rig, "films", true).await;

    let dune = json!({"kind": "film", "name": "Dune"});
    let refused = rig.try_call("title_create", dune).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict);
    let films = rig.path("films");
    assert!(
        refused.message.contains("media path films")
            && refused.message.contains(&*films.to_string_lossy()),
        "{refused:?}"
    );
    let wants = rig.call("title_list_wanted", json!({})).await;
    assert_eq!(wants["total"], 0, "nothing was added");

    // Picked into a writable Media path it is added; moved by a later pick to the read-only one,
    // refused.
    let into =
        |media_path: &str| json!({"kind": "film", "name": "Dune", "media_path_id": media_path});
    rig.call("title_create", into("more")).await;
    let moved = rig
        .try_call("title_create", into("films"))
        .await
        .unwrap_err();
    assert!(moved.message.contains("media path films"), "{moved:?}");

    probed(&rig, "films", false).await;
    let arrival = json!({"kind": "film", "name": "Arrival", "year": 2016});
    rig.call("title_create", arrival).await;
}

/// The last Media path of a Kind takes a Title no rule takes, and is refused read-only like any other.
#[tokio::test]
async fn a_want_for_a_read_only_default_is_refused_with_its_name() {
    let mut world = films_and_more();
    let mut items =
        (*common::library(&[("films", world.path("films")), ("more", world.path("more"))])).clone();
    for library in items.values_mut() {
        library.media_paths[0].films = false;
        library.media_paths[1].films = true;
    }
    world.library_config =
        bowerbird_library::LibraryConfig::new(tokio::sync::watch::channel(Arc::new(items)).1);
    let rig = Rig::with(world, hd(), |_| {});
    probed(&rig, "more", true).await;

    let lanterns = json!({"kind": "film", "name": "Paper Lanterns"});
    let refused = rig
        .try_call("title_create", lanterns.clone())
        .await
        .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict);
    assert!(refused.message.contains("media path more"), "{refused:?}");

    probed(&rig, "more", false).await;
    rig.call("title_create", lanterns).await;
}

/// `kids` takes the films tagged so, by a person or an Automation; the default `films` the rest.
#[tokio::test]
async fn a_film_is_refused_only_when_its_tags_send_it_to_the_read_only_media_path() {
    let (none, kids) = (json!([]), json!(["kids"]));
    for (case, read_only, genre, tags, removed, goes_to) in [
        ("an automation's", "films", "Family", &none, &none, "kids"),
        ("a person's", "films", "Drama", &kids, &none, "kids"),
        ("no tag", "films", "Drama", &none, &none, "films"),
        ("into it", "kids", "Family", &none, &none, "kids"),
        ("a person's into it", "kids", "Drama", &kids, &none, "kids"),
        ("taken off", "kids", "Family", &none, &kids, "films"),
    ] {
        let rig = Rig::with(own_folders(), hd(), |plugins| {
            plugins.metadata_source = Arc::new(FakeMetadataSource {
                titles: vec![film(0, genre)],
            });
        });
        let family = json!({"name": "Kids", "triggers": ["title.metadata_refreshed"],
            "conditions": [{"fact": "genre", "test": "is", "values": ["Family"]}], "actions": {"tag_add": ["kids"]},
        });
        rig.automate("kids", family).await;
        probed(&rig, read_only, true).await;
        let (name, year) = FILMS[0];
        let ask = json!({
            "kind": "film", "name": name, "year": year, "ids": {"tmdb_id": 1},
            "tags": tags, "tags_removed": removed,
        });
        let asked = rig.try_call("title_create", ask).await;
        if goes_to == read_only {
            let refused = asked.unwrap_err();
            assert_eq!(refused.kind, ErrorKind::Conflict, "{case}");
            let named = format!("media path {read_only}");
            assert!(refused.message.contains(&named), "{case}: {refused:?}");
            let wants = rig.call("title_list_wanted", json!({})).await;
            assert_eq!(wants["total"], 0, "{case}: nothing was added");
        } else {
            let state = &asked.unwrap()["state"];
            assert!(state.is_string() && state != "read_only", "{case}: {state}");
        }
    }
}

/// `(state, read_only_media_path)` as `title_list_wanted`, `title_read` by `want_id` and by `title_id`, and `title_list` give
/// them; `title_list` serves no Media path.
async fn want_words(rig: &Rig, want: &Want) -> Vec<(Value, Value)> {
    let listed = rig.call("title_list_wanted", json!({})).await;
    let got = rig.call("title_read", json!({"want_id": want.id})).await;
    let title = (rig.call("title_read", json!({"title_id": want.title.id}))).await;
    let titles = rig.call("title_list", json!({"held": null})).await;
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
            title["want"]["read_only_media_path"].clone(),
        ),
        (titles["items"][0]["want_state"].clone(), Value::Null),
    ]
}

/// The Want reads `read_only` and nothing is searched for it, with one Warning, until a probe can
/// write. A Job started just before the Media path turned read-only searches and downloads
/// nothing until it can write again.
#[tokio::test]
async fn a_read_only_media_path_holds_back_its_wants_and_jobs_until_a_probe_can_write() {
    let tracker = FakeFeed::finding(vec![release_from(
        "tracker",
        "Dune.2021.1080p.WEB-DL.x264-GRP",
    )]);
    let rig = Rig::new(hd(), &tracker);
    let (want, _) = rig
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    probed(&rig, "films", false).await;
    let missing = vec![(json!("missing"), Value::Null); 4];
    assert_eq!(want_words(&rig, &want).await, missing, "writable");

    probed(&rig, "films", true).await;
    let mut read_only = vec![(json!("read_only"), json!("films")); 3];
    read_only.push((json!("read_only"), Value::Null));
    assert_eq!(want_words(&rig, &want).await, read_only, "read-only");
    let refused = rig.engine.search(want.id.clone()).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "read-only");
    assert!(refused.message.contains("media path films"), "{refused:?}");
    rig.pace(now()).await;
    assert_eq!(tracker.searches(), 0, "read-only: nothing was searched");
    assert_eq!(rig.jobs_made().await, 0, "read-only: no job");
    let raised = rig.open_warnings(WarningKind::ReadOnly).await;
    let raised: Vec<_> = raised.iter().map(|open| &open.media_path_id).collect();
    assert_eq!(
        raised,
        [&Some(MediaPathId::new("films"))],
        "read-only: one per media path, however often unplaceable"
    );

    assert!(
        probed(&rig, "films", true).await.is_empty(),
        "still read-only: the warning stays as it is"
    );
    let open = rig.open_warnings(WarningKind::ReadOnly).await;
    assert_eq!(open.len(), 1, "still read-only");

    let closed = probed(&rig, "films", false).await;
    assert!(
        matches!(&closed[..], [Event::WarningClosed { warning, .. }] if warning.kind == WarningKind::ReadOnly),
        "writable again: {closed:?}"
    );
    let open = rig.open_warnings(WarningKind::ReadOnly).await;
    assert!(open.is_empty(), "writable again");
    assert_eq!(want_words(&rig, &want).await, missing, "writable again");
    rig.engine.pace_at(now()).await;
    assert_eq!(rig.jobs_made().await, 1, "writable again: a job starts");

    probed(&rig, "films", true).await;
    rig.engine.tick().await.unwrap();
    assert_eq!(tracker.searches(), 1, "read-only under a job: it searches");
    assert!(rig.taken().is_empty(), "read-only under a job: no download");

    probed(&rig, "films", false).await;
    rig.engine.tick().await.unwrap();
    assert_eq!(rig.taken().len(), 1, "writable at last");
}

#[tokio::test]
async fn each_read_only_media_path_has_its_warning_from_the_probe_and_a_read_raises_none() {
    let world = World::with_media_paths(|dir| {
        ["films", "shows", "standup"]
            .map(|media_path| (media_path, dir.join(media_path)))
            .to_vec()
    });
    let rig = with_tracker(world);
    let (want, _) = rig
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    for media_path in ["films", "shows", "standup"] {
        let raised = probed(&rig, media_path, true).await;
        assert!(
            matches!(&raised[..], [Event::WarningRaised { warning }] if warning.media_path_id == Some(MediaPathId::new(media_path))),
            "{raised:?}"
        );
    }
    let open = rig.open_warnings(WarningKind::ReadOnly).await;
    assert_eq!(open.len(), 3);
    // Kept, so a read that raised Warnings would raise it again.
    keep(&rig, "films").await;

    let mut events = rig.bus.subscribe();
    let planned = rig
        .call(
            "title_search",
            json!({"title_id": want.title.id, "plan": true}),
        )
        .await;
    // A plan answers why it would search nothing, never a conflict a page must hide.
    assert_eq!(
        (&planned["part_ids"], &planned["not_searched"]),
        (&json!([]), &json!("read_only")),
        "{planned}"
    );
    assert!(events.try_recv().is_err(), "a plan logs nothing");
    assert_eq!(rig.open_warnings(WarningKind::ReadOnly).await.len(), 2);
}

/// A kept Warning stays closed while probes, as every ten minutes and at each start, still find
/// the Media path read-only, and across one that fails, as of a mount that comes up late at boot.
/// Writable again, the `keep` ends. A store from an older build holds a read-only probe with
/// no Warning and no `keep`, and so does a Media path removed and added again: the next read-only
/// probe raises one.
#[tokio::test]
async fn a_kept_read_only_warning_stays_closed_until_the_media_path_turns_read_only_again() {
    let world = World::new();
    let open = async || world.open_warnings(WarningKind::ReadOnly).await;
    probed(&world, "films", true).await;
    assert_eq!(open().await[0].answers, vec![WarningAnswer::Keep], "raised");
    keep(&world, "films").await;
    assert!(open().await.is_empty(), "kept");

    assert!(probed(&world, "films", true).await.is_empty(), "again");
    assert!(open().await.is_empty(), "again");

    let (id, path) = (MediaPathId::new("films"), world.path("films"));
    let failed = world
        .store
        .call(move |c| media_path_storage::record(c, &id, &path, &Err("not mounted".into())))
        .await
        .unwrap();
    assert!(failed.is_empty(), "failed probe: {failed:?}");
    let after = probed(&world, "films", true).await;
    assert!(after.is_empty(), "after a failed probe: {after:?}");
    assert!(open().await.is_empty(), "after a failed probe");

    probed(&world, "films", false).await;
    probed(&world, "films", true).await;
    assert_eq!(open().await.len(), 1, "writable, then read-only");

    let forgotten = (world.store).call(|c| Ok(c.execute("DELETE FROM warning", [])?));
    forgotten.await.unwrap();
    let raised = probed(&world, "films", true).await;
    assert!(
        matches!(&raised[..], [Event::WarningRaised { .. }]),
        "no warning and no keep: {raised:?}"
    );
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
            // Matched, so the Want an answer gives it is matched too.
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
                    part_ids: vec![part_id],
                    ..warning::NewWarning::new(
                        WarningKind::FileGone,
                        warning::Subject::Title(title_id.clone()),
                        "gone".into(),
                    )
                },
            )?;
            let Event::WarningRaised { warning } = raised.event else {
                unreachable!("raise logs warning.raised")
            };
            Ok((title_id, warning.id))
        })
        .await
        .unwrap()
}

/// Die Hard's file was in writable `more`; wanting it again must not send it to
/// read-only `films`.
#[tokio::test]
async fn a_gone_file_is_wanted_again_in_its_own_root_and_never_a_read_only_one() {
    let rig = with_tracker(films_and_more());
    probed(&rig, "films", true).await;

    let (die_hard, asked) = gone_from(&rig, "Die Hard", "more").await;
    let answer = |asked: &WarningId| json!({"warning_id": asked, "answer": "want"});
    let answered = rig.call("warning_answer", answer(&asked)).await;
    // The answer says the search it started.
    assert_eq!(answered["not_searched"], Value::Null, "{answered:#}");
    assert_eq!(
        answered["jobs"][0]["title_id"],
        json!(die_hard),
        "{answered:#}"
    );
    let wants = rig.call("title_list_wanted", json!({})).await;
    assert_eq!(wants["items"][0]["title"]["id"], json!(die_hard));
    assert_ne!(wants["items"][0]["state"], "read_only", "{wants:#}");
    let picked = rig
        .store
        .call(move |c| want::media_paths_of_title(c, &die_hard).map(|placed| placed.picked))
        .await
        .unwrap();
    assert_eq!(picked, Some(MediaPathId::new("more")));

    let (heat, asked) = gone_from(&rig, "Heat", "films").await;
    let refused = rig.try_call("warning_answer", answer(&asked)).await;
    let refused = refused.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict);
    assert!(
        refused.message.contains("media path films") && refused.message.contains("media_path_id"),
        "{refused:?}"
    );
    let heat_want = rig
        .store
        .call(move |c| want::of_title(c, &heat))
        .await
        .unwrap();
    assert!(heat_want.is_none(), "no want");
    let open = rig.store.call(|c| warning::list(c)).await.unwrap();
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

/// Unpacks nothing, as a disk answered.
struct RefusedUnpack(std::io::ErrorKind, Arc<TurnsReadOnly>);

impl Processor for RefusedUnpack {
    fn takes(&self, file: &DownloadFile) -> bool {
        file.path.extension().is_some_and(|e| e == "rar")
    }

    fn process<'a>(
        &'a self,
        _: &'a [DownloadFile],
        _: &'a Path,
        _: UnpackLimits,
    ) -> BoxFuture<'a, Result<Processed, OperationError>> {
        self.1.turned.store(true, Ordering::SeqCst);
        let error = OperationError {
            disk_fault: Some(DiskFault::from(&self.0.into())),
            ..OperationError::new(ErrorKind::Unavailable, "creating the unpack folder")
        };
        Box::pin(std::future::ready(Err(error)))
    }
}

/// A finished Download its Media path refuses, at the file or at the archive's unpacking. When the probe finds the Media path read-only too,
/// BEHAVIORS.md 5.6 holds from that first file, with no restart; when only the one folder refuses
/// it, the Media path still takes Titles.
#[tokio::test]
async fn a_failed_placement_makes_its_media_path_read_only_when_the_probe_cannot_write() {
    use std::io::ErrorKind::{PermissionDenied, ReadOnlyFilesystem};
    for (refuses, folder, file, state, reason) in [
        (PermissionDenied, false, "mkv", "read_only", "read_only · "),
        (
            ReadOnlyFilesystem,
            false,
            "mkv",
            "read_only",
            "read_only · ",
        ),
        (PermissionDenied, true, "mkv", "missing", "no_permission · "),
        (
            ReadOnlyFilesystem,
            false,
            "rar",
            "read_only",
            "read_only · ",
        ),
        (PermissionDenied, true, "rar", "missing", "no_permission · "),
    ] {
        let case = format!("{refuses:?}, {file}, one folder: {folder}");
        let found = release_from("tracker", "Dune.2021.1080p.WEB-DL-GROUP");
        let tracker = FakeFeed::finding(vec![found]);
        let rig = Rig::with(World::new(), hd(), |plugins| {
            plugins.indexers = common::indexers(vec![("tracker", tracker)]);
            let placer = Arc::new(TurnsReadOnly {
                refuses,
                folder,
                turned: AtomicBool::new(false),
            });
            plugins.processor = Some(Arc::new(RefusedUnpack(refuses, placer.clone())));
            plugins.placer = placer;
        });
        probed(&rig, "films", false).await;
        let (want, _) = rig
            .matched_film("Dune", 2021, "hd", PartState::Missing, None)
            .await;
        let job = (rig.engine.search(want.id.clone()).await.unwrap()).remove(0);
        rig.engine.tick().await.unwrap();
        let path = rig.path(format!("downloads/Dune.2021.1080p.WEB-DL-GROUP.{file}"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"the film").unwrap();
        let downloaded = DownloadFile { path, bytes: 8 };
        (rig.client).complete(&ClientDownloadId::new("fake-1"), vec![downloaded]);
        rig.engine.tick().await.unwrap();

        let got = rig.call("title_read", json!({"want_id": want.id})).await;
        assert_eq!(got["want"]["state"], state, "{case}");
        let open = rig.open_warnings(WarningKind::ReadOnly).await;
        assert_eq!(open.len(), usize::from(!folder), "{case}");
        let arrival = json!({"kind": "film", "name": "Arrival"});
        let added = rig.try_call("title_create", arrival).await;
        let refused = added.err().map(|error| error.kind);
        assert_eq!(refused, (!folder).then_some(ErrorKind::Conflict), "{case}");
        let output = rig.job_output(&rig.engine, &job).await;
        let step = (output["steps"].as_array().unwrap().iter())
            .find(|step| step["detail"]["name"] == "not_placed")
            .unwrap();
        let why = step["reason"].as_str().unwrap();
        assert!(why.starts_with(reason), "{case}: {step}");
        let expected = if file == "rar" { "processor" } else { "placer" };
        assert_eq!(step["step"], expected, "{case}: {step}");
    }
}

/// Every folder is on one disk with `free` bytes, and a file it has no room for fails as a full
/// disk's does.
#[derive(Default)]
struct Filling {
    free: AtomicU64,
    /// No file fits, whatever is `free`, as under a quota.
    quota: AtomicBool,
    hung: Mutex<Option<Hung>>,
}

/// The free space of `path` does not answer until the other end of `until` is dropped.
struct Hung {
    path: PathBuf,
    until: Arc<Mutex<mpsc::Receiver<()>>>,
    asked: Arc<Notify>,
}

/// Unpacks a `.rar` to a file of its size, on [`Filling`]'s disk.
struct Archives(Arc<Filling>);

impl Processor for Archives {
    fn takes(&self, file: &DownloadFile) -> bool {
        file.path
            .extension()
            .is_some_and(|extension| extension == "rar")
    }

    fn process<'a>(
        &'a self,
        taken: &'a [DownloadFile],
        into: &'a Path,
        _: UnpackLimits,
    ) -> BoxFuture<'a, Result<Processed, OperationError>> {
        let needs = taken[0].bytes;
        let quota = self.0.quota.load(Ordering::SeqCst);
        if quota || self.0.free.load(Ordering::SeqCst) < needs {
            return Box::pin(std::future::ready(Ok(Processed::NoRoom { needs })));
        }
        let name = taken[0].path.with_extension("mkv");
        let path = into.join(name.file_name().unwrap());
        std::fs::create_dir_all(into).unwrap();
        std::fs::write(&path, vec![0; 8]).unwrap();
        let made = vec![DownloadFile { path, bytes: needs }];
        Box::pin(std::future::ready(Ok(Processed::Done {
            made,
            unread: Vec::new(),
        })))
    }
}

impl Placer for Filling {
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let bytes = std::fs::metadata(source.as_path()).unwrap().len();
        let full = self.quota.load(Ordering::SeqCst);
        if !full && bytes < self.free.load(Ordering::SeqCst) {
            return FilePlacer.place(source, destination, job, methods, retire);
        }
        let error = PlacementError::Method {
            method: PlacementMethod::Copy,
            source: std::io::ErrorKind::StorageFull.into(),
        };
        Box::pin(std::future::ready(Err(error.into())))
    }

    fn probe(&self, _: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        Box::pin(std::future::ready(Ok(probe(false))))
    }

    fn check_copy(
        &self,
        _: PathBuf,
        _: PathBuf,
    ) -> BoxFuture<'_, Result<PlacedAs, OperationError>> {
        Box::pin(std::future::ready(Ok(PlacedAs::HardLink)))
    }

    fn free_bytes(&self, path: &Path) -> Option<u64> {
        let hung = (self.hung.lock().unwrap().as_ref())
            .filter(|hung| hung.path == path)
            .map(|hung| (hung.until.clone(), hung.asked.clone()));
        if let Some((until, asked)) = hung {
            asked.notify_one();
            let _ = until.lock().unwrap().recv();
        }
        Some(self.free.load(Ordering::SeqCst))
    }
}

/// BEHAVIORS.md 5.6: a full Media path has one Warning, for the largest file that did not fit.
/// Dismissed, it shows again for a larger one, and after it closed for any.
#[tokio::test]
async fn a_full_media_path_has_one_warning_until_the_file_has_room() {
    let films = ["Dune", "Arrival", "Sicario", "Enemy"];
    let named = |film: &str| format!("{film}.2021.1080p.WEB-DL-GROUP");
    let found = (films.iter())
        .map(|film| release_from("tracker", &named(film)))
        .collect();
    let placer = Arc::new(Filling {
        free: AtomicU64::new(5),
        ..Filling::default()
    });
    let rig = Rig::with(World::new(), hd(), |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", FakeFeed::finding(found))]);
        plugins.placer = placer.clone();
    });
    let fills = async |n: usize, bytes: usize| {
        let (want, _) = rig
            .matched_film(films[n], 2021, "hd", PartState::Missing, None)
            .await;
        rig.engine.search(want.id).await.unwrap();
        rig.engine.tick().await.unwrap();
        let path = rig.path(format!("downloads/{}.mkv", named(films[n])));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, vec![0; bytes]).unwrap();
        let file = DownloadFile {
            path,
            bytes: bytes as u64,
        };
        let id = ClientDownloadId::new(format!("fake-{}", n + 1));
        rig.client.complete(&id, vec![file]);
        rig.engine.tick().await.unwrap();
    };
    // Each open one's Media path and whether it shows.
    let open = async || {
        rig.engine.follow_room().await.unwrap();
        let open = rig.open_warnings(WarningKind::MediaPathFull).await;
        (open.into_iter())
            .map(|w| (w.media_path_id.unwrap().to_string(), w.dismissed.is_none()))
            .collect::<Vec<_>>()
    };
    let shown = [("films".to_owned(), true)];
    let dismissed = [("films".to_owned(), false)];

    fills(0, 8).await;
    assert_eq!(open().await, shown, "full");
    rig.call("warning_dismiss", json!({})).await;
    fills(1, 7).await;
    assert_eq!(open().await, dismissed, "a smaller file: as it was");
    fills(2, 9).await;
    assert_eq!(open().await, shown, "a larger file");
    placer.free.store(9, Ordering::SeqCst);
    assert_eq!(open().await, shown, "still no room for it");
    rig.call("warning_dismiss", json!({})).await;
    placer.free.store(10, Ordering::SeqCst);
    assert_eq!(open().await, [], "room again");
    placer.free.store(5, Ordering::SeqCst);
    fills(3, 6).await;
    assert_eq!(open().await, shown, "full again");
}

/// 5.49: a Release waits at Fetch, across a restart, until there is room for it, whether its files
/// are copied or hard links. The Media path loop lets it go on.
#[tokio::test]
async fn a_release_with_no_room_waits_until_there_is() {
    let release = Release {
        bytes: Some(10),
        ..release_from("tracker", "Dune.2021.1080p.WEB-DL-GROUP")
    };
    let placer = Arc::new(Filling {
        free: AtomicU64::new(15),
        ..Filling::default()
    });
    for (case, checked, short, enough) in [
        ("not known: a copy", false, 9, 10),
        ("a hard link", true, 9, 10),
    ] {
        placer.free.store(short, Ordering::SeqCst);
        let mut rig = Rig::with(World::new(), hd(), |plugins| {
            let tracker = FakeFeed::finding(vec![release.clone()]);
            plugins.indexers = common::indexers(vec![("tracker", tracker)]);
            plugins.placer = placer.clone();
        });
        if checked {
            std::fs::create_dir_all(rig.path("films")).unwrap();
            std::fs::create_dir_all(rig.path("downloads")).unwrap();
            rig.engine.check_copies(true).await.unwrap();
        }
        let (want, _) = rig
            .matched_film("Dune", 2021, "hd", PartState::Missing, None)
            .await;
        let job = (rig.engine.search(want.id.clone()).await.unwrap()).remove(0);
        let waits = async |rig: &Rig, step: &str| {
            assert!(rig.taken().is_empty(), "{case}, {step}: no download");
            let output = rig.job_output(&rig.engine, &job).await;
            let steps = output["steps"].as_array().unwrap().iter();
            let said = steps.filter(|step| step["step"] == "room").count();
            assert_eq!(said, 1, "{case}, {step}: said once");
            let open = rig.open_warnings(WarningKind::MediaPathFull).await;
            assert_eq!(open.len(), 1, "{case}, {step}: one warning");
            let got = rig.call("title_read", json!({"want_id": want.id})).await;
            let reason = got["jobs"][0]["no_room"].as_str().unwrap();
            assert!(reason.starts_with("disk_full · "), "{case}, {step}: {got}");
        };
        rig.tick().await;
        waits(&rig, "short").await;
        rig.engine.follow_room().await.unwrap();
        rig.tick().await;
        waits(&rig, "still short").await;
        rig.restart();
        placer.free.store(enough, Ordering::SeqCst);
        rig.tick().await;
        waits(&rig, "before the media paths are looked at").await;

        if checked {
            rig.engine.check_copies(true).await.unwrap();
        }
        rig.engine.follow_room().await.unwrap();
        // The Warning goes with the wait: the Download may use up the room at once.
        placer.free.store(0, Ordering::SeqCst);
        let open = rig.open_warnings(WarningKind::MediaPathFull).await;
        assert!(open.is_empty(), "{case}: room again");
        rig.tick().await;
        assert!(rig.taken().is_empty(), "{case}: checked again at Fetch");
        placer.free.store(enough, Ordering::SeqCst);
        rig.engine.follow_room().await.unwrap();
        rig.tick().await;
        assert_eq!(rig.taken().len(), 1, "{case}: it starts");
    }
}

/// 5.49: a Media path whose disk hangs keeps what waits on it, and a Download that waits for room
/// on another goes on. A read that hangs is not started again.
#[tokio::test]
async fn a_hung_media_path_holds_back_no_other() {
    let named = |film: &str| format!("{film}.2021.1080p.WEB-DL-GROUP");
    let found = vec![
        release_from("tracker", &named("Dune")),
        Release {
            bytes: Some(10),
            ..release_from("tracker", &named("Arrival"))
        },
    ];
    let placer = Arc::new(Filling {
        free: AtomicU64::new(5),
        ..Filling::default()
    });
    let rig = Rig::with(own_folders(), hd(), |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", FakeFeed::finding(found))]);
        plugins.placer = placer.clone();
    });
    let state = PartState::Missing;

    // Downloaded for `films`, where it does not fit.
    let (dune, _) = rig.matched_film("Dune", 2021, "hd", state, None).await;
    rig.engine.search(dune.id).await.unwrap();
    rig.tick().await;
    let path = rig.path("dune.mkv");
    std::fs::write(&path, [0; 8]).unwrap();
    let file = DownloadFile { path, bytes: 8 };
    (rig.client).complete(&ClientDownloadId::new("fake-1"), vec![file]);
    rig.tick().await;

    let (arrival, _) = rig.matched_film("Arrival", 2021, "hd", state, None).await;
    let vault = json!({"title_id": arrival.title.id, "media_path_id": "vault"});
    rig.call("title_update", vault).await;
    rig.engine.search(arrival.id).await.unwrap();
    rig.tick().await;
    assert_eq!(rig.taken(), [named("Dune")], "the other waits");
    let open = rig.open_warnings(WarningKind::MediaPathFull).await;
    assert_eq!(open.len(), 2, "both are full");

    let (_answers, until) = mpsc::channel();
    let asked = Arc::new(Notify::new());
    *placer.hung.lock().unwrap() = Some(Hung {
        path: rig.path("films"),
        until: Arc::new(Mutex::new(until)),
        asked: asked.clone(),
    });
    placer.free.store(100, Ordering::SeqCst);
    let look = async || {
        let looked = tokio::time::timeout(Duration::from_secs(10), rig.engine.follow_room());
        looked.await.expect("the look ends").unwrap();
    };
    tokio::join!(look(), async {
        asked.notified().await;
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(3)).await;
        tokio::time::resume();
    });
    rig.tick().await;
    assert_eq!(rig.taken(), [named("Dune"), named("Arrival")], "it goes on");
    let open = rig.open_warnings(WarningKind::MediaPathFull).await;
    let open = Vec::from_iter(open.into_iter().map(|w| w.media_path_id.unwrap()));
    assert_eq!(open, [MediaPathId::new("films")], "only the hung one stays");

    look().await;
    let again = tokio::time::timeout(Duration::ZERO, asked.notified()).await;
    assert!(again.is_err(), "not read again while it hangs");
}

/// 5.49: once a torrent's own size is known, it needs room for that and not for the size listed.
/// Known from its torrent file, it is not added; a magnet leaves the client. Its link is asked for
/// once before the wait and once after it.
#[tokio::test]
async fn a_torrent_needs_room_for_its_own_size_once_that_is_known() {
    let name = "Dune.2021.1080p.WEB-DL-GROUP";
    // The torrent keeps its id when it is added again.
    let id = ClientDownloadId::new("fake-1");
    for magnet in [false, true] {
        for (case, listed, holds) in [
            ("larger than listed", Some(10), 12),
            ("no size listed", None, 12),
        ] {
            let case = format!("{case}, magnet {magnet}");
            let release = Release {
                bytes: listed,
                ..release_from("tracker", name)
            };
            let tracker = FakeFeed::finding(vec![release]);
            if !magnet {
                let torrent = torrent_of_files(name, &[("a.mkv", &vec![0; holds])], 16_384);
                let mut torrents = tracker.torrents.lock().unwrap();
                torrents.insert(name.to_owned(), torrent);
            }
            // Room for the size listed.
            let placer = Arc::new(Filling {
                free: AtomicU64::new(11),
                ..Filling::default()
            });
            let mut rig = Rig::with(World::new(), hd(), |plugins| {
                plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
                plugins.placer = placer.clone();
            });
            std::fs::create_dir_all(rig.path("films")).unwrap();
            std::fs::create_dir_all(rig.path("downloads")).unwrap();
            rig.engine.check_copies(true).await.unwrap();
            let knows_files = |rig: &Rig| {
                let figures = DownloadFigures::default();
                (rig.client).set_status(&id, DownloadState::Downloading, 0.0, figures);
                let file = DownloadFile {
                    path: PathBuf::from("/downloads/a.mkv"),
                    bytes: holds as u64,
                };
                rig.client.set_files(&id, vec![file]);
            };
            let (want, _) = rig
                .matched_film("Dune", 2021, "hd", PartState::Missing, None)
                .await;
            rig.engine.search(want.id.clone()).await.unwrap();
            rig.tick().await;
            if magnet {
                assert_eq!(rig.taken(), [name], "{case}: its size is not known yet");
                knows_files(&rig);
                rig.tick().await;
                assert_eq!(rig.client.removed(), std::slice::from_ref(&id), "{case}");
            }
            for step in ["waits", "still waits", "waits after a restart"] {
                let got = rig.call("title_read", json!({"want_id": want.id})).await;
                assert!(got["jobs"][0]["no_room"].is_string(), "{case}, {step}");
                let open = rig.open_warnings(WarningKind::MediaPathFull).await;
                assert_eq!(open.len(), 1, "{case}, {step}: one warning");
                assert_eq!(tracker.fetched.lock().unwrap().len(), 1, "{case}, {step}");
                if step == "still waits" {
                    rig.restart();
                    rig.engine.check_copies(true).await.unwrap();
                }
                rig.engine.follow_room().await.unwrap();
                rig.tick().await;
            }

            placer.free.store(12, Ordering::SeqCst);
            rig.engine.follow_room().await.unwrap();
            rig.tick().await;
            assert_eq!(rig.taken().len(), 1 + usize::from(magnet), "{case}: starts");
            assert_eq!(tracker.fetched.lock().unwrap().len(), 2, "{case}: starts");

            // The client set all its space aside: a look from now on would find none.
            knows_files(&rig);
            placer.free.store(0, Ordering::SeqCst);
            rig.restart();
            rig.tick().await;
            let removed = Vec::from_iter(magnet.then(|| id.clone()));
            assert_eq!(rig.client.removed(), removed, "{case}: it runs on");
        }
    }
}

/// 5.49: what a magnet has downloaded counts as room for it.
#[tokio::test]
async fn a_running_magnet_needs_room_for_what_is_left_of_it() {
    let name = "Dune.2021.1080p.WEB-DL-GROUP";
    let first = ClientDownloadId::new("fake-1");
    for (free, stays) in [(6, false), (7, true)] {
        let release = Release {
            bytes: Some(10),
            ..release_from("tracker", name)
        };
        let placer = Arc::new(Filling {
            free: AtomicU64::new(10),
            ..Filling::default()
        });
        let rig = Rig::with(World::new(), hd(), |plugins| {
            let tracker = FakeFeed::finding(vec![release]);
            plugins.indexers = common::indexers(vec![("tracker", tracker)]);
            plugins.placer = placer.clone();
        });
        std::fs::create_dir_all(rig.path("films")).unwrap();
        std::fs::create_dir_all(rig.path("downloads")).unwrap();
        rig.engine.check_copies(true).await.unwrap();
        let state = PartState::Missing;
        let (want, _) = rig.matched_film("Dune", 2021, "hd", state, None).await;
        rig.engine.search(want.id).await.unwrap();
        rig.tick().await;

        let figures = DownloadFigures {
            bytes: Some(12),
            bytes_done: Some(5),
            ..DownloadFigures::default()
        };
        (rig.client).set_status(&first, DownloadState::Downloading, 0.4, figures);
        let path = PathBuf::from("/downloads/a.mkv");
        let file = DownloadFile { path, bytes: 12 };
        rig.client.set_files(&first, vec![file]);
        placer.free.store(free, Ordering::SeqCst);
        rig.tick().await;
        let removed = Vec::from_iter((!stays).then(|| first.clone()));
        assert_eq!(rig.client.removed(), removed, "{free} free");
    }
}

/// 5.49: a Release has the room that Downloads underway leave: what is left of each, and its
/// size again where it is copied. Of two that wait, one goes on and the other says nothing new.
#[tokio::test]
async fn two_downloads_never_count_the_same_room() {
    let films = ["Dune", "Arrival"];
    let named = |film: &str| format!("{film}.2021.1080p.WEB-DL-GROUP");
    // The free space with room for one of 10 bytes, and once 5 are there, for the other or not.
    for (case, checked, one, short, enough) in [
        ("hard links", true, 19, 14, 15),
        ("copies", false, 19, 19, 20),
    ] {
        let found = films.map(|film| Release {
            bytes: Some(10),
            ..release_from("tracker", &named(film))
        });
        let placer = Arc::new(Filling {
            free: AtomicU64::new(9),
            ..Filling::default()
        });
        let rig = Rig::with(World::new(), hd(), |plugins| {
            let tracker = FakeFeed::finding(found.to_vec());
            plugins.indexers = common::indexers(vec![("tracker", tracker)]);
            plugins.placer = placer.clone();
        });
        if checked {
            std::fs::create_dir_all(rig.path("films")).unwrap();
            std::fs::create_dir_all(rig.path("downloads")).unwrap();
            rig.engine.check_copies(true).await.unwrap();
        }
        let mut jobs = Vec::new();
        for film in films {
            let state = PartState::Missing;
            let (want, _) = rig.matched_film(film, 2021, "hd", state, None).await;
            jobs.extend(rig.engine.search(want.id).await.unwrap());
        }
        let look = async |free: u64| {
            placer.free.store(free, Ordering::SeqCst);
            rig.engine.follow_room().await.unwrap();
            rig.tick().await;
            rig.taken().len()
        };
        rig.tick().await;
        assert_eq!(rig.taken().len(), 0, "{case}: no room for one");
        assert_eq!(look(one).await, 1, "{case}: room for one");
        let output = rig.job_output(&rig.engine, &jobs[1]).await;
        let steps = output["steps"].as_array().unwrap().iter();
        let said = steps.filter(|step| step["step"] == "room").count();
        assert_eq!(said, 1, "{case}: the other waits on");

        let figures = DownloadFigures {
            bytes: Some(10),
            bytes_done: Some(5),
            ..DownloadFigures::default()
        };
        let first = ClientDownloadId::new("fake-1");
        (rig.client).set_status(&first, DownloadState::Downloading, 0.5, figures);
        rig.tick().await;
        assert_eq!(look(short).await, 1, "{case}: half of the first is there");
        let open = rig.open_warnings(WarningKind::MediaPathFull).await;
        assert_eq!(open.len(), 1, "{case}: the other still waits");
        assert_eq!(look(enough).await, 2, "{case}: room beside the first");
    }
}

/// 5.8: a download whose file did not fit is placed once there is room, with no search and no new
/// download, and tried once each time. One a person picked needs no Profile's yes.
#[tokio::test]
async fn a_kept_download_is_placed_once_its_file_has_room() {
    #[derive(Clone, Copy, PartialEq)]
    enum Of {
        Film,
        Upgrade,
        Picked,
        Archive,
        Episode,
    }
    for (case, of) in [
        ("a film", Of::Film),
        ("a better file for a film", Of::Upgrade),
        ("a picked film", Of::Picked),
        ("a film in an archive", Of::Archive),
        ("an episode", Of::Episode),
    ] {
        let name = match of {
            Of::Film | Of::Upgrade | Of::Archive => "Dune.2021.1080p.WEB-DL-GROUP",
            Of::Picked => "Dune.2021.480p.WEB-DL-GROUP",
            Of::Episode => "Glass.Harbor.S01E01.1080p.WEB-DL-GROUP",
        };
        let tracker = FakeFeed::finding(vec![release_from("tracker", name)]);
        let placer = Arc::new(Filling {
            free: AtomicU64::new(5),
            ..Filling::default()
        });
        let profile = json!({"hd": levels(&["1080p", "720p"])});
        let mut rig = Rig::with(World::new(), profile, |plugins| {
            plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
            plugins.placer = placer.clone();
            plugins.processor = Some(Arc::new(Archives(placer.clone())));
        });
        let want = if of == Of::Episode {
            rig.matched_show("Glass Harbor", 2021, "hd", &[(1, 1)], None)
                .await
        } else {
            let state = match of {
                Of::Upgrade => PartState::Available,
                _ => PartState::Missing,
            };
            let (want, part) = rig.matched_film("Dune", 2021, "hd", state, None).await;
            if of == Of::Upgrade {
                let old = "Dune (2021)/Dune (2021) [WEBDL-720p].mkv";
                let path = rig.path("films").join(old);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, b"old").unwrap();
                let from = release_from("tracker", "Dune.2021.720p.WEB-DL-GROUP");
                (rig.store)
                    .call(move |c| {
                        let file = NewMediaFile {
                            quality: serde_json::from_str(
                                r#"{"source":"web_dl","resolution":"720p","modifier":null}"#,
                            )?,
                            ..NewMediaFile::new(
                                part,
                                MediaPathId::new("films"),
                                LibraryPath::new(old),
                                3,
                            )
                        };
                        media_file::record_placed(c, &file, &from)?;
                        c.execute(
                            "UPDATE media_file
                             SET body = json_set(body, '$.added_at', '2021-10-22T00:00:00Z')",
                            [],
                        )?;
                        Ok(())
                    })
                    .await
                    .unwrap();
            }
            want
        };
        if of == Of::Picked {
            let title = json!({"title_id": want.title.id});
            rig.call("title_list_releases", title).await;
            let pick = json!({"title_id": want.title.id, "release_name": name});
            rig.call("title_set_pick", pick).await;
        } else {
            rig.engine.search(want.id.clone()).await.unwrap();
        }
        rig.tick().await;
        let extension = if of == Of::Archive { "rar" } else { "mkv" };
        let path = rig.path(format!("downloads/{name}.{extension}"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, vec![0; 8]).unwrap();
        let file = DownloadFile { path, bytes: 8 };
        (rig.client).complete(&ClientDownloadId::new("fake-1"), vec![file]);
        rig.tick().await;
        let new_files = async |rig: &Rig| {
            let live = rig.live().await;
            live.iter().filter(|path| !path.contains("720p")).count()
        };
        assert_eq!(new_files(&rig).await, 0, "{case}: full");
        let open = rig.open_warnings(WarningKind::MediaPathFull).await;
        assert_eq!(open.len(), 1, "{case}: warned");
        let (made, asked) = (rig.jobs_made().await, tracker.searches());

        rig.engine.follow_room().await.unwrap();
        rig.tick().await;
        assert_eq!(rig.jobs_made().await, made, "{case}: still full");

        rig.world.mode = Mode::Shadow;
        rig.restart();
        placer.free.store(9, Ordering::SeqCst);
        rig.engine.follow_room().await.unwrap();
        assert_eq!(rig.jobs_made().await, made, "{case}: shadow starts none");
        rig.world.mode = Mode::Active;
        rig.restart();

        // Read as free and full all the same: tried once, and again only with more free.
        placer.quota.store(true, Ordering::SeqCst);
        placer.free.store(9, Ordering::SeqCst);
        for _ in 0..2 {
            rig.engine.follow_room().await.unwrap();
            rig.tick().await;
        }
        assert_eq!(rig.jobs_made().await, made + 1, "{case}: tried again");
        assert_eq!(new_files(&rig).await, 0, "{case}: and full again");

        placer.quota.store(false, Ordering::SeqCst);
        placer.free.store(10, Ordering::SeqCst);
        for _ in 0..2 {
            rig.engine.follow_room().await.unwrap();
            rig.tick().await;
        }
        assert_eq!(new_files(&rig).await, 1, "{case}: placed");
        assert_eq!(rig.jobs_made().await, made + 2, "{case}: once");
        assert_eq!(rig.taken().len(), 1, "{case}: from the one download");
        assert_eq!(tracker.searches(), asked, "{case}: no tracker asked");
        let open = rig.open_warnings(WarningKind::MediaPathFull).await;
        assert!(open.is_empty(), "{case}: no warning left");
    }
}

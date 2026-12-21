//! A Download of a Title finished while its move is queued (#2693), or while the move is
//! planned and queued (#2724): placed between the move's file Tasks, or after its plan listed
//! the files, its file would stay behind in the old Media path, splitting the Title.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use bowerbird_core::OperationError;
use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, JobId, MediaPathId, TitleId};
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadFile, IndexerProtocol, Placed, PlacementMethod,
    Placer, Retire, SourcePath, StorageProbe,
};
use bowerbird_core::{CallContext, Caller, PartState};
use bowerbird_engine::{Engine, Job, Plugins, Stage, TaskChange};
use bowerbird_files::placer::FilePlacer;
use bowerbird_library::gauges::Statting;
use bowerbird_wants::want;
use bowerbird_wants::want::Commit;
use common::World;
use futures::future::BoxFuture;
use serde_json::json;

const HELD: &str = "Glass Harbour (2020)/Season 01/Glass Harbour - S01E01.mkv";
const FOUND: &str = "Glass.Harbour.S01E02.1080p.WEB-DL-GROUP";

// Mutation: `start_file_work` not waiting on a queued move: S01E02 is placed in `films` and
// stays there.
#[tokio::test]
async fn a_download_finished_while_a_move_is_queued_is_placed_where_the_title_moved() {
    let world = World::with_media_paths(|dir| {
        vec![
            ("films", dir.join("films")),
            ("archive", dir.join("archive")),
        ]
    });
    let indexer: Arc<dyn IndexerProtocol> =
        FakeFeed::finding(vec![common::release_from("tracker", FOUND)]);
    let indexers = BTreeMap::from([(IndexerId::new("tracker"), indexer)]);
    let profiles = common::profiles(json!({"hd": {
        "levels": [{ "resolution": "any" }],
        "choose_after": "0s",
    }}));
    let plugins = Plugins {
        indexers: Arc::new(move || indexers.clone()),
        profiles: profiles.clone(),
        placer: Arc::new(FilePlacer),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let mut registry = world.registry_with(&profiles, &engine);
    bowerbird_library::register(
        &mut registry,
        &world.store,
        &world.bus,
        &world.library_config,
        engine.library_scan(),
        &Statting::default(),
        &bowerbird_wants::testing::no_remove_refused(),
        &engine.facts_of(),
    )
    .unwrap();
    let call = async |name: &str, input| {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        registry.call(context, name, input).await.unwrap()
    };

    let show = world
        .matched_show("Glass Harbour", 2020, "hd", &[(1, 1), (1, 2)], Some(45))
        .await;
    let title_id = show.title.id.clone();
    let held = world.path(format!("films/{HELD}"));
    std::fs::create_dir_all(held.parent().unwrap()).unwrap();
    std::fs::write(&held, b"the first episode").unwrap();
    let id = title_id.clone();
    world
        .store
        .call(move |c| {
            let s01e01 = want::parts(c, &id)?[0].id.clone();
            want::set_part_state(c, &s01e01, PartState::Available)?;
            common::hold(c, &s01e01, "films", HELD, 17, r#"{"resolution":"720p"}"#)?;
            Ok(())
        })
        .await
        .unwrap();
    let jobs = engine.search_title(title_id.clone()).await.unwrap();
    engine.tick().await.unwrap();
    assert_eq!(world.client.added().len(), 1, "S01E02 fetched");

    let plan = call(
        "title_move",
        json!({"title_id": title_id, "media_path_id": "archive", "plan": true}),
    )
    .await;
    call(
        "title_move",
        json!({"title_id": title_id, "media_path_id": "archive", "files": plan["files"]}),
    )
    .await;
    let download = world.path(format!("downloads/{FOUND}/{FOUND}.mkv"));
    std::fs::create_dir_all(download.parent().unwrap()).unwrap();
    std::fs::write(&download, b"the second episode").unwrap();
    world.client.complete(
        &ClientDownloadId::new("fake-1"),
        vec![DownloadFile {
            path: download,
            bytes: 18,
        }],
    );
    for _ in 0..3 {
        engine.tick().await.unwrap();
    }
    let (job, _) = world.job(&engine, &jobs[0]).await;
    assert_eq!(job.stage, Stage::Process, "waits for the move");
    assert_eq!(world.live().await, [format!("films:{HELD}")]);

    engine.run_tasks().await;
    for _ in 0..3 {
        engine.tick().await.unwrap();
    }
    let live = world.live().await;
    assert_eq!(live.len(), 2, "{live:?}");
    assert!(
        live.iter().all(|file| file.starts_with("archive:")),
        "{live:?}"
    );
}

/// The file Placer, but the first `same_filesystem` after `armed` runs `then` first: inside a
/// move's plan, once its walk has listed the files.
#[derive(Default)]
struct InThePlan {
    armed: AtomicBool,
    then: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl Placer for InThePlan {
    fn place(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let job = job.clone();
        let methods = methods.to_vec();
        Box::pin(
            async move { (FilePlacer.place(source, destination, &job, &methods, retire)).await },
        )
    }

    fn probe(
        &self,
        dir: std::path::PathBuf,
    ) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }

    fn same_filesystem(&self, a: &Path, b: &Path) -> std::io::Result<bool> {
        if self.armed.swap(false, Ordering::SeqCst)
            && let Some(then) = self.then.get()
        {
            then();
        }
        FilePlacer.same_filesystem(a, b)
    }
}

/// S01E01 held in `films`, S01E02's Download fetched, and the move to `archive` planned. The
/// next plan's walk finishes the Download and runs a round, as the worker could then.
struct Gap {
    world: World,
    engine: Engine,
    title_id: TitleId,
    job: Job,
    placer: Arc<InThePlan>,
}

async fn gap() -> Gap {
    let world = World::with_media_paths(|dir| {
        vec![
            ("films", dir.join("films")),
            ("archive", dir.join("archive")),
        ]
    });
    let indexer: Arc<dyn IndexerProtocol> =
        FakeFeed::finding(vec![common::release_from("tracker", FOUND)]);
    let indexers = BTreeMap::from([(IndexerId::new("tracker"), indexer)]);
    let profiles = common::profiles(json!({"hd": {
        "levels": [{ "resolution": "any" }],
        "choose_after": "0s",
    }}));
    let placer = Arc::new(InThePlan::default());
    let plugins = Plugins {
        indexers: Arc::new(move || indexers.clone()),
        profiles,
        placer: placer.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let show = world
        .matched_show("Glass Harbour", 2020, "hd", &[(1, 1), (1, 2)], Some(45))
        .await;
    let title_id = show.title.id.clone();
    let held = world.path(format!("films/{HELD}"));
    std::fs::create_dir_all(held.parent().unwrap()).unwrap();
    std::fs::write(&held, b"the first episode").unwrap();
    let id = title_id.clone();
    world
        .store
        .call(move |c| {
            let s01e01 = want::parts(c, &id)?[0].id.clone();
            want::set_part_state(c, &s01e01, PartState::Available)?;
            common::hold(c, &s01e01, "films", HELD, 17, r#"{"resolution":"720p"}"#)?;
            Ok(())
        })
        .await
        .unwrap();
    let jobs = engine.search_title(title_id.clone()).await.unwrap();
    engine.tick().await.unwrap();
    assert_eq!(world.client.added().len(), 1, "S01E02 fetched");
    let download = world.path(format!("downloads/{FOUND}/{FOUND}.mkv"));
    std::fs::create_dir_all(download.parent().unwrap()).unwrap();
    std::fs::write(&download, b"the second episode").unwrap();
    let (client, ticked) = (world.client.clone(), engine.clone());
    let finish = move || {
        client.complete(
            &ClientDownloadId::new("fake-1"),
            vec![DownloadFile {
                path: download.clone(),
                bytes: 18,
            }],
        );
        tokio::runtime::Handle::current()
            .block_on(ticked.tick())
            .unwrap();
    };
    assert!(placer.then.set(Box::new(finish)).is_ok(), "set once");
    Gap {
        world,
        engine,
        title_id,
        job: jobs[0].clone(),
        placer,
    }
}

impl Gap {
    /// After the move: the Download waited for it, then landed with the rest in `archive`.
    async fn placed_with_the_rest(&self) {
        let (job, _) = self.world.job(&self.engine, &self.job).await;
        assert_eq!(job.stage, Stage::Process, "waits for the move");
        self.engine.run_tasks().await;
        for _ in 0..3 {
            self.engine.tick().await.unwrap();
        }
        let live = self.world.live().await;
        assert_eq!(live.len(), 2, "{live:?}");
        assert!(
            live.iter().all(|file| file.starts_with("archive:")),
            "{live:?}"
        );
    }
}

// Mutations: `move_title` not marking the Title `queuing`, or `start_file_work` not reading the
// mark: S01E02 is placed in `films` after the walk listed the folder, and stays there.
#[tokio::test]
async fn a_download_finished_while_title_move_plans_waits_and_lands_with_the_rest() {
    let gap = gap().await;
    let archive = MediaPathId::new("archive");
    let plan = (gap.engine)
        .move_title(
            gap.title_id.clone(),
            Some(archive.clone()),
            Commit::Plan,
            None,
            "ada".into(),
        )
        .await
        .unwrap();
    gap.placer.armed.store(true, Ordering::SeqCst);
    let moved = (gap.engine)
        .move_title(
            gap.title_id.clone(),
            Some(archive),
            Commit::Apply,
            Some(plan.files),
            "ada".into(),
        )
        .await
        .unwrap();
    assert!(moved.applied);
    assert!(
        !gap.placer.armed.load(Ordering::SeqCst),
        "finished in the plan"
    );
    gap.placed_with_the_rest().await;
}

// Mutation: `add_tasks` not marking the Titles `queuing`: S01E02 is placed in `films` after the
// walk listed the folder, and stays there.
#[tokio::test]
async fn a_download_finished_while_task_add_plans_a_move_waits_and_lands_with_the_rest() {
    let gap = gap().await;
    gap.placer.armed.store(true, Ordering::SeqCst);
    let change = TaskChange {
        kind: "file.move".into(),
        title_id: Some(gap.title_id.clone()),
        fields: serde_json::Map::from_iter([("media_path_id".into(), "archive".into())]),
    };
    let added = gap
        .engine
        .add_tasks(vec![change], "ada".into(), false)
        .await
        .unwrap();
    assert_eq!(added[0].refused, None);
    assert!(
        !gap.placer.armed.load(Ordering::SeqCst),
        "finished in the plan"
    );
    gap.placed_with_the_rest().await;
}

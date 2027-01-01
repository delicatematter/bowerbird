//! A Download of a Title finished while its move is queued, or while the move is
//! planned and queued: placed between the move's file Tasks, or after its plan listed
//! the files, its file would stay behind in the old Media path, splitting the Title.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{JobId, MediaPathId, TitleId};
use bowerbird_core::plugin::{
    ClientDownloadId, DestinationPath, DownloadFile, Placed, PlacementMethod, Placer, Retire,
    SourcePath, StorageProbe,
};
use bowerbird_core::{OperationError, PartState};
use bowerbird_engine::{Job, Stage, TaskChange};
use bowerbird_files::placer::FilePlacer;
use bowerbird_library::gauges::Statting;
use bowerbird_wants::want::{self, Commit};
use common::{Rig, World, levels, release_from, user};
use futures::future::BoxFuture;
use serde_json::json;

const HELD: &str = "Glass Harbour (2020)/Season 01/Glass Harbour - S01E01.mkv";
const FOUND: &str = "Glass.Harbour.S01E02.1080p.WEB-DL-GROUP";

/// The file Placer, but the first `renames_between` after `armed` runs `then` first: inside a
/// move's plan, once its walk has listed the files.
#[derive(Default)]
struct InThePlan {
    armed: AtomicBool,
    then: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl Placer for InThePlan {
    fn place_file(
        &self,
        source: SourcePath,
        destination: DestinationPath,
        job: &JobId,
        methods: &[PlacementMethod],
        retire: Option<Retire>,
    ) -> BoxFuture<'_, Result<Placed, OperationError>> {
        let job = job.clone();
        let methods = methods.to_vec();
        Box::pin(async move {
            (FilePlacer.place_file(source, destination, &job, &methods, retire)).await
        })
    }

    fn probe(&self, dir: PathBuf) -> BoxFuture<'_, Result<StorageProbe, OperationError>> {
        FilePlacer.probe(dir)
    }

    fn renames_between(&self, a: &Path, b: &Path) -> std::io::Result<bool> {
        if self.armed.swap(false, Ordering::SeqCst)
            && let Some(then) = self.then.get()
        {
            then();
        }
        FilePlacer.renames_between(a, b)
    }
}

/// S01E01 held in `films`, and S01E02's Download fetched but not finished.
struct Gap {
    rig: Rig,
    title_id: TitleId,
    job: Job,
    /// S01E02's video, written.
    download: PathBuf,
    placer: Arc<InThePlan>,
}

impl std::ops::Deref for Gap {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

async fn gap() -> Gap {
    let world = World::with_media_paths(|dir| {
        vec![
            ("films", dir.join("films")),
            ("archive", dir.join("archive")),
        ]
    });
    let placer = Arc::new(InThePlan::default());
    let feed = FakeFeed::finding(vec![release_from("tracker", FOUND)]);
    let rig = Rig::with(world, json!({ "hd": levels(&["any"]) }), |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", feed)]);
        plugins.placer = placer.clone();
    });
    let show = rig
        .matched_show("Glass Harbour", 2020, "hd", &[(1, 1), (1, 2)], Some(45))
        .await;
    let title_id = show.title.id;
    let held = rig.path(format!("films/{HELD}"));
    std::fs::create_dir_all(held.parent().unwrap()).unwrap();
    std::fs::write(&held, b"the first episode").unwrap();
    let id = title_id.clone();
    let s01e02 = rig
        .store
        .call(move |c| {
            let parts = want::parts(c, &id)?;
            let s01e01 = parts[0].id.clone();
            want::set_part_state(c, &s01e01, PartState::Available)?;
            common::hold(
                c,
                &s01e01,
                "films",
                HELD,
                17,
                r#"{"resolution":"720p","three_d":false,"interlaced":false}"#,
            )?;
            Ok(parts[1].id.clone())
        })
        .await
        .unwrap();
    let jobs = rig.engine.search_title(title_id.clone()).await.unwrap();
    rig.engine.tick().await.unwrap();
    assert_eq!(rig.client.added().len(), 1, "S01E02 fetched");
    let download = rig.path(format!("downloads/{FOUND}/{FOUND}.mkv"));
    std::fs::create_dir_all(download.parent().unwrap()).unwrap();
    std::fs::write(&download, b"the second episode").unwrap();
    Gap {
        rig,
        title_id,
        job: (jobs.into_iter())
            .find(|job| job.part_ids.contains(&s01e02))
            .unwrap(),
        download,
        placer,
    }
}

impl Gap {
    /// What finishes the Download.
    fn finish(&self) -> impl Fn() + Send + Sync + 'static {
        let (client, download) = (self.client.clone(), self.download.clone());
        move || {
            let file = DownloadFile {
                path: download.clone(),
                bytes: 18,
            };
            client.complete(&ClientDownloadId::new("fake-1"), vec![file]);
        }
    }

    /// The next plan's walk finishes the Download and runs a round, as the worker could then.
    fn arm(&self) {
        let (finish, engine) = (self.finish(), self.engine.clone());
        let then = move || {
            finish();
            tokio::runtime::Handle::current()
                .block_on(engine.tick())
                .unwrap();
        };
        assert!(self.placer.then.set(Box::new(then)).is_ok(), "set once");
        self.placer.armed.store(true, Ordering::SeqCst);
    }

    /// The Download waits for the move, then lands with the rest in `archive`.
    async fn placed_with_the_rest(&self, case: &str) {
        let (job, _) = self.world.job(&self.engine, &self.job).await;
        assert_eq!(job.stage, Stage::Process, "{case}: waits for the move");
        assert_eq!(self.live().await, [format!("films:{HELD}")], "{case}");
        self.engine.run_tasks().await;
        self.tick().await;
        let live = self.live().await;
        assert_eq!(live.len(), 2, "{case}: {live:?}");
        assert!(
            live.iter().all(|file| file.starts_with("archive:")),
            "{case}: {live:?}"
        );
    }
}

#[tokio::test]
async fn a_download_finished_while_a_move_is_queued_is_placed_where_the_title_moved() {
    let gap = gap().await;
    let mut registry = gap.registry();
    bowerbird_library::register(
        &mut registry,
        &gap.store,
        &gap.bus,
        &gap.library_config,
        &gap.profiles,
        gap.engine.library_scan(),
        &Statting::default(),
        &bowerbird_wants::testing::no_remove_refused(),
        &gap.engine.facts_of(),
    )
    .unwrap();
    let mut input = json!({"title_id": gap.title_id, "media_path_id": "archive", "plan": true});
    let plan = (registry.call(user(), "title_move", input.clone()))
        .await
        .unwrap();
    input["plan"] = json!(false);
    input["files"] = plan["files"].clone();
    (registry.call(user(), "title_move", input)).await.unwrap();

    gap.finish()();
    gap.tick().await;
    gap.placed_with_the_rest("queued").await;
}

/// The same while the move is planned, by either operation that plans one.
#[tokio::test]
async fn a_download_finished_while_a_move_is_planned_waits_and_lands_with_the_rest() {
    for planner in ["title_move", "task_add"] {
        let gap = gap().await;
        if planner == "title_move" {
            let archive = MediaPathId::new("archive");
            let move_to = |commit, files| {
                let to = Some(archive.clone());
                (gap.engine).move_title(gap.title_id.clone(), to, commit, files, "ada".into())
            };
            let plan = move_to(Commit::Plan, None).await.unwrap();
            gap.arm();
            let moved = move_to(Commit::Apply, Some(plan.files)).await.unwrap();
            assert!(moved.applied, "{planner}");
        } else {
            gap.arm();
            let change = TaskChange {
                kind: "file.move".into(),
                title_id: Some(gap.title_id.clone()),
                fields: serde_json::Map::from_iter([("media_path_id".into(), "archive".into())]),
            };
            let added = (gap.engine).add_tasks(vec![change], "ada".into(), false, true);
            assert_eq!(added.await.unwrap()[0].refused, None, "{planner}");
        }
        assert!(
            !gap.placer.armed.load(Ordering::SeqCst),
            "{planner}: finished in the plan"
        );
        gap.placed_with_the_rest(planner).await;
    }
}

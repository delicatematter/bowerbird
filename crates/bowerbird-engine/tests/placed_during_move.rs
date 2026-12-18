//! A Download of a Title finished while its move is queued (#2693): placed between the move's
//! file Tasks, its file would stay behind in the old Media path, splitting the Title.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, IndexerProtocol};
use bowerbird_core::{CallContext, Caller, PartState};
use bowerbird_engine::{Plugins, Stage};
use bowerbird_library::gauges::Statting;
use bowerbird_placer::FilePlacer;
use bowerbird_wants::want;
use common::World;
use serde_json::json;

const HELD: &str = "Glass Harbour (2020)/Season 01/Glass Harbour - S01E01.mkv";
const FOUND: &str = "Glass.Harbour.S01E02.1080p.WEB-DL-GROUP";

// Mutations: `start_file_work` not waiting on a queued move: S01E02 is placed in `films` and
// stays there. `claim_move` counting a Job that waits in Process: the move's Task meets Busy
// and is queued again, so S01E01 never moves.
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

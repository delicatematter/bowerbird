//! A save of the engine's settings restarts nothing, and the next use takes the new value.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFigures, DownloadFile, DownloadState, IndexerProtocol,
};
use bowerbird_core::{PartState, WarningKind, date};
use bowerbird_engine::Plugins;
use bowerbird_wants::want::Commit;
use common::{World, now};
use serde_json::json;

const MINUTE: i64 = 60;
const DAY: i64 = 24 * 3600;

/// `hd`: any resolution, chosen at once; the Indexer `fake` finds `found`.
fn plugins(world: &World, found: Arc<dyn IndexerProtocol>) -> Plugins {
    Plugins {
        indexers: common::indexers(vec![("fake", found)]),
        profiles: common::profiles(json!({"hd": {
            "levels": [{ "resolution": "any" }],
            "choose_after": "0s",
        }})),
        ..world.plugins()
    }
}

/// Two, so a stalled one has another to be replaced by.
fn dune() -> Arc<FakeFeed> {
    FakeFeed::finding(vec![
        common::release_from("fake", "Dune.2021.1080p.WEB-DL-GROUP"),
        common::release_from("fake", "Dune.2021.720p.WEB-DL-OTHER"),
    ])
}

/// A held film `Dune (2021)`, its video on disk.
async fn held_dune(world: &World) -> (bowerbird_core::Want, std::path::PathBuf) {
    let available = PartState::Available;
    let (want, part) = world
        .matched_film("Dune", 2021, "hd", available, None)
        .await;
    let video = world.path("films/Dune (2021)/Dune (2021).mkv");
    std::fs::create_dir_all(video.parent().unwrap()).unwrap();
    std::fs::write(&video, b"video").unwrap();
    world
        .store
        .call(move |c| {
            common::hold(
                c,
                &part,
                "films",
                "Dune (2021)/Dune (2021).mkv",
                5,
                r#"{"source":"web_dl","resolution":"720p","modifier":null}"#,
            )
        })
        .await
        .unwrap();
    (want, video)
}

/// #2793. Mutation: the default `delete_files_of_removed_titles: false`: the video stays.
#[tokio::test]
async fn a_fresh_instance_deletes_a_removed_titles_files() {
    let world = World::new();
    let (engine, _saving) = world.saving_engine(world.plugins());
    let (want, video) = held_dune(&world).await;

    let removed = engine
        .remove_title(want.title.id, Commit::Apply, "local".into(), None)
        .await
        .unwrap();
    assert!(removed.deletes_files);
    assert!(!video.exists());
}

/// #2793. Mutation: a saved `false` ignored for the default: the video is deleted.
#[tokio::test]
async fn a_saved_off_keeps_a_removed_titles_files() {
    let world = World::new();
    let (engine, saving) = world.saving_engine(world.plugins());
    let (want, video) = held_dune(&world).await;

    saving.save("storage.delete_files_of_removed_titles", json!(false));
    let removed = engine
        .remove_title(want.title.id, Commit::Apply, "local".into(), None)
        .await
        .unwrap();
    assert!(!removed.deletes_files);
    assert!(video.exists());
}

#[tokio::test]
async fn take_files_it_cannot_check_applies_to_the_next_release() {
    let world = World::new();
    let plugins = Plugins {
        container_reader: Arc::new(bowerbird_files::process::HeaderReader),
        ..plugins(&world, dune())
    };
    let (engine, saving) = world.saving_engine(plugins);
    let missing = PartState::Missing;
    let (want, _) = world.matched_film("Dune", 2021, "hd", missing, None).await;

    saving.save("storage.take_files_it_cannot_check", json!(true));
    engine.search(want.id).await.unwrap();
    engine.tick().await.unwrap();
    let iso = world.path("downloads/Dune/dune.iso");
    std::fs::create_dir_all(iso.parent().unwrap()).unwrap();
    std::fs::write(&iso, b"CD001").unwrap();
    let file = DownloadFile {
        path: iso,
        bytes: 5,
    };
    world
        .client
        .complete(&ClientDownloadId::new("fake-1"), vec![file]);
    engine.tick().await.unwrap();
    assert_eq!(world.live().await.len(), 1, "placed");
}

/// The Download stalled two days before the save: the next check judges it by the new limit.
#[tokio::test]
async fn replace_stalled_after_applies_at_the_next_check() {
    let world = World::new();
    let (engine, saving) = world.saving_engine(plugins(&world, dune()));
    let missing = PartState::Missing;
    let (want, _) = world.matched_film("Dune", 2021, "hd", missing, None).await;
    engine.search_title(want.title.id).await.unwrap();
    engine.tick_at(now()).await.unwrap();
    let id = ClientDownloadId::new("fake-1");
    assert_eq!(world.client.added().len(), 1, "added");
    let figures = DownloadFigures {
        bytes: Some(100),
        bytes_done: Some(50),
        ..DownloadFigures::default()
    };
    world
        .client
        .set_status(&id, DownloadState::Downloading, 0.5, figures);

    tokio::time::pause();
    engine.tick_at(now()).await.unwrap();
    tokio::time::advance(Duration::from_secs(2 * 86_400)).await;
    engine.tick_at(now()).await.unwrap();
    assert!(world.client.removed().is_empty(), "within 7 days");
    saving.save("downloads.replace_stalled_after", json!("1d"));
    engine.tick_at(now()).await.unwrap();
    assert_eq!(world.client.removed(), [id], "past 1 day");
}

/// The Download got no data in the two hours before the save: the next check judges it by
/// the new limit.
#[tokio::test]
async fn replace_not_started_after_applies_at_the_next_check() {
    let world = World::new();
    let (engine, saving) = world.saving_engine(plugins(&world, dune()));
    let missing = PartState::Missing;
    let (want, _) = world.matched_film("Dune", 2021, "hd", missing, None).await;
    engine.search_title(want.title.id).await.unwrap();
    engine.tick_at(now()).await.unwrap();
    let id = ClientDownloadId::new("fake-1");
    assert_eq!(world.client.added().len(), 1, "added");
    let figures = DownloadFigures {
        bytes: Some(100),
        bytes_done: Some(0),
        ..DownloadFigures::default()
    };
    world
        .client
        .set_status(&id, DownloadState::Downloading, 0.0, figures);

    tokio::time::pause();
    engine.tick_at(now()).await.unwrap();
    tokio::time::advance(Duration::from_secs(2 * 3_600)).await;
    engine.tick_at(now()).await.unwrap();
    assert!(world.client.removed().is_empty(), "within 1 day");
    saving.save("downloads.replace_not_started_after", json!("1h"));
    engine.tick_at(now()).await.unwrap();
    assert_eq!(world.client.removed(), [id], "past 1 hour");
}

#[tokio::test]
async fn backlog_search_applies_to_its_next_search() {
    let indexer = FakeFeed::new(true);
    let world = World::new();
    let (engine, saving) = world.saving_engine(plugins(&world, indexer.clone()));
    for (name, year) in [("Alien", 1979), ("Dune", 2021), ("Up", 2009)] {
        let missing = PartState::Missing;
        world.matched_film(name, year, "hd", missing, None).await;
    }
    let run = async |at: i64| {
        engine.pace_at(at).await;
        engine.tick_at(at).await.unwrap();
    };
    let start = now();
    engine.follow(start).await;
    for minute in 0..3 {
        run(start + minute * MINUTE).await;
    }
    assert_eq!(indexer.searches(), 3, "each once, a minute apart");

    // A day on, every Part is due; every 15 minutes the next backlog search would wait.
    let day = start + DAY + MINUTE;
    run(day).await;
    assert_eq!(indexer.searches(), 4);
    saving.save("trackers.backlog_search", json!("1m"));
    run(day + 2 * MINUTE).await;
    assert_eq!(indexer.searches(), 5, "a minute apart");
    saving.save("trackers.backlog_search", json!("0s"));
    run(day + 30 * MINUTE).await;
    assert_eq!(indexer.searches(), 5, "off");
}

#[tokio::test]
async fn ask_after_applies_to_the_next_settle() {
    let world = World::new();
    let (engine, saving) = world.saving_engine(world.plugins());
    let missing = PartState::Missing;
    world.matched_film("Dune", 2021, "hd", missing, None).await;
    let month_ago = date::timestamp(now() - 30 * DAY);
    world
        .store
        .call(move |c| {
            c.execute(
                "UPDATE want SET body = json_set(body, '$.matched_at', ?1)",
                [&month_ago],
            )?;
            c.execute(
                "UPDATE part SET body = json_set(body, '$.release_dates.digital', ?1)",
                [&month_ago[..10]],
            )?;
            Ok(())
        })
        .await
        .unwrap();

    engine.tick().await.unwrap();
    assert!(
        world
            .open_warnings(WarningKind::StillWanted)
            .await
            .is_empty()
    );
    saving.save("wants.ask_after", json!("7d"));
    engine.tick().await.unwrap();
    assert_eq!(world.open_warnings(WarningKind::StillWanted).await.len(), 1);
}

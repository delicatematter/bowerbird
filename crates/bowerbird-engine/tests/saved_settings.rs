//! A save of the engine's settings restarts nothing, and the next use takes the new value.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFigures, DownloadFile, DownloadState, TrackerProtocol,
};
use bowerbird_core::{PartState, Want, WarningKind, date};
use bowerbird_engine::Plugins;
use bowerbird_titles::want::Commit;
use common::{DAY, World, levels, now, release_from};
use serde_json::json;

/// `hd`: any resolution, chosen at once; the Tracker `tracker` finds `found`.
fn plugins(world: &World, found: Arc<dyn TrackerProtocol>) -> Plugins {
    Plugins {
        trackers: common::trackers(vec![("tracker", found)]),
        profiles: common::profiles(json!({ "hd": levels(&["any"]) })),
        ..world.plugins()
    }
}

/// Two, so a stalled one has another to be replaced by.
fn dune() -> Arc<FakeFeed> {
    FakeFeed::finding(vec![
        release_from("tracker", "Dune.2021.1080p.WEB-DL-GROUP"),
        release_from("tracker", "Dune.2021.720p.WEB-DL-OTHER"),
    ])
}

/// The held film `name`, its video on disk.
async fn held(world: &World, name: &str) -> (Want, PathBuf) {
    let available = PartState::Available;
    let (want, part) = world.matched_film(name, 2021, "hd", available, None).await;
    let relative = format!("{name} (2021)/{name} (2021).mkv");
    let video = world.path("films").join(&relative);
    std::fs::create_dir_all(video.parent().unwrap()).unwrap();
    std::fs::write(&video, b"video").unwrap();
    let quality = r#"{"source":"web_dl","resolution":"720p","modifier":null,"three_d":false,"interlaced":false}"#;
    world
        .store
        .call(move |c| common::hold(c, &part, "films", &relative, 5, quality))
        .await
        .unwrap();
    (want, video)
}

/// A fresh instance deletes a removed Title's files; saved off, the next removal keeps
/// them.
#[tokio::test]
async fn a_removed_titles_files_are_deleted_until_a_save_turns_it_off() {
    let world = World::new();
    let (engine, saving) = world.saving_engine(world.plugins());
    for (step, name, deletes) in [("fresh", "Dune", true), ("saved off", "Alien", false)] {
        let (want, video) = held(&world, name).await;
        if !deletes {
            saving.save("storage.delete_files_of_removed_titles", json!(false));
        }
        let removed = engine
            .remove_title(want.title.id, Commit::Apply, "local".into(), Some(deletes))
            .await
            .unwrap();
        assert_eq!(removed.deletes_files, deletes, "{step}");
        assert_eq!(video.exists(), !deletes, "{step}");
    }
}

#[tokio::test]
async fn allow_unchecked_files_applies_to_the_next_release() {
    let world = World::new();
    let plugins = Plugins {
        container_reader: Arc::new(bowerbird_media_reader::HeaderReader),
        ..plugins(&world, dune())
    };
    let (engine, saving) = world.saving_engine(plugins);
    let missing = PartState::Missing;
    let (want, _) = world.matched_film("Dune", 2021, "hd", missing, None).await;

    saving.save("storage.allow_unchecked_files", json!(true));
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

/// The Download got no data for two days, or 4% a day: a check judges it by the setting just
/// saved.
#[tokio::test]
async fn stuck_after_and_least_progress_apply_at_the_next_check() {
    for (setting, a_day, before, saved, after) in [
        ("stuck_after", 0, 2, "1d", 0),
        ("least_daily_progress", 4, 8, "5%", 7),
    ] {
        let world = World::new();
        let (engine, saving) = world.saving_engine(plugins(&world, dune()));
        let missing = PartState::Missing;
        let (want, _) = world.matched_film("Dune", 2021, "hd", missing, None).await;
        engine.search_title(want.title.id).await.unwrap();
        engine.tick_at(now()).await.unwrap();
        let id = ClientDownloadId::new("fake-1");
        assert_eq!(world.client.added().len(), 1, "added");
        let poll = async |day: u64| {
            let figures = DownloadFigures {
                bytes: Some(100),
                bytes_done: Some(10 + a_day * day),
                ..DownloadFigures::default()
            };
            (world.client).set_status(&id, DownloadState::Downloading, 0.0, figures);
            engine.tick_at(now()).await.unwrap();
            engine.give_up_stuck().await.unwrap()
        };
        tokio::time::pause();
        poll(0).await;
        for day in 1..=before {
            tokio::time::advance(Duration::from_secs(86_400)).await;
            assert_eq!(poll(day).await, Some(0), "{setting}");
        }
        saving.save(&format!("downloads.{setting}"), json!(saved));
        let mut canceled = poll(before).await;
        for day in before + 1..=before + after {
            assert_eq!(canceled, Some(0), "{setting}");
            tokio::time::advance(Duration::from_secs(86_400)).await;
            canceled = poll(day).await;
        }
        assert_eq!(canceled, Some(1), "{setting}");
        tokio::time::resume();
    }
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
    saving.save("schedules.ask_if_still_wanted_after", json!("7d"));
    engine.tick().await.unwrap();
    assert_eq!(world.open_warnings(WarningKind::StillWanted).await.len(), 1);
}

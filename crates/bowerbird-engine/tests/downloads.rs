//! What the engine asks the download client, and how often: one request per tick for
//! every running Download, one list call per seeding sweep.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::FakeIndexerProtocol;
use bowerbird_core::id::{IndexerId, ReleaseId, TitleId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFigures, DownloadFile, DownloadState};
use bowerbird_core::{DownloadLink, ExternalIds, PartState, Release, date};
use bowerbird_engine::{DownloadSettings, Engine, Plugins};
use bowerbird_store::WantSettings;
use bowerbird_store::want;
use common::World;

/// `Heronaa`, `Heronab`, ...: one word, so no part reads as a language or a tag.
fn name(n: usize) -> String {
    let (first, second) = (b'a' + (n / 26) as u8, b'a' + (n % 26) as u8);
    format!("Heron{}{}", first as char, second as char)
}

fn release(n: usize) -> Release {
    let name = format!("{}.2020.1080p.WEB-DL-GROUP", name(n));
    Release {
        id: ReleaseId::of(&IndexerId::new("fake"), &name),
        indexer_id: IndexerId::new("fake"),
        name,
        link: DownloadLink::marked(
            &format!("magnet:?xt=urn:btih:{n:040x}"),
            &bowerbird_core::Access::default(),
        ),
        bytes: Some(1),
        seeders: Some(5),
        peers: None,
        published_at: None,
        ids: ExternalIds::default(),
        info_url: None,
        info_hash: None,
    }
}

/// `count` films, each with its Download added and running.
async fn downloading(count: usize, downloads: DownloadSettings) -> (World, Engine, Vec<TitleId>) {
    let world = World::new();
    let releases = (0..count).map(release).collect();
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", Arc::new(FakeIndexerProtocol::new(releases)))]),
        profiles: common::profiles(serde_json::json!({"up": {
            "levels": [{ "resolution": "1080p" }],
            "choose_after_hours": 0,
        }})),
        ..world.plugins()
    };
    let engine = Engine::new(
        world.settings(),
        downloads,
        WantSettings::default(),
        world.indexer_settings.clone(),
        world.store.clone(),
        world.bus.clone(),
        plugins,
        world.placement.clone(),
    );
    let mut titles = Vec::new();
    for n in 0..count {
        let (want, _) = world
            .matched_film(&name(n), 2020, "up", PartState::Missing, None)
            .await;
        engine.search_title(want.title.id.clone()).await.unwrap();
        titles.push(want.title.id);
    }
    engine.tick_at(common::now()).await.unwrap();
    assert_eq!(world.client.added().len(), count, "every Download added");
    (world, engine, titles)
}

fn id(n: usize) -> ClientDownloadId {
    ClientDownloadId::new(format!("fake-{}", n + 1))
}

/// When the client gave the figures stored for the film's Download.
async fn reported_at(world: &World, title_id: &TitleId) -> Option<String> {
    let title_id = title_id.clone();
    world
        .store
        .call(move |c| want::downloads(c, std::slice::from_ref(&title_id)))
        .await
        .unwrap()
        .into_values()
        .flatten()
        .next()
        .map(|progress| progress.reported_at)
}

#[tokio::test]
async fn fifty_running_downloads_are_read_in_one_request_per_tick() {
    let (world, engine, titles) = downloading(50, DownloadSettings::default()).await;
    let half = |bytes_done| DownloadFigures {
        bytes: Some(100),
        bytes_done: Some(bytes_done),
        ..DownloadFigures::default()
    };
    for n in 0..50 {
        world
            .client
            .set_status(&id(n), DownloadState::Downloading, 0.5, half(50));
    }
    let start = common::now();
    let before = world.client.downloads_calls();
    engine.tick_at(start).await.unwrap();
    assert_eq!(world.client.downloads_calls(), before + 1, "one for all 50");
    let first = Some(date::timestamp(start));
    assert_eq!(reported_at(&world, &titles[0]).await, first);

    engine.tick_at(start + 30).await.unwrap();
    assert_eq!(world.client.downloads_calls(), before + 2);
    assert_eq!(
        reported_at(&world, &titles[0]).await,
        first,
        "the same figures are not written again"
    );

    world
        .client
        .set_status(&id(0), DownloadState::Downloading, 0.6, half(60));
    engine.tick_at(start + 60).await.unwrap();
    assert_eq!(
        reported_at(&world, &titles[0]).await,
        Some(date::timestamp(start + 60)),
        "moved on"
    );
    assert_eq!(reported_at(&world, &titles[1]).await, first);
}

#[tokio::test]
async fn the_seeding_sweep_reads_every_ratio_in_one_call_every_ten_minutes() {
    let downloads = DownloadSettings {
        remove_at_ratio: Some(2.0),
        ..DownloadSettings::default()
    };
    let (world, engine, _) = downloading(3, downloads).await;
    for n in 0..3 {
        let path = PathBuf::from(format!("/downloads/{}.mkv", name(n)));
        world
            .client
            .complete(&id(n), vec![DownloadFile { path, bytes: 1 }]);
    }
    let start = common::now();
    engine.tick_at(start).await.unwrap();
    assert_eq!(world.client.list_calls(), 1, "placed, then one sweep");

    let seeded = DownloadFigures {
        ratio: Some(2.5),
        ..DownloadFigures::default()
    };
    world
        .client
        .set_status(&id(0), DownloadState::Completed, 1.0, seeded);
    engine.tick_at(start + 60).await.unwrap();
    assert_eq!(world.client.list_calls(), 1, "not yet ten minutes");
    assert_eq!(world.client.removed(), []);

    engine.tick_at(start + 600).await.unwrap();
    assert_eq!(world.client.list_calls(), 2, "one call for all three");
    assert_eq!(
        world.client.removed(),
        [id(0)],
        "only the one past its ratio"
    );
}

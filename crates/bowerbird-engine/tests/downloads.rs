//! What the engine asks the download client, and how often: one request per tick for
//! every running Download and one list of its category, one more every 2 s while a page
//! is open.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, ReleaseId, TitleId};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFigures, DownloadFile, DownloadProgress, DownloadState,
};
use bowerbird_core::{DownloadLink, ExternalIds, Nudge, PartState, Release, SeedRule, date};
use bowerbird_engine::{AfterPlacing, DownloadSettings, Engine, Plugins};
use bowerbird_store::WantSettings;
use bowerbird_store::want;
use common::World;

/// `Heronaa`, `Heronab`, ...: one word, so no part reads as a language or a tag.
fn name(n: usize) -> String {
    let (first, second) = (b'a' + (n / 26) as u8, b'a' + (n % 26) as u8);
    format!("Heron{}{}", first as char, second as char)
}

fn release(n: usize, seed_rule: Option<SeedRule>) -> Release {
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
        seed_rule,
    }
}

/// `count` films, each with its Download added and running, its Release carrying `seed_rule`.
async fn downloading(
    count: usize,
    downloads: DownloadSettings,
    seed_rule: Option<SeedRule>,
) -> (World, Engine, Vec<TitleId>) {
    let world = World::new();
    let releases = (0..count).map(|n| release(n, seed_rule.clone())).collect();
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", FakeFeed::finding(releases))]),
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
        Default::default(),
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
    let (world, engine, titles) = downloading(50, DownloadSettings::default(), None).await;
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
async fn the_seeding_sweep_reads_every_ratio_from_the_rounds_one_list() {
    let downloads = DownloadSettings {
        remove_at_ratio: Some(2.0),
        ..DownloadSettings::default()
    };
    let (world, engine, _) = downloading(3, downloads, None).await;
    for n in 0..3 {
        let path = PathBuf::from(format!("/downloads/{}.mkv", name(n)));
        world
            .client
            .complete(&id(n), vec![DownloadFile { path, bytes: 1 }]);
    }
    let start = common::now();
    let before = world.client.list_calls();
    engine.tick_at(start).await.unwrap();
    assert_eq!(
        world.client.list_calls(),
        before + 1,
        "placed, then one list"
    );
    assert_eq!(world.client.removed(), []);

    let seeded = DownloadFigures {
        ratio: Some(2.5),
        ..DownloadFigures::default()
    };
    world
        .client
        .set_status(&id(0), DownloadState::Completed, 1.0, seeded);
    engine.tick_at(start + 30).await.unwrap();
    assert_eq!(
        world.client.list_calls(),
        before + 2,
        "one call for all three"
    );
    assert_eq!(
        world.client.removed(),
        [id(0)],
        "only the one past its ratio"
    );
}

const HOUR: i64 = 3600;

fn remove() -> DownloadSettings {
    DownloadSettings {
        after_placing: AfterPlacing::Remove,
        ..DownloadSettings::default()
    }
}

/// One film, its Download completed and placed at `start`.
async fn placed(downloads: DownloadSettings, seed_rule: Option<SeedRule>) -> (World, Engine, i64) {
    let (world, engine, _) = downloading(1, downloads, seed_rule).await;
    let path = PathBuf::from(format!("/downloads/{}.mkv", name(0)));
    world
        .client
        .complete(&id(0), vec![DownloadFile { path, bytes: 1 }]);
    let start = common::now();
    engine.tick_at(start).await.unwrap();
    (world, engine, start)
}

async fn served_seed_rule(world: &World, engine: &Engine) -> serde_json::Value {
    let mut registry = bowerbird_core::Registry::default();
    bowerbird_engine::register(&mut registry, engine, &world.store).unwrap();
    let context = bowerbird_core::CallContext {
        caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let listed = registry
        .call(context, "download_list", serde_json::json!({}))
        .await
        .unwrap();
    listed["downloads"][0]["seed_rule"].clone()
}

#[tokio::test]
async fn remove_waits_for_the_site_s_hours() {
    let rule = SeedRule {
        min_ratio: None,
        min_hours: Some(72.0),
    };
    let (world, engine, start) = placed(remove(), Some(rule)).await;
    assert_eq!(world.client.removed(), []);
    assert_eq!(
        served_seed_rule(&world, &engine).await,
        serde_json::json!({"min_ratio": null, "min_hours": 72.0}),
        "served while it waits"
    );

    engine.tick_at(start + 71 * HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [], "71 of 72 hours");

    engine.tick_at(start + 72 * HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [id(0)]);
}

#[tokio::test]
async fn remove_goes_once_the_site_s_ratio_is_met_before_its_hours() {
    let rule = SeedRule {
        min_ratio: Some(1.0),
        min_hours: Some(72.0),
    };
    let (world, engine, start) = placed(remove(), Some(rule)).await;
    assert_eq!(world.client.removed(), []);

    let seeded = DownloadFigures {
        ratio: Some(1.2),
        ..DownloadFigures::default()
    };
    world
        .client
        .set_status(&id(0), DownloadState::Completed, 1.0, seeded);
    engine.tick_at(start + HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [id(0)]);
}

#[tokio::test]
async fn a_rule_nothing_waits_on_is_not_served() {
    let rule = SeedRule {
        min_ratio: None,
        min_hours: Some(72.0),
    };
    let (world, engine, _) = placed(DownloadSettings::default(), Some(rule)).await;
    assert_eq!(
        served_seed_rule(&world, &engine).await,
        serde_json::Value::Null,
        "kept: no setting would remove it"
    );
}

#[tokio::test]
async fn remove_without_a_site_rule_goes_once_placed() {
    let (world, engine, _) = placed(remove(), None).await;
    assert_eq!(world.client.removed(), [id(0)]);
    assert_eq!(
        served_seed_rule(&world, &engine).await,
        serde_json::Value::Null
    );
}

/// Moves the paused clock on in steps, letting the Live read run at each.
async fn pass(span: Duration) {
    let step = Duration::from_millis(100);
    let mut passed = Duration::ZERO;
    while passed < span {
        tokio::time::advance(step).await;
        tokio::task::yield_now().await;
        passed += step;
    }
}

/// Rows the store's connection has changed, and the newest Event.
async fn writes(world: &World) -> (u64, Option<String>) {
    world
        .store
        .call(|c| {
            let last = bowerbird_store::event_log::last_id(c)?;
            Ok((c.total_changes(), last.map(|id| id.as_str().to_owned())))
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn running_downloads_are_read_every_two_seconds_only_while_a_live_stream_is_open() {
    let (world, engine, _) = downloading(2, DownloadSettings::default(), None).await;
    let figures = |bytes_done| DownloadFigures {
        bytes: Some(100),
        bytes_done: Some(bytes_done),
        ..DownloadFigures::default()
    };
    for n in 0..2 {
        world
            .client
            .set_status(&id(n), DownloadState::Downloading, 0.1, figures(10));
    }
    engine.tick_at(common::now()).await.unwrap();
    let mut nudges = world.bus.subscribe_nudges();
    tokio::time::pause();
    let reader = engine.clone();
    let reading = tokio::spawn(async move { reader.read_live_progress().await });

    let before = world.client.downloads_calls();
    pass(Duration::from_secs(60)).await;
    assert_eq!(world.client.downloads_calls(), before, "no page open");

    let open = world.bus.open_live_stream();
    let stored = writes(&world).await;
    for step in 1..=4u32 {
        world.client.set_status(
            &id(0),
            DownloadState::Downloading,
            0.1 * step as f32,
            figures(10 * u64::from(step)),
        );
        pass(Duration::from_secs(2)).await;
    }
    pass(Duration::from_secs(1)).await;
    assert_eq!(
        world.client.downloads_calls(),
        before + 5,
        "at 0, 2, 4, 6 and 8 s"
    );
    assert_eq!(writes(&world).await, stored, "nothing stored, no Event");
    let mut batches = Vec::new();
    while let Ok(nudge) = nudges.try_recv() {
        if let Nudge::Downloads { downloads } = nudge {
            batches.push(downloads);
        }
    }
    assert_eq!(batches.len(), 5, "one Nudge per read");
    assert!(
        batches.iter().all(|batch| batch.len() == 2),
        "every Download in each"
    );
    let progress = |batch: &[DownloadProgress]| {
        batch
            .iter()
            .find(|download| download.client_download_id == id(0))
            .map(|download| download.figures.bytes_done)
    };
    assert_eq!(progress(&batches[0]), Some(Some(10)));
    assert_eq!(progress(&batches[4]), Some(Some(40)));

    drop(open);
    let closed = world.client.downloads_calls();
    pass(Duration::from_secs(60)).await;
    assert_eq!(world.client.downloads_calls(), closed, "the page closed");
    reading.abort();
}

#[tokio::test]
async fn with_nothing_in_fetch_an_open_page_asks_nothing() {
    let world = World::new();
    let engine = Engine::new(
        world.settings(),
        DownloadSettings::default(),
        WantSettings::default(),
        world.indexer_settings.clone(),
        world.store.clone(),
        world.bus.clone(),
        world.plugins(),
        world.placement.clone(),
        Default::default(),
    );
    tokio::time::pause();
    let reader = engine.clone();
    let reading = tokio::spawn(async move { reader.read_live_progress().await });
    let _open = world.bus.open_live_stream();
    pass(Duration::from_secs(60)).await;
    assert_eq!(world.client.downloads_calls(), 0);
    reading.abort();
}

/// The sample of `series` exactly, e.g. `bowerbird_download_client_failing`.
fn sample(rendered: &str, series: &str) -> Option<f64> {
    rendered
        .lines()
        .find_map(|line| line.strip_prefix(series)?.strip_prefix(' ')?.parse().ok())
}

/// #745: each round's list of the category feeds every transfer name: the counter on the
/// recorder the round runs under, the gauges into each scrape's.
#[tokio::test]
async fn a_scrape_shows_what_the_category_moved() {
    let global = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
    let counters = global.handle();
    let _global = metrics::set_default_local_recorder(&global);
    let (world, engine, _) = downloading(1, DownloadSettings::default(), None).await;
    let figures = |downloaded, uploaded| DownloadFigures {
        bytes_per_second: Some(300),
        upload_bytes_per_second: Some(20),
        bytes_downloaded: Some(downloaded),
        bytes_uploaded: Some(uploaded),
        ..DownloadFigures::default()
    };
    let scrape = || async {
        let recorder = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
        let handle = recorder.handle();
        engine.set_gauges(Arc::new(recorder)).await.unwrap();
        format!("{}{}", counters.render(), handle.render())
    };
    let start = common::now();
    world
        .client
        .set_status(&id(0), DownloadState::Downloading, 0.5, figures(1_000, 10));
    engine.tick_at(start).await.unwrap();
    world
        .client
        .set_status(&id(0), DownloadState::Downloading, 0.6, figures(4_000, 30));
    engine.tick_at(start + 30).await.unwrap();

    let rendered = scrape().await;
    for (series, value) in [
        ("bowerbird_download_client_failing", 0.0),
        (
            r#"bowerbird_downloads_speed_bytes{direction="down"}"#,
            300.0,
        ),
        (r#"bowerbird_downloads_speed_bytes{direction="up"}"#, 20.0),
        (
            r#"bowerbird_transferred_bytes_total{direction="down",indexer="fake"}"#,
            3_000.0,
        ),
        (
            r#"bowerbird_transferred_bytes_total{direction="up",indexer="fake"}"#,
            20.0,
        ),
        (r#"bowerbird_downloads_complete{indexer="fake"}"#, 0.0),
    ] {
        assert_eq!(
            sample(&rendered, series),
            Some(value),
            "{series}\n{rendered}"
        );
    }

    world
        .client
        .fail_lists(Some(bowerbird_core::OperationError::new(
            bowerbird_core::ErrorKind::Unavailable,
            "connection refused",
        )));
    engine.tick_at(start + 60).await.unwrap();
    let rendered = scrape().await;
    assert_eq!(
        sample(&rendered, "bowerbird_download_client_failing"),
        Some(1.0),
        "{rendered}"
    );
    assert!(
        !rendered.contains("bowerbird_downloads_speed_bytes{"),
        "{rendered}"
    );
}

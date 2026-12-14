//! A Download its Job lets go of unplaced (#990): a complete one keeps seeding until its
//! site's seed rule is met, whatever refused or cancelled it; an incomplete one goes at once.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeProcessor};
use bowerbird_core::id::{IndexerId, ReleaseId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, ContainerReader, DownloadFigures, DownloadFile, DownloadState, Processor,
};
use bowerbird_core::{DownloadLink, ExternalIds, PartState, Release, SeedRule, date};
use bowerbird_engine::{DownloadSettings, Engine, EngineSettings, Plugins};
use bowerbird_store::WantSettings;
use bowerbird_store::want;
use common::World;
use rusqlite::OptionalExtension;
use serde_json::{Value, json};

const HOUR: i64 = 3600;
const GB: u64 = 1_000_000_000;

fn hours_72() -> SeedRule {
    SeedRule {
        min_ratio: None,
        min_hours: Some(72.0),
    }
}

fn id() -> ClientDownloadId {
    ClientDownloadId::new("fake-1")
}

fn release(name: &str, bytes: u64, seed_rule: Option<SeedRule>) -> Release {
    Release {
        id: ReleaseId::of(&IndexerId::new("fake"), name),
        indexer_id: IndexerId::new("fake"),
        name: name.to_owned(),
        link: DownloadLink::marked(
            &format!("magnet:?xt=urn:btih:{:040x}", 1),
            &bowerbird_core::Access::default(),
        ),
        bytes: Some(bytes),
        seeders: Some(5),
        peers: None,
        published_at: None,
        ids: ExternalIds::default(),
        info_url: None,
        info_hash: None,
        seed_rule,
    }
}

/// How the film's one Release is fetched and judged.
struct Setup {
    release: Release,
    /// Found with it, but ranked below.
    others: Vec<Release>,
    resolution: &'static str,
    place_unchecked: bool,
    reader: Option<Arc<dyn ContainerReader>>,
    processor: Option<Arc<dyn Processor>>,
    downloads: DownloadSettings,
}

impl Setup {
    fn new(bytes: u64, seed_rule: Option<SeedRule>) -> Self {
        Self {
            release: release("Heron.2020.1080p.WEB-DL-GROUP", bytes, seed_rule),
            others: Vec::new(),
            resolution: "1080p",
            place_unchecked: true,
            reader: None,
            processor: None,
            downloads: DownloadSettings::default(),
        }
    }
}

/// The film's Download added and running.
async fn fetching(world: &World, setup: Setup) -> (Engine, WantId) {
    let default = world.plugins();
    let plugins = Plugins {
        indexers: common::indexers(vec![(
            "fake",
            FakeFeed::finding([vec![setup.release], setup.others].concat()),
        )]),
        profiles: common::profiles(json!({"up": {
            "levels": [{ "resolution": setup.resolution }],
            "choose_after_hours": 0,
        }})),
        container_reader: setup.reader.unwrap_or(default.container_reader.clone()),
        processor: setup.processor,
        ..default
    };
    let settings = EngineSettings {
        place_unchecked: setup.place_unchecked,
        ..world.settings()
    };
    let engine = Engine::new(
        settings,
        setup.downloads,
        WantSettings::default(),
        world.indexer_settings.clone(),
        world.store.clone(),
        world.bus.clone(),
        plugins,
        world.placement.clone(),
        Default::default(),
    );
    let (want, _) = world
        .matched_film("Heron", 2020, "up", PartState::Missing, None)
        .await;
    engine.search_title(want.title.id.clone()).await.unwrap();
    engine.tick_at(common::now()).await.unwrap();
    assert_eq!(world.client.added().len(), 1, "added");
    (engine, want.id)
}

/// `bytes` written under the World's `downloads` folder as `name`.
fn on_disk(world: &World, name: &str, bytes: &[u8]) -> DownloadFile {
    let path = world.path("downloads").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    DownloadFile {
        path,
        bytes: bytes.len() as u64,
    }
}

fn not_on_disk(path: &str, bytes: u64) -> DownloadFile {
    DownloadFile {
        path: path.into(),
        bytes,
    }
}

async fn refusal_cause(world: &World) -> Option<String> {
    world
        .store
        .call(|c| {
            Ok(c.query_row(
                "SELECT json_extract(payload, '$.cause') FROM event
                 WHERE name IN ('release_refused', 'download_replaced')",
                [],
                |row| row.get(0),
            )
            .optional()?)
        })
        .await
        .unwrap()
}

async fn call(world: &World, engine: &Engine, name: &str, input: Value) -> Value {
    let mut registry = bowerbird_core::Registry::default();
    bowerbird_engine::register(&mut registry, engine, &world.store).unwrap();
    let context = bowerbird_core::CallContext {
        caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
    };
    registry.call(context, name, input).await.unwrap()
}

/// Completes the Download with `files` and checks the Release is refused for `cause` and
/// the Download kept until the 72 hours are up, through a restart.
async fn seeds_out_after(world: World, setup: Setup, files: Vec<DownloadFile>, cause: &str) {
    let (engine, _) = fetching(&world, setup).await;
    world.client.complete(&id(), files);
    let start = common::now();
    engine.tick_at(start).await.unwrap();
    assert_eq!(
        refusal_cause(&world).await.as_deref(),
        Some(cause),
        "refused"
    );
    assert_eq!(world.client.removed(), [], "{cause}: kept at once");

    engine.tick_at(start + 71 * HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [], "{cause}: 71 of 72 hours");

    let restarted = world.engine(world.settings(), world.plugins());
    restarted.tick_at(start + 72 * HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [id()], "{cause}: rule met");
}

#[tokio::test]
async fn far_smaller_than_promised_seeds_out_its_rule() {
    let world = World::new();
    let files = vec![not_on_disk("/downloads/Heron/heron.mkv", 1)];
    seeds_out_after(world, Setup::new(8 * GB, Some(hours_72())), files, "short").await;
}

#[tokio::test]
async fn only_a_sample_seeds_out_its_rule() {
    let world = World::new();
    let files = vec![not_on_disk("/downloads/Heron/Sample/heron.sample.mkv", 1)];
    seeds_out_after(world, Setup::new(1, Some(hours_72())), files, "no_video").await;
}

#[tokio::test]
async fn a_disc_image_not_placed_seeds_out_its_rule() {
    let world = World::new();
    let files = vec![not_on_disk("/downloads/Heron/heron.iso", 1)];
    let setup = Setup {
        place_unchecked: false,
        ..Setup::new(1, Some(hours_72()))
    };
    seeds_out_after(world, setup, files, "unchecked").await;
}

#[tokio::test]
async fn a_sample_verify_reads_seeds_out_its_rule() {
    let world = World::new();
    let sample = include_bytes!("fixtures/synthetic/sample-1m30s-1920x1080.mkv");
    let files = vec![on_disk(&world, "heron.mkv", sample)];
    let setup = Setup {
        place_unchecked: false,
        reader: Some(Arc::new(bowerbird_process::HeaderReader)),
        ..Setup::new(sample.len() as u64, Some(hours_72()))
    };
    seeds_out_after(world, setup, files, "verify").await;
}

#[tokio::test]
async fn the_wrong_resolution_seeds_out_its_rule() {
    let world = World::new();
    let film = include_bytes!("fixtures/synthetic/film-1h52m-1920x800.avi");
    let files = vec![on_disk(&world, "Heron/heron.avi", film)];
    let setup = Setup {
        release: release(
            "Heron.2020.2160p.WEB-DL-GROUP",
            film.len() as u64,
            Some(hours_72()),
        ),
        resolution: "2160p",
        place_unchecked: false,
        reader: Some(Arc::new(bowerbird_process::HeaderReader)),
        ..Setup::new(1, None)
    };
    seeds_out_after(world, setup, files, "verify").await;
}

#[tokio::test]
async fn an_encrypted_archive_seeds_out_its_rule() {
    let world = World::new();
    let files = vec![on_disk(&world, "Heron/heron.rar", b"Rar!")];
    let setup = Setup {
        processor: Some(Arc::new(FakeProcessor::refusing("encrypted"))),
        ..Setup::new(4, Some(hours_72()))
    };
    seeds_out_after(world, setup, files, "processor").await;
}

#[tokio::test]
async fn a_refused_download_shows_seeding_until_removed() {
    let world = World::new();
    let (engine, want_id) = fetching(&world, Setup::new(8 * GB, Some(hours_72()))).await;
    world
        .client
        .complete(&id(), vec![not_on_disk("/downloads/heron.mkv", 1)]);
    let start = common::now();
    engine.tick_at(start).await.unwrap();

    let listed = call(&world, &engine, "download_list", json!({})).await;
    let download = &listed["items"][0];
    assert!(download["seeding_since"].is_string(), "{listed}");
    assert_eq!(download["seed_rule"]["min_hours"], 72.0, "{listed}");
    let refusals = call(&world, &engine, "refusal_list", json!({"want_id": want_id})).await;
    assert_eq!(refusals["seeding"], json!(["fake-1"]), "{refusals}");

    engine.tick_at(start + 72 * HOUR).await.unwrap();
    let refusals = call(&world, &engine, "refusal_list", json!({"want_id": want_id})).await;
    assert_eq!(refusals["seeding"], json!([]), "{refusals}");
}

#[tokio::test]
async fn refused_with_no_rule_is_removed_at_once() {
    let world = World::new();
    let (engine, _) = fetching(&world, Setup::new(8 * GB, None)).await;
    world
        .client
        .complete(&id(), vec![not_on_disk("/downloads/heron.mkv", 1)]);
    engine.tick_at(common::now()).await.unwrap();
    assert_eq!(world.client.removed(), [id()]);
}

async fn cancel(world: &World, want_id: &WantId) {
    let (bus, want_id) = (world.bus.clone(), want_id.clone());
    world
        .store
        .call(move |c| want::cancel(c, &bus, &want_id, "local"))
        .await
        .unwrap();
}

#[tokio::test]
async fn cancelled_after_completing_seeds_out_its_rule() {
    let world = World::new();
    let (engine, want_id) = fetching(&world, Setup::new(1, Some(hours_72()))).await;
    // Complete in the client, not yet seen by the Job, which is still in Fetch.
    world
        .client
        .complete(&id(), vec![not_on_disk("/downloads/heron.mkv", 1)]);
    cancel(&world, &want_id).await;
    let start = common::now();
    engine.tick_at(start).await.unwrap();
    assert_eq!(world.client.removed(), [], "kept at once");

    engine.tick_at(start + 71 * HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [], "71 of 72 hours");
    engine.tick_at(start + 72 * HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [id()]);
}

#[tokio::test]
async fn cancelled_before_completing_is_removed_at_once() {
    let world = World::new();
    let (engine, want_id) = fetching(&world, Setup::new(1, Some(hours_72()))).await;
    let half = DownloadFigures {
        bytes: Some(100),
        bytes_done: Some(50),
        ..DownloadFigures::default()
    };
    world
        .client
        .set_status(&id(), DownloadState::Downloading, 0.5, half);
    cancel(&world, &want_id).await;
    engine.tick_at(common::now()).await.unwrap();
    assert_eq!(world.client.removed(), [id()]);
}

/// Stuck with `done` of 100 bytes and replaced: nothing or part, it is incomplete and goes
/// at once.
async fn stalled(done: u64) {
    let world = World::new();
    let setup = Setup {
        others: vec![release("Heron.2020.1080p.WEB-DL-OTHER", 1, None)],
        downloads: DownloadSettings {
            replace_not_started_after_days: 0.0,
            replace_stalled_after_days: 0.0,
            ..DownloadSettings::default()
        },
        ..Setup::new(1, Some(hours_72()))
    };
    let (engine, _) = fetching(&world, setup).await;
    let figures = DownloadFigures {
        bytes: Some(100),
        bytes_done: Some(done),
        ..DownloadFigures::default()
    };
    world.client.set_status(
        &id(),
        DownloadState::Downloading,
        done as f32 / 100.0,
        figures,
    );
    // The first tick starts the clock; the next finds it past the zero limit.
    tokio::time::pause();
    engine.tick_at(common::now()).await.unwrap();
    tokio::time::advance(std::time::Duration::from_secs(60)).await;
    engine.tick_at(common::now()).await.unwrap();
    tokio::time::resume();
    let cause = if done == 0 { "not_started" } else { "stalled" };
    assert_eq!(
        refusal_cause(&world).await.as_deref(),
        Some(cause),
        "refused"
    );
    assert_eq!(world.client.removed(), [id()], "{done} bytes");
}

#[tokio::test]
async fn stalled_at_nothing_is_removed_at_once() {
    stalled(0).await;
}

#[tokio::test]
async fn stalled_part_way_is_removed_at_once() {
    stalled(50).await;
}

/// `name` from `indexer`; every twin is the same torrent, one info hash.
fn twin(indexer: &str, name: &str, bytes: u64) -> Release {
    Release {
        id: ReleaseId::of(&IndexerId::new(indexer), name),
        indexer_id: IndexerId::new(indexer),
        info_hash: Some(format!("{:040x}", 7).parse().unwrap()),
        ..release(name, bytes, Some(hours_72()))
    }
}

/// A Job's first Release, from `fake`, completes far smaller than promised and is refused.
/// The Job then takes its twin from `other`, published at `start` and chosen `choose_after`
/// hours later, which the client answers with the same Download.
async fn refused_then_twin(world: &World, twin_bytes: u64, choose_after: i64) -> (Engine, i64) {
    let start = common::now();
    let first = Release {
        published_at: Some(date::timestamp(start - 1000 * HOUR)),
        ..twin("fake", "Heron.2020.1080p.WEB-DL-GROUP", 8 * GB)
    };
    let second = Release {
        published_at: Some(date::timestamp(start)),
        ..twin("other", "Heron.2020.1080p.BluRay-OTHER", twin_bytes)
    };
    let plugins = Plugins {
        indexers: common::indexers(vec![
            ("fake", FakeFeed::finding(vec![first])),
            ("other", FakeFeed::finding(vec![second])),
        ]),
        profiles: common::profiles(json!({"up": {
            "levels": [{ "resolution": "1080p" }],
            "choose_after_hours": choose_after,
        }})),
        ..world.plugins()
    };
    let settings = EngineSettings {
        place_unchecked: true,
        ..world.settings()
    };
    let engine = world.engine(settings, plugins);
    let (want, _) = world
        .matched_film("Heron", 2020, "up", PartState::Missing, None)
        .await;
    engine.search_title(want.title.id.clone()).await.unwrap();
    engine.tick_at(start).await.unwrap();
    let added = world.client.added();
    assert_eq!(added.len(), 1, "added");
    assert_eq!(added[0].indexer_id, IndexerId::new("fake"), "{added:?}");
    world
        .client
        .complete(&id(), vec![not_on_disk("/downloads/Heron/heron.mkv", 1)]);
    engine.tick_at(start).await.unwrap();
    assert_eq!(
        refusal_cause(world).await.as_deref(),
        Some("short"),
        "refused short"
    );
    // Rechecking: the twin's Job fetches, as it would while the client checks the files.
    world.client.set_status(
        &id(),
        DownloadState::Downloading,
        0.5,
        DownloadFigures::default(),
    );
    engine.tick_at(start + choose_after * HOUR).await.unwrap();
    assert_eq!(world.client.added().len(), 2, "the twin added");
    (engine, start)
}

async fn job(world: &World) -> Value {
    world
        .store
        .call(|c| {
            let body: String = c.query_row("SELECT body FROM job", [], |row| row.get(0))?;
            Ok(serde_json::from_str(&body).unwrap())
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn a_seeding_out_download_its_running_job_fetches_again_is_not_removed() {
    let world = World::new();
    let (engine, start) = refused_then_twin(&world, 8 * GB, 71).await;
    engine.tick_at(start + 72 * HOUR).await.unwrap();
    let job = job(&world).await;
    assert_eq!(job["state"], "running", "{job}");
    assert_eq!(job["client_download_id"], "fake-1", "{job}");
    assert_eq!(world.client.removed(), [], "the running Job's Download");
    assert!(job.get("seeding_out").is_none(), "forgotten: {job}");
}

#[tokio::test]
async fn a_seeding_out_download_its_job_placed_from_again_is_not_removed() {
    let world = World::new();
    let (engine, start) = refused_then_twin(&world, 1, 0).await;
    let job = job(&world).await;
    assert_eq!(job["state"], "succeeded", "{job}");
    assert!(job["seeding_since"].is_string(), "{job}");
    engine.tick_at(start + 72 * HOUR).await.unwrap();
    assert_eq!(
        world.client.removed(),
        [],
        "kept to seed, as placed ones are"
    );
}

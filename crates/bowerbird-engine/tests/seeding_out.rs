//! A Download its Job lets go of unplaced (#990, #1228): a complete one follows its Tracker's
//! rule as a placed one does, whatever refused or canceled it; an incomplete one goes at
//! once.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeProcessor};
use bowerbird_core::id::{IndexerId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, ContainerReader, DownloadFigures, DownloadFile, DownloadState, Processor,
};
use bowerbird_core::{
    ErrorKind, OperationError, Part, PartState, Release, RemoveWhen, SeedingRule, Span, date,
};
use bowerbird_engine::{DownloadSettings, Engine, EngineSettings, Plugins, SeedingRules};
use bowerbird_settings::Live;
use bowerbird_wants::WantSettings;
use bowerbird_wants::want;
use common::{Saved, World, fixed};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
const GB: u64 = 1_000_000_000;

fn hours(hours: u64) -> SeedingRule {
    SeedingRule {
        managed: true,
        ratio: None,
        seed_time: Some(Span::from_seconds(hours * 3600)),
        remove_when: RemoveWhen::Any,
    }
}

fn hours_72() -> Arc<SeedingRules> {
    fixed(hours(72))
}

/// `seed_time: 0s`: removed at once.
fn at_once() -> Arc<SeedingRules> {
    fixed(hours(0))
}

fn unmanaged() -> Arc<SeedingRules> {
    fixed(SeedingRule::UNMANAGED)
}

fn id() -> ClientDownloadId {
    ClientDownloadId::new("fake-1")
}

fn release(name: &str, bytes: u64) -> Release {
    Release {
        bytes: Some(bytes),
        ..common::release_from("fake", name)
    }
}

/// How the film's one Release is fetched and judged, and its Tracker's rule.
struct Setup {
    release: Release,
    /// Found with it, but ranked below.
    others: Vec<Release>,
    resolution: &'static str,
    take_files_it_cannot_check: bool,
    reader: Option<Arc<dyn ContainerReader>>,
    processor: Option<Arc<dyn Processor>>,
    downloads: DownloadSettings,
    rules: Arc<SeedingRules>,
}

impl Setup {
    fn new(bytes: u64, rules: Arc<SeedingRules>) -> Self {
        Self {
            release: release("Heron.2020.1080p.WEB-DL-GROUP", bytes),
            others: Vec::new(),
            resolution: "1080p",
            take_files_it_cannot_check: true,
            reader: None,
            processor: None,
            downloads: DownloadSettings::default(),
            rules,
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
            "choose_after": "0s",
        }})),
        container_reader: setup.reader.unwrap_or(default.container_reader.clone()),
        processor: setup.processor,
        seeding_rules: setup.rules,
        ..default
    };
    let settings = EngineSettings {
        take_files_it_cannot_check: setup.take_files_it_cannot_check,
        ..world.settings()
    };
    let engine = Engine::new(
        Live::fixed(settings),
        Live::fixed(Default::default()),
        Live::fixed(setup.downloads),
        Live::fixed(WantSettings::default()),
        Live::fixed(world.indexer_settings.clone()),
        world.store.clone(),
        world.bus.clone(),
        plugins,
        world.library_config.clone(),
        Default::default(),
        bowerbird_core::Mode::Active,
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

fn sample() -> Vec<DownloadFile> {
    vec![not_on_disk("/downloads/Heron/Sample/heron.sample.mkv", 1)]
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

    let plugins = Plugins {
        seeding_rules: hours_72(),
        ..world.plugins()
    };
    let restarted = world.engine(world.settings(), plugins);
    restarted.tick_at(start + 72 * HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [id()], "{cause}: seed time met");
}

#[tokio::test]
async fn far_smaller_than_promised_seeds_out_its_tracker_s_seed_time() {
    let world = World::new();
    let files = vec![not_on_disk("/downloads/Heron/heron.mkv", 1)];
    seeds_out_after(world, Setup::new(8 * GB, hours_72()), files, "short").await;
}

#[tokio::test]
async fn only_a_sample_seeds_out_its_tracker_s_seed_time() {
    let world = World::new();
    seeds_out_after(world, Setup::new(1, hours_72()), sample(), "no_video").await;
}

#[tokio::test]
async fn a_disc_image_not_placed_seeds_out_its_tracker_s_seed_time() {
    let world = World::new();
    let files = vec![not_on_disk("/downloads/Heron/heron.iso", 1)];
    let setup = Setup {
        take_files_it_cannot_check: false,
        ..Setup::new(1, hours_72())
    };
    seeds_out_after(world, setup, files, "unchecked").await;
}

#[tokio::test]
async fn a_sample_verify_reads_seeds_out_its_tracker_s_seed_time() {
    let world = World::new();
    let sample = include_bytes!("fixtures/recorded/sample-1m00s-1280x720.mkv");
    let files = vec![on_disk(&world, "heron.mkv", sample)];
    let setup = Setup {
        take_files_it_cannot_check: false,
        reader: Some(Arc::new(bowerbird_files::process::HeaderReader)),
        ..Setup::new(sample.len() as u64, hours_72())
    };
    seeds_out_after(world, setup, files, "sample").await;
}

#[tokio::test]
async fn the_wrong_resolution_seeds_out_its_tracker_s_seed_time() {
    let world = World::new();
    let film = include_bytes!("fixtures/ffmpeg/film-1h52m-1920x800.avi");
    let files = vec![on_disk(&world, "Heron/heron.avi", film)];
    let setup = Setup {
        release: release("Heron.2020.2160p.WEB-DL-GROUP", film.len() as u64),
        resolution: "2160p",
        take_files_it_cannot_check: false,
        reader: Some(Arc::new(bowerbird_files::process::HeaderReader)),
        ..Setup::new(1, hours_72())
    };
    seeds_out_after(world, setup, files, "verify").await;
}

#[tokio::test]
async fn an_encrypted_archive_seeds_out_its_tracker_s_seed_time() {
    let world = World::new();
    let files = vec![on_disk(&world, "Heron/heron.rar", b"Rar!")];
    let setup = Setup {
        processor: Some(Arc::new(FakeProcessor::refusing("encrypted"))),
        ..Setup::new(4, hours_72())
    };
    seeds_out_after(world, setup, files, "processor").await;
}

#[tokio::test]
async fn a_refused_sample_under_unmanaged_is_still_seeding_out_after_30_days() {
    let world = World::new();
    let (engine, want_id) = fetching(&world, Setup::new(1, unmanaged())).await;
    world.client.complete(&id(), sample());
    let start = common::now();
    engine.tick_at(start).await.unwrap();
    assert_eq!(refusal_cause(&world).await.as_deref(), Some("no_video"));

    engine.tick_at(start + 30 * DAY).await.unwrap();
    assert_eq!(world.client.removed(), []);
    let listed = call(&world, &engine, "download_list", json!({})).await;
    let download = &listed["items"][0];
    assert!(download["seeding_since"].is_string(), "{listed}");
    assert_eq!(download["seeding"], json!({"managed": false}), "{listed}");
    let refusals = call(&world, &engine, "refusal_list", json!({"want_id": want_id})).await;
    assert_eq!(refusals["seeding"], json!(["fake-1"]), "{refusals}");
}

#[tokio::test]
async fn a_refused_download_shows_seeding_until_removed() {
    let world = World::new();
    let (engine, want_id) = fetching(&world, Setup::new(8 * GB, hours_72())).await;
    world
        .client
        .complete(&id(), vec![not_on_disk("/downloads/heron.mkv", 1)]);
    let start = common::now();
    engine.tick_at(start).await.unwrap();

    let listed = call(&world, &engine, "download_list", json!({})).await;
    let download = &listed["items"][0];
    assert!(download["seeding_since"].is_string(), "{listed}");
    assert_eq!(download["seeding"]["seed_time"], "3d", "{listed}");
    let refusals = call(&world, &engine, "refusal_list", json!({"want_id": want_id})).await;
    assert_eq!(refusals["seeding"], json!(["fake-1"]), "{refusals}");

    engine.tick_at(start + 72 * HOUR).await.unwrap();
    let refusals = call(&world, &engine, "refusal_list", json!({"want_id": want_id})).await;
    assert_eq!(refusals["seeding"], json!([]), "{refusals}");
}

/// #2443: a Download seeding out is named on Downloads by the Release its refusal names, not
/// by the client's name for it.
#[tokio::test]
async fn a_download_seeding_out_is_named_by_its_refused_release() {
    let world = World::new();
    let (engine, want_id) = fetching(&world, Setup::new(1, hours_72())).await;
    world.client.complete(&id(), sample());
    world
        .client
        .set_name(&id(), "Heron.2020.1080p.WEB-DL.DDP5.1.H.264-GROUP");
    engine.tick_at(common::now()).await.unwrap();

    let listed = call(&world, &engine, "download_list", json!({})).await;
    let download = &listed["items"][0];
    assert!(download["seeding_since"].is_string(), "{listed}");
    assert_eq!(
        download["name"],
        "Heron.2020.1080p.WEB-DL.DDP5.1.H.264-GROUP"
    );
    let refusals = call(&world, &engine, "refusal_list", json!({"want_id": want_id})).await;
    assert_eq!(
        download["release_name"],
        refusals["refusals"][0]["release_name"]
    );
    assert_eq!(download["release_name"], "Heron.2020.1080p.WEB-DL-GROUP");
}

#[tokio::test]
async fn refused_under_a_seed_time_of_0s_is_removed_at_once() {
    let world = World::new();
    let (engine, _) = fetching(&world, Setup::new(1, at_once())).await;
    world.client.complete(&id(), sample());
    engine.tick_at(common::now()).await.unwrap();
    assert_eq!(world.client.removed(), [id()]);
}

#[tokio::test]
async fn a_refused_download_whose_tracker_is_removed_is_left() {
    let saved = Saved::new(hours(72));
    let world = World::new();
    let (engine, _) = fetching(&world, Setup::new(1, saved.rules())).await;
    world.client.complete(&id(), sample());
    let start = common::now();
    engine.tick_at(start).await.unwrap();
    saved.set(None);
    engine.tick_at(start + 30 * DAY).await.unwrap();
    assert_eq!(world.client.removed(), []);
}

async fn cancel(world: &World, want_id: &WantId) {
    let (bus, want_id) = (world.bus.clone(), want_id.clone());
    world
        .store
        .call(move |c| want::cancel(c, &bus, &want_id, "local"))
        .await
        .unwrap();
}

/// Canceled once its Download completed, unseen by the Job, which is still in Fetch.
async fn canceled_complete(rules: Arc<SeedingRules>) -> (World, Engine, i64) {
    let world = World::new();
    let (engine, want_id) = fetching(&world, Setup::new(1, rules)).await;
    world
        .client
        .complete(&id(), vec![not_on_disk("/downloads/heron.mkv", 1)]);
    cancel(&world, &want_id).await;
    let start = common::now();
    engine.tick_at(start).await.unwrap();
    (world, engine, start)
}

#[tokio::test]
async fn canceled_after_completing_seeds_out_its_tracker_s_seed_time() {
    let (world, engine, start) = canceled_complete(hours_72()).await;
    assert_eq!(world.client.removed(), [], "kept at once");
    engine.tick_at(start + 71 * HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [], "71 of 72 hours");
    engine.tick_at(start + 72 * HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [id()]);
}

#[tokio::test]
async fn canceled_after_completing_under_unmanaged_is_left_after_30_days() {
    let (world, engine, start) = canceled_complete(unmanaged()).await;
    engine.tick_at(start + 30 * DAY).await.unwrap();
    assert_eq!(world.client.removed(), []);
}

#[tokio::test]
async fn canceled_after_completing_under_a_seed_time_of_0s_is_removed_at_once() {
    let (world, _, _) = canceled_complete(at_once()).await;
    assert_eq!(world.client.removed(), [id()]);
}

#[tokio::test]
async fn canceled_after_completing_whose_tracker_is_removed_is_left() {
    let saved = Saved::new(hours(72));
    let (world, engine, start) = canceled_complete(saved.rules()).await;
    saved.set(None);
    engine.tick_at(start + 30 * DAY).await.unwrap();
    assert_eq!(world.client.removed(), []);
}

/// Refused at once for holding only a sample.
async fn refused_complete(rules: Arc<SeedingRules>) -> (World, Engine, i64) {
    let world = World::new();
    let (engine, _) = fetching(&world, Setup::new(1, rules)).await;
    world.client.complete(&id(), sample());
    let start = common::now();
    engine.tick_at(start).await.unwrap();
    assert_eq!(
        refusal_cause(&world).await.as_deref(),
        Some("no_video"),
        "refused"
    );
    (world, engine, start)
}

/// BEHAVIORS.md 5.8: refused or canceled once complete, a Download follows its Tracker's ratio
/// as a placed one does. Under any it goes at its ratio; under all, once its seed time has
/// passed too.
#[tokio::test]
async fn refused_or_canceled_after_completing_goes_at_its_ratio_as_its_rule_says() {
    for canceled in [false, true] {
        for when in [RemoveWhen::Any, RemoveWhen::All] {
            let rules = fixed(common::managed(Some(2.0), Some(5), when));
            let (world, engine, start) = if canceled {
                canceled_complete(rules).await
            } else {
                refused_complete(rules).await
            };
            let figures = DownloadFigures {
                ratio: Some(2.0),
                ..DownloadFigures::default()
            };
            (world.client).set_status(&id(), DownloadState::Completed, 1.0, figures);
            engine.tick_at(start + DAY).await.unwrap();
            let case = format!("canceled {canceled}, {when:?}");
            if when == RemoveWhen::Any {
                assert_eq!(world.client.removed(), [id()], "{case}: at ratio 2");
                continue;
            }
            assert_eq!(world.client.removed(), [], "{case}: ratio alone");
            engine.tick_at(start + 5 * DAY).await.unwrap();
            assert_eq!(world.client.removed(), [id()], "{case}: and day 5");
        }
    }
}

#[tokio::test]
async fn canceled_before_completing_is_removed_at_once_under_every_rule() {
    for rules in [unmanaged(), hours_72(), at_once()] {
        let world = World::new();
        let (engine, want_id) = fetching(&world, Setup::new(1, rules)).await;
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
}

/// Stuck with `done` of 100 bytes and replaced: nothing or part, it is incomplete and goes
/// at once, whatever its Tracker's rule.
async fn stalled(done: u64) {
    for rules in [unmanaged(), hours_72(), at_once()] {
        let world = World::new();
        let setup = Setup {
            others: vec![release("Heron.2020.1080p.WEB-DL-OTHER", 1)],
            downloads: DownloadSettings {
                replace_not_started_after: Span::ZERO,
                replace_stalled_after: Span::ZERO,
            },
            ..Setup::new(1, rules)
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
}

#[tokio::test]
async fn stalled_at_nothing_is_removed_at_once_under_every_rule() {
    stalled(0).await;
}

#[tokio::test]
async fn stalled_part_way_is_removed_at_once_under_every_rule() {
    stalled(50).await;
}

/// `name` from `indexer`; every twin is the same torrent, one info hash.
fn twin(indexer: &str, name: &str, bytes: u64) -> Release {
    Release {
        bytes: Some(bytes),
        info_hash: Some(format!("{:040x}", 7).parse().unwrap()),
        ..common::release_from(indexer, name)
    }
}

/// A Job's first Release, from `fake` (72 hours of seed time), completes far smaller than
/// promised and is refused. The Job at once takes its twin from `other` (under `other`'s
/// rule), which the client answers with the same Download once it takes adds again.
/// `rechecking`: the client checks the files meanwhile, so the twin's Job fetches.
async fn refused_then_twin(
    world: &World,
    twin_bytes: u64,
    rechecking: bool,
    other: SeedingRule,
) -> (Engine, WantId, i64) {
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
        }})),
        seeding_rules: Arc::new(move |indexer: &IndexerId| match indexer.as_str() {
            "fake" => hours(72),
            _ => other.clone(),
        }),
        ..world.plugins()
    };
    let settings = EngineSettings {
        take_files_it_cannot_check: true,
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
    let down = OperationError::new(ErrorKind::Unavailable, "connection refused");
    world.client.fail_adds(Some(down));
    engine.tick_at(start).await.unwrap();
    assert_eq!(
        refusal_cause(world).await.as_deref(),
        Some("short"),
        "refused short"
    );
    if rechecking {
        world.client.set_status(
            &id(),
            DownloadState::Downloading,
            0.5,
            DownloadFigures::default(),
        );
    }
    world.client.fail_adds(None);
    engine.tick_at(start).await.unwrap();
    let added = world.client.added();
    assert_eq!(added.len(), 3, "the twin, refused while down, then added");
    assert_eq!(added[2].indexer_id, IndexerId::new("other"), "{added:?}");
    (engine, want.id, start)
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
    let (engine, _, start) = refused_then_twin(&world, 8 * GB, true, SeedingRule::UNMANAGED).await;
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
    let (engine, _, start) = refused_then_twin(&world, 1, false, SeedingRule::UNMANAGED).await;
    let job = job(&world).await;
    assert_eq!(job["state"], "succeeded", "{job}");
    assert!(job["seeding_since"].is_string(), "{job}");
    engine.tick_at(start + 72 * HOUR).await.unwrap();
    assert_eq!(
        world.client.removed(),
        [],
        "kept under the placed Release's Tracker"
    );
}

/// #1541: the Job places from the twin, whose Tracker's rule (1 hour) is met long before
/// the refused Release's (72 hours). Removing it then would be a hit-and-run on `fake`.
#[tokio::test]
async fn a_download_placed_under_a_shorter_rule_waits_for_the_rule_it_seeds_out() {
    let world = World::new();
    let (engine, _, start) = refused_then_twin(&world, 1, false, hours(1)).await;
    engine.tick_at(start + 2 * HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [], "70 hours short of fake's rule");
    engine.tick_at(start + 71 * HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [], "71 of 72 hours");
    engine.tick_at(start + 72 * HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [id()], "both rules met");
}

/// #1541: the twin's Download is canceled part way, which removes an incomplete one at once.
/// But it is the one the Job seeds out for `fake`, so it stays for `fake`'s rule.
#[tokio::test]
async fn a_twin_canceled_part_way_waits_for_the_rule_it_seeds_out() {
    let world = World::new();
    let (engine, want_id, start) = refused_then_twin(&world, 8 * GB, true, hours(0)).await;
    cancel(&world, &want_id).await;
    engine.tick_at(start).await.unwrap();
    assert_eq!(world.client.removed(), [], "fake's rule is not met");
    engine.tick_at(start + 72 * HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [id()]);
}

async fn part(world: &World, want_id: &WantId) -> Part {
    let want_id = want_id.clone();
    world
        .store
        .call(move |c| {
            let title_id = want::get(c, &want_id)?.title.id;
            Ok(want::parts(c, &title_id)?.remove(0))
        })
        .await
        .unwrap()
}

/// The film's Download completes and unpacking it fails, which no Release is to blame for:
/// its Job ends at needs help.
async fn needs_help(rules: Arc<SeedingRules>) -> (World, Engine, WantId, i64) {
    let world = World::new();
    let files = vec![on_disk(&world, "Heron/heron.rar", b"Rar!")];
    let full = OperationError::new(ErrorKind::Internal, "no space left on the device");
    let setup = Setup {
        processor: Some(Arc::new(FakeProcessor::failing(full))),
        ..Setup::new(4, rules)
    };
    let (engine, want_id) = fetching(&world, setup).await;
    world.client.complete(&id(), files);
    let start = common::now();
    engine.tick_at(start).await.unwrap();
    let job = job(&world).await;
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(
        part(&world, &want_id).await.state,
        PartState::NeedsHelp,
        "{job}"
    );
    (world, engine, want_id, start)
}

/// The person answers: try again.
async fn answer(world: &World, engine: &Engine, want_id: &WantId) {
    let part = part(world, want_id).await;
    let input = json!({"part_id": part.id, "keep": true});
    let answered = call(world, engine, "refusal_clear", input).await;
    assert!(answered["change"].is_string(), "{answered}");
}

#[tokio::test]
async fn needs_help_is_kept_until_answered_then_seeds_out_its_tracker_s_seed_time() {
    let (world, engine, want_id, start) = needs_help(hours_72()).await;
    engine.tick_at(start + 30 * DAY).await.unwrap();
    assert_eq!(world.client.removed(), [], "the question is open");
    let listed = call(&world, &engine, "download_list", json!({})).await;
    let download = &listed["items"][0];
    assert_eq!(download["needs_help"], true, "{listed}");
    assert_eq!(download["seeding"]["seed_time"], "3d", "{listed}");

    answer(&world, &engine, &want_id).await;
    let listed = call(&world, &engine, "download_list", json!({})).await;
    assert_eq!(listed["items"][0]["needs_help"], false, "{listed}");
    engine.tick_at(start + 30 * DAY).await.unwrap();
    assert_eq!(world.client.removed(), [id()], "seeded 30 days of 3");
}

#[tokio::test]
async fn needs_help_under_a_seed_time_of_0s_waits_for_the_answer() {
    let (world, engine, want_id, start) = needs_help(at_once()).await;
    assert_eq!(world.client.removed(), [], "the question is open");
    engine.tick_at(start + HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [], "the question is open");
    answer(&world, &engine, &want_id).await;
    engine.tick_at(start + HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [id()]);
}

#[tokio::test]
async fn needs_help_under_unmanaged_is_left_after_the_answer() {
    let (world, engine, want_id, start) = needs_help(unmanaged()).await;
    answer(&world, &engine, &want_id).await;
    engine.tick_at(start + 30 * DAY).await.unwrap();
    assert_eq!(world.client.removed(), []);
    let listed = call(&world, &engine, "download_list", json!({})).await;
    let download = &listed["items"][0];
    assert_eq!(download["seeding"], json!({"managed": false}), "{listed}");
}

#[tokio::test]
async fn canceling_a_want_that_needs_help_answers_it() {
    let (world, engine, want_id, start) = needs_help(at_once()).await;
    cancel(&world, &want_id).await;
    engine.tick_at(start + HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [id()]);
}

/// The client saves into a Media path, so the Job needs help. Removing the Download after
/// the answer leaves its files, which a scan may take for the Library's.
#[tokio::test]
async fn a_download_saved_inside_the_library_goes_after_the_answer_with_its_files_kept() {
    let world = World::new();
    let (engine, want_id) = fetching(&world, Setup::new(4, at_once())).await;
    let inside = world.path("films/incoming/Heron/heron.mkv");
    std::fs::create_dir_all(inside.parent().unwrap()).unwrap();
    std::fs::write(&inside, b"film").unwrap();
    let file = DownloadFile {
        path: inside.clone(),
        bytes: 4,
    };
    world.client.complete(&id(), vec![file]);
    let start = common::now();
    engine.tick_at(start).await.unwrap();
    assert_eq!(part(&world, &want_id).await.state, PartState::NeedsHelp);
    assert_eq!(world.client.removed(), [], "the question is open");

    answer(&world, &engine, &want_id).await;
    engine.tick_at(start + HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [id()]);
    assert_eq!(world.client.kept_files(), [id()]);
    assert!(inside.exists());
}

/// The client names a file outside its Download, so the Job gives up reading it: it fails, its
/// Part goes back to missing, and the Download seeds out its Tracker's rule. Its files are
/// kept, as where they are is unknown.
#[tokio::test]
async fn a_download_whose_files_the_client_cannot_name_seeds_out_with_its_files_kept() {
    let world = World::new();
    let (engine, want_id) = fetching(&world, Setup::new(1, hours_72())).await;
    world
        .client
        .complete(&id(), vec![not_on_disk("/downloads/heron.mkv", 1)]);
    let outside = OperationError::new(ErrorKind::Internal, "a file name leads outside");
    world.client.fail_files(Some(outside));
    let start = common::now();
    engine.tick_at(start).await.unwrap();
    let job = job(&world).await;
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(part(&world, &want_id).await.state, PartState::Missing);
    assert_eq!(world.client.removed(), [], "kept at once");

    engine.tick_at(start + 71 * HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [], "71 of 72 hours");
    engine.tick_at(start + 72 * HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [id()]);
    assert_eq!(world.client.kept_files(), [id()]);
}

/// A Release picked for Heron, added and running under a seed time of 0s.
async fn picked(world: &World) -> (Engine, WantId, i64) {
    let picked = release("Heron.2020.1080p.WEB-DL-GROUP", 1);
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", FakeFeed::finding(vec![picked.clone()]))]),
        profiles: common::profiles(json!({"up": {
            "levels": [{ "resolution": "1080p" }],
            "choose_after": "0s",
        }})),
        seeding_rules: at_once(),
        ..world.plugins()
    };
    // Zero limits: a stuck pick needs help at the next round.
    let downloads = DownloadSettings {
        replace_not_started_after: Span::ZERO,
        replace_stalled_after: Span::ZERO,
    };
    let engine = Engine::new(
        Live::fixed(world.settings()),
        Live::fixed(Default::default()),
        Live::fixed(downloads),
        Live::fixed(WantSettings::default()),
        Live::fixed(world.indexer_settings.clone()),
        world.store.clone(),
        world.bus.clone(),
        plugins,
        world.library_config.clone(),
        Default::default(),
        bowerbird_core::Mode::Active,
    );
    let (want, part_id) = world
        .matched_film("Heron", 2020, "up", PartState::Missing, None)
        .await;
    world
        .store
        .call(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.release_dates.digital', '2019-06-01')
                 WHERE id = ?1",
                [&part_id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let input = json!({"title_id": want.title.id, "release_name": picked.name});
    call(world, &engine, "want_search", input).await;
    let start = common::now();
    engine.tick_at(start).await.unwrap();
    assert_eq!(world.client.added().len(), 1, "the pick is added");
    (engine, want.id, start)
}

/// The pick's Download holds only a sample, so it is refused and the pick needs help (4.9).
async fn refused_pick(world: &World) -> (Engine, WantId, i64) {
    let (engine, want_id, start) = picked(world).await;
    world.client.complete(&id(), sample());
    engine.tick_at(start).await.unwrap();
    let cause = refusal_cause(world).await;
    assert_eq!(cause.as_deref(), Some("no_video"), "refused");
    let state = part(world, &want_id).await.state;
    assert_eq!(state, PartState::NeedsHelp, "the pick needs help");
    (engine, want_id, start)
}

/// Under a seed time of 0s a refused pick's Download waits for the answer, as 5.8 says.
#[tokio::test]
async fn a_refused_pick_under_a_seed_time_of_0s_waits_for_the_answer() {
    let world = World::new();
    let (engine, _, start) = refused_pick(&world).await;
    assert_eq!(world.client.removed(), [], "the question is open");
    engine.tick_at(start + HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [], "the question is open");
}

#[tokio::test]
async fn a_refused_pick_under_a_seed_time_of_0s_goes_after_the_answer() {
    let world = World::new();
    let (engine, want_id, start) = refused_pick(&world).await;
    answer(&world, &engine, &want_id).await;
    engine.tick_at(start + HOUR).await.unwrap();
    assert_eq!(world.client.removed(), [id()]);
}

/// A pick that needs help keeps only a Download that finished: one never finished cannot
/// seed, so a stalled pick's goes at once, as 5.8 says.
#[tokio::test]
async fn a_stalled_pick_is_removed_at_once_though_it_needs_help() {
    let world = World::new();
    let (engine, want_id, start) = picked(&world).await;
    let figures = DownloadFigures {
        bytes: Some(100),
        bytes_done: Some(50),
        ..DownloadFigures::default()
    };
    world
        .client
        .set_status(&id(), DownloadState::Downloading, 0.5, figures);
    // The first tick starts the clock; the next finds it past the zero limit.
    tokio::time::pause();
    engine.tick_at(start).await.unwrap();
    tokio::time::advance(std::time::Duration::from_secs(60)).await;
    engine.tick_at(start).await.unwrap();
    tokio::time::resume();
    assert_eq!(refusal_cause(&world).await.as_deref(), Some("stalled"));
    assert_eq!(part(&world, &want_id).await.state, PartState::NeedsHelp);
    assert_eq!(world.client.removed(), [id()]);
}

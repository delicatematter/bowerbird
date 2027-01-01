//! A Download its Job lets go of unplaced: a complete one follows its Tracker's
//! rule as a placed one does, whatever refused or canceled it; an incomplete one goes at
//! once.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeProcessor};
use bowerbird_core::id::{IndexerId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, ContainerReader, DownloadFigures, DownloadFile, DownloadState, Processor,
};
use bowerbird_core::{
    ErrorKind, OperationError, Part, PartState, Release, RemoveWhen, SeedingRule, Span, date,
};
use bowerbird_engine::{DownloadSettings, Engine, SeedingRules};
use bowerbird_settings::Live;
use bowerbird_wants::want;
use common::{DAY, GB, Rig, Saved, World, fixed, levels, managed};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};

const HOUR: i64 = 3600;

fn hours(hours: u64) -> SeedingRule {
    SeedingRule {
        enabled: true,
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
    allow_unchecked_files: bool,
    reader: Option<Arc<dyn ContainerReader>>,
    processor: Option<Arc<dyn Processor>>,
    /// A stuck Download is canceled at the next check.
    impatient: bool,
    rules: Arc<SeedingRules>,
}

impl Setup {
    fn new(bytes: u64, rules: Arc<SeedingRules>) -> Self {
        Self {
            release: release("Heron.2020.1080p.WEB-DL-GROUP", bytes),
            others: Vec::new(),
            resolution: "1080p",
            allow_unchecked_files: true,
            reader: None,
            processor: None,
            impatient: false,
            rules,
        }
    }
}

/// An Engine as `setup` says, nothing wanted yet.
fn rig(mut world: World, setup: Setup) -> Rig {
    world.storage.allow_unchecked_files = setup.allow_unchecked_files;
    let profile = json!({ "up": levels(&[setup.resolution]) });
    let mut rig = Rig::with(world, profile, |plugins| {
        let found = [vec![setup.release], setup.others].concat();
        plugins.indexers = common::indexers(vec![("fake", FakeFeed::finding(found))]);
        if let Some(reader) = setup.reader {
            plugins.container_reader = reader;
        }
        plugins.processor = setup.processor;
        plugins.seeding_rules = setup.rules;
    });
    if setup.impatient {
        let downloads = DownloadSettings {
            stuck_after: Span::ZERO,
            ..DownloadSettings::default()
        };
        rig.engine = Engine::new(
            Live::fixed(rig.settings.clone()),
            common::choosing_at_once(),
            Live::fixed(Default::default()),
            Live::fixed(Default::default()),
            Live::fixed(rig.storage.clone()),
            Live::fixed(downloads),
            Live::fixed(rig.schedule_settings.clone()),
            Live::fixed(Default::default()),
            rig.store.clone(),
            rig.bus.clone(),
            rig.plugins.clone(),
            rig.library_config.clone(),
            Default::default(),
            bowerbird_core::Mode::Active,
        );
    }
    rig
}

/// The film's Download added and running.
async fn fetching(world: World, setup: Setup) -> (Rig, WantId) {
    let rig = rig(world, setup);
    let (want, _) = rig
        .matched_film("Heron", 2020, "up", PartState::Missing, None)
        .await;
    let search = rig.engine.search_title(want.title.id.clone());
    search.await.unwrap();
    rig.engine.tick_at(common::now()).await.unwrap();
    assert_eq!(rig.taken().len(), 1, "added");
    (rig, want.id)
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
                 WHERE name IN ('title.refused', 'title.download_replaced')",
                [],
                |row| row.get(0),
            )
            .optional()?)
        })
        .await
        .unwrap()
}

/// Completes the Download with `files` and checks the Release is refused for `cause` and
/// the Download kept until the 72 hours are up, through a restart.
async fn seeds_out_after(world: World, setup: Setup, files: Vec<DownloadFile>, cause: &str) {
    let (mut rig, _) = fetching(world, setup).await;
    rig.client.complete(&id(), files);
    let start = common::now();
    rig.engine.tick_at(start).await.unwrap();
    let refused = refusal_cause(&rig).await;
    assert_eq!(refused.as_deref(), Some(cause), "refused");
    assert_eq!(rig.client.removed(), [], "{cause}: kept at once");

    rig.engine.tick_at(start + 71 * HOUR).await.unwrap();
    assert_eq!(rig.client.removed(), [], "{cause}: 71 of 72 hours");

    rig.restart();
    rig.engine.tick_at(start + 72 * HOUR).await.unwrap();
    assert_eq!(rig.client.removed(), [id()], "{cause}: seed time met");
}

/// Whatever refuses a complete Download, it seeds out its Tracker's seed time.
#[tokio::test]
async fn a_refused_complete_download_seeds_out_its_tracker_s_seed_time() {
    let (short, disc) = ("/downloads/Heron/heron.mkv", "/downloads/Heron/heron.vob");
    let setup = Setup::new(8 * GB, hours_72());
    seeds_out_after(World::new(), setup, vec![not_on_disk(short, 1)], "short").await;

    let setup = Setup::new(1, hours_72());
    seeds_out_after(World::new(), setup, sample(), "no_video").await;

    let setup = Setup {
        allow_unchecked_files: false,
        ..Setup::new(1, hours_72())
    };
    let files = vec![not_on_disk(disc, 1)];
    seeds_out_after(World::new(), setup, files, "unchecked").await;

    // A magnet with no video, whole before its files were looked at.
    let files = vec![not_on_disk("/downloads/Heron/heron.nfo", 1)];
    seeds_out_after(World::new(), Setup::new(1, hours_72()), files, "not_media").await;

    // A sample by the running time Verify reads.
    let world = World::new();
    let video = include_bytes!("fixtures/recorded/sample-1m00s-1280x720.mkv");
    let files = vec![on_disk(&world, "heron.mkv", video)];
    let setup = Setup {
        allow_unchecked_files: false,
        reader: Some(Arc::new(bowerbird_files::process::HeaderReader)),
        ..Setup::new(video.len() as u64, hours_72())
    };
    seeds_out_after(world, setup, files, "sample").await;

    // The wrong resolution.
    let world = World::new();
    let film = include_bytes!("fixtures/ffmpeg/film-1h52m-1920x800.avi");
    let files = vec![on_disk(&world, "Heron/heron.avi", film)];
    let setup = Setup {
        release: release("Heron.2020.2160p.WEB-DL-GROUP", film.len() as u64),
        resolution: "2160p",
        allow_unchecked_files: false,
        reader: Some(Arc::new(bowerbird_files::process::HeaderReader)),
        ..Setup::new(1, hours_72())
    };
    seeds_out_after(world, setup, files, "below_claim").await;

    let world = World::new();
    let files = vec![on_disk(&world, "Heron/heron.rar", b"Rar!")];
    let setup = Setup {
        processor: Some(Arc::new(FakeProcessor::refusing("encrypted"))),
        ..Setup::new(4, hours_72())
    };
    seeds_out_after(world, setup, files, "processor").await;
}

/// A refused Download is served as seeding out until it is removed, under Unmanaged for good,
/// named by the Release its refusal names and not by the client's name for it.
#[tokio::test]
async fn a_refused_download_shows_seeding_until_removed() {
    let hours_72_served = json!({"enabled": true, "seed_time": "3d"});
    for (rules, served, removed) in [
        (hours_72(), hours_72_served, true),
        (unmanaged(), json!({"enabled": false}), false),
    ] {
        let (rig, want_id) = fetching(World::new(), Setup::new(1, rules)).await;
        rig.client.complete(&id(), sample());
        let clients_name = "Heron.2020.1080p.WEB-DL.DDP5.1.H.264-GROUP";
        rig.client.set_name(&id(), clients_name);
        let start = common::now();
        rig.engine.tick_at(start).await.unwrap();
        let cause = refusal_cause(&rig).await;
        assert_eq!(cause.as_deref(), Some("no_video"), "{served}: refused");

        let title_id = part(&rig, &want_id).await.title_id;
        let refusals = || rig.call("title_list_refusals", json!({"title_id": title_id}));
        let shown = async |step: &str| {
            let listed = rig.call("download_list", json!({})).await;
            let download = &listed["items"][0];
            assert!(
                download["seeding_since"].is_string(),
                "{served}: {step}: {listed}"
            );
            assert_eq!(download["remove_seeded"], served, "{step}: {listed}");
            assert_eq!(download["name"], clients_name, "{served}: {step}");
            let refusals = refusals().await;
            let refused = &refusals["refusals"][0]["release_name"];
            assert_eq!(&download["release_name"], refused, "{served}: {step}");
            assert_eq!(refused, "Heron.2020.1080p.WEB-DL-GROUP", "{served}: {step}");
            assert_eq!(
                refusals["seeding"],
                json!(["fake-1"]),
                "{served}: {step}: {refusals}"
            );
        };
        shown("at once").await;

        if removed {
            rig.engine.tick_at(start + 72 * HOUR).await.unwrap();
            let refusals = refusals().await;
            assert_eq!(refusals["seeding"], json!([]), "removed: {refusals}");
        } else {
            rig.engine.tick_at(start + 30 * DAY).await.unwrap();
            assert_eq!(rig.client.removed(), [], "{served}: 30 days");
            shown("30 days").await;
        }
    }
}

async fn cancel(world: &World, want_id: &WantId) {
    let (bus, want_id) = (world.bus.clone(), want_id.clone());
    world
        .store
        .call(move |c| want::cancel(c, &bus, &want_id, "local"))
        .await
        .unwrap();
}

/// The Download complete, and let go: canceled unseen by its Job, which is still in Fetch, or
/// refused at once for holding only a sample.
async fn let_go_complete(canceled: bool, rules: Arc<SeedingRules>) -> (Rig, i64) {
    let (rig, want_id) = fetching(World::new(), Setup::new(1, rules)).await;
    if canceled {
        rig.client
            .complete(&id(), vec![not_on_disk("/downloads/heron.mkv", 1)]);
        cancel(&rig, &want_id).await;
    } else {
        rig.client.complete(&id(), sample());
    }
    let start = common::now();
    rig.engine.tick_at(start).await.unwrap();
    if !canceled {
        let cause = refusal_cause(&rig).await;
        assert_eq!(cause.as_deref(), Some("no_video"), "refused");
    }
    (rig, start)
}

/// BEHAVIORS.md 5.8: refused or canceled once complete, a Download follows its Tracker's rule as
/// a placed one does: its seed time, and its ratio, alone under any and with its seed time
/// under all.
#[tokio::test]
async fn refused_or_canceled_after_completing_goes_as_its_tracker_s_rule_says() {
    let two_or_five_days = |when| managed(Some(2.0), Some(5), when);
    for canceled in [false, true] {
        // The rule, the ratio reached, the last hour it stays and the hour it goes.
        for (rule, ratio, stays, goes) in [
            (hours(72), None, Some(71), Some(72)),
            (hours(0), None, None, Some(0)),
            (SeedingRule::UNMANAGED, None, Some(30 * 24), None),
            (two_or_five_days(RemoveWhen::Any), Some(2.0), None, Some(24)),
            (
                two_or_five_days(RemoveWhen::All),
                Some(2.0),
                Some(24),
                Some(5 * 24),
            ),
        ] {
            let case = format!("canceled {canceled}, {rule:?}");
            let (rig, start) = let_go_complete(canceled, fixed(rule)).await;
            if goes != Some(0) {
                assert_eq!(rig.client.removed(), [], "{case}: kept at once");
            }
            if ratio.is_some() {
                let figures = DownloadFigures {
                    ratio,
                    ..DownloadFigures::default()
                };
                (rig.client).set_status(&id(), DownloadState::Completed, 1.0, figures);
            }
            if let Some(hour) = stays {
                rig.engine.tick_at(start + hour * HOUR).await.unwrap();
                assert_eq!(rig.client.removed(), [], "{case}: hour {hour}");
            }
            if let Some(hour) = goes {
                if hour > 0 {
                    rig.engine.tick_at(start + hour * HOUR).await.unwrap();
                }
                assert_eq!(rig.client.removed(), [id()], "{case}: hour {hour}");
            }
        }

        let saved = Saved::new(hours(72));
        let (rig, start) = let_go_complete(canceled, saved.rules()).await;
        saved.set(None);
        rig.engine.tick_at(start + 30 * DAY).await.unwrap();
        let removed = rig.client.removed();
        assert_eq!(removed, [], "canceled {canceled}: its tracker removed");
    }
}

/// `done` of 100 bytes downloaded, and no more since.
async fn stall(rig: &Rig, done: u64) {
    let figures = DownloadFigures {
        bytes: Some(100),
        bytes_done: Some(done),
        ..DownloadFigures::default()
    };
    let part = done as f32 / 100.0;
    (rig.client).set_status(&id(), DownloadState::Downloading, part, figures);
    // The first tick starts the clock; the check finds it past the zero limit.
    tokio::time::pause();
    rig.engine.tick_at(common::now()).await.unwrap();
    tokio::time::advance(std::time::Duration::from_secs(60)).await;
    rig.engine.give_up_stuck().await.unwrap();
    rig.engine.tick_at(common::now()).await.unwrap();
    tokio::time::resume();
}

/// Canceled, or stuck at nothing or part way: an incomplete Download cannot seed,
/// so it goes at once, whatever its Tracker's rule.
#[tokio::test]
async fn an_incomplete_download_let_go_is_removed_at_once_under_every_rule() {
    for rule in [SeedingRule::UNMANAGED, hours(72), hours(0)] {
        for (done, stuck) in [(50, None), (0, Some("not_started")), (50, Some("stalled"))] {
            let case = format!("{done} bytes, stuck {stuck:?}, {rule:?}");
            let setup = Setup {
                others: vec![release("Heron.2020.1080p.WEB-DL-OTHER", 1)],
                impatient: stuck.is_some(),
                ..Setup::new(1, fixed(rule.clone()))
            };
            let (rig, want_id) = fetching(World::new(), setup).await;
            if stuck.is_some() {
                stall(&rig, done).await;
            } else {
                let half = DownloadFigures {
                    bytes: Some(100),
                    bytes_done: Some(done),
                    ..DownloadFigures::default()
                };
                (rig.client).set_status(&id(), DownloadState::Downloading, 0.5, half);
                cancel(&rig, &want_id).await;
                rig.engine.tick_at(common::now()).await.unwrap();
            }
            assert_eq!(refusal_cause(&rig).await.as_deref(), stuck, "{case}");
            assert_eq!(rig.client.removed(), [id()], "{case}");
        }
    }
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
    twin_bytes: u64,
    rechecking: bool,
    other: SeedingRule,
) -> (Rig, WantId, i64) {
    let start = common::now();
    let first = Release {
        published_at: Some(date::timestamp(start - 1000 * HOUR)),
        ..twin("fake", "Heron.2020.1080p.WEB-DL-GROUP", 8 * GB)
    };
    let second = Release {
        published_at: Some(date::timestamp(start)),
        ..twin("other", "Heron.2020.1080p.BluRay-OTHER", twin_bytes)
    };
    let profile = json!({ "up": levels(&["1080p"]) });
    let rig = Rig::with(World::new(), profile, |plugins| {
        plugins.indexers = common::indexers(vec![
            ("fake", FakeFeed::finding(vec![first])),
            ("other", FakeFeed::finding(vec![second])),
        ]);
        plugins.seeding_rules = Arc::new(move |indexer: &IndexerId| match indexer.as_str() {
            "fake" => hours(72),
            _ => other.clone(),
        });
    });
    let (want, _) = rig
        .matched_film("Heron", 2020, "up", PartState::Missing, None)
        .await;
    rig.engine
        .search_title(want.title.id.clone())
        .await
        .unwrap();
    rig.engine.tick_at(start).await.unwrap();
    let added = rig.client.added();
    assert_eq!(added.len(), 1, "added");
    assert_eq!(added[0].indexer_id, IndexerId::new("fake"), "{added:?}");
    rig.client
        .complete(&id(), vec![not_on_disk("/downloads/Heron/heron.mkv", 1)]);
    let down = OperationError::new(ErrorKind::Unavailable, "connection refused");
    rig.client.fail_adds(Some(down));
    rig.engine.tick_at(start).await.unwrap();
    assert_eq!(
        refusal_cause(&rig).await.as_deref(),
        Some("short"),
        "refused short"
    );
    if rechecking {
        rig.client.set_status(
            &id(),
            DownloadState::Downloading,
            0.5,
            DownloadFigures::default(),
        );
    }
    rig.client.fail_adds(None);
    rig.engine.tick_at(start).await.unwrap();
    let added = rig.client.added();
    assert_eq!(added.len(), 3, "the twin, refused while down, then added");
    assert_eq!(added[2].indexer_id, IndexerId::new("other"), "{added:?}");
    (rig, want.id, start)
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

/// A Download its Job fetches again from a twin stays while that runs, and the Job forgets it
/// seeds out. Canceled part way, an incomplete one goes at once, but this one still seeds out
/// for `fake`, so it waits for `fake`'s rule.
#[tokio::test]
async fn a_seeding_out_download_its_job_fetches_again_waits_for_every_rule() {
    let (rig, _, start) = refused_then_twin(8 * GB, true, SeedingRule::UNMANAGED).await;
    rig.engine.tick_at(start + 72 * HOUR).await.unwrap();
    let job = job(&rig).await;
    assert_eq!(job["state"], "running", "fetching: {job}");
    assert_eq!(job["client_download_id"], "fake-1", "fetching: {job}");
    assert_eq!(rig.client.removed(), [], "the running job's download");
    assert!(job.get("seeding_out").is_none(), "forgotten: {job}");

    let (rig, want_id, start) = refused_then_twin(8 * GB, true, hours(0)).await;
    cancel(&rig, &want_id).await;
    rig.engine.tick_at(start).await.unwrap();
    assert_eq!(rig.client.removed(), [], "canceled: fake's rule is not met");
    rig.engine.tick_at(start + 72 * HOUR).await.unwrap();
    assert_eq!(rig.client.removed(), [id()], "canceled: fake's rule met");
}

/// The Job places from the twin: its Download is kept under the placed Release's Tracker, and
/// where that rule (1 hour) is met long before the refused Release's (72 hours), for both.
/// Removing it then would be a hit-and-run on `fake`.
#[tokio::test]
async fn a_seeding_out_download_its_job_placed_from_waits_for_both_rules() {
    for (rule, stays, goes) in [
        (SeedingRule::UNMANAGED, &[72][..], None),
        (hours(1), &[2, 71][..], Some(72)),
    ] {
        let (rig, _, start) = refused_then_twin(1, false, rule.clone()).await;
        let job = job(&rig).await;
        assert_eq!(job["state"], "succeeded", "{rule:?}: placed: {job}");
        assert!(job["seeding_since"].is_string(), "{rule:?}: placed: {job}");
        for hour in stays {
            rig.engine.tick_at(start + hour * HOUR).await.unwrap();
            assert_eq!(rig.client.removed(), [], "{rule:?}: hour {hour}");
        }
        if let Some(hour) = goes {
            rig.engine.tick_at(start + hour * HOUR).await.unwrap();
            let removed = rig.client.removed();
            assert_eq!(removed, [id()], "{rule:?}: both rules met");
        }
    }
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
/// its Job fails with nothing placed.
async fn unplaced(rules: Arc<SeedingRules>) -> (Rig, WantId, i64) {
    let world = World::new();
    let files = vec![on_disk(&world, "Heron/heron.rar", b"Rar!")];
    let full = OperationError::new(ErrorKind::Internal, "no space left on the device");
    let setup = Setup {
        processor: Some(Arc::new(FakeProcessor::failing(full))),
        ..Setup::new(4, rules)
    };
    let (rig, want_id) = fetching(world, setup).await;
    rig.client.complete(&id(), files);
    let start = common::now();
    rig.engine.tick_at(start).await.unwrap();
    let job = job(&rig).await;
    assert_eq!(job["state"], "failed", "{job}");
    (rig, want_id, start)
}

/// The next search takes the same Release, so its Download stays while the film is wanted.
#[tokio::test]
async fn an_unplaced_download_stays_while_its_film_is_wanted_then_goes_by_its_rule() {
    for (rule, removed) in [
        (hours(72), vec![id()]),
        (hours(0), vec![id()]),
        (SeedingRule::UNMANAGED, vec![]),
    ] {
        let (rig, want_id, start) = unplaced(fixed(rule.clone())).await;
        rig.engine.tick_at(start + 30 * DAY).await.unwrap();
        assert_eq!(rig.client.removed(), [], "{rule:?}: the film is wanted");
        cancel(&rig, &want_id).await;
        rig.engine.tick_at(start + 30 * DAY).await.unwrap();
        assert_eq!(rig.client.removed(), removed, "{rule:?}: canceled");
    }
}

/// What it was kept for is settled: a scan took in another file of the film since, or the film is
/// Locked with the file it holds. The file it was to replace settles nothing.
#[tokio::test]
async fn an_unplaced_download_goes_by_its_rule_once_its_film_has_another_file_or_is_locked() {
    const OLD: &str = "2020-01-01T00:00:00Z";
    for (what, added_at, locked, removed) in [
        ("another file since", None, false, vec![id()]),
        ("the file it was to replace", Some(OLD), false, vec![]),
        ("Locked", Some(OLD), true, vec![id()]),
    ] {
        let (rig, want_id, start) = unplaced(at_once()).await;
        let part_id = part(&rig, &want_id).await.id;
        let quality =
            r#"{"source":"web_dl","resolution":"720p","three_d":false,"interlaced":false}"#;
        let hold = move |c: &mut rusqlite::Connection| {
            common::hold(c, &part_id, "films", "Heron (2020)/h.mkv", 8, quality)?;
            want::set_part_state(c, &part_id, PartState::Available)?;
            if let Some(at) = added_at {
                let sql = "UPDATE media_file SET body = json_set(body, '$.added_at', ?1)";
                c.execute(sql, [at])?;
            }
            Ok(want::get(c, &want_id)?.title.id)
        };
        let title_id = rig.store.call(hold).await.unwrap();
        if locked {
            let lock = json!({"title_id": title_id, "locked": true});
            rig.call("title_update", lock).await;
        }
        rig.engine.tick_at(start + HOUR).await.unwrap();
        assert_eq!(rig.client.removed(), removed, "{what}");
    }
}

/// The client saves into a Media path, so the Job fails. Removing the Download once the film
/// is not wanted leaves its files, which a scan may take for the Library's.
#[tokio::test]
async fn a_download_saved_inside_the_library_goes_with_its_files_kept() {
    let (rig, want_id) = fetching(World::new(), Setup::new(4, at_once())).await;
    let inside = rig.path("films/incoming/Heron/heron.mkv");
    std::fs::create_dir_all(inside.parent().unwrap()).unwrap();
    std::fs::write(&inside, b"film").unwrap();
    let file = DownloadFile {
        path: inside.clone(),
        bytes: 4,
    };
    rig.client.complete(&id(), vec![file]);
    let start = common::now();
    rig.engine.tick_at(start).await.unwrap();
    assert_eq!(part(&rig, &want_id).await.state, PartState::Missing);
    assert_eq!(rig.client.removed(), [], "the film is wanted");

    cancel(&rig, &want_id).await;
    rig.engine.tick_at(start + HOUR).await.unwrap();
    assert_eq!(rig.client.removed(), [id()], "canceled");
    assert_eq!(rig.client.kept_files(), [id()], "canceled");
    assert!(inside.exists(), "canceled");
}

/// The client names a file outside its Download, so the Job gives up reading it: it fails, its
/// Part goes back to missing, and the Download seeds out its Tracker's rule. Its files are
/// kept, as where they are is unknown.
#[tokio::test]
async fn a_download_whose_files_the_client_cannot_name_seeds_out_with_its_files_kept() {
    let (rig, want_id) = fetching(World::new(), Setup::new(1, hours_72())).await;
    rig.client
        .complete(&id(), vec![not_on_disk("/downloads/heron.mkv", 1)]);
    let outside = OperationError::new(ErrorKind::Internal, "a file name leads outside");
    rig.client.fail_files(Some(outside));
    let start = common::now();
    rig.engine.tick_at(start).await.unwrap();
    let job = job(&rig).await;
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(part(&rig, &want_id).await.state, PartState::Missing);
    assert_eq!(rig.client.removed(), [], "kept at once");

    rig.engine.tick_at(start + 71 * HOUR).await.unwrap();
    assert_eq!(rig.client.removed(), [], "71 of 72 hours");
    rig.engine.tick_at(start + 72 * HOUR).await.unwrap();
    assert_eq!(rig.client.removed(), [id()], "72 hours");
    assert_eq!(rig.client.kept_files(), [id()], "72 hours");
}

/// A pick's Download under a seed time of 0s goes at once: refused for holding only a sample,
/// or stalled, as one that never finished cannot seed (5.8).
#[tokio::test]
async fn a_pick_refused_or_stalled_under_a_seed_time_of_0s_goes_at_once() {
    for (stalled, cause) in [(false, "no_video"), (true, "stalled")] {
        let picked = Setup {
            impatient: true,
            ..Setup::new(1, at_once())
        };
        let name = picked.release.name.clone();
        let rig = rig(World::new(), picked);
        let (want, part_id) = rig
            .matched_film("Heron", 2020, "up", PartState::Missing, None)
            .await;
        rig.store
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
        let input = json!({"title_id": want.title.id, "release_name": name});
        rig.call("title_set_pick", input).await;
        let start = common::now();
        rig.engine.tick_at(start).await.unwrap();
        assert_eq!(rig.taken(), [name], "{cause}: the pick is added");

        if stalled {
            stall(&rig, 50).await;
        } else {
            rig.client.complete(&id(), sample());
            rig.engine.tick_at(start).await.unwrap();
        }
        let refused = refusal_cause(&rig).await;
        assert_eq!(refused.as_deref(), Some(cause), "{cause}: refused");
        if !stalled {
            rig.engine.tick_at(start + HOUR).await.unwrap();
        }
        assert_eq!(rig.client.removed(), [id()], "{cause}: removed");
    }
}

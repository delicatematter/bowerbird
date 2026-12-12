//! A film Want through the engine with fake plugins: the state transitions are the contract.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::{
    FakeContainerReader, FakeIndexerProtocol, FakeMetadataSource, FakeProcessor,
};
use bowerbird_core::id::{IndexerId, MediaFileId, ProfileId, ReleaseId, TitleId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, ContainerReader, DownloadFile, IndexerProtocol, MetadataSource, PartMetadata,
    Processor, ReleaseDates, TitleMetadata,
};
use bowerbird_core::{
    DownloadLink, ErrorKind, Event, ExternalIds, Kind, OperationError, PartState, Release, Scope,
    Want,
};
use bowerbird_engine::{
    Engine, EngineSettings, Indexers, Job, JobState, Plugins, Stage, StepOutcome, StepResult,
};
use bowerbird_rules::Profiles;
use bowerbird_store::StoreError;
use bowerbird_store::want::{self, NewWant};
use common::World;
use rusqlite::OptionalExtension;

/// `hd`: anything but a cam, never replaced. `up`: 1080p aiming at 4 GB an hour, then 720p.
/// Both choose at once, so a search takes what it finds.
fn profiles() -> Profiles {
    common::profiles(serde_json::json!({
        "hd": {
            "levels": [{ "resolution": "any" }],
            "choose_after_hours": 0,
        },
        "up": {
            "levels": [
                { "resolution": "1080p", "target_gb_per_hour": 4 },
                { "resolution": "720p" },
            ],
            "choose_after_hours": 0,
        },
    }))
}

fn indexers(releases: Vec<Release>) -> Arc<Indexers> {
    common::indexers(vec![("fake", Arc::new(FakeIndexerProtocol::new(releases)))])
}

/// Two films named Dune, so a Want without a year is ambiguous.
fn metadata_source() -> Arc<dyn MetadataSource> {
    let film = |year: u16, tmdb_id: u64| TitleMetadata {
        kind: Kind::Film,
        status: None,
        name: "Dune".into(),
        year: Some(year),
        ids: ExternalIds {
            tmdb_id: Some(tmdb_id),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata {
            running_minutes: None,
            release_dates: ReleaseDates {
                digital: Some("2000-01-01".into()),
                ..ReleaseDates::default()
            },
            ..PartMetadata::default()
        }],
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
    };
    Arc::new(FakeMetadataSource {
        titles: vec![film(2021, 438_631), film(1984, 841)],
    })
}

fn no_indexers() -> Arc<Indexers> {
    Arc::new(BTreeMap::new)
}

const GB: u64 = 1_000_000_000;

/// Of a byte, which only a Level with no size range takes.
fn release(name: &str) -> Release {
    sized(name, 1)
}

fn sized(name: &str, bytes: u64) -> Release {
    Release {
        id: ReleaseId::of(&IndexerId::new("fake"), name),
        indexer_id: IndexerId::new("fake"),
        name: name.into(),
        link: DownloadLink::marked(
            "magnet:?xt=urn:btih:secret",
            &bowerbird_core::Access::default(),
        ),
        bytes: Some(bytes),
        seeders: Some(5),
        peers: None,
        published_at: None,
        categories: vec![2000],
        ids: ExternalIds::default(),
        info_url: None,
    }
}

struct Harness {
    world: World,
    processor: Arc<FakeProcessor>,
    /// What [`Harness::engine`] was built with, for a test's own Engine to start from.
    settings: EngineSettings,
    plugins: Plugins,
    engine: Engine,
}

impl std::ops::Deref for Harness {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

fn harness(shadow: bool, unpack: bool) -> Harness {
    harness_with(
        shadow,
        unpack,
        vec![
            release("Dune.2021.CAM-X"),
            release("Dune.2021.1080p.WEB-DL-GROUP"),
        ],
    )
}

fn harness_with(shadow: bool, unpack: bool, releases: Vec<Release>) -> Harness {
    // FakeContainerReader reads no container.
    harness_reading(
        shadow,
        unpack,
        releases,
        Arc::new(FakeContainerReader),
        true,
    )
}

fn harness_reading(
    shadow: bool,
    unpack: bool,
    releases: Vec<Release>,
    container_reader: Arc<dyn ContainerReader>,
    place_unchecked: bool,
) -> Harness {
    let world = World::new();
    let processor = Arc::new(FakeProcessor::default());
    let base = world.plugins();
    let plugins = Plugins {
        metadata_source: metadata_source(),
        indexers: indexers(releases),
        profiles: profiles(),
        container_reader,
        ..base
    };
    let settings = EngineSettings {
        shadow,
        place_unchecked,
        ..world.settings()
    };
    let engine = world.engine(
        settings.clone(),
        Plugins {
            processor: unpack.then(|| processor.clone() as Arc<dyn Processor>),
            ..plugins.clone()
        },
    );
    Harness {
        world,
        processor,
        settings,
        plugins,
        engine,
    }
}

impl Harness {
    /// A fresh Engine over the same store and fakes, as after a restart.
    fn engine_with(&self, settings: EngineSettings, plugins: Plugins) -> Engine {
        self.world.engine(settings, plugins)
    }

    /// A Want, then matched the way a metadata source leaves it: one missing Part.
    async fn matched_want(&self) -> WantId {
        self.matched_film(2021).await
    }

    async fn matched_film(&self, year: u16) -> WantId {
        let missing = PartState::Missing;
        let (want, _) = self
            .world
            .matched_film("Dune", year, "hd", missing, None)
            .await;
        want.id
    }

    /// `None` once it is gone, fulfilled or cancelled.
    async fn want(&self, id: WantId) -> Option<Want> {
        self.store
            .call(move |c| match want::get(c, &id) {
                Ok(want) => Ok(Some(want)),
                Err(StoreError::NotFound(_)) => Ok(None),
                Err(error) => Err(error),
            })
            .await
            .unwrap()
    }

    /// From the event log, which outlives the Want.
    async fn title_of(&self, id: WantId) -> TitleId {
        self.store
            .call(move |c| {
                Ok(c.query_row(
                    "SELECT json_extract(payload, '$.want.title.id') FROM event
                     WHERE name = 'want_added' AND json_extract(payload, '$.want.id') = ?1",
                    [&id],
                    |row| row.get(0),
                )?)
            })
            .await
            .unwrap()
    }

    async fn part_state(&self, id: WantId) -> PartState {
        let title_id = self.title_of(id).await;
        let parts = self
            .store
            .call(move |c| want::parts(c, &title_id))
            .await
            .unwrap();
        parts[0].state
    }

    async fn job(&self, job: &Job) -> (Job, Vec<StepResult>) {
        let mut registry = bowerbird_core::Registry::default();
        bowerbird_engine::register(&mut registry, &self.engine, &self.store).unwrap();
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::Local,
        };
        let output = registry
            .call(context, "job_get", serde_json::json!({ "job_id": job.id }))
            .await
            .unwrap();
        assert!(
            !output.to_string().contains("secret"),
            "a download link leaked: {output}"
        );
        let job: Job = serde_json::from_value(output["job"].clone()).unwrap();
        let steps: Vec<StepResult> = serde_json::from_value(output["steps"].clone()).unwrap();
        (job, steps)
    }
}

fn movie() -> Vec<DownloadFile> {
    movie_of(6 * GB)
}

fn movie_of(bytes: u64) -> Vec<DownloadFile> {
    vec![
        DownloadFile {
            path: PathBuf::from("/downloads/Dune/sample.mkv"),
            bytes: 10,
        },
        DownloadFile {
            path: PathBuf::from("/downloads/Dune/dune.mkv"),
            bytes,
        },
    ]
}

#[tokio::test]
async fn a_want_goes_from_pending_to_fulfilled() {
    let h = harness(false, false);
    let mut events = h.bus.subscribe();
    let want_id = h.matched_want().await;
    assert_eq!(h.want(want_id.clone()).await.unwrap().progress.missing, 1);

    let jobs = h.engine.search(want_id.clone()).await.unwrap();
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(h.part_state(want_id.clone()).await, PartState::Searching);
    assert!(
        h.engine.search(want_id.clone()).await.unwrap().is_empty(),
        "a Part got a second Job"
    );

    h.engine.tick().await.unwrap();
    assert_eq!(h.part_state(want_id.clone()).await, PartState::Downloading);
    let added = h.client.added();
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].name, "Dune.2021.1080p.WEB-DL-GROUP");

    h.engine.tick().await.unwrap();
    assert_eq!(
        h.part_state(want_id.clone()).await,
        PartState::Downloading,
        "still queued"
    );

    h.placer.report(6 * GB);
    h.client.complete(&ClientDownloadId::new("fake-1"), movie());
    h.engine.tick().await.unwrap();
    assert_eq!(h.part_state(want_id.clone()).await, PartState::Available);
    assert_eq!(h.want(want_id).await, None, "fulfilled, so gone");
    let placed = h.placer.destinations();
    assert_eq!(placed.len(), 1);
    assert_eq!(
        placed[0].as_path(),
        h.path("films/Dune (2021)/Dune (2021) [WEBDL-1080p].mkv")
    );
    let media_file: (String, i64) = h
        .store
        .call(|c| {
            Ok(c.query_row("SELECT path, bytes FROM media_file", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?)
        })
        .await
        .unwrap();
    assert_eq!(
        media_file,
        (
            "Dune (2021)/Dune (2021) [WEBDL-1080p].mkv".to_owned(),
            i64::try_from(6 * GB).unwrap()
        )
    );

    let (job, steps) = h.job(&jobs[0]).await;
    assert_eq!(job.state, JobState::Succeeded);
    assert_eq!(
        job.release_name.as_deref(),
        Some("Dune.2021.1080p.WEB-DL-GROUP")
    );
    let rejected = steps
        .iter()
        .find(|s| s.outcome == StepOutcome::Rejected)
        .unwrap();
    assert_eq!(rejected.release_name.as_deref(), Some("Dune.2021.CAM-X"));
    assert!(
        rejected.reason.starts_with("meets no level of hd: CAM"),
        "{}",
        rejected.reason
    );
    let stages: Vec<Stage> = steps.iter().map(|s| s.stage).collect();
    for stage in [Stage::Search, Stage::Decide, Stage::Fetch, Stage::Place] {
        assert!(
            stages.contains(&stage),
            "no step result for {stage}: {steps:?}"
        );
    }
    let mut published = None;
    while let Ok(logged) = events.try_recv() {
        if let Event::PartAvailable { part, .. } = logged.event {
            published = Some(part);
        }
    }
    assert_eq!(published.map(|p| p.state), Some(PartState::Available));
}

/// A link the Indexer turns down (401, 403) is its fault: the Job waits, the Indexer is
/// marked failing once, and nothing is refused (#229). Other refusals stay refusals.
#[tokio::test]
async fn a_turned_down_link_marks_the_indexer_failing_not_the_release() {
    for (kind, refuses, failing) in [
        (ErrorKind::Forbidden, false, true),
        (ErrorKind::InvalidInput, true, false),
        (ErrorKind::Unavailable, false, false),
    ] {
        let h = harness(false, false);
        let mut events = h.bus.subscribe();
        h.client
            .fail_adds(Some(OperationError::new(kind, "fake.test answered 403")));
        let want_id = h.matched_want().await;
        h.engine.search(want_id.clone()).await.unwrap();
        h.engine.tick().await.unwrap();
        h.engine.tick().await.unwrap();

        let refusals: u32 = h
            .store
            .call(|c| Ok(c.query_row("SELECT count(*) FROM refusal", [], |r| r.get(0))?))
            .await
            .unwrap();
        assert_eq!(refusals > 0, refuses, "{kind}: {refusals} Refusals");
        let mut said = 0;
        while let Ok(logged) = events.try_recv() {
            if let Event::WarningRaised { warning } = logged.event
                && warning.kind == bowerbird_core::WarningKind::IndexerFailing
            {
                assert_eq!(warning.indexer_id, Some(IndexerId::new("fake")));
                said += 1;
            }
        }
        assert_eq!(said, u32::from(failing), "{kind}: indexer_failing Warnings");
        let feeds = h.engine.feeds().await.unwrap();
        assert_eq!(
            feeds[0].failing.as_deref(),
            failing.then_some("fake.test answered 403"),
            "{kind}"
        );
        if failing {
            assert_eq!(
                h.client.added().len(),
                1,
                "the Job waits, not asks every tick"
            );
            assert_eq!(h.part_state(want_id).await, PartState::Searching);
        }
    }
}

#[tokio::test]
async fn shadow_mode_stops_after_the_decision() {
    let h = harness(true, false);
    let want_id = h.matched_want().await;
    let jobs = h.engine.search(want_id.clone()).await.unwrap();
    h.engine.tick().await.unwrap();

    assert!(h.client.added().is_empty(), "shadow mode grabbed");
    assert_eq!(h.part_state(want_id.clone()).await, PartState::Missing);
    assert_eq!(h.want(want_id).await.unwrap().progress.missing, 1);
    let (job, steps) = h.job(&jobs[0]).await;
    assert_eq!((job.stage, job.state), (Stage::Decide, JobState::Shadowed));
    let choose = steps.last().unwrap();
    assert_eq!(choose.step, "choose");
    assert_eq!(
        choose.release_name.as_deref(),
        Some("Dune.2021.1080p.WEB-DL-GROUP")
    );
    assert!(choose.reason.contains("shadow mode"), "{}", choose.reason);
}

#[tokio::test]
async fn a_restart_resumes_a_download() {
    let h = harness(false, true);
    let want_id = h.matched_want().await;
    h.engine.search(want_id.clone()).await.unwrap();
    h.engine.tick().await.unwrap();
    assert_eq!(h.part_state(want_id.clone()).await, PartState::Downloading);

    // A new engine over the same store and client, as after a restart.
    let restarted = h.engine_with(
        EngineSettings {
            shadow: true,
            place_unchecked: true,
            ..h.settings.clone()
        },
        Plugins {
            indexers: no_indexers(),
            processor: Some(h.processor.clone()),
            ..h.plugins.clone()
        },
    );
    h.client.complete(&ClientDownloadId::new("fake-1"), movie());
    restarted.tick().await.unwrap();
    assert_eq!(h.part_state(want_id).await, PartState::Available);
    assert_eq!(h.processor.runs(), 1);
    // Two Workspace copies, then the Library.
    assert_eq!(h.placer.destinations().len(), 3);
}

#[tokio::test]
async fn a_part_leaving_the_scope_stops_its_download() {
    let h = harness(false, false);
    let want_id = h.matched_want().await;
    let jobs = h.engine.search(want_id.clone()).await.unwrap();
    h.engine.tick().await.unwrap();
    assert_eq!(h.part_state(want_id.clone()).await, PartState::Downloading);

    h.store
        .call(|c| {
            c.execute("UPDATE part SET state = 'skipped'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    h.engine.tick().await.unwrap();
    let (job, steps) = h.job(&jobs[0]).await;
    assert_eq!((job.stage, job.state), (Stage::Fetch, JobState::Cancelled));
    assert_eq!(h.client.removed(), [ClientDownloadId::new("fake-1")]);
    let reason = &steps.last().unwrap().reason;
    assert!(reason.contains("wanted"), "{reason}");
    assert_eq!(h.part_state(want_id).await, PartState::Skipped);
    assert!(h.placer.destinations().is_empty());
}

#[tokio::test]
async fn a_failed_processor_needs_help() {
    let h = harness(false, false);
    let want_id = h.matched_want().await;
    let failing = Arc::new(FakeProcessor::failing(OperationError::new(
        ErrorKind::Internal,
        "corrupt archive",
    )));
    let engine = h.engine_with(
        EngineSettings {
            shadow: false,
            place_unchecked: true,
            ..h.settings.clone()
        },
        Plugins {
            indexers: indexers(vec![release("Dune.2021.1080p.WEB-DL")]),
            processor: Some(failing),
            ..h.plugins.clone()
        },
    );
    let jobs = engine.search(want_id.clone()).await.unwrap();
    engine.tick().await.unwrap();
    h.client.complete(&ClientDownloadId::new("fake-1"), movie());
    engine.tick().await.unwrap();

    assert_eq!(h.part_state(want_id.clone()).await, PartState::NeedsHelp);
    assert_eq!(h.want(want_id).await.unwrap().progress.needs_help, 1);
    let (job, steps) = h.job(&jobs[0]).await;
    assert_eq!(job.state, JobState::Failed);
    let [.., last, help] = steps.as_slice() else {
        panic!("{steps:?}")
    };
    assert_eq!(help.step, "needs help");
    assert_eq!(last.step, "processor");
    assert!(last.reason.contains("corrupt archive"), "{}", last.reason);
    let workspace = h.path("workspaces").join(job.id.to_string());
    let left: Option<()> = std::fs::metadata(&workspace).ok().map(|_| ());
    assert!(left.is_none(), "the Workspace was left behind");
}

/// `job_list`'s `needs_help` holds for every way a Job leaves a Part `needs_help`, not
/// only a Refusal, so the Job and its Want read the same word.
#[tokio::test]
async fn a_job_whose_placing_failed_reads_needs_help() {
    let h = harness(false, false);
    let want_id = h.matched_want().await;
    // A Root not on disk: the Guard places nothing in it.
    let engine = h.world.engine_in(
        EngineSettings {
            shadow: false,
            place_unchecked: true,
            ..h.settings.clone()
        },
        Plugins {
            indexers: indexers(vec![release("Dune.2021.1080p.WEB-DL")]),
            ..h.plugins.clone()
        },
        common::placement(&[("films", h.path("not-mounted"))]),
    );
    let jobs = engine.search(want_id.clone()).await.unwrap();
    engine.tick().await.unwrap();
    h.client.complete(&ClientDownloadId::new("fake-1"), movie());
    engine.tick().await.unwrap();

    assert_eq!(h.part_state(want_id).await, PartState::NeedsHelp);
    let mut registry = bowerbird_core::Registry::default();
    bowerbird_engine::register(&mut registry, &engine, &h.store).unwrap();
    let context = bowerbird_core::CallContext {
        caller: bowerbird_core::Caller::Local,
    };
    let listed = registry
        .call(context, "job_list", serde_json::json!({}))
        .await
        .unwrap();
    let job = &listed["items"][0];
    assert_eq!(job["id"], jobs[0].id.as_str(), "{listed}");
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(job["needs_help"], true, "{job}");
}

#[tokio::test]
async fn nothing_acceptable_sends_the_part_back_to_missing() {
    let h = harness(false, false);
    let want_id = h.matched_want().await;
    let bus = h.bus.clone();
    let other = h
        .store
        .call(move |connection| {
            want::add(
                connection,
                &bus,
                NewWant {
                    kind: Kind::Film,
                    name: "Other".into(),
                    year: None,
                    ids: ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("unknown"),
                },
            )
        })
        .await
        .unwrap();
    let pending = h.engine.search(other.id).await.unwrap_err();
    assert_eq!(pending.kind, ErrorKind::Conflict);

    // Swap the Profile to one that does not exist.
    let id = want_id.clone();
    h.store
        .call(move |c| {
            c.execute(
                "UPDATE title SET profile_id = 'unknown'
                 WHERE id = (SELECT title_id FROM want WHERE id = ?1)",
                [&id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let jobs = h.engine.search(want_id.clone()).await.unwrap();
    h.engine.tick().await.unwrap();
    assert_eq!(h.part_state(want_id).await, PartState::Missing);
    let (job, steps) = h.job(&jobs[0]).await;
    assert_eq!(job.state, JobState::Failed);
    assert!(
        steps
            .last()
            .unwrap()
            .reason
            .contains("no Profile named unknown"),
        "{steps:?}"
    );
    let running: Option<i64> = h
        .store
        .call(|c| {
            Ok(
                c.query_row("SELECT id FROM job WHERE state = 'running'", [], |r| {
                    r.get(0)
                })
                .optional()?,
            )
        })
        .await
        .unwrap();
    assert_eq!(running, None);
}

#[tokio::test]
async fn the_worker_matches_and_searches_on_its_own() {
    let h = harness(true, false);
    let mut ids = Vec::new();
    for year in [Some(2021), None] {
        let bus = h.bus.clone();
        let want = h
            .store
            .call(move |connection| {
                let input = NewWant {
                    kind: Kind::Film,
                    name: "dune".into(),
                    year,
                    ids: ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                };
                want::add(connection, &bus, input)
            })
            .await
            .unwrap();
        ids.push(want.id);
    }
    let (dated, undated) = (ids[0].clone(), ids[1].clone());

    h.engine.pace().await;
    h.engine.tick().await.unwrap();
    assert!(!h.want(undated.clone()).await.unwrap().matched, "ambiguous");
    assert!(h.want(dated.clone()).await.unwrap().matched);
    let mut registry = bowerbird_core::Registry::default();
    bowerbird_engine::register(&mut registry, &h.engine, &h.store).unwrap();
    let context = || bowerbird_core::CallContext {
        caller: bowerbird_core::Caller::Local,
    };
    let jobs = registry
        .call(context(), "job_list", serde_json::json!({}))
        .await
        .unwrap();
    let jobs: Vec<Job> = serde_json::from_value(jobs["items"].clone()).unwrap();
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(
        (jobs[0].want_id.clone(), jobs[0].state),
        (Some(dated), JobState::Shadowed)
    );
    let attempts = registry
        .call(context(), "match_attempt_list", serde_json::json!({}))
        .await
        .unwrap();
    let attempts = &attempts["items"];
    assert_eq!(attempts.as_array().map(Vec::len), Some(1), "{attempts}");
    assert_eq!(attempts[0]["want_id"], undated.as_str());
    assert_eq!(attempts[0]["candidates"].as_array().map(Vec::len), Some(2));
}

/// Issue #80: with a 720p file on disk, a 1080p release short of the target is taken, then
/// one on target, and nothing after that is: an on-target file is never replaced.
#[tokio::test]
async fn upgrades_climb_the_levels_to_the_target_and_retire_the_old_file() {
    let h = harness(false, false);
    let want_id = h.matched_want().await;
    let title_id = h.title_of(want_id.clone()).await;
    let library = h.path("films");
    let old_path = "Dune (2021)/Dune (2021) [WEBDL-720p].mkv";
    std::fs::create_dir_all(library.join("Dune (2021)")).unwrap();
    std::fs::write(library.join(old_path), b"720p").unwrap();
    let id = want_id.clone();
    h.store
        .call(move |c| {
            c.execute(
                "UPDATE title SET profile_id = 'up'
                 WHERE id = (SELECT title_id FROM want WHERE id = ?1)",
                [&id],
            )?;
            c.execute("UPDATE part SET state = 'available'", [])?;
            c.execute(
                "INSERT INTO media_file (id, part_id, root_id, path, bytes, quality)
                 SELECT ?3, id, 'films', ?1, 4, ?2 FROM part",
                (
                    old_path,
                    r#"{"source":"web_dl","resolution":"720p","modifier":null}"#,
                    MediaFileId::generate(),
                ),
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let offered = Arc::new(std::sync::Mutex::new(Vec::<Release>::new()));
    let shared = Arc::clone(&offered);
    let indexers: Arc<Indexers> = Arc::new(move || {
        let releases = shared.lock().unwrap().clone();
        let indexer: Arc<dyn IndexerProtocol> = Arc::new(FakeIndexerProtocol::new(releases));
        BTreeMap::from([(IndexerId::new("fake"), indexer)])
    });
    let engine = h.world.engine_in(
        EngineSettings {
            shadow: false,
            place_unchecked: true,
            ..h.settings.clone()
        },
        Plugins {
            indexers,
            ..h.plugins.clone()
        },
        common::placement(&[("films", library.clone())]),
    );
    let live = || {
        h.store.call(|c| {
            let mut statement =
                c.prepare("SELECT path FROM media_file WHERE replaced_by IS NULL ORDER BY id")?;
            let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<Result<Vec<String>, _>>()?)
        })
    };

    let rounds = [
        ("Dune.2021.1080p.WEB-DL-GROUP", "WEBDL-1080p", 6 * GB),
        ("Dune.2021.1080p.BluRay-GROUP", "Bluray-1080p", 8 * GB),
    ];
    for (round, (name, quality, bytes)) in rounds.iter().enumerate() {
        *offered.lock().unwrap() = vec![
            release("Dune.2021.720p.BluRay-GROUP"),
            sized(name, *bytes),
            release("Dune.2021.2160p.BluRay-GROUP"),
        ];
        let jobs = engine.search_title(title_id.clone()).await.unwrap();
        assert_eq!(jobs.len(), 1, "round {round}");
        assert_eq!(h.part_state(want_id.clone()).await, PartState::Available);
        engine.tick().await.unwrap();
        let (_, steps) = h.job(&jobs[0]).await;
        assert_eq!(h.client.added()[round].name, *name, "{steps:#?}");
        assert_eq!(h.part_state(want_id.clone()).await, PartState::Available);
        h.placer.report(*bytes);
        h.client.complete(
            &ClientDownloadId::new(format!("fake-{}", round + 1)),
            movie_of(*bytes),
        );
        engine.tick().await.unwrap();
        let (job, steps) = h.job(&jobs[0]).await;
        assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");
        assert_eq!(
            live().await.unwrap(),
            [format!("Dune (2021)/Dune (2021) [{quality}].mkv")]
        );
    }
    assert!(
        !library.join(old_path).exists(),
        "the 720p file is still in the Library"
    );

    *offered.lock().unwrap() = vec![sized("Dune.2021.1080p.BluRay.REMUX-GROUP", 8 * GB)];
    assert!(
        engine.search_title(title_id).await.unwrap().is_empty(),
        "searched past a file on target"
    );
}

fn severance(episodes: u32) -> Arc<dyn MetadataSource> {
    let episode = |number| PartMetadata {
        absolute: None,
        running_minutes: None,
        season: Some(1),
        number: Some(number),
        name: None,
        release_dates: ReleaseDates {
            air: Some("2022-02-18".into()),
            ..ReleaseDates::default()
        },
    };
    Arc::new(FakeMetadataSource {
        titles: vec![TitleMetadata {
            kind: Kind::Show,
            status: None,
            name: "Severance".into(),
            year: Some(2022),
            ids: ExternalIds {
                tmdb_id: Some(95_396),
                tvdb_id: Some(371_980),
                ..ExternalIds::default()
            },
            parts: (1..=episodes).map(episode).collect(),
            poster: None,
            aliases: Vec::new(),
            original_name: None,
            overview: None,
            facts: Default::default(),
        }],
    })
}

/// Issues #89 and #84: the worker matches a show, searches its one episode by season and
/// number, takes the Release that holds it, and places it in its season folder. A refresh
/// later adds the episode announced since.
#[tokio::test]
async fn a_show_episode_goes_from_want_to_its_season_folder() {
    let h = harness(false, false);
    let indexer = Arc::new(FakeIndexerProtocol::new(vec![
        release("Severance.S01E02.1080p.WEB-DL-GROUP"),
        release("Severance.S01E01.1080p.WEB-DL-GROUP"),
        // Holds no more than the single for a one-episode season, so it loses the tie.
        release("Severance.S01.1080p.WEB-DL-GROUP"),
        release("Severance.S01E01.CAM-X"),
    ]));
    let protocol: Arc<dyn IndexerProtocol> = indexer.clone();
    let all = BTreeMap::from([(IndexerId::new("fake"), protocol)]);
    let shows = |metadata_source, shadow| {
        let all = all.clone();
        h.world.engine_in(
            EngineSettings {
                shadow,
                ..h.settings.clone()
            },
            Plugins {
                metadata_source,
                indexers: Arc::new(move || all.clone()),
                matcher: Arc::new(bowerbird_library::KindMatcher),
                ..h.plugins.clone()
            },
            common::placement(&[("shows", h.path("films"))]),
        )
    };
    let engine = shows(severance(1), false);
    let bus = h.bus.clone();
    let want = h
        .store
        .call(move |connection| {
            let input = NewWant {
                kind: Kind::Show,
                name: "Severance".into(),
                year: Some(2022),
                ids: ExternalIds::default(),
                scope: Scope::default(),
                profile_id: ProfileId::new("hd"),
            };
            want::add(connection, &bus, input)
        })
        .await
        .unwrap();

    engine.pace().await;
    assert!(h.want(want.id.clone()).await.unwrap().matched);
    engine.tick().await.unwrap();
    let query = &indexer.queries()[0];
    assert_eq!((query.season, query.number), (Some(1), Some(1)));
    assert_eq!(query.ids.tvdb_id, Some(371_980));
    let added = h.client.added();
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].name, "Severance.S01E01.1080p.WEB-DL-GROUP");

    let file = |path: &str, bytes| DownloadFile {
        path: PathBuf::from(path),
        bytes,
    };
    h.client.complete(
        &ClientDownloadId::new("fake-1"),
        vec![
            file("/downloads/Severance.S01E01/sample.mkv", 10),
            file("/downloads/Severance.S01E01/Severance.S01E01.mkv", 1000),
        ],
    );
    engine.tick().await.unwrap();
    assert_eq!(h.part_state(want.id.clone()).await, PartState::Available);
    assert_eq!(
        h.placer.destinations()[0].as_path(),
        h.path("films/Severance (2022)/Season 01/Severance - S01E01 [WEBDL-1080p].mkv")
    );

    assert_eq!(h.want(want.id).await, None, "fulfilled, so gone");

    // E02 announced since: the show is followed, so a title_refresh run gives it a Want and
    // the worker searches it.
    let later = shows(severance(2), true);
    later
        .refresh_followed(bowerbird_core::date::now_seconds())
        .await
        .unwrap();
    later.pace().await;
    let title_id = want.title.id;
    let parts = h
        .store
        .call(move |c| want::parts(c, &title_id))
        .await
        .unwrap();
    let states: Vec<(Option<u32>, PartState)> = parts.iter().map(|p| (p.number, p.state)).collect();
    assert_eq!(
        states,
        [
            (Some(1), PartState::Available),
            (Some(2), PartState::Searching)
        ]
    );
}

/// Issue #118: a whole season missing is one Job that asks for the season, takes the pack
/// over the singles, and places one file per episode.
#[tokio::test]
async fn a_season_pack_goes_from_want_to_three_placed_files() {
    let h = harness(false, false);
    let indexer = Arc::new(FakeIndexerProtocol::new(vec![
        release("Severance.S01E01.1080p.WEB-DL-GROUP"),
        release("Severance.S01.720p.WEB-DL-GROUP"),
        release("Severance.S01E02.1080p.WEB-DL-GROUP"),
    ]));
    let protocol: Arc<dyn IndexerProtocol> = indexer.clone();
    let all = BTreeMap::from([(IndexerId::new("fake"), protocol)]);
    let engine = h.world.engine_in(
        EngineSettings {
            shadow: false,
            start_spacing_seconds: 1,
            place_unchecked: true,
            ..h.settings.clone()
        },
        Plugins {
            metadata_source: severance(3),
            indexers: Arc::new(move || all.clone()),
            matcher: Arc::new(bowerbird_library::KindMatcher),
            ..h.plugins.clone()
        },
        common::placement(&[("shows", h.path("films"))]),
    );
    let bus = h.bus.clone();
    let want = h
        .store
        .call(move |connection| {
            let input = NewWant {
                kind: Kind::Show,
                name: "Severance".into(),
                year: Some(2022),
                ids: ExternalIds::default(),
                scope: Scope::default(),
                profile_id: ProfileId::new("hd"),
            };
            want::add(connection, &bus, input)
        })
        .await
        .unwrap();

    engine.pace().await;
    engine.tick().await.unwrap();
    let queries = indexer.queries();
    assert_eq!(queries.len(), 1, "one search for the season: {queries:?}");
    assert_eq!((queries[0].season, queries[0].number), (Some(1), None));
    let added = h.client.added();
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].name, "Severance.S01.720p.WEB-DL-GROUP");

    let file = |path: &str| DownloadFile {
        path: PathBuf::from(format!("/downloads/Severance.S01/{path}")),
        bytes: 1000,
    };
    h.client.complete(
        &ClientDownloadId::new("fake-1"),
        vec![
            file("Severance.S01E01.mkv"),
            file("Severance.S01E02.mkv"),
            file("Severance.S01E03.mkv"),
            file("Sample/Severance.S01E01.sample.mkv"),
        ],
    );
    engine.tick().await.unwrap();
    let placed: Vec<PathBuf> = h
        .placer
        .destinations()
        .iter()
        .map(|d| d.as_path().to_path_buf())
        .collect();
    let episode = |n| {
        h.path(format!(
            "films/Severance (2022)/Season 01/Severance - S01E0{n} [WEBDL-720p].mkv"
        ))
    };
    assert_eq!(placed, [episode(1), episode(2), episode(3)]);
    let title_id = want.title.id;
    let states: Vec<PartState> = h
        .store
        .call(move |c| want::parts(c, &title_id))
        .await
        .unwrap()
        .iter()
        .map(|p| p.state)
        .collect();
    assert_eq!(states, [PartState::Available; 3]);
    let media_files: i64 = h
        .store
        .call(|c| Ok(c.query_row("SELECT count(*) FROM media_file", [], |r| r.get(0))?))
        .await
        .unwrap();
    assert_eq!(media_files, 3);
    assert_eq!(h.want(want.id).await, None, "fulfilled, so gone");
}

/// While shadow mode is on, a live Want is grabbed and placed; the rest only record what
/// they would take (#239).
#[tokio::test]
async fn a_live_want_is_placed_while_the_rest_stay_shadowed() {
    let h = harness_with(
        true,
        false,
        vec![
            release("Dune.2021.1080p.WEB-DL-GROUP"),
            release("Dune.1984.1080p.WEB-DL-OLD"),
        ],
    );
    let live = h.matched_film(2021).await;
    let shadowed = h.matched_film(1984).await;
    let (bus, id) = (h.bus.clone(), live.clone());
    let marked = h
        .store
        .call(move |c| want::set_live(c, &bus, &id, true))
        .await
        .unwrap();
    assert!(marked.live);

    let live_jobs = h.engine.search(live.clone()).await.unwrap();
    let shadowed_jobs = h.engine.search(shadowed.clone()).await.unwrap();
    assert!(!live_jobs[0].shadow && shadowed_jobs[0].shadow);
    h.engine.tick().await.unwrap();
    let added = h.client.added();
    assert_eq!(added.len(), 1, "only the live Want grabs");
    assert_eq!(added[0].name, "Dune.2021.1080p.WEB-DL-GROUP");
    h.client.complete(&ClientDownloadId::new("fake-1"), movie());
    h.engine.tick().await.unwrap();

    assert_eq!(h.want(live).await, None, "placed, so fulfilled");
    assert_eq!(h.placer.destinations().len(), 1);
    let want = h.want(shadowed.clone()).await.unwrap();
    assert!(!want.live);
    assert_eq!(want.progress.missing, 1);
    let [would_take] = want.would_take.as_slice() else {
        panic!("{:?}", want.would_take);
    };
    assert_eq!(would_take.release_name, "Dune.1984.1080p.WEB-DL-OLD");
    assert_eq!(would_take.level, "level 1, any");
    assert_eq!(would_take.job_id, shadowed_jobs[0].id);
    assert!(!would_take.decided_at.is_empty());
}

/// A shadowed Part counts as in the Library: days of scheduling start nothing new, a
/// search decides the same Release again for nothing, and marking the Want live searches
/// it for real at once.
#[tokio::test]
async fn a_shadowed_part_is_not_decided_again_for_the_same_release() {
    let h = harness(true, false);
    let want_id = h.matched_want().await;
    let now = bowerbird_core::date::now_seconds();
    h.engine.pace_at(now).await;
    h.engine.tick().await.unwrap();
    assert_eq!(h.jobs().await, 1, "searched once on add");
    assert_eq!(h.want(want_id.clone()).await.unwrap().would_take.len(), 1);

    for day in 1..=5 {
        h.engine.pace_at(now + day * 24 * 3600).await;
        h.engine.tick().await.unwrap();
    }
    assert_eq!(h.jobs().await, 1, "neither search_due nor the comb");

    let again = h.engine.search(want_id.clone()).await.unwrap();
    h.engine.tick().await.unwrap();
    let (job, steps) = h.job(&again[0]).await;
    assert_eq!(job.state, JobState::Failed);
    let same = steps
        .iter()
        .find(|s| s.release_name.as_deref() == Some("Dune.2021.1080p.WEB-DL-GROUP"))
        .unwrap();
    assert_eq!(same.outcome, StepOutcome::Rejected);
    assert!(same.reason.contains("shadow mode"), "{}", same.reason);

    let (bus, id) = (h.bus.clone(), want_id.clone());
    h.store
        .call(move |c| want::set_live(c, &bus, &id, true))
        .await
        .unwrap();
    h.engine.pace_at(now + 6 * 24 * 3600).await;
    h.engine.tick().await.unwrap();
    assert_eq!(h.client.added().len(), 1, "live: searched for real at once");
}

impl Harness {
    /// A matched Want searched once in shadow mode, so its Part carries what it chose.
    async fn shadow_decided(&self, now: i64) -> (WantId, TitleId) {
        let want_id = self.matched_want().await;
        self.engine.pace_at(now).await;
        self.engine.tick().await.unwrap();
        assert_eq!(self.shadow_choices().await, 1, "decided once in shadow");
        let title_id = self.title_of(want_id.clone()).await;
        (want_id, title_id)
    }

    /// Parts that carry a shadowed choice.
    async fn shadow_choices(&self) -> i64 {
        self.store
            .call(|c| {
                Ok(c.query_row(
                    "SELECT count(*) FROM part WHERE would_take IS NOT NULL",
                    [],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap()
    }

    async fn jobs(&self) -> i64 {
        self.store
            .call(|c| Ok(c.query_row("SELECT count(*) FROM job", [], |r| r.get(0))?))
            .await
            .unwrap()
    }
}

/// A shadowed choice ends with its Want (#252): the Title wanted again is searched afresh,
/// not skipped as if the old choice were on disk.
#[tokio::test]
async fn a_cancelled_want_takes_its_shadowed_choice_with_it() {
    let h = harness(true, false);
    let now = bowerbird_core::date::now_seconds();
    let (want_id, title_id) = h.shadow_decided(now).await;
    let bus = h.bus.clone();
    h.store
        .call(move |c| want::cancel(c, &bus, &want_id))
        .await
        .unwrap();
    assert_eq!(h.shadow_choices().await, 0);

    let bus = h.bus.clone();
    let again = h
        .store
        .call(move |c| {
            let input = NewWant {
                kind: Kind::Film,
                name: "Dune".into(),
                year: Some(2021),
                ids: ExternalIds::default(),
                scope: Scope::default(),
                profile_id: ProfileId::new("hd"),
            };
            let want = want::add(c, &bus, input)?;
            c.execute(
                "UPDATE want SET matched_at = '2026-12-11T00:00:00Z' WHERE id = ?1",
                [&want.id],
            )?;
            c.execute(
                "UPDATE part SET state = 'missing' WHERE title_id = ?1",
                [&title_id],
            )?;
            Ok(want)
        })
        .await
        .unwrap();
    assert!(again.would_take.is_empty());
    h.engine.pace_at(now + 24 * 3600).await;
    h.engine.tick().await.unwrap();
    assert_eq!(h.jobs().await, 2, "the new Want is searched");
}

#[tokio::test]
async fn a_removed_title_takes_its_shadowed_choice_with_it() {
    let h = harness(true, false);
    let (_, title_id) = h.shadow_decided(bowerbird_core::date::now_seconds()).await;
    h.engine
        .remove_title(title_id, want::Commit::Apply)
        .await
        .unwrap();
    assert_eq!(h.shadow_choices().await, 0);
}

#[tokio::test]
async fn a_fulfilled_want_takes_its_shadowed_choice_with_it() {
    let h = harness(true, false);
    let (want_id, title_id) = h.shadow_decided(bowerbird_core::date::now_seconds()).await;
    h.store
        .call(move |c| {
            c.execute(
                "UPDATE part SET state = 'available' WHERE title_id = ?1",
                [&title_id],
            )?;
            want::fulfil(c, &title_id)?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(h.want(want_id).await, None, "fulfilled");
    assert_eq!(h.shadow_choices().await, 0);
}

#[tokio::test]
async fn a_want_gone_live_drops_its_shadowed_choice() {
    let h = harness(true, false);
    let (want_id, _) = h.shadow_decided(bowerbird_core::date::now_seconds()).await;
    let bus = h.bus.clone();
    let live = h
        .store
        .call(move |c| want::set_live(c, &bus, &want_id, true))
        .await
        .unwrap();
    assert!(live.would_take.is_empty(), "{:?}", live.would_take);
}

/// With shadow mode off, a choice left from a shadow run is cleared at startup, so the Title page does not show it as what Bowerbird would take.
#[tokio::test]
async fn shadow_mode_off_clears_what_a_shadow_run_chose() {
    let h = harness(true, false);
    let now = bowerbird_core::date::now_seconds();
    h.shadow_decided(now).await;
    let restarted = h.engine_with(
        EngineSettings {
            shadow: false,
            ..h.settings.clone()
        },
        Plugins {
            indexers: no_indexers(),
            ..h.plugins.clone()
        },
    );
    restarted.forget_shadow_run().await;
    assert_eq!(h.shadow_choices().await, 0);
}

/// A shadowed missing Part whose Profile no longer compiles cannot have its choice
/// weighed, so the comb keeps looking for it rather than treating it as in the Library.
#[tokio::test]
async fn a_shadowed_part_with_a_broken_profile_stays_wanted() {
    let h = harness(true, false);
    let now = bowerbird_core::date::now_seconds();
    let (_, title_id) = h.shadow_decided(now).await;
    h.store
        .call(move |c| {
            c.execute(
                "UPDATE title SET profile_id = 'gone' WHERE id = ?1",
                [&title_id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    for day in 1..=5 {
        h.engine.pace_at(now + day * 24 * 3600).await;
        h.engine.tick().await.unwrap();
    }
    assert!(h.jobs().await > 1, "the comb looked again");
}

/// One Download of real files under the Harness's directory, read by `HeaderReader`: the
/// first Job's steps, the cause of its Refusal if any, and the media files' `unchecked`.
async fn read_and_place(
    files: &[(&str, Vec<u8>)],
    place_unchecked: bool,
) -> (Vec<StepResult>, Option<String>, Vec<Option<String>>) {
    let h = harness_reading(
        false,
        false,
        vec![release("Dune.2021.1080p.WEB-DL-GROUP")],
        Arc::new(bowerbird_process::HeaderReader),
        place_unchecked,
    );
    let mut download = Vec::new();
    for (name, bytes) in files {
        let path = h.path("downloads").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        download.push(DownloadFile {
            path,
            bytes: bytes.len() as u64,
        });
    }
    let want_id = h.matched_want().await;
    let jobs = h.engine.search(want_id).await.unwrap();
    h.engine.tick().await.unwrap();
    h.client
        .complete(&ClientDownloadId::new("fake-1"), download);
    h.engine.tick().await.unwrap();
    let (_, steps) = h.job(&jobs[0]).await;
    let (cause, unchecked) = h
        .store
        .call(|c| {
            let cause = c
                .query_row(
                    "SELECT json_extract(payload, '$.cause') FROM event
                     WHERE name = 'release_refused'",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            let mut statement = c.prepare("SELECT unchecked FROM media_file")?;
            let rows = statement.query_map([], |row| row.get(0))?;
            Ok((cause, rows.collect::<Result<Vec<_>, _>>()?))
        })
        .await
        .unwrap();
    (steps, cause, unchecked)
}

fn verify_step(steps: &[StepResult]) -> (StepOutcome, &str) {
    let step = steps.iter().find(|s| s.step == "verify").unwrap();
    (step.outcome, step.reason.as_str())
}

#[tokio::test]
async fn an_avi_sample_is_refused_like_a_matroska_one() {
    let samples = [
        (
            "dune.mkv",
            include_bytes!("fixtures/synthetic/sample-1m30s-1920x1080.mkv").to_vec(),
        ),
        (
            "dune.avi",
            include_bytes!("fixtures/synthetic/sample-1m30s-1920x1080.avi").to_vec(),
        ),
    ];
    for (name, bytes) in samples {
        let (steps, cause, placed) = read_and_place(&[(name, bytes)], false).await;
        assert_eq!(
            verify_step(&steps),
            (
                StepOutcome::Rejected,
                format!("{name}: runs 1m 30s, too short for a film: a sample").as_str()
            ),
            "{steps:#?}"
        );
        assert_eq!(cause.as_deref(), Some("verify"), "{name}");
        assert!(placed.is_empty(), "{name} was placed");
    }
    let film = include_bytes!("fixtures/synthetic/film-1h52m-1920x800.avi").to_vec();
    let (steps, cause, placed) = read_and_place(&[("Dune/dune.avi", film)], false).await;
    assert_eq!(
        verify_step(&steps),
        (StepOutcome::Ok, "dune.avi: 1h 52m, 1920x800"),
        "{steps:#?}"
    );
    assert_eq!(
        (cause, placed),
        (None, vec![None]),
        "checked, so not marked"
    );
}

#[tokio::test]
async fn a_disc_image_is_placed_only_when_the_setting_allows() {
    let iso = || vec![("Dune/dune.iso", b"CD001".to_vec())];
    let (steps, cause, placed) = read_and_place(&iso(), false).await;
    assert_eq!(
        verify_step(&steps),
        (StepOutcome::Rejected, "dune.iso: a disc image, not read"),
        "{steps:#?}"
    );
    assert_eq!(cause.as_deref(), Some("unchecked"));
    assert!(placed.is_empty(), "refused by default");

    let (steps, cause, placed) = read_and_place(&iso(), true).await;
    assert_eq!(
        verify_step(&steps),
        (
            StepOutcome::Ok,
            "dune.iso: a disc image, not read: only its size was checked"
        ),
        "{steps:#?}"
    );
    assert_eq!(cause, None);
    assert_eq!(
        placed,
        [Some("disc".to_owned())],
        "marked on the media file"
    );
}

/// #269: an upgrade deletes only the Part's own file. A second film beside it stays on disk
/// and a `videos_beside` Warning names it; so do pieces the old rule joined by a guess.
#[tokio::test]
async fn an_upgrade_beside_a_second_film_leaves_it_and_warns() {
    for guessed in [false, true] {
        let h = harness(false, false);
        let want_id = h.matched_want().await;
        let title_id = h.title_of(want_id.clone()).await;
        let library = h.path("films");
        let one = "Dune (2021)/Dune (2021) Part 1 [WEBDL-720p].mkv";
        let two = "Dune (2021)/Dune (2021) Part 2 [WEBDL-720p].mkv";
        std::fs::create_dir_all(library.join("Dune (2021)")).unwrap();
        std::fs::write(library.join(one), b"720p").unwrap();
        std::fs::write(library.join(two), b"720p").unwrap();
        let id = want_id.clone();
        h.store
            .call(move |c| {
                c.execute(
                    "UPDATE title SET profile_id = 'up'
                     WHERE id = (SELECT title_id FROM want WHERE id = ?1)",
                    [&id],
                )?;
                c.execute("UPDATE part SET state = 'available'", [])?;
                let quality = r#"{"source":"web_dl","resolution":"720p","modifier":null}"#;
                let files = if guessed {
                    vec![(one, Some(1)), (two, Some(2))]
                } else {
                    vec![(one, None)]
                };
                for (path, piece) in files {
                    c.execute(
                        "INSERT INTO media_file (id, part_id, root_id, path, bytes, quality, piece)
                         SELECT ?3, id, 'films', ?1, 4, ?2, ?4 FROM part",
                        (path, quality, MediaFileId::generate(), piece),
                    )?;
                }
                Ok(())
            })
            .await
            .unwrap();
        let engine = h.world.engine_in(
            EngineSettings {
                shadow: false,
                place_unchecked: true,
                ..h.settings.clone()
            },
            Plugins {
                indexers: indexers(vec![sized("Dune.2021.1080p.WEB-DL-GROUP", 6 * GB)]),
                ..h.plugins.clone()
            },
            common::placement(&[("films", library.clone())]),
        );

        let jobs = engine.search_title(title_id.clone()).await.unwrap();
        engine.tick().await.unwrap();
        h.client.complete(&ClientDownloadId::new("fake-1"), movie());
        engine.tick().await.unwrap();
        let (job, steps) = h.job(&jobs[0]).await;
        assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");

        assert_eq!(
            library.join(one).exists(),
            guessed,
            "the one file of an unjoined Part is retired, a guessed piece never"
        );
        assert!(
            library.join(two).exists(),
            "guessed {guessed}: a film deleted"
        );
        let (live, warnings) = h
            .store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT path FROM media_file WHERE replaced_by IS NULL ORDER BY path",
                )?;
                let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
                let live = rows.collect::<Result<Vec<String>, _>>()?;
                Ok((live, bowerbird_store::warning::list(c)?))
            })
            .await
            .unwrap();
        assert_eq!(
            live,
            ["Dune (2021)/Dune (2021) [WEBDL-1080p].mkv"],
            "guessed pieces are no longer the Part's"
        );
        assert_eq!(warnings.len(), 1, "{warnings:#?}");
        assert_eq!(warnings[0].kind, bowerbird_core::WarningKind::VideosBeside);
        assert!(
            warnings[0]
                .message
                .contains("Dune (2021) Part 2 [WEBDL-720p].mkv"),
            "{}",
            warnings[0].message
        );
        assert_eq!(warnings[0].answers, [bowerbird_core::WarningAnswer::Keep]);
    }
}

/// #476: a search that asked no Indexer says so, not that nothing was on offer.
#[tokio::test]
async fn a_miss_says_how_many_indexers_were_asked() {
    for (indexers, asked, words) in [
        (no_indexers(), 0, "No Indexer"),
        (indexers(Vec::new()), 1, "Nothing on offer"),
    ] {
        let h = harness_with(false, false, Vec::new());
        let engine = h.engine_with(
            h.settings.clone(),
            Plugins {
                indexers,
                ..h.plugins.clone()
            },
        );
        let want_id = h.matched_want().await;
        let jobs = engine.search(want_id.clone()).await.unwrap();
        engine.tick().await.unwrap();

        let mut registry = bowerbird_core::Registry::default();
        bowerbird_store::register(
            &mut registry,
            &h.store,
            &h.bus,
            &h.plugins.profiles,
            h.placement.config(),
            bowerbird_store::WantView { shadow: false },
            &ProfileId::new("hd"),
        )
        .unwrap();
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::Local,
        };
        let answer = registry
            .call(
                context,
                "want_get",
                serde_json::json!({ "want_id": want_id }),
            )
            .await
            .unwrap();
        let missed = &answer["want"]["missed"][0];
        assert_eq!(missed["releases"], 0, "{answer}");
        assert_eq!(missed["asked"], asked, "{answer}");
        let (_, steps) = h.job(&jobs[0]).await;
        let choose = steps.iter().rfind(|step| step.step == "choose").unwrap();
        assert_eq!(choose.reason, words);
    }
}

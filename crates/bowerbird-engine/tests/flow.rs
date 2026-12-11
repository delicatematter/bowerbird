//! A film Want through the engine with fake plugins: the state transitions are the contract.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::{
    FakeContainerReader, FakeDownloadClient, FakeIndexerProtocol, FakeMatcher, FakeMetadataSource,
    FakePlacer, FakeProcessor,
};
use bowerbird_core::id::{
    IndexerId, LibraryId, MediaFileId, PartId, ProfileId, ReleaseId, TitleId, WantId,
};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFile, IndexerProtocol, MetadataSource, PartMetadata, ReleaseDates,
    TitleMetadata,
};
use bowerbird_core::{
    DownloadLink, ErrorKind, Event, EventBus, ExternalIds, Kind, Library, OperationError,
    PartState, Profile, Release, Scope, Storage, Want,
};
use bowerbird_engine::{
    DownloadSettings, Engine, EngineSettings, IndexerSettings, Indexers, Job, JobState, Named,
    Plugins, Stage, StepOutcome, StepResult,
};
use bowerbird_rules::Profiles;
use bowerbird_script::ScriptHost;
use bowerbird_store::want::{self, NewWant};
use bowerbird_store::{Store, StoreError, StoreSettings, WantSettings};
use rusqlite::OptionalExtension;
use tempfile::TempDir;
use tokio::sync::watch;

/// `hd`: web-dl only, so a cam is rejected. `up`: 720p to 1080p, upgrading until 1080p
/// Blu-ray.
fn profiles() -> Profiles {
    let hd: Profile = serde_json::from_value(serde_json::json!({
        "rules": [{ "rule": "source", "arguments": { "scores": { "web_dl": 10 } } }]
    }))
    .unwrap();
    let up: Profile = serde_json::from_value(serde_json::json!({
        "rules": [
            { "rule": "resolution", "arguments": { "scores": { "720p": 1, "1080p": 100 } } },
            { "rule": "source", "arguments": { "scores": { "web_dl": 10, "blu_ray": 20 } } },
        ],
        "minimum": { "resolution": "720p" },
        "maximum": { "resolution": "1080p" },
        "upgrade": { "allowed": true, "cutoff": { "source": "blu_ray", "resolution": "1080p" } },
    }))
    .unwrap();
    let (_, config) = watch::channel(Arc::new(BTreeMap::from([
        (ProfileId::new("hd"), hd),
        (ProfileId::new("up"), up),
    ])));
    Profiles::new(config, &Arc::new(ScriptHost::new(Default::default())))
}

fn indexers(releases: Vec<Release>) -> Arc<dyn Indexers> {
    let indexer: Arc<dyn IndexerProtocol> = Arc::new(FakeIndexerProtocol::new(releases));
    let all = BTreeMap::from([(IndexerId::new("fake"), indexer)]);
    Arc::new(move || all.clone())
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
            release_dates: ReleaseDates {
                digital: Some("2000-01-01".into()),
                ..ReleaseDates::default()
            },
            ..PartMetadata::default()
        }],
        poster: None,
        aliases: Vec::new(),
    };
    Arc::new(FakeMetadataSource {
        titles: vec![film(2021, 438_631), film(1984, 841)],
    })
}

fn no_indexers() -> Arc<dyn Indexers> {
    Arc::new(BTreeMap::new)
}

fn release(name: &str) -> Release {
    Release {
        id: ReleaseId::of(&IndexerId::new("fake"), name),
        indexer_id: IndexerId::new("fake"),
        name: name.into(),
        link: DownloadLink::new("magnet:?xt=urn:btih:secret"),
        bytes: Some(1),
        seeders: Some(5),
        peers: None,
        published_at: None,
        categories: vec![2000],
        ids: ExternalIds::default(),
        info_url: None,
    }
}

struct Harness {
    _dir: TempDir,
    store: Store,
    bus: EventBus,
    client: Arc<FakeDownloadClient>,
    placer: Arc<FakePlacer>,
    processor: Arc<FakeProcessor>,
    engine: Engine,
}

fn harness(shadow: bool, processors: bool) -> Harness {
    let dir = TempDir::new().unwrap();
    let store = Store::new(
        StoreSettings {
            path: dir.path().join("bowerbird.db"),
        },
        &[bowerbird_engine::MIGRATIONS, bowerbird_library::MIGRATIONS],
    );
    let bus = EventBus::default();
    let client = Arc::new(FakeDownloadClient::default());
    let placer = Arc::new(FakePlacer::default());
    let processor = Arc::new(FakeProcessor::default());
    let plugins = Plugins {
        metadata_source: metadata_source(),
        indexers: indexers(vec![
            release("Dune.2021.CAM-X"),
            release("Dune.2021.1080p.WEB-DL-GROUP"),
        ]),
        profiles: profiles(),
        download_client: Some(client.clone()),
        processors: if processors {
            vec![Named {
                name: "fake".into(),
                plugin: processor.clone(),
            }]
        } else {
            Vec::new()
        },
        matcher: Arc::new(FakeMatcher),
        container_reader: Arc::new(FakeContainerReader),
        placer: placer.clone(),
    };
    let (_, libraries) = watch::channel(Arc::new(BTreeMap::from([(
        LibraryId::new("films"),
        Library {
            path: PathBuf::from("/films"),
            kinds: vec![Kind::Film],
            naming: Default::default(),
            storage: Storage::default(),
            max_gone_percent: 10,
        },
    )])));
    let settings = EngineSettings {
        shadow,
        workspace_dir: dir.path().join("workspaces"),
        // Every due Want and Part in one `schedule`.
        start_spacing_seconds: 1,
        ..EngineSettings::default()
    };
    let engine = Engine::new(
        settings,
        DownloadSettings::default(),
        WantSettings::default(),
        IndexerSettings::default(),
        store.clone(),
        bus.clone(),
        plugins,
        libraries,
    );
    Harness {
        _dir: dir,
        store,
        bus,
        client,
        placer,
        processor,
        engine,
    }
}

impl Harness {
    /// A Want, then matched the way a metadata source leaves it: one missing Part.
    async fn matched_want(&self) -> WantId {
        let bus = self.bus.clone();
        let want = self
            .store
            .call(move |connection| {
                let input = NewWant {
                    kind: Kind::Film,
                    name: "Dune".into(),
                    year: Some(2021),
                    ids: ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                    library_id: LibraryId::new("films"),
                };
                want::add(connection, &bus, input)
            })
            .await
            .unwrap();
        assert!(!want.matched, "a new Want");
        let id = want.id;
        let want_id = id.clone();
        self.store
            .call(move |connection| {
                connection.execute(
                    "UPDATE want SET matched_at = '2026-12-11T00:00:00Z' WHERE id = ?1",
                    [&want_id],
                )?;
                connection.execute(
                    "INSERT INTO part (id, title_id, state) VALUES (?1, ?2, 'missing')",
                    (PartId::generate(), &want.title.id),
                )?;
                Ok(())
            })
            .await
            .unwrap();
        id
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
    vec![
        DownloadFile {
            path: PathBuf::from("/downloads/Dune/sample.mkv"),
            bytes: 10,
        },
        DownloadFile {
            path: PathBuf::from("/downloads/Dune/dune.mkv"),
            bytes: 1000,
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

    h.client.complete(&ClientDownloadId::new("fake-1"), movie());
    h.engine.tick().await.unwrap();
    assert_eq!(h.part_state(want_id.clone()).await, PartState::Available);
    assert_eq!(h.want(want_id).await, None, "fulfilled, so gone");
    let placed = h.placer.destinations();
    assert_eq!(placed.len(), 1);
    assert_eq!(
        placed[0].as_path(),
        PathBuf::from("/films/Dune (2021)/Dune (2021) [WEBDL-1080p].mkv")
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
        ("Dune (2021)/Dune (2021) [WEBDL-1080p].mkv".to_owned(), 0)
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
        rejected.reason.starts_with("source: "),
        "{}",
        rejected.reason
    );
    let stages: Vec<Stage> = steps.iter().map(|s| s.stage).collect();
    for stage in [
        Stage::Search,
        Stage::Decide,
        Stage::Fetch,
        Stage::Place,
        Stage::Announce,
    ] {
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
    let restarted = Engine::new(
        EngineSettings {
            shadow: true,
            workspace_dir: h._dir.path().join("workspaces"),
            ..EngineSettings::default()
        },
        DownloadSettings::default(),
        WantSettings::default(),
        IndexerSettings::default(),
        h.store.clone(),
        h.bus.clone(),
        Plugins {
            metadata_source: metadata_source(),
            indexers: no_indexers(),
            profiles: profiles(),
            download_client: Some(h.client.clone()),
            processors: vec![Named {
                name: "fake".into(),
                plugin: h.processor.clone(),
            }],
            matcher: Arc::new(FakeMatcher),
            container_reader: Arc::new(FakeContainerReader),
            placer: h.placer.clone(),
        },
        watch::channel(Arc::new(BTreeMap::from([(
            LibraryId::new("films"),
            Library {
                path: PathBuf::from("/films"),
                kinds: vec![Kind::Film],
                naming: Default::default(),
                storage: Storage::default(),
                max_gone_percent: 10,
            },
        )])))
        .1,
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
    let engine = Engine::new(
        EngineSettings {
            shadow: false,
            workspace_dir: h._dir.path().join("workspaces"),
            ..EngineSettings::default()
        },
        DownloadSettings::default(),
        WantSettings::default(),
        IndexerSettings::default(),
        h.store.clone(),
        h.bus.clone(),
        Plugins {
            metadata_source: metadata_source(),
            indexers: indexers(vec![release("Dune.2021.1080p.WEB-DL")]),
            profiles: profiles(),
            download_client: Some(h.client.clone()),
            processors: vec![Named {
                name: "unpack".into(),
                plugin: failing,
            }],
            matcher: Arc::new(FakeMatcher),
            container_reader: Arc::new(FakeContainerReader),
            placer: h.placer.clone(),
        },
        watch::channel(Arc::new(BTreeMap::new())).1,
    );
    let jobs = engine.search(want_id.clone()).await.unwrap();
    engine.tick().await.unwrap();
    h.client.complete(&ClientDownloadId::new("fake-1"), movie());
    engine.tick().await.unwrap();

    assert_eq!(h.part_state(want_id.clone()).await, PartState::NeedsHelp);
    assert_eq!(h.want(want_id).await.unwrap().progress.needs_help, 1);
    let (job, steps) = h.job(&jobs[0]).await;
    assert_eq!(job.state, JobState::Failed);
    let last = steps.last().unwrap();
    assert_eq!(last.step, "processor unpack");
    assert!(last.reason.contains("corrupt archive"), "{}", last.reason);
    let workspace = h._dir.path().join("workspaces").join(job.id.to_string());
    let left: Option<()> = std::fs::metadata(&workspace).ok().map(|_| ());
    assert!(left.is_none(), "the Workspace was left behind");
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
                    library_id: LibraryId::new("films"),
                },
            )
        })
        .await
        .unwrap();
    let pending = h.engine.search(other.id).await.unwrap_err();
    assert_eq!(pending.kind, ErrorKind::Conflict);

    // Swap the Profile to one with no rule chain.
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
                    library_id: LibraryId::new("films"),
                };
                want::add(connection, &bus, input)
            })
            .await
            .unwrap();
        ids.push(want.id);
    }
    let (dated, undated) = (ids[0].clone(), ids[1].clone());

    h.engine.schedule().await;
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
    let jobs: Vec<Job> = serde_json::from_value(jobs["jobs"].clone()).unwrap();
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(
        (jobs[0].want_id.clone(), jobs[0].state),
        (Some(dated), JobState::Shadowed)
    );
    let attempts = registry
        .call(context(), "match_attempt_list", serde_json::json!({}))
        .await
        .unwrap();
    let attempts = &attempts["match_attempts"];
    assert_eq!(attempts.as_array().map(Vec::len), Some(1), "{attempts}");
    assert_eq!(attempts[0]["want_id"], undated.as_str());
    assert_eq!(attempts[0]["candidates"].as_array().map(Vec::len), Some(2));
}

/// Issue #80: with a 720p file on disk and a Profile that upgrades until 1080p Blu-ray, a
/// 1080p web release is taken, a later 1080p Blu-ray is taken, and nothing after that is.
#[tokio::test]
async fn upgrades_climb_to_the_cutoff_and_retire_the_old_file() {
    let h = harness(false, false);
    let want_id = h.matched_want().await;
    let title_id = h.title_of(want_id.clone()).await;
    let library = h._dir.path().join("films");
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
                "INSERT INTO media_file (id, part_id, library_id, path, bytes, quality)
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
    let indexers: Arc<dyn Indexers> = Arc::new(move || {
        let releases = shared.lock().unwrap().clone();
        let indexer: Arc<dyn IndexerProtocol> = Arc::new(FakeIndexerProtocol::new(releases));
        BTreeMap::from([(IndexerId::new("fake"), indexer)])
    });
    let engine = Engine::new(
        EngineSettings {
            shadow: false,
            workspace_dir: h._dir.path().join("workspaces"),
            ..EngineSettings::default()
        },
        DownloadSettings::default(),
        WantSettings::default(),
        IndexerSettings::default(),
        h.store.clone(),
        h.bus.clone(),
        Plugins {
            indexers,
            profiles: profiles(),
            download_client: Some(h.client.clone()),
            processors: Vec::new(),
            matcher: Arc::new(FakeMatcher),
            container_reader: Arc::new(FakeContainerReader),
            placer: h.placer.clone(),
            metadata_source: metadata_source(),
        },
        watch::channel(Arc::new(BTreeMap::from([(
            LibraryId::new("films"),
            Library {
                path: library.clone(),
                kinds: vec![Kind::Film],
                naming: Default::default(),
                storage: Storage::default(),
                max_gone_percent: 10,
            },
        )])))
        .1,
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
        ("Dune.2021.1080p.WEB-DL-GROUP", "WEBDL-1080p"),
        ("Dune.2021.1080p.BluRay-GROUP", "Bluray-1080p"),
    ];
    for (round, (name, quality)) in rounds.iter().enumerate() {
        *offered.lock().unwrap() = vec![
            release("Dune.2021.720p.BluRay-GROUP"),
            release(name),
            release("Dune.2021.2160p.BluRay-GROUP"),
        ];
        let jobs = engine.search_title(title_id.clone()).await.unwrap();
        assert_eq!(jobs.len(), 1, "round {round}");
        assert_eq!(h.part_state(want_id.clone()).await, PartState::Available);
        engine.tick().await.unwrap();
        let (_, steps) = h.job(&jobs[0]).await;
        assert_eq!(h.client.added()[round].name, *name, "{steps:#?}");
        assert_eq!(h.part_state(want_id.clone()).await, PartState::Available);
        h.client.complete(
            &ClientDownloadId::new(format!("fake-{}", round + 1)),
            movie(),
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

    *offered.lock().unwrap() = vec![release("Dune.2021.1080p.BluRay.REMUX-GROUP")];
    assert!(
        engine.search_title(title_id).await.unwrap().is_empty(),
        "searched past the cutoff"
    );
}

fn severance(episodes: u32) -> Arc<dyn MetadataSource> {
    let episode = |number| PartMetadata {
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
            kind: Kind::Series,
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
        let settings = EngineSettings {
            shadow,
            workspace_dir: h._dir.path().join("workspaces"),
            start_spacing_seconds: 1,
            ..EngineSettings::default()
        };
        let all = all.clone();
        let plugins = Plugins {
            metadata_source,
            indexers: Arc::new(move || all.clone()),
            profiles: profiles(),
            download_client: Some(h.client.clone()),
            processors: Vec::new(),
            matcher: Arc::new(bowerbird_library::KindMatcher),
            container_reader: Arc::new(FakeContainerReader),
            placer: h.placer.clone(),
        };
        let library = Library {
            path: PathBuf::from("/shows"),
            kinds: vec![Kind::Series],
            naming: Default::default(),
            storage: Storage::default(),
            max_gone_percent: 10,
        };
        let libraries = watch::channel(Arc::new(BTreeMap::from([(
            LibraryId::new("shows"),
            library,
        )])));
        Engine::new(
            settings,
            DownloadSettings::default(),
            WantSettings::default(),
            IndexerSettings::default(),
            h.store.clone(),
            h.bus.clone(),
            plugins,
            libraries.1,
        )
    };
    let engine = shows(severance(1), false);
    let bus = h.bus.clone();
    let want = h
        .store
        .call(move |connection| {
            let input = NewWant {
                kind: Kind::Series,
                name: "Severance".into(),
                year: Some(2022),
                ids: ExternalIds::default(),
                scope: Scope::default(),
                profile_id: ProfileId::new("hd"),
                library_id: LibraryId::new("shows"),
            };
            want::add(connection, &bus, input)
        })
        .await
        .unwrap();

    engine.schedule().await;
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
        PathBuf::from("/shows/Severance (2022)/Season 01/Severance - S01E01 [WEBDL-1080p].mkv")
    );

    assert_eq!(h.want(want.id).await, None, "fulfilled, so gone");

    // E02 announced since: the show is followed, so it gets a Want and the worker
    // searches it.
    shows(severance(2), true).schedule().await;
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
    let engine = Engine::new(
        EngineSettings {
            shadow: false,
            workspace_dir: h._dir.path().join("workspaces"),
            start_spacing_seconds: 1,
            ..EngineSettings::default()
        },
        DownloadSettings::default(),
        WantSettings::default(),
        IndexerSettings::default(),
        h.store.clone(),
        h.bus.clone(),
        Plugins {
            metadata_source: severance(3),
            indexers: Arc::new(move || all.clone()),
            profiles: profiles(),
            download_client: Some(h.client.clone()),
            processors: Vec::new(),
            matcher: Arc::new(bowerbird_library::KindMatcher),
            container_reader: Arc::new(FakeContainerReader),
            placer: h.placer.clone(),
        },
        watch::channel(Arc::new(BTreeMap::from([(
            LibraryId::new("shows"),
            Library {
                path: PathBuf::from("/shows"),
                kinds: vec![Kind::Series],
                naming: Default::default(),
                storage: Storage::default(),
                max_gone_percent: 10,
            },
        )])))
        .1,
    );
    let bus = h.bus.clone();
    let want = h
        .store
        .call(move |connection| {
            let input = NewWant {
                kind: Kind::Series,
                name: "Severance".into(),
                year: Some(2022),
                ids: ExternalIds::default(),
                scope: Scope::default(),
                profile_id: ProfileId::new("hd"),
                library_id: LibraryId::new("shows"),
            };
            want::add(connection, &bus, input)
        })
        .await
        .unwrap();

    engine.schedule().await;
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
        PathBuf::from(format!(
            "/shows/Severance (2022)/Season 01/Severance - S01E0{n} [WEBDL-720p].mkv"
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

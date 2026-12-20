//! A film Want through the engine with fake plugins: the state transitions are the contract.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::{FakeContainerReader, FakeFeed, FakeMetadataSource, FakeProcessor};
use bowerbird_core::id::{IndexerId, PartId, ProfileId, TitleId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, ContainerReader, DownloadFile, IndexerProtocol, MetadataSource, PartMetadata,
    Processor, ReleaseDates, ShowStatus, TitleMetadata,
};
use bowerbird_core::{
    ErrorKind, Event, ExternalIds, Kind, OperationError, PartState, Release, Scope, TagOrigin,
    Want, WantState,
};
use bowerbird_engine::{
    Engine, EngineSettings, Indexers, Job, JobState, Plugins, Stage, StepOutcome, StepResult,
};
use bowerbird_rules::Profiles;
use bowerbird_store::StoreError;
use bowerbird_wants::want::{self, NewWant};
use common::{Uncached, WEEK, World};
use rusqlite::OptionalExtension;

/// `hd`: anything but a cam, never replaced. `up`: 1080p aiming at 4 GB an hour, then 720p.
/// Both choose at once, so a search takes what it finds.
fn profiles() -> Profiles {
    common::profiles(serde_json::json!({
        "hd": {
            "levels": [{ "resolution": "any" }],
            "choose_after": "0s",
        },
        "up": {
            "levels": [
                { "resolution": "1080p", "target": "4GB/h" },
                { "resolution": "720p" },
            ],
            "choose_after": "0s",
        },
    }))
}

fn indexers(releases: Vec<Release>) -> Arc<Indexers> {
    common::indexers(vec![("fake", FakeFeed::finding(releases))])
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
        orders: Vec::new(),
        language_names: Vec::new(),
    };
    Arc::new(FakeMetadataSource {
        titles: vec![film(2021, 438_631), film(1984, 841)],
    })
}

fn no_indexers() -> Arc<Indexers> {
    Arc::new(BTreeMap::new)
}

const GB: u64 = 1_000_000_000;

fn release(name: &str) -> Release {
    common::release_from("fake", name)
}

fn sized(name: &str, bytes: u64) -> Release {
    Release {
        bytes: Some(bytes),
        ..release(name)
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

fn harness(unpack: bool) -> Harness {
    // FakeContainerReader reads no container.
    harness_reading(
        unpack,
        vec![
            release("Dune.2021.CAM-X"),
            release("Dune.2021.1080p.WEB-DL-GROUP"),
        ],
        Arc::new(FakeContainerReader),
        true,
    )
}

fn harness_reading(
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

    /// `None` once canceled.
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
        let output = self.world.job_output(&self.engine, job).await;
        assert!(
            !output.to_string().contains("secret"),
            "a download link leaked: {output}"
        );
        common::job_and_steps(&output)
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
    let h = harness(false);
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
    let done = h.want(want_id).await.map(|want| want.state);
    assert_eq!(done, Some(WantState::Available), "Done, and it stays");
    let placed = h.placer.destinations();
    assert_eq!(placed.len(), 1);
    assert_eq!(
        placed[0].as_path(),
        h.path("films/Dune (2021)/Dune (2021) [WEBDL-1080p].mkv")
    );
    let media_file: (String, i64, String) = h
        .store
        .call(|c| {
            Ok(c.query_row(
                "SELECT path, json_extract(body, '$.bytes'), json_extract(body, '$.indexer_id')
                 FROM media_file",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(
        media_file,
        (
            "Dune (2021)/Dune (2021) [WEBDL-1080p].mkv".to_owned(),
            i64::try_from(6 * GB).unwrap(),
            added[0].indexer_id.as_str().to_owned(),
        ),
        "kept with the Tracker it came from"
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
        rejected.reason.starts_with("meets no Level of hd: CAM"),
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
        let h = harness(false);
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

/// #430: nothing calls a removed Indexer again to clear its failing, so the next tick
/// closes its Warning; one added back under its name starts clean.
#[tokio::test]
async fn removing_a_failing_indexer_closes_its_warning() {
    let h = harness(false);
    h.client.fail_adds(Some(OperationError::new(
        ErrorKind::Forbidden,
        "fake.test answered 403",
    )));
    let want_id = h.matched_want().await;
    h.engine.search(want_id).await.unwrap();
    h.engine.tick().await.unwrap();
    h.engine.tick().await.unwrap();
    let failing = || async {
        h.store
            .call(|c| bowerbird_wants::warning::failing_indexers(c))
            .await
            .unwrap()
    };
    assert_eq!(failing().await, [IndexerId::new("fake")]);

    let mut events = h.bus.subscribe();
    let none: Arc<Indexers> = Arc::new(BTreeMap::new);
    let removed = Plugins {
        indexers: none,
        ..h.plugins.clone()
    };
    h.engine_with(h.settings.clone(), removed)
        .tick()
        .await
        .unwrap();
    assert!(failing().await.is_empty());
    let logged = events.try_recv().unwrap();
    assert!(
        matches!(&logged.event, Event::WarningClosed { warning }
            if warning.indexer_id == Some(IndexerId::new("fake"))),
        "{:?}",
        logged.event
    );

    let back = h.engine_with(h.settings.clone(), h.plugins.clone());
    assert_eq!(back.feeds().await.unwrap()[0].failing, None);
}

#[tokio::test]
async fn a_restart_resumes_a_download() {
    let h = harness(true);
    let want_id = h.matched_want().await;
    h.engine.search(want_id.clone()).await.unwrap();
    h.engine.tick().await.unwrap();
    assert_eq!(h.part_state(want_id.clone()).await, PartState::Downloading);

    // A new engine over the same store and client, as after a restart.
    let restarted = h.engine_with(
        EngineSettings {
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
    // It gave back the Download's own file, which is not under the Unpack folder.
    assert_eq!(h.placer.destinations().len(), 1);
}

#[tokio::test]
async fn a_part_leaving_the_scope_stops_its_download() {
    let h = harness(false);
    let want_id = h.matched_want().await;
    let jobs = h.engine.search(want_id.clone()).await.unwrap();
    h.engine.tick().await.unwrap();
    assert_eq!(h.part_state(want_id.clone()).await, PartState::Downloading);

    h.store
        .call(|c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.state', 'skipped')",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    h.engine.tick().await.unwrap();
    let (job, steps) = h.job(&jobs[0]).await;
    assert_eq!((job.stage, job.state), (Stage::Fetch, JobState::Canceled));
    assert_eq!(h.client.removed(), [ClientDownloadId::new("fake-1")]);
    let reason = &steps.last().unwrap().reason;
    assert!(reason.contains("wanted"), "{reason}");
    assert_eq!(h.part_state(want_id).await, PartState::Skipped);
    assert!(h.placer.destinations().is_empty());
}

#[tokio::test]
async fn a_failed_processor_needs_help() {
    let h = harness(false);
    let want_id = h.matched_want().await;
    let failing = Arc::new(FakeProcessor::failing(OperationError::new(
        ErrorKind::Internal,
        "corrupt archive",
    )));
    let engine = h.engine_with(
        EngineSettings {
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
    let unpack_folder = h.path(format!("films/.bowerbird-unpack-{}", job.id));
    let left: Option<()> = std::fs::metadata(&unpack_folder).ok().map(|_| ());
    assert!(left.is_none(), "the Unpack folder was left behind");
}

/// `job_list`'s `needs_help` holds for every way a Job leaves a Part `needs_help`, not
/// only a Refusal, so the Job and its Want read the same word.
#[tokio::test]
async fn a_job_whose_placing_failed_reads_needs_help() {
    let h = harness(false);
    let want_id = h.matched_want().await;
    // A Media path not on disk: the Guard places nothing in it.
    let engine = h.world.engine_in(
        EngineSettings {
            place_unchecked: true,
            ..h.settings.clone()
        },
        Plugins {
            indexers: indexers(vec![release("Dune.2021.1080p.WEB-DL")]),
            ..h.plugins.clone()
        },
        common::library_config(&[("films", h.path("not-mounted"))]),
    );
    let jobs = engine.search(want_id.clone()).await.unwrap();
    engine.tick().await.unwrap();
    h.client.complete(&ClientDownloadId::new("fake-1"), movie());
    engine.tick().await.unwrap();

    assert_eq!(h.part_state(want_id).await, PartState::NeedsHelp);
    let mut registry = bowerbird_core::Registry::default();
    bowerbird_engine::register(&mut registry, &engine, &h.store).unwrap();
    let context = bowerbird_core::CallContext {
        caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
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

/// BEHAVIORS.md 7.1: a film it could not place waits for a person: no search of its own.
/// Told to try again as the film page does, `refusal_clear` keep then `want_search`, it
/// searches again and places the film.
#[tokio::test]
async fn a_film_it_could_not_place_is_searched_again_once_told_to_try_again() {
    let h = harness(false);
    let (want, part_id) = (h.world)
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    let feed = FakeFeed::finding(vec![release("Dune.2021.1080p.WEB-DL")]);
    let media_path = h.path("not-mounted");
    let engine = h.world.engine_in(
        h.settings.clone(),
        Plugins {
            indexers: common::indexers(vec![("fake", feed.clone())]),
            ..h.plugins.clone()
        },
        common::library_config(&[("films", media_path.clone())]),
    );
    engine.search(want.id.clone()).await.unwrap();
    engine.tick().await.unwrap();
    h.client.complete(&ClientDownloadId::new("fake-1"), movie());
    engine.tick().await.unwrap();
    assert_eq!(h.part_state(want.id.clone()).await, PartState::NeedsHelp);

    let searched = feed.searches();
    let later = common::now() + 60;
    engine.search_missing(later, true).await.unwrap();
    engine.pace_at(later + 60).await;
    engine.tick().await.unwrap();
    assert_eq!(feed.searches(), searched, "not searched on its own");

    std::fs::create_dir_all(&media_path).unwrap();
    let mut registry = bowerbird_core::Registry::default();
    bowerbird_engine::register(&mut registry, &engine, &h.store).unwrap();
    let call = |operation: &'static str, input: serde_json::Value| {
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
        };
        registry.call(context, operation, input)
    };
    let input = serde_json::json!({ "part_id": part_id, "keep": true });
    let cleared = call("refusal_clear", input).await.unwrap();
    assert_eq!(cleared["part"]["state"], "missing", "{cleared}");
    let input = serde_json::json!({ "want_id": want.id });
    let started = call("want_search", input).await.unwrap();
    assert_eq!(started["jobs"].as_array().unwrap().len(), 1, "{started}");
    engine.tick().await.unwrap();
    assert_eq!(feed.searches(), searched + 1, "searched again");
    h.client.complete(&ClientDownloadId::new("fake-2"), movie());
    engine.tick().await.unwrap();
    assert_eq!(h.part_state(want.id).await, PartState::Available);
}

/// #2061: `want_get`'s `needs_help` names why the Job that left the film needing help ended.
/// Tried again and placed, it names nothing: the old Job's cause is not kept.
#[tokio::test]
async fn want_get_names_why_a_film_needs_help_and_nothing_once_placed() {
    let h = harness(false);
    let (want, part_id) = (h.world)
        .matched_film("Dune", 2021, "hd", PartState::Missing, None)
        .await;
    let media_path = h.path("not-mounted");
    let engine = h.world.engine_in(
        h.settings.clone(),
        Plugins {
            indexers: indexers(vec![release("Dune.2021.1080p.WEB-DL")]),
            ..h.plugins.clone()
        },
        common::library_config(&[("films", media_path.clone())]),
    );
    engine.search(want.id.clone()).await.unwrap();
    engine.tick().await.unwrap();
    h.client.complete(&ClientDownloadId::new("fake-1"), movie());
    engine.tick().await.unwrap();
    assert_eq!(h.part_state(want.id.clone()).await, PartState::NeedsHelp);

    let registry = h.world.registry_with(&profiles(), &engine);
    let call = |operation: &'static str, input: serde_json::Value| {
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
        };
        registry.call(context, operation, input)
    };
    let get = serde_json::json!({ "want_id": want.id });
    let got = call("want_get", get.clone()).await.unwrap();
    let reason = format!("Media path films: {} does not exist", media_path.display());
    assert_eq!(
        got["needs_help"],
        serde_json::json!([{
            "part_ids": [part_id],
            "cause": { "from": "job", "reason": reason },
        }]),
        "{got:#}"
    );

    std::fs::create_dir_all(&media_path).unwrap();
    let input = serde_json::json!({ "part_id": part_id, "keep": true });
    call("refusal_clear", input).await.unwrap();
    call("want_search", get.clone()).await.unwrap();
    engine.tick().await.unwrap();
    h.client.complete(&ClientDownloadId::new("fake-2"), movie());
    engine.tick().await.unwrap();
    assert_eq!(h.part_state(want.id).await, PartState::Available);
    let got = call("want_get", get).await.unwrap();
    assert_eq!(got["needs_help"], serde_json::json!([]), "{got:#}");
}

#[tokio::test]
async fn nothing_acceptable_sends_the_part_back_to_missing() {
    let h = harness(false);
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
                "local",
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
                "UPDATE title SET body = json_set(body, '$.profile_id', 'unknown')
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
            Ok(c.query_row(
                "SELECT id FROM job WHERE json_extract(body, '$.state') = 'running'",
                [],
                |r| r.get(0),
            )
            .optional()?)
        })
        .await
        .unwrap();
    assert_eq!(running, None);
}

#[tokio::test]
async fn the_worker_matches_and_searches_on_its_own() {
    let h = harness(false);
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
                want::add(connection, &bus, input, "local")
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
        caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let jobs = registry
        .call(context(), "job_list", serde_json::json!({}))
        .await
        .unwrap();
    let jobs: Vec<Job> = serde_json::from_value(jobs["items"].clone()).unwrap();
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(
        (jobs[0].want_id.clone(), jobs[0].state),
        (Some(dated), JobState::Running)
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

/// Wants added together wait their turn at the match pacer, one `start_spacing_seconds`
/// apart, and each answer says when its turn is due; one the source found nothing for
/// waits out its backoff behind the rest (#883).
#[tokio::test]
async fn a_pending_want_says_when_its_match_is_due() {
    let world = World::new();
    let plugins = Plugins {
        profiles: profiles(),
        ..world.plugins()
    };
    let settings = EngineSettings {
        start_spacing_seconds: 60,
        ..world.settings()
    };
    let engine = world.engine(settings, plugins);
    let registry = world.registry_with(&profiles(), &engine);
    let context = || bowerbird_core::CallContext {
        caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let at = |answer: &serde_json::Value| {
        bowerbird_core::date::seconds(answer["match_at"].as_str().unwrap()).unwrap()
    };
    let before = bowerbird_core::date::now_seconds();
    let mut ids = Vec::new();
    for name in ["Dune", "Arrival", "Sicario"] {
        let input = serde_json::json!({"kind": "film", "name": name, "profile_id": "hd"});
        let added = registry.call(context(), "want_add", input).await.unwrap();
        ids.push(added["id"].clone());
        if name == "Dune" {
            assert!(at(&added) >= before, "{added}");
            assert!(at(&added) <= bowerbird_core::date::now_seconds(), "due now");
        }
    }
    let due = |listed: &serde_json::Value| -> Vec<i64> {
        let items = listed["items"].as_array().unwrap();
        (ids.iter())
            .map(|id| at(items.iter().find(|want| want["id"] == *id).unwrap()))
            .collect()
    };
    let listed = (registry.call(context(), "want_list", serde_json::json!({})))
        .await
        .unwrap();
    let [dune, arrival, sicario] = due(&listed).try_into().unwrap();
    assert_eq!((arrival - dune, sicario - dune), (60, 120), "{listed}");

    // A second on, so the try is not older than the Want, which forgets it.
    let now = bowerbird_core::date::now_seconds() + 1;
    engine.pace_at(now).await;
    let listed = (registry.call(context(), "want_list", serde_json::json!({})))
        .await
        .unwrap();
    let [dune, arrival, sicario] = due(&listed).try_into().unwrap();
    assert_eq!((arrival, sicario), (now + 60, now + 120), "{listed}");
    assert!(dune > sicario, "Dune waits out its backoff: {listed}");
    let got = registry
        .call(
            context(),
            "want_get",
            serde_json::json!({"want_id": ids[1]}),
        )
        .await
        .unwrap();
    assert_eq!(at(&got["want"]), now + 60);
}

/// Issue #80: with a 720p file on disk, a 1080p release short of the target is taken, then
/// one on target, and nothing after that is: an on-target file is never replaced. Each
/// Job's `job_list` row names what it took and the file it replaced (#775).
#[tokio::test]
async fn upgrades_climb_the_levels_to_the_target_and_retire_the_old_file() {
    let h = harness(false);
    // An episode of a running show, two hours long: its Want stays open, so it chases the
    // target as well as the Levels.
    let want = h
        .world
        .matched_show("Dune", 2021, "up", &[(1, 1)], Some(120))
        .await;
    let (want_id, title_id) = (want.id, want.title.id);
    let library = h.path("films");
    let old_path = "Dune (2021)/Season 01/Dune - S01E01 [WEBDL-720p].mkv";
    std::fs::create_dir_all(library.join("Dune (2021)/Season 01")).unwrap();
    std::fs::write(library.join(old_path), b"720p").unwrap();
    h.store
        .call(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.state', 'available')",
                [],
            )?;
            let part: PartId = c.query_row("SELECT id FROM part", [], |r| r.get(0))?;
            common::hold(
                c,
                &part,
                "films",
                old_path,
                4,
                r#"{"source":"web_dl","resolution":"720p","modifier":null}"#,
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let offered = Arc::new(std::sync::Mutex::new(Vec::<Release>::new()));
    let shared = Arc::clone(&offered);
    let indexers: Arc<Indexers> = Arc::new(move || {
        let releases = shared.lock().unwrap().clone();
        let indexer: Arc<dyn IndexerProtocol> = FakeFeed::finding(releases);
        BTreeMap::from([(IndexerId::new("fake"), indexer)])
    });
    let engine = h.world.engine_in(
        EngineSettings {
            place_unchecked: true,
            ..h.settings.clone()
        },
        Plugins {
            indexers,
            ..h.plugins.clone()
        },
        common::library_config(&[("films", library.clone())]),
    );
    let live = || {
        h.store.call(|c| {
            let mut statement = c.prepare(
                "SELECT path FROM media_file WHERE json_extract(body, '$.replaced_by') IS NULL
                 ORDER BY id",
            )?;
            let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<Result<Vec<String>, _>>()?)
        })
    };

    let rounds = [
        ("Dune.S01E01.1080p.WEB-DL-GROUP", "WEBDL-1080p", 6 * GB),
        ("Dune.S01E01.1080p.BluRay-GROUP", "Bluray-1080p", 8 * GB),
    ];
    for (round, (name, quality, bytes)) in rounds.iter().enumerate() {
        *offered.lock().unwrap() = vec![
            release("Dune.S01E01.720p.BluRay-GROUP"),
            sized(name, *bytes),
            release("Dune.S01E01.2160p.BluRay-GROUP"),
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
            [format!(
                "Dune (2021)/Season 01/Dune - S01E01 [{quality}].mkv"
            )]
        );
    }
    assert!(
        !library.join(old_path).exists(),
        "the 720p file is still in the Library"
    );

    *offered.lock().unwrap() = vec![sized("Dune.S01E01.1080p.BluRay.REMUX-GROUP", 8 * GB)];
    assert!(
        engine
            .search_title(title_id.clone())
            .await
            .unwrap()
            .is_empty(),
        "searched past a file on target"
    );

    // #775: the Title page's History, from `job_list`, newest first; it reads no step
    // result, so Retention's trim changes nothing.
    h.store
        .call(|c| Ok(c.execute("DELETE FROM step_result", [])?))
        .await
        .unwrap();
    let mut registry = bowerbird_core::Registry::default();
    bowerbird_engine::register(&mut registry, &engine, &h.store).unwrap();
    let context = bowerbird_core::CallContext {
        caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let listed = registry
        .call(
            context,
            "job_list",
            serde_json::json!({"title_id": title_id}),
        )
        .await
        .unwrap();
    let rows: Vec<_> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|job| {
            let replaced = &job["replaced"][0];
            (
                job["state"].as_str().unwrap().to_owned(),
                job["release_name"].as_str().unwrap().to_owned(),
                job["release_quality"]["resolution"].clone(),
                job["release_size"].as_str().map(str::to_owned),
                job["indexer_id"].as_str().unwrap().to_owned(),
                replaced["quality"]["resolution"].clone(),
                replaced["bytes"].as_u64(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (
                "succeeded".to_owned(),
                "Dune.S01E01.1080p.BluRay-GROUP".to_owned(),
                serde_json::json!("1080p"),
                Some("8GB".to_owned()),
                "fake".to_owned(),
                serde_json::json!("1080p"),
                Some(6 * GB),
            ),
            (
                "succeeded".to_owned(),
                "Dune.S01E01.1080p.WEB-DL-GROUP".to_owned(),
                serde_json::json!("1080p"),
                Some("6GB".to_owned()),
                "fake".to_owned(),
                serde_json::json!("720p"),
                Some(4),
            ),
        ],
        "{listed}"
    );
    // #914: a replaced file names its Media path.
    for job in listed["items"].as_array().unwrap() {
        assert_eq!(job["replaced"][0]["media_path_id"], "films", "{job}");
    }
    // #820: only the Job whose file is held reads In Library; the 2nd replaced the 1st's.
    let placed: Vec<_> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|job| job["placed"].clone())
        .collect();
    assert_eq!(
        placed,
        [serde_json::json!("held"), serde_json::json!("replaced")]
    );
}

/// #820: a gone file wanted again and placed elsewhere leaves the first Job Gone, not a
/// second In Library.
#[tokio::test]
async fn a_gone_file_placed_again_reads_gone_on_the_first_job() {
    let h = harness(false);
    let want_id = h.matched_want().await;
    let title_id = h.title_of(want_id.clone()).await;
    for round in 1..=2 {
        let jobs = h.engine.search_title(title_id.clone()).await.unwrap();
        assert_eq!(jobs.len(), 1, "round {round}");
        h.engine.tick().await.unwrap();
        h.placer.report(6 * GB);
        h.client
            .complete(&ClientDownloadId::new(format!("fake-{round}")), movie());
        h.engine.tick().await.unwrap();
        let (job, steps) = h.job(&jobs[0]).await;
        assert_eq!(job.state, JobState::Succeeded, "round {round}: {steps:#?}");
        if round == 2 {
            break;
        }
        // A scan found it missing; moved so the next placement is a new row, not a takeover.
        for placed in h.placer.destinations() {
            #[allow(clippy::disallowed_methods, reason = "the file the fake placed")]
            std::fs::remove_file(placed.as_path()).unwrap();
        }
        h.store
            .call(|c| {
                c.execute(
                    "UPDATE media_file SET path = 'moved.mkv',
                         body = json_set(body, '$.gone_at', '2026-01-01T00:00:00Z', '$.path', 'moved.mkv')
                     WHERE json_extract(body, '$.gone_at') IS NULL",
                    [],
                )?;
                Ok(c.execute(
                    "UPDATE part SET body = json_set(body, '$.state', 'missing')",
                    [],
                )?)
            })
            .await
            .unwrap();
    }

    let mut registry = bowerbird_core::Registry::default();
    bowerbird_engine::register(&mut registry, &h.engine, &h.store).unwrap();
    let context = bowerbird_core::CallContext {
        caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let listed = registry
        .call(
            context,
            "job_list",
            serde_json::json!({"title_id": title_id}),
        )
        .await
        .unwrap();
    let placed: Vec<_> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|job| job["placed"].clone())
        .collect();
    assert_eq!(
        placed,
        [serde_json::json!("held"), serde_json::json!("gone")],
        "{listed}"
    );
}

/// One season of `episodes`, all aired, under `name`.
fn show(name: &str, episodes: u32) -> Arc<dyn MetadataSource> {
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
        tvdb_id: None,
    };
    Arc::new(FakeMetadataSource {
        titles: vec![TitleMetadata {
            kind: Kind::Show,
            status: None,
            name: name.into(),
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
            orders: Vec::new(),
            language_names: Vec::new(),
        }],
    })
}

/// #1082: a show its source names "Copper Street (US)", 2022, matched and wanted, with an
/// Engine over `indexer`. Each name but the last is the same name with another year or
/// country, and better than the last, so only the title check keeps them out.
async fn copper_street(h: &Harness, indexer: &Arc<FakeFeed>) -> (Engine, Want) {
    let protocol: Arc<dyn IndexerProtocol> = indexer.clone();
    let all = BTreeMap::from([(IndexerId::new("fake"), protocol)]);
    let engine = h.world.engine_in(
        h.settings.clone(),
        Plugins {
            metadata_source: show("Copper Street (US)", 1),
            indexers: Arc::new(move || all.clone()),
            ..h.plugins.clone()
        },
        common::library_config(&[("shows", h.path("shows"))]),
    );
    let bus = h.bus.clone();
    let want = h
        .store
        .call(move |connection| {
            let input = NewWant {
                kind: Kind::Show,
                name: "Copper Street (US)".into(),
                year: Some(2022),
                ids: ExternalIds::default(),
                scope: Scope::default(),
                profile_id: ProfileId::new("hd"),
            };
            want::add(connection, &bus, input, "local")
        })
        .await
        .unwrap();
    (engine, want)
}

const COPPER_STREET: [&str; 3] = [
    "Copper.Street.2009.S01E01.1080p.WEB-DL-GRP",
    "Copper.Street.UK.S01E01.1080p.WEB-DL-GRP",
    "Copper.Street.2022.S01E01.720p.HDTV.x264-GRP",
];

#[tokio::test]
async fn a_show_named_with_its_country_is_searched_bare_and_taken() {
    let h = harness(false);
    let indexer = FakeFeed::finding(COPPER_STREET.into_iter().map(release).collect());
    let (engine, want) = copper_street(&h, &indexer).await;
    engine.pace().await;
    assert!(h.want(want.id).await.unwrap().matched);
    engine.tick().await.unwrap();
    assert_eq!(indexer.queries()[0].name, "Copper Street");
    let added: Vec<String> = h.client.added().into_iter().map(|r| r.name).collect();
    assert_eq!(added, [COPPER_STREET[2]]);
}

#[tokio::test]
async fn a_show_named_with_its_country_is_taken_from_the_feed() {
    let h = harness(false);
    let indexer = FakeFeed::new(true);
    let (engine, _) = copper_street(&h, &indexer).await;
    let start = bowerbird_core::date::now_seconds();
    engine.follow(start).await;
    engine.pace_at(start).await;
    engine.tick_at(start).await.unwrap();
    assert!(h.client.added().is_empty(), "the search found nothing");

    indexer.publish(COPPER_STREET.into_iter().map(release));
    engine.follow(start + 900).await;
    engine.tick_at(start + 900).await.unwrap();
    let added: Vec<String> = h.client.added().into_iter().map(|r| r.name).collect();
    assert_eq!(added, [COPPER_STREET[2]]);
}

/// Issues #89 and #84: the worker matches a show, searches its one episode by season and
/// number, takes the Release that holds it, and places it in its season folder. #1059: the
/// Want stays while the show runs, and the episode a refresh finds later joins it.
#[tokio::test(start_paused = true)]
async fn a_show_episode_goes_from_want_to_its_season_folder() {
    let h = harness(false);
    let indexer = FakeFeed::finding(vec![
        release("Severance.S01E02.1080p.WEB-DL-GROUP"),
        release("Severance.S01E01.1080p.WEB-DL-GROUP"),
        // Holds no more than the single for a one-episode season, so it loses the tie.
        release("Severance.S01.1080p.WEB-DL-GROUP"),
        release("Severance.S01E01.CAM-X"),
    ]);
    let protocol: Arc<dyn IndexerProtocol> = indexer.clone();
    let all = BTreeMap::from([(IndexerId::new("fake"), protocol)]);
    let shows = |metadata_source| {
        let all = all.clone();
        h.world.engine_in(
            EngineSettings {
                ..h.settings.clone()
            },
            Plugins {
                metadata_source,
                indexers: Arc::new(move || all.clone()),
                ..h.plugins.clone()
            },
            common::library_config(&[("shows", h.path("films"))]),
        )
    };
    let engine = shows(show("Severance", 1));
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
            want::add(connection, &bus, input, "local")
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

    let held = h.want(want.id.clone()).await.unwrap();
    assert_eq!(held.state, WantState::MayReturn);

    // E02 announced since: the Want's `future` takes it, and the worker searches it.
    let later = shows(show("Severance", 2));
    let at = bowerbird_core::date::now_seconds() + WEEK;
    later.refresh_titles_since(at, false).await.unwrap();
    later.pace_at(at).await;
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
    let wants: Vec<WantId> = h
        .store
        .call(|c| {
            let mut statement = c.prepare("SELECT id FROM want")?;
            let ids = statement.query_map([], |row| row.get(0))?;
            Ok(ids.collect::<Result<_, _>>()?)
        })
        .await
        .unwrap();
    assert_eq!(wants, [want.id], "the same Want, and no other");
}

/// A show's name, year and tmdb id; its tvdb id is the next number.
type Show = (&'static str, u16, u64);
const HARBOUR_LIGHTS: Show = ("Harbour Lights", 2023, 900_001);
const NIGHT_FERRY: Show = ("Night Ferry", 2024, 900_011);
const AIRED: Option<&str> = Some("2025-03-01");

/// The source's `show` with these episodes, `None` for one with no air date.
fn show_source(
    (name, year, tmdb): Show,
    status: ShowStatus,
    episodes: &[(u32, u32, Option<&str>)],
) -> Arc<dyn MetadataSource> {
    let episode = |&(season, number, air): &(u32, u32, Option<&str>)| PartMetadata {
        absolute: None,
        running_minutes: None,
        season: Some(season),
        number: Some(number),
        name: None,
        release_dates: ReleaseDates {
            air: air.map(str::to_owned),
            ..ReleaseDates::default()
        },
        tvdb_id: None,
    };
    Arc::new(FakeMetadataSource {
        titles: vec![TitleMetadata {
            kind: Kind::Show,
            status: Some(status),
            name: name.into(),
            year: Some(year),
            ids: ExternalIds {
                tmdb_id: Some(tmdb),
                tvdb_id: Some(tmdb + 1),
                ..ExternalIds::default()
            },
            parts: episodes.iter().map(episode).collect(),
            poster: None,
            aliases: Vec::new(),
            original_name: None,
            overview: None,
            facts: Default::default(),
            orders: Vec::new(),
            language_names: Vec::new(),
        }],
    })
}

/// Issue #1011: a chosen season is the whole season. With new episodes off, its Want stays
/// while it is the last season listed, so an episode of it announced later joins and is
/// fetched; one of the next season is not.
#[tokio::test(start_paused = true)]
async fn a_chosen_season_fetches_its_episode_announced_later() {
    let h = harness(false);
    let indexer = FakeFeed::finding(vec![
        release("Harbour.Lights.S03E01.1080p.WEB-DL-GROUP"),
        release("Harbour.Lights.S03E02.1080p.WEB-DL-GROUP"),
        release("Harbour.Lights.S04E01.1080p.WEB-DL-GROUP"),
    ]);
    let protocol: Arc<dyn IndexerProtocol> = indexer.clone();
    let all = BTreeMap::from([(IndexerId::new("fake"), protocol)]);
    let shows = |metadata_source| {
        let all = all.clone();
        h.world.engine_in(
            h.settings.clone(),
            Plugins {
                metadata_source,
                indexers: Arc::new(move || all.clone()),
                ..h.plugins.clone()
            },
            common::library_config(&[("shows", h.path("films"))]),
        )
    };
    let engine = shows(show_source(
        HARBOUR_LIGHTS,
        ShowStatus::Continuing,
        &[(2, 1, AIRED), (3, 1, AIRED)],
    ));
    let bus = h.bus.clone();
    let want = h
        .store
        .call(move |connection| {
            let input = NewWant {
                kind: Kind::Show,
                name: "Harbour Lights".into(),
                year: Some(2023),
                ids: ExternalIds::default(),
                scope: Scope {
                    selection: bowerbird_core::Selection::Chosen {
                        seasons: [3].into(),
                        parts: Default::default(),
                        seasonless: false,
                    },
                    future: false,
                    specials: false,
                },
                profile_id: ProfileId::new("hd"),
            };
            want::add(connection, &bus, input, "local")
        })
        .await
        .unwrap();

    engine.pace().await;
    engine.tick().await.unwrap();
    assert_eq!(
        h.client.added()[0].name,
        "Harbour.Lights.S03E01.1080p.WEB-DL-GROUP"
    );
    h.client.complete(
        &ClientDownloadId::new("fake-1"),
        vec![DownloadFile {
            path: PathBuf::from("/downloads/Harbour.Lights.S03E01/Harbour.Lights.S03E01.mkv"),
            bytes: 1000,
        }],
    );
    engine.tick().await.unwrap();
    let held = h.want(want.id.clone()).await.unwrap();
    assert_eq!(held.state, WantState::MayReturn, "season 3 may still grow");

    let later = shows(show_source(
        HARBOUR_LIGHTS,
        ShowStatus::Continuing,
        &[(2, 1, AIRED), (3, 1, AIRED), (3, 2, AIRED), (4, 1, AIRED)],
    ));
    let at = bowerbird_core::date::now_seconds() + WEEK;
    later.refresh_titles_since(at, false).await.unwrap();
    later.pace_at(at).await;
    later.tick().await.unwrap();
    let title_id = want.title.id.clone();
    let parts = h
        .store
        .call(move |c| want::parts(c, &title_id))
        .await
        .unwrap();
    let states: Vec<(Option<u32>, Option<u32>, PartState)> = parts
        .iter()
        .map(|p| (p.season, p.number, p.state))
        .collect();
    assert_eq!(
        states,
        [
            (Some(2), Some(1), PartState::Skipped),
            (Some(3), Some(1), PartState::Available),
            (Some(3), Some(2), PartState::Downloading),
            (Some(4), Some(1), PartState::Skipped),
        ]
    );
    let added: Vec<String> = h.client.added().into_iter().map(|r| r.name).collect();
    assert_eq!(
        added,
        [
            "Harbour.Lights.S03E01.1080p.WEB-DL-GROUP",
            "Harbour.Lights.S03E02.1080p.WEB-DL-GROUP"
        ]
    );
    assert_eq!(h.want(want.id.clone()).await.unwrap().id, want.id);
}

/// A show Want through Night Ferry's engines, each over the metadata the source gives then.
struct ShowLife {
    h: Harness,
    all: BTreeMap<IndexerId, Arc<dyn IndexerProtocol>>,
    want: Want,
}

impl ShowLife {
    async fn new(found: &[&str], metadata: Arc<dyn MetadataSource>) -> Self {
        Self::taking(found, metadata, true).await
    }

    /// [`ShowLife::new`] with the Want's `future` as given.
    async fn taking(found: &[&str], metadata: Arc<dyn MetadataSource>, future: bool) -> Self {
        let h = harness(false);
        let indexer = FakeFeed::finding(found.iter().map(|name| release(name)).collect());
        let protocol: Arc<dyn IndexerProtocol> = indexer;
        let all = BTreeMap::from([(IndexerId::new("fake"), protocol)]);
        let bus = h.bus.clone();
        let want = h
            .store
            .call(move |connection| {
                let input = NewWant {
                    kind: Kind::Show,
                    name: "Night Ferry".into(),
                    year: Some(2024),
                    ids: ExternalIds::default(),
                    scope: Scope {
                        future,
                        ..Scope::default()
                    },
                    profile_id: ProfileId::new("up"),
                };
                want::add(connection, &bus, input, "local")
            })
            .await
            .unwrap();
        let life = Self { h, all, want };
        life.engine(metadata).pace().await;
        life
    }

    fn engine(&self, metadata_source: Arc<dyn MetadataSource>) -> Engine {
        let all = self.all.clone();
        self.h.world.engine_in(
            self.h.settings.clone(),
            Plugins {
                metadata_source,
                indexers: Arc::new(move || all.clone()),
                ..self.h.plugins.clone()
            },
            common::library_config(&[("shows", self.h.path("films"))]),
        )
    }

    /// Ticks `engine` and completes every Download the client was handed, until none is left.
    async fn place_all(&self, engine: &Engine) {
        engine.tick().await.unwrap();
        for (n, added) in self.h.client.added().iter().enumerate() {
            let id = ClientDownloadId::new(format!("fake-{}", n + 1));
            let file = format!("/downloads/{0}/{0}.mkv", added.name);
            self.h.client.complete(
                &id,
                vec![DownloadFile {
                    path: PathBuf::from(file),
                    bytes: 1000,
                }],
            );
        }
        engine.tick().await.unwrap();
    }

    async fn state(&self) -> WantState {
        self.h.want(self.want.id.clone()).await.unwrap().state
    }

    async fn events(&self, name: &'static str) -> i64 {
        self.h
            .store
            .call(move |c| {
                Ok(c.query_row(
                    "SELECT count(*) FROM event WHERE name = ?1",
                    [name],
                    |row| row.get(0),
                )?)
            })
            .await
            .unwrap()
    }

    async fn parts(&self) -> Vec<(u32, u32, PartState)> {
        let title_id = self.want.title.id.clone();
        let parts = self.h.store.call(move |c| want::parts(c, &title_id));
        let parts = parts.await.unwrap();
        parts
            .iter()
            .map(|p| (p.season.unwrap(), p.number.unwrap(), p.state))
            .collect()
    }

    /// What a manual search of the show would search now, by season and number.
    async fn plan(&self, engine: &Engine) -> Vec<(u32, u32)> {
        let title_id = self.want.title.id.clone();
        let (plan, _) = engine.search_plan(title_id.clone()).await.unwrap();
        let parts = self.h.store.call(move |c| want::parts(c, &title_id));
        let parts = parts.await.unwrap();
        parts
            .iter()
            .filter(|p| plan.contains(&p.id))
            .map(|p| (p.season.unwrap(), p.number.unwrap()))
            .collect()
    }

    /// Calls `title_refresh` for the show, looking it up in `metadata`.
    async fn refresh_asked(&self, metadata: Arc<dyn MetadataSource>) {
        let world = &self.h.world;
        let mut registry = bowerbird_core::Registry::default();
        bowerbird_metadata::register(
            &mut registry,
            &metadata,
            &world.store,
            &world.bus,
            &world.library_config,
            &bowerbird_cache::Caches::new(world.dir.path().join("cache")),
            &bowerbird_wants::testing::served(),
            world.mode,
            &bowerbird_wants::testing::no_refresh_queue(),
        )
        .unwrap();
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let input = serde_json::json!({ "title_id": self.want.title.id });
        registry
            .call(context, "title_refresh", input)
            .await
            .unwrap();
    }

    /// A `title_refresh` run a week after the last lookup.
    async fn refresh(&self, metadata: Arc<dyn MetadataSource>) -> Engine {
        let engine = self.engine(metadata);
        let at = bowerbird_core::date::now_seconds() + WEEK;
        engine.refresh_titles_since(at, false).await.unwrap();
        engine.pace_at(at).await;
        engine
    }
}

/// #1060: a show's Want is Done only once the source says it ended, and stays the same
/// Want; the show coming back reopens it.
#[tokio::test(start_paused = true)]
async fn a_show_is_done_once_it_ends_and_reopens_when_it_returns() {
    let two = [(1, 1, AIRED), (2, 1, AIRED)];
    let life = ShowLife::new(
        &[
            "Night.Ferry.S01E01.720p.WEB-DL-GROUP",
            "Night.Ferry.S02E01.720p.WEB-DL-GROUP",
            "Night.Ferry.S03E01.720p.WEB-DL-GROUP",
        ],
        show_source(NIGHT_FERRY, ShowStatus::Continuing, &two),
    )
    .await;
    let engine = life.engine(show_source(NIGHT_FERRY, ShowStatus::Continuing, &two));
    life.place_all(&engine).await;
    assert_eq!(
        life.parts().await,
        [(1, 1, PartState::Available), (2, 1, PartState::Available)]
    );
    assert_eq!(life.state().await, WantState::MayReturn, "running");
    assert_eq!(life.events("want_fulfilled").await, 0);

    life.refresh(show_source(NIGHT_FERRY, ShowStatus::Ended, &two))
        .await;
    assert_eq!(life.state().await, WantState::Available, "ended");
    assert_eq!(life.events("want_fulfilled").await, 1);
    // Out and ended, it is looked up only by age (#2245): these are asked for.
    life.refresh_asked(show_source(NIGHT_FERRY, ShowStatus::Ended, &two))
        .await;
    assert_eq!(life.events("want_fulfilled").await, 1, "logged once");

    let three = [two[0], two[1], (3, 1, AIRED)];
    life.refresh_asked(show_source(NIGHT_FERRY, ShowStatus::Continuing, &three))
        .await;
    let engine = life.engine(show_source(NIGHT_FERRY, ShowStatus::Continuing, &three));
    engine.pace().await;
    assert_ne!(life.state().await, WantState::Available, "reopened");
    life.place_all(&engine).await;
    assert_eq!(life.parts().await[2], (3, 1, PartState::Available));
    assert_eq!(life.state().await, WantState::MayReturn);
    assert_eq!(
        life.h.want(life.want.id.clone()).await.unwrap().id,
        life.want.id,
        "the same Want throughout"
    );
}

/// #1061: canceling while S03E01 downloads stops its Job; the held episodes stay and the
/// same Want reads Canceled. One episode a season, so each is its own search.
#[tokio::test(start_paused = true)]
async fn a_cancel_stops_the_download_and_keeps_the_held_files() {
    let three = [(1, 1, AIRED), (2, 1, AIRED), (3, 1, AIRED)];
    let life = ShowLife::new(
        &[
            "Night.Ferry.S01E01.720p.WEB-DL-GROUP",
            "Night.Ferry.S02E01.720p.WEB-DL-GROUP",
            "Night.Ferry.S03E01.720p.WEB-DL-GROUP",
        ],
        show_source(NIGHT_FERRY, ShowStatus::Continuing, &three),
    )
    .await;
    let engine = life.engine(show_source(NIGHT_FERRY, ShowStatus::Continuing, &three));
    engine.tick().await.unwrap();
    let mut s03 = None;
    for (n, added) in life.h.client.added().iter().enumerate() {
        let id = ClientDownloadId::new(format!("fake-{}", n + 1));
        if added.name.contains("S03E01") {
            s03 = Some(id);
            continue;
        }
        let file = format!("/downloads/{0}/{0}.mkv", added.name);
        life.h.client.complete(
            &id,
            vec![DownloadFile {
                path: PathBuf::from(file),
                bytes: 1000,
            }],
        );
    }
    engine.tick().await.unwrap();
    assert_eq!(
        life.parts().await,
        [
            (1, 1, PartState::Available),
            (2, 1, PartState::Available),
            (3, 1, PartState::Downloading)
        ]
    );

    let (bus, want_id) = (life.h.bus.clone(), life.want.id.clone());
    life.h
        .store
        .call(move |c| want::cancel(c, &bus, &want_id, "local"))
        .await
        .unwrap();
    engine.tick().await.unwrap();
    assert_eq!(life.h.client.removed(), [s03.unwrap()], "its Job stopped");
    assert_eq!(
        life.parts().await,
        [
            (1, 1, PartState::Available),
            (2, 1, PartState::Available),
            (3, 1, PartState::Skipped)
        ],
        "the held files stay"
    );
    assert_eq!(life.state().await, WantState::Canceled);
    assert_eq!(life.events("want_canceled").await, 1);
}

/// #1062: a followed show an older store left held with no Want gets its one Want at the
/// first start, and the episode a refresh finds later joins it and is fetched.
#[tokio::test(start_paused = true)]
async fn the_first_start_gives_a_followed_show_its_want_and_new_episodes_join_it() {
    let one = [(1, 1, AIRED)];
    let life = ShowLife::new(
        &[
            "Night.Ferry.S01E01.720p.WEB-DL-GROUP",
            "Night.Ferry.S02E01.720p.WEB-DL-GROUP",
        ],
        show_source(NIGHT_FERRY, ShowStatus::Continuing, &one),
    )
    .await;
    let engine = life.engine(show_source(NIGHT_FERRY, ShowStatus::Continuing, &one));
    life.place_all(&engine).await;
    // As an older store left it: the Want deleted once fulfilled, `follow` on the Title.
    let title_id = life.want.title.id.clone();
    let want = life
        .h
        .store
        .call(move |c| {
            c.execute("DELETE FROM want WHERE title_id = ?1", [&title_id])?;
            c.execute(
                "UPDATE title SET body = json_set(body, '$.follow', json('true')) WHERE id = ?1",
                [&title_id],
            )?;
            let transaction = c.transaction()?;
            let started = bowerbird_wants::first_start(&transaction)?;
            transaction.commit()?;
            assert_eq!(started.made, 1);
            Ok(want::of_title(c, &title_id)?.unwrap())
        })
        .await
        .unwrap();
    assert_eq!(want.state, WantState::MayReturn);
    assert!(want.scope.future);

    let two = [(1, 1, AIRED), (2, 1, AIRED)];
    let engine = life
        .refresh(show_source(NIGHT_FERRY, ShowStatus::Continuing, &two))
        .await;
    life.place_all(&engine).await;
    assert_eq!(
        life.parts().await,
        [(1, 1, PartState::Available), (2, 1, PartState::Available)]
    );
    let again = life.h.want(want.id.clone()).await.unwrap();
    assert_eq!((again.id, again.state), (want.id, WantState::MayReturn));
}

/// #1045: an ended show whose source drops an episode with no file, and lists one with no
/// date, is Done once every other episode is held; the dropped one is not searched again.
#[tokio::test(start_paused = true)]
async fn an_ended_show_is_done_without_a_dropped_or_undated_episode() {
    let listed = [(2, 4, AIRED), (2, 5, AIRED)];
    let life = ShowLife::new(
        &["Night.Ferry.S02E04.720p.WEB-DL-GROUP"],
        show_source(NIGHT_FERRY, ShowStatus::Continuing, &listed),
    )
    .await;
    let engine = life.engine(show_source(NIGHT_FERRY, ShowStatus::Continuing, &listed));
    life.place_all(&engine).await;
    assert_eq!(
        life.parts().await,
        [(2, 4, PartState::Available), (2, 5, PartState::Missing)],
        "nothing found for S02E05"
    );

    let ended = [(2, 4, AIRED), (2, 6, None)];
    let engine = life
        .refresh(show_source(NIGHT_FERRY, ShowStatus::Ended, &ended))
        .await;
    assert_eq!(life.state().await, WantState::Available);
    assert_eq!(life.events("want_fulfilled").await, 1);
    let searched = life.h.store.call(|c| want::missing(c)).await.unwrap();
    assert!(searched.is_empty(), "S02E05 is not searched");
    engine.tick().await.unwrap();
    assert_eq!(life.state().await, WantState::Available);
    assert_eq!(
        life.plan(&engine).await,
        [(2, 4)],
        "an ask searches a done Want only for a higher Level (#1365), never the dropped S02E05"
    );
}

/// 1.6 with 6.10: an undated episode before an aired one of an ended show aired, so the
/// Want is not done without it.
#[tokio::test(start_paused = true)]
async fn an_ended_show_is_not_done_without_an_undated_episode_before_an_aired_one() {
    let listed = [(2, 4, AIRED), (2, 5, None), (2, 6, AIRED)];
    let life = ShowLife::new(
        &[
            "Night.Ferry.S02E04.720p.WEB-DL-GROUP",
            "Night.Ferry.S02E06.720p.WEB-DL-GROUP",
        ],
        show_source(NIGHT_FERRY, ShowStatus::Ended, &listed),
    )
    .await;
    let engine = life.engine(show_source(NIGHT_FERRY, ShowStatus::Ended, &listed));
    life.place_all(&engine).await;
    life.place_all(&engine).await;
    assert_eq!(
        life.parts().await,
        [
            (2, 4, PartState::Available),
            (2, 5, PartState::Missing),
            (2, 6, PartState::Available)
        ],
        "nothing found for S02E05"
    );
    assert_ne!(life.state().await, WantState::Available, "not Done");
}

/// #1172: one answer with no episodes for a show that had them is a failed refresh: nothing
/// is dropped, the show is not `available`, and its missing episode is still searched.
#[tokio::test(start_paused = true)]
async fn an_empty_refresh_drops_no_episode() {
    let listed = [(2, 4, AIRED), (2, 5, AIRED)];
    let life = ShowLife::new(
        &["Night.Ferry.S02E04.720p.WEB-DL-GROUP"],
        show_source(NIGHT_FERRY, ShowStatus::Continuing, &listed),
    )
    .await;
    let engine = life.engine(show_source(NIGHT_FERRY, ShowStatus::Continuing, &listed));
    life.place_all(&engine).await;
    assert_eq!(life.parts().await[1], (2, 5, PartState::Missing));

    life.refresh(show_source(NIGHT_FERRY, ShowStatus::Ended, &[]))
        .await;
    assert_ne!(life.state().await, WantState::Available, "not Done");
    assert_eq!(
        life.parts().await[1],
        (2, 5, PartState::Searching),
        "the backlog search searches S02E05 again"
    );

    life.refresh(show_source(NIGHT_FERRY, ShowStatus::Ended, &listed))
        .await;
    assert_ne!(life.state().await, WantState::Available, "not Done");
    assert_eq!(life.events("want_fulfilled").await, 0);
}

impl ShowLife {
    /// The source's requests so far after each `title_refresh` run, one run on each of
    /// `days` counted from now, all on one Engine.
    async fn lookups(&self, metadata: Arc<dyn MetadataSource>, days: &[i64]) -> Vec<u64> {
        let counted = Arc::new(Uncached::new(metadata));
        let engine = self.engine(counted.clone());
        let start = bowerbird_core::date::now_seconds();
        let mut seen = Vec::new();
        for day in days {
            let at = start + day * 86_400;
            engine.refresh_titles_since(at, false).await.unwrap();
            engine.pace_at(at).await;
            seen.push(counted.requests_sent());
        }
        seen
    }
}

/// #2245. A
/// continuing show between seasons, its Want open, is looked up once a week.
#[tokio::test(start_paused = true)]
async fn a_continuing_show_between_seasons_is_looked_up_weekly() {
    let listed = [(1, 1, AIRED), (2, 1, AIRED)];
    let life = ShowLife::new(
        &[],
        show_source(NIGHT_FERRY, ShowStatus::Continuing, &listed),
    )
    .await;
    assert_eq!(life.state().await, WantState::Searching);
    let lookups = life
        .lookups(
            show_source(NIGHT_FERRY, ShowStatus::Continuing, &listed),
            &[0, 1, 6, 7, 8, 14],
        )
        .await;
    assert_eq!(lookups, [0, 0, 0, 1, 1, 2], "a week from the match (#2260)");
}

/// #2245: a show in mid-season is looked up daily while an episode airs within 7 days, so
/// each new one is listed the day it comes out; weekly once none does.
#[tokio::test(start_paused = true)]
async fn a_show_with_an_episode_airing_within_a_week_is_looked_up_daily() {
    let today = bowerbird_core::date::now_seconds().div_euclid(86_400);
    let in_three_days = bowerbird_core::date::date(today + 3);
    let listed = [(1, 1, AIRED), (1, 2, Some(in_three_days.as_str()))];
    let life = ShowLife::new(
        &[],
        show_source(NIGHT_FERRY, ShowStatus::Continuing, &listed),
    )
    .await;
    let lookups = life
        .lookups(
            show_source(NIGHT_FERRY, ShowStatus::Continuing, &listed),
            &[1, 2, 3, 4, 9, 10],
        )
        .await;
    assert_eq!(
        lookups,
        [1, 2, 3, 3, 3, 4],
        "daily up to the day it airs, then a week from the last"
    );
}

/// #2245. An ended show whose
/// episodes are all out is not looked up by the run, its Want open or done taking new
/// episodes; only by age, at five months (6.15).
#[tokio::test(start_paused = true)]
async fn an_ended_show_is_looked_up_only_by_age() {
    let listed = [(1, 1, AIRED), (2, 1, AIRED)];
    let open = ShowLife::new(&[], show_source(NIGHT_FERRY, ShowStatus::Ended, &listed)).await;
    assert_eq!(open.state().await, WantState::Searching);
    let lookups = open
        .lookups(
            show_source(NIGHT_FERRY, ShowStatus::Ended, &listed),
            &[0, 1, 7, 149, 151],
        )
        .await;
    assert_eq!(lookups, [0, 0, 0, 0, 1], "an open Want");

    let done = ShowLife::new(
        &[
            "Night.Ferry.S01E01.720p.WEB-DL-GROUP",
            "Night.Ferry.S02E01.720p.WEB-DL-GROUP",
        ],
        show_source(NIGHT_FERRY, ShowStatus::Continuing, &listed),
    )
    .await;
    let engine = done.engine(show_source(NIGHT_FERRY, ShowStatus::Continuing, &listed));
    done.place_all(&engine).await;
    done.refresh(show_source(NIGHT_FERRY, ShowStatus::Ended, &listed))
        .await;
    assert_eq!(done.state().await, WantState::Available);
    let lookups = done
        .lookups(
            show_source(NIGHT_FERRY, ShowStatus::Ended, &listed),
            &[0, 1, 7],
        )
        .await;
    assert_eq!(lookups, [0, 0, 0], "a done Want taking new episodes");
}

/// #1057: only "shows whose Want is not done or cancelled, plus done ones with `future`
/// on" are looked up. A done Want that takes no new episodes waits for nothing.
#[tokio::test(start_paused = true)]
async fn a_done_show_taking_no_new_episodes_is_not_looked_up() {
    let listed = [(1, 1, AIRED), (2, 1, AIRED)];
    let life = ShowLife::taking(
        &[
            "Night.Ferry.S01E01.720p.WEB-DL-GROUP",
            "Night.Ferry.S02E01.720p.WEB-DL-GROUP",
        ],
        show_source(NIGHT_FERRY, ShowStatus::Continuing, &listed),
        false,
    )
    .await;
    let engine = life.engine(show_source(NIGHT_FERRY, ShowStatus::Continuing, &listed));
    life.place_all(&engine).await;
    assert_eq!(life.state().await, WantState::Available);
    let lookups = life
        .lookups(
            show_source(NIGHT_FERRY, ShowStatus::Continuing, &listed),
            &[0, 1, 7],
        )
        .await;
    assert_eq!(lookups, [0, 0, 0]);
}

/// #1057: a canceled Want's show is not looked up, so its new episodes never surface.
#[tokio::test(start_paused = true)]
async fn a_canceled_show_is_not_looked_up() {
    let listed = [(1, 1, AIRED), (2, 1, AIRED)];
    let life = ShowLife::new(
        &[],
        show_source(NIGHT_FERRY, ShowStatus::Continuing, &listed),
    )
    .await;
    let (bus, want_id) = (life.h.bus.clone(), life.want.id.clone());
    life.h
        .store
        .call(move |c| want::cancel(c, &bus, &want_id, "local"))
        .await
        .unwrap();
    assert_eq!(life.state().await, WantState::Canceled);
    let lookups = life
        .lookups(
            show_source(NIGHT_FERRY, ShowStatus::Continuing, &listed),
            &[0, 1, 7],
        )
        .await;
    assert_eq!(lookups, [0, 0, 0]);
}

/// Issue #1012: the source renames a show whose Want takes new episodes. A refresh takes the
/// new name, a Feed upload under either name matches, and the new episodes go in the folder
/// its files are already in.
#[tokio::test]
async fn a_renamed_show_matches_either_name_and_keeps_its_folder() {
    let h = harness(false);
    let indexer = FakeFeed::new(true);
    indexer.find(vec![release("Night.Ferry.S01E01.1080p.WEB-DL-GROUP")]);
    let protocol: Arc<dyn IndexerProtocol> = indexer.clone();
    let all = BTreeMap::from([(IndexerId::new("fake"), protocol)]);
    let shows = |metadata_source| {
        let all = all.clone();
        h.world.engine_in(
            h.settings.clone(),
            Plugins {
                metadata_source,
                indexers: Arc::new(move || all.clone()),
                ..h.plugins.clone()
            },
            common::library_config(&[("shows", h.path("films"))]),
        )
    };
    let start = common::now();
    let engine = shows(show("Night Ferry", 1));
    engine.follow(start).await;
    let bus = h.bus.clone();
    let want = h
        .store
        .call(move |connection| {
            let input = NewWant {
                kind: Kind::Show,
                name: "Night Ferry".into(),
                year: Some(2022),
                ids: ExternalIds::default(),
                scope: Scope::default(),
                profile_id: ProfileId::new("hd"),
            };
            want::add(connection, &bus, input, "local")
        })
        .await
        .unwrap();
    engine.pace().await;
    engine.tick().await.unwrap();
    let file = |path: &str| DownloadFile {
        path: PathBuf::from(path),
        bytes: 1000,
    };
    h.client.complete(
        &ClientDownloadId::new("fake-1"),
        vec![file("/downloads/Night.Ferry.S01E01.mkv")],
    );
    engine.tick().await.unwrap();
    let folder = h.path("films/Night Ferry (2022)/Season 01");
    assert_eq!(
        h.placer.destinations()[0].as_path(),
        folder.join("Night Ferry - S01E01 [WEBDL-1080p].mkv")
    );

    // The search for the new episodes finds nothing: the Feed brings them.
    indexer.find(Vec::new());
    let later = shows(show("The Night Ferry", 3));
    let refreshed_at = common::now() + WEEK;
    later
        .refresh_titles_since(refreshed_at, false)
        .await
        .unwrap();
    later.pace_at(refreshed_at).await;
    later.tick().await.unwrap();
    let title_id = want.title.id;
    let title = h
        .store
        .call(move |c| want::title(c, &title_id))
        .await
        .unwrap();
    assert_eq!(title.name, "The Night Ferry");

    for (at, name) in [
        (15, "Night.Ferry.S01E02.1080p.WEB-DL-GROUP"),
        (30, "The.Night.Ferry.S01E03.1080p.WEB-DL-GROUP"),
    ] {
        indexer.publish([release(name)]);
        later.follow(start + at * 60).await;
        later.tick().await.unwrap();
        assert_eq!(h.client.added().last().unwrap().name, name);
    }
    h.client.complete(
        &ClientDownloadId::new("fake-2"),
        vec![file("/downloads/Night.Ferry.S01E02.mkv")],
    );
    h.client.complete(
        &ClientDownloadId::new("fake-3"),
        vec![file("/downloads/The.Night.Ferry.S01E03.mkv")],
    );
    later.tick().await.unwrap();
    let placed: Vec<PathBuf> = h
        .placer
        .destinations()
        .iter()
        .map(|d| d.as_path().to_owned())
        .collect();
    assert_eq!(
        placed[1..],
        [
            folder.join("The Night Ferry - S01E02 [WEBDL-1080p].mkv"),
            folder.join("The Night Ferry - S01E03 [WEBDL-1080p].mkv"),
        ]
    );
}

/// Issue #1017: one Feed pass brings an upload of each of two missing episodes. Each gets
/// its own Job and both are placed, also when each episode's best upload is one the client
/// will not take.
#[tokio::test]
async fn one_feed_pass_with_two_episodes_starts_a_job_for_each() {
    for bad_first in [false, true] {
        let h = harness(false);
        let indexer = FakeFeed::new(true);
        let protocol: Arc<dyn IndexerProtocol> = indexer.clone();
        let all = BTreeMap::from([(IndexerId::new("fake"), protocol)]);
        let engine = h.world.engine_in(
            h.settings.clone(),
            Plugins {
                metadata_source: show("Lantern Bay", 2),
                indexers: Arc::new(move || all.clone()),
                ..h.plugins.clone()
            },
            common::library_config(&[("shows", h.path("films"))]),
        );
        tokio::time::pause();
        let start = common::now();
        engine.follow(start).await;
        let bus = h.bus.clone();
        h.store
            .call(move |connection| {
                let input = NewWant {
                    kind: Kind::Show,
                    name: "Lantern Bay".into(),
                    year: Some(2022),
                    ids: ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                };
                want::add(connection, &bus, input, "local")
            })
            .await
            .unwrap();
        engine.pace().await;
        engine.tick().await.unwrap();
        assert_eq!(h.client.added(), [], "the search finds nothing");

        // With no target, the larger wins: the 1080p is each episode's best.
        let mut uploads = vec![
            sized("Lantern.Bay.S01E01.1080p.WEB-DL-GROUP", 2 * GB),
            sized("Lantern.Bay.S01E02.1080p.WEB-DL-GROUP", 2 * GB),
        ];
        if bad_first {
            for upload in &uploads {
                h.client.fail_adds_of(
                    &upload.name,
                    OperationError::new(ErrorKind::InvalidInput, "not a torrent"),
                );
            }
            uploads.push(sized("Lantern.Bay.S01E01.720p.WEB-DL-GROUP", GB));
            uploads.push(sized("Lantern.Bay.S01E02.720p.WEB-DL-GROUP", GB));
        }
        // A refused add sends its Job back to search, which finds the uploads too.
        indexer.find(uploads.clone());
        indexer.publish(uploads);
        engine.follow(start + 15 * 60).await;
        engine.tick().await.unwrap();
        let added: Vec<String> = h.client.added().into_iter().map(|r| r.name).collect();
        let taken: Vec<&str> = if bad_first {
            vec![
                "Lantern.Bay.S01E01.720p.WEB-DL-GROUP",
                "Lantern.Bay.S01E02.720p.WEB-DL-GROUP",
            ]
        } else {
            vec![
                "Lantern.Bay.S01E01.1080p.WEB-DL-GROUP",
                "Lantern.Bay.S01E02.1080p.WEB-DL-GROUP",
            ]
        };
        for name in &taken {
            assert!(added.iter().any(|a| a == name), "{bad_first}: {added:?}");
        }
        assert_eq!(added.len(), if bad_first { 4 } else { 2 }, "{added:?}");

        for (episode, name) in taken.iter().enumerate() {
            let index = added.iter().position(|a| a == name).unwrap();
            h.client.complete(
                &ClientDownloadId::new(format!("fake-{}", index + 1)),
                vec![DownloadFile {
                    path: PathBuf::from(format!("/downloads/Lantern.Bay.S01E0{}.mkv", episode + 1)),
                    bytes: if bad_first { GB } else { 2 * GB },
                }],
            );
        }
        engine.tick().await.unwrap();
        let mut placed: Vec<PathBuf> = h
            .placer
            .destinations()
            .iter()
            .map(|d| d.as_path().to_owned())
            .collect();
        placed.sort();
        let folder = h.path("films/Lantern Bay (2022)/Season 01");
        let resolution = if bad_first { "720p" } else { "1080p" };
        assert_eq!(
            placed,
            [
                folder.join(format!("Lantern Bay - S01E01 [WEBDL-{resolution}].mkv")),
                folder.join(format!("Lantern Bay - S01E02 [WEBDL-{resolution}].mkv")),
            ],
            "{bad_first}"
        );
        tokio::time::resume();
    }
}

/// Issue #118: a whole season missing is one Job that asks for the season, takes the pack
/// over the singles, and places one file per episode.
#[tokio::test]
async fn a_season_pack_goes_from_want_to_three_placed_files() {
    let h = harness(false);
    let indexer = FakeFeed::finding(vec![
        release("Severance.S01E01.1080p.WEB-DL-GROUP"),
        release("Severance.S01.720p.WEB-DL-GROUP"),
        release("Severance.S01E02.1080p.WEB-DL-GROUP"),
    ]);
    let protocol: Arc<dyn IndexerProtocol> = indexer.clone();
    let all = BTreeMap::from([(IndexerId::new("fake"), protocol)]);
    let engine = h.world.engine_in(
        EngineSettings {
            start_spacing_seconds: 1,
            place_unchecked: true,
            ..h.settings.clone()
        },
        Plugins {
            metadata_source: show("Severance", 3),
            indexers: Arc::new(move || all.clone()),
            ..h.plugins.clone()
        },
        common::library_config(&[("shows", h.path("films"))]),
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
            want::add(connection, &bus, input, "local")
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
    let held = h.want(want.id).await.unwrap();
    assert_eq!(held.state, WantState::MayReturn, "the show may get more");
}

/// #929: `want_add` with the Tag `daily` gives the show that Tag as a person's, and its
/// first search asks by air date, never for the season.
#[tokio::test]
async fn a_show_added_tagged_daily_is_searched_by_air_date() {
    let h = harness(false);
    let indexer = FakeFeed::finding(Vec::new());
    let protocol: Arc<dyn IndexerProtocol> = indexer.clone();
    let all = BTreeMap::from([(IndexerId::new("fake"), protocol)]);
    let engine = h.world.engine_in(
        EngineSettings {
            start_spacing_seconds: 1,
            ..h.settings.clone()
        },
        Plugins {
            metadata_source: show("Severance", 2),
            indexers: Arc::new(move || all.clone()),
            ..h.plugins.clone()
        },
        common::library_config(&[("shows", h.path("films"))]),
    );
    let registry = h.world.registry_with(&h.plugins.profiles, &engine);
    let context = bowerbird_core::CallContext {
        caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let input = serde_json::json!({
        "kind": "show", "name": "Severance", "year": 2022, "profile_id": "hd", "tags": ["daily"],
    });
    let added = registry.call(context, "want_add", input).await.unwrap();
    let title_id: TitleId = serde_json::from_value(added["title"]["id"].clone()).unwrap();
    let tags = h
        .store
        .call(move |c| bowerbird_wants::tag::list(c, &title_id))
        .await
        .unwrap();
    assert!(
        tags.iter()
            .any(|t| t.tag.as_str() == "daily" && t.origin == TagOrigin::Added),
        "{tags:?}"
    );

    engine.pace().await;
    engine.tick().await.unwrap();
    let queries = indexer.queries();
    assert!(!queries.is_empty());
    for query in &queries {
        assert_eq!(query.air_date.as_deref(), Some("2022-02-18"), "{query:?}");
        assert_eq!(query.season, None, "{query:?}");
    }
}

/// #466: each episode of a show tagged `daily` is searched by its air date and takes the
/// Release dated that day, though the stand-in Tracker answers both dates to each search.
#[tokio::test(start_paused = true)]
async fn a_daily_show_takes_the_release_dated_its_air_date() {
    const DATED: [&str; 2] = [
        "Night.Desk.Tonight.2024.03.02.1080p.WEB-DL-GROUP",
        "Night.Desk.Tonight.2024.03.01.1080p.WEB-DL-GROUP",
    ];
    let h = harness(false);
    let indexer = FakeFeed::finding(DATED.into_iter().map(release).collect());
    let protocol: Arc<dyn IndexerProtocol> = indexer.clone();
    let all = BTreeMap::from([(IndexerId::new("fake"), protocol)]);
    let engine = h.world.engine_in(
        h.settings.clone(),
        Plugins {
            metadata_source: show_source(
                ("Night Desk Tonight", 2019, 900_021),
                ShowStatus::Continuing,
                &[(1, 1, Some("2024-03-01")), (1, 2, Some("2024-03-02"))],
            ),
            indexers: Arc::new(move || all.clone()),
            ..h.plugins.clone()
        },
        common::library_config(&[("shows", h.path("films"))]),
    );
    let registry = h.world.registry_with(&h.plugins.profiles, &engine);
    let context = bowerbird_core::CallContext {
        caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let input = serde_json::json!({
        "kind": "show", "name": "Night Desk Tonight", "year": 2019, "profile_id": "hd",
        "tags": ["daily"],
    });
    registry.call(context, "want_add", input).await.unwrap();

    engine.pace().await;
    engine.tick().await.unwrap();
    let mut dates: Vec<Option<String>> =
        indexer.queries().into_iter().map(|q| q.air_date).collect();
    dates.sort();
    assert_eq!(
        dates,
        [Some("2024-03-01".into()), Some("2024-03-02".into())]
    );
    let mut added: Vec<String> = h.client.added().into_iter().map(|r| r.name).collect();
    added.sort();
    assert_eq!(added, [DATED[1], DATED[0]]);
}

/// One Download of real files under the Harness's directory, read by `HeaderReader`: the
/// first Job's steps, the cause of its Refusal if any, and the media files' `unchecked`.
async fn read_and_place(
    files: &[(&str, Vec<u8>)],
    place_unchecked: bool,
) -> (Vec<StepResult>, Option<String>, Vec<Option<String>>) {
    let h = harness_reading(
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
            let mut statement =
                c.prepare("SELECT json_extract(body, '$.unchecked') FROM media_file")?;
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
            include_bytes!("fixtures/recorded/sample-1m00s-1280x720.mkv").to_vec(),
            "1m 0s",
        ),
        (
            "dune.avi",
            include_bytes!("fixtures/recorded/sample-1m04s-576x432.avi").to_vec(),
            "1m 4s",
        ),
    ];
    for (name, bytes, runs) in samples {
        let (steps, cause, placed) = read_and_place(&[(name, bytes)], false).await;
        assert_eq!(
            verify_step(&steps),
            (
                StepOutcome::Rejected,
                format!("{name}: sample · runs {runs} · shortest 20m 0s").as_str()
            ),
            "{steps:#?}"
        );
        assert_eq!(cause.as_deref(), Some("sample"), "{name}");
        assert!(placed.is_empty(), "{name} was placed");
        // #2923: its table marks the running time. Mutation: `Sample` deciding another row.
        let refuse = steps.iter().find(|step| step.step == "refuse").unwrap();
        let detail = serde_json::to_value(&refuse.detail).unwrap();
        assert_eq!(detail["compared"]["decided"], "running", "{detail}");
    }
    let film = include_bytes!("fixtures/ffmpeg/film-1h52m-1920x800.avi").to_vec();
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

/// A container Bowerbird does not read (WMV, MPEG-PS): `place_unchecked` alone decides.
#[tokio::test]
async fn an_unread_container_is_placed_only_when_the_setting_allows() {
    for (path, name) in [("Dune/dune.wmv", "dune.wmv"), ("Dune/dune.mpg", "dune.mpg")] {
        let file = || vec![(path, vec![0x47; 188])];
        let (steps, cause, placed) = read_and_place(&file(), false).await;
        assert_eq!(
            verify_step(&steps),
            (
                StepOutcome::Rejected,
                format!("{name}: a container Bowerbird does not read").as_str()
            ),
            "{steps:#?}"
        );
        assert_eq!(cause.as_deref(), Some("unchecked"), "{name}");
        assert!(placed.is_empty(), "{name}: refused by default");

        let (steps, cause, placed) = read_and_place(&file(), true).await;
        assert_eq!(
            verify_step(&steps),
            (
                StepOutcome::Ok,
                format!("{name}: a container Bowerbird does not read: only its size was checked")
                    .as_str()
            ),
            "{steps:#?}"
        );
        assert_eq!(cause, None, "{name}");
        assert_eq!(placed, [Some("container".to_owned())], "{name}");
    }
}

/// #269: an upgrade deletes only the Part's own file. A second film beside it stays on disk
/// and a `videos_beside` Warning names it.
#[tokio::test]
async fn an_upgrade_beside_a_second_film_leaves_it_and_warns() {
    let h = harness(false);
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
                "UPDATE title SET body = json_set(body, '$.profile_id', 'up')
                 WHERE id = (SELECT title_id FROM want WHERE id = ?1)",
                [&id],
            )?;
            c.execute(
                "UPDATE part SET body = json_set(body, '$.state', 'available')",
                [],
            )?;
            let quality = r#"{"source":"web_dl","resolution":"720p","modifier":null}"#;
            let part: PartId = c.query_row("SELECT id FROM part", [], |r| r.get(0))?;
            common::hold(c, &part, "films", one, 4, quality)?;
            Ok(())
        })
        .await
        .unwrap();
    let engine = h.world.engine_in(
        EngineSettings {
            place_unchecked: true,
            ..h.settings.clone()
        },
        Plugins {
            indexers: indexers(vec![sized("Dune.2021.1080p.WEB-DL-GROUP", 6 * GB)]),
            ..h.plugins.clone()
        },
        common::library_config(&[("films", library.clone())]),
    );

    let jobs = engine.search_title(title_id.clone()).await.unwrap();
    engine.tick().await.unwrap();
    h.client.complete(&ClientDownloadId::new("fake-1"), movie());
    engine.tick().await.unwrap();
    let (job, steps) = h.job(&jobs[0]).await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");

    assert!(
        !library.join(one).exists(),
        "the one file of an unjoined Part is retired"
    );
    assert!(library.join(two).exists(), "a film deleted");
    let (live, warnings) = h
        .store
        .call(|c| {
            let mut statement = c.prepare(
                "SELECT path FROM media_file WHERE json_extract(body, '$.replaced_by') IS NULL
                 ORDER BY path",
            )?;
            let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
            let live = rows.collect::<Result<Vec<String>, _>>()?;
            Ok((live, bowerbird_wants::warning::list(c)?))
        })
        .await
        .unwrap();
    assert_eq!(
        live,
        ["Dune (2021)/Dune (2021) [WEBDL-1080p].mkv"],
        "the old file is no longer the Part's"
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

/// Three Trackers that find nothing, the last `down` of them down.
fn three_trackers_down(down: usize) -> Arc<Indexers> {
    let all: Vec<_> = (["tracker-a", "tracker-b", "tracker-c"]
        .into_iter()
        .enumerate())
    .map(|(n, id)| {
        let feed = FakeFeed::finding(Vec::new());
        *feed.down.lock().unwrap() = n >= 3 - down;
        (id, feed as Arc<dyn IndexerProtocol>)
    })
    .collect();
    common::indexers(all)
}

/// #476: a search that asked no Indexer says so, not that nothing was on offer. #1643: a
/// Tracker that failed is not counted as asked.
#[tokio::test]
async fn a_miss_says_how_many_indexers_were_asked() {
    for (indexers, asked, words) in [
        (no_indexers(), 0, "No Tracker"),
        (indexers(Vec::new()), 1, "Nothing found"),
        (three_trackers_down(1), 2, "Nothing found"),
        (
            three_trackers_down(3),
            0,
            "Not searched: tracker-a, tracker-b, tracker-c",
        ),
    ] {
        let h = harness_reading(false, Vec::new(), Arc::new(FakeContainerReader), true);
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
        bowerbird_wants::register(
            &mut registry,
            &h.store,
            &h.bus,
            &h.plugins.profiles,
            h.library_config.config(),
            &bowerbird_wants::want::Served {
                unplaceable_of: bowerbird_library::media_path_storage::unplaceable_of(
                    h.library_config.clone(),
                    bowerbird_core::Mode::Active,
                ),
                has_indexer: Arc::new(|_| true),
                judged_of: bowerbird_engine::judged_of(
                    h.plugins.profiles.clone(),
                    bowerbird_settings::Live::fixed(bowerbird_engine::EngineSettings::default()),
                ),
            },
            &(Arc::new(|_: &bowerbird_core::Title| bowerbird_rules::TrackerOrder::default())
                as bowerbird_wants::want::TrackerOrderOf),
            &bowerbird_wants::testing::default_languages(),
            &bowerbird_wants::testing::no_ask_again(),
            &bowerbird_wants::testing::no_match_at(),
            &bowerbird_wants::testing::no_search_at(),
            &bowerbird_library::media_file::adopt_kept_of(h.library_config.clone()),
            &bowerbird_wants::testing::no_picks(),
            &bowerbird_wants::testing::no_remove_refused(),
        )
        .unwrap();
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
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
        assert_eq!(missed["lead"], words, "{answer}");
        let (_, steps) = h.job(&jobs[0]).await;
        let choose = steps.iter().rfind(|step| step.step == "choose").unwrap();
        assert_eq!(choose.reason, words);
        let detail = serde_json::to_value(&choose.detail).unwrap();
        assert_eq!(detail["missed"]["asked"], asked, "{detail}");
    }
}

/// BEHAVIORS.md 7.3: a search that takes nothing leaves the film missing, and `want_get`
/// says how many Releases there were, why they were turned down, and what the best lacked.
#[tokio::test]
async fn a_miss_says_how_many_releases_why_and_what_the_best_lacked() {
    let world = World::new();
    let found = ["Dune.2021.720p.WEB-DL-B", "Dune.2021.1080p.WEB-DL-B"];
    let feed = FakeFeed::finding(found.iter().map(|name| release(name)).collect());
    let profiles = common::profiles(serde_json::json!({ "uhd": {
        "levels": [{ "resolution": "2160p" }],
        "choose_after": "0s",
    }}));
    let plugins = Plugins {
        indexers: common::indexers(vec![("fake", feed)]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, part_id) = world
        .matched_film("Dune", 2021, "uhd", PartState::Missing, None)
        .await;
    engine.search(want.id.clone()).await.unwrap();
    engine.tick().await.unwrap();

    let part = world.store.call(move |c| want::part(c, &part_id));
    assert_eq!(
        part.await.unwrap().state,
        PartState::Missing,
        "still looked for"
    );
    let context = bowerbird_core::CallContext {
        caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let input = serde_json::json!({ "want_id": want.id });
    let answer = (world.registry(&profiles).call(context, "want_get", input))
        .await
        .unwrap();
    assert_eq!(answer["want"]["state"], "missing", "{answer}");
    let missed = &answer["want"]["missed"][0];
    assert_eq!(missed["releases"], 2, "{answer}");
    assert_eq!(
        missed["causes"],
        serde_json::json!([{ "ruled_out": "no_level", "rule": null, "releases": 2 }])
    );
    assert_eq!(missed["best"]["release_name"], found[1], "{missed}");
    assert_eq!(missed["best"]["lacked"], "no Level for 1080p", "{missed}");
    assert_eq!(missed["lead"], "2 outside the Profile", "{missed}");
}

/// #861: with no Indexer, `want_search` starts no Job and says why, and `want_add`,
/// `want_list` and `want_get` say it before any search; with one, none of them does once
/// the Want is matched. Before, `want_add` says `not_matched` (#2904).
#[tokio::test]
async fn with_no_tracker_operations_say_why_nothing_is_searched() {
    for (indexers, why) in [
        (no_indexers(), serde_json::json!("no_tracker")),
        (indexers(Vec::new()), serde_json::Value::Null),
    ] {
        let h = harness(false);
        let engine = h.engine_with(
            h.settings.clone(),
            Plugins {
                indexers: indexers.clone(),
                ..h.plugins.clone()
            },
        );
        let mut registry = bowerbird_core::Registry::default();
        bowerbird_engine::register(&mut registry, &engine, &h.store).unwrap();
        bowerbird_wants::register(
            &mut registry,
            &h.store,
            &h.bus,
            &h.plugins.profiles,
            h.library_config.config(),
            &engine.served(),
            &bowerbird_engine::tracker_order_of(indexers.clone()),
            &bowerbird_wants::testing::default_languages(),
            &engine.ask_again_of(),
            &engine.match_at_of(),
            &engine.search_at_of(),
            &bowerbird_library::media_file::adopt_kept_of(h.library_config.clone()),
            &engine.pick_of(),
            &bowerbird_wants::testing::no_remove_refused(),
        )
        .unwrap();
        let call = |name: &'static str, input: serde_json::Value| {
            let context = bowerbird_core::CallContext {
                caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
            };
            let registry = &registry;
            async move { registry.call(context, name, input).await.unwrap() }
        };
        let added = call(
            "want_add",
            serde_json::json!({"kind": "film", "name": "Arrival", "profile_id": "hd"}),
        )
        .await;
        let before_match = if why.is_null() {
            serde_json::json!("not_matched")
        } else {
            why.clone()
        };
        assert_eq!(added["not_searched"], before_match, "{added}");

        let want_id = h.matched_want().await;
        let got = call("want_get", serde_json::json!({ "want_id": want_id })).await;
        assert_eq!(got["want"]["not_searched"], why, "{got}");
        let listed = call("want_list", serde_json::json!({})).await;
        assert!(
            listed["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|want| want["matched"] == true)
                .all(|want| want["not_searched"] == why),
            "{listed}"
        );

        let searched = call("want_search", serde_json::json!({ "want_id": want_id })).await;
        assert_eq!(searched["not_searched"], why, "{searched}");
        let jobs = call("job_list", serde_json::json!({})).await;
        assert_eq!(
            jobs["total"],
            u32::from(why.is_null()),
            "a Job only with an Indexer: {jobs}"
        );
    }
}

/// #549: `job_list` says why a failed Job ended.
#[tokio::test]
async fn job_list_says_why_a_job_failed() {
    let h = harness(false);
    let engine = h.engine_with(
        h.settings.clone(),
        Plugins {
            indexers: no_indexers(),
            ..h.plugins.clone()
        },
    );
    let want_id = h.matched_want().await;
    engine.search(want_id.clone()).await.unwrap();
    engine.tick().await.unwrap();

    let mut registry = bowerbird_core::Registry::default();
    bowerbird_engine::register(&mut registry, &engine, &h.store).unwrap();
    let list = || async {
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let listed = registry
            .call(context, "job_list", serde_json::json!({}))
            .await
            .unwrap();
        listed["items"][0].clone()
    };
    let job = list().await;
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(job["last_step"]["reason"], "No Tracker", "{job}");
    assert_eq!(job["last_step"]["detail"]["name"], "missed", "{job}");
}

/// `download_list` names the Title holding each Download and when a placed one began
/// seeding; a client whose list fails reads `down`, with its error.
#[tokio::test]
async fn download_list_names_each_download_s_title_and_seeding() {
    let h = harness(false);
    let mut registry = bowerbird_core::Registry::default();
    bowerbird_engine::register(&mut registry, &h.engine, &h.store).unwrap();
    let list = || async {
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
        };
        registry
            .call(context, "download_list", serde_json::json!({}))
            .await
            .unwrap()
    };
    let listed = list().await;
    assert_eq!(listed["client"], "ready", "{listed}");
    assert_eq!(listed["items"], serde_json::json!([]));

    let want_id = h.matched_want().await;
    h.engine.search(want_id).await.unwrap();
    h.engine.tick().await.unwrap();
    let listed = list().await;
    let download = &listed["items"][0];
    assert_eq!(download["client_download_id"], "fake-1", "{listed}");
    assert_eq!(download["name"], "Dune.2021.1080p.WEB-DL-GROUP");
    assert_eq!(download["state"], "queued");
    assert_eq!(download["title"]["name"], "Dune");
    assert!(download["job_id"].is_string(), "{listed}");
    assert_eq!(download["seeding_since"], serde_json::Value::Null);

    h.placer.report(6 * GB);
    h.client.complete(&ClientDownloadId::new("fake-1"), movie());
    let before = common::now();
    h.engine.tick().await.unwrap();
    let listed = list().await;
    let download = &listed["items"][0];
    assert_eq!(download["state"], "completed", "{listed}");
    assert_eq!(download["title"]["name"], "Dune");
    let since = download["seeding_since"].as_str().unwrap();
    let since = bowerbird_core::date::seconds(since).unwrap();
    assert!((before - 1..=common::now()).contains(&since), "{listed}");

    h.client.fail_lists(Some(OperationError::new(
        ErrorKind::Unavailable,
        "connection refused",
    )));
    let listed = list().await;
    assert_eq!(listed["client"], "down", "{listed}");
    assert_eq!(listed["error"], "connection refused");
    assert_eq!(listed["items"], serde_json::json!([]));
}

/// #2443: a Download is named by its Release, as its Tracker listed it, while it runs and
/// while it seeds; `name` stays the client's own.
#[tokio::test]
async fn download_list_names_a_download_by_its_release_as_job_list_does() {
    let h = harness(false);
    let mut registry = bowerbird_core::Registry::default();
    bowerbird_engine::register(&mut registry, &h.engine, &h.store).unwrap();
    let call = |name: &'static str| {
        let registry = &registry;
        async move {
            let context = bowerbird_core::CallContext {
                caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
            };
            registry
                .call(context, name, serde_json::json!({}))
                .await
                .unwrap()
        }
    };
    let want_id = h.matched_want().await;
    h.engine.search(want_id).await.unwrap();
    h.engine.tick().await.unwrap();
    let id = ClientDownloadId::new("fake-1");
    let torrent = "Dune.2021.1080p.WEB-DL.DDP5.1.H.264-GROUP";
    h.client.set_name(&id, torrent);

    let listed = call("download_list").await;
    let jobs = call("job_list").await;
    let download = &listed["items"][0];
    assert_eq!(download["name"], torrent, "{listed}");
    assert_eq!(download["release_name"], "Dune.2021.1080p.WEB-DL-GROUP");
    assert_eq!(
        download["release_name"], jobs["items"][0]["release_name"],
        "{jobs}"
    );

    h.placer.report(6 * GB);
    h.client.complete(&id, movie());
    h.engine.tick().await.unwrap();
    let listed = call("download_list").await;
    let download = &listed["items"][0];
    assert!(download["seeding_since"].is_string(), "{listed}");
    assert_eq!(download["release_name"], "Dune.2021.1080p.WEB-DL-GROUP");
}

/// #864: `download_list` pages, by name.
#[tokio::test]
async fn download_list_pages_by_name() {
    use bowerbird_core::plugin::{DownloadClient, FetchedLink, TorrentFile};
    let h = harness(false);
    for name in ["C", "A", "B"] {
        let link = FetchedLink::Torrent(TorrentFile(Vec::new()));
        h.client.add(&release(name), link).await.unwrap();
    }
    let mut registry = bowerbird_core::Registry::default();
    bowerbird_engine::register(&mut registry, &h.engine, &h.store).unwrap();
    let list = |input: serde_json::Value| {
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let registry = &registry;
        async move {
            registry
                .call(context, "download_list", input)
                .await
                .unwrap()
        }
    };
    let names = |listed: &serde_json::Value| -> Vec<String> {
        listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|download| download["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let first = list(serde_json::json!({"limit": 2})).await;
    assert_eq!(names(&first), ["A", "B"], "{first}");
    assert_eq!(
        (&first["total"], &first["next_offset"]),
        (&3.into(), &2.into())
    );
    let last = list(serde_json::json!({"limit": 2, "offset": 2})).await;
    assert_eq!(names(&last), ["C"], "{last}");
    assert_eq!(last["next_offset"], serde_json::Value::Null);
}

#[tokio::test]
async fn download_list_is_off_without_a_download_client() {
    let h = harness(false);
    let engine = h.engine_with(
        h.settings.clone(),
        Plugins {
            download_client: Arc::new(|| None),
            ..h.plugins.clone()
        },
    );
    let mut registry = bowerbird_core::Registry::default();
    bowerbird_engine::register(&mut registry, &engine, &h.store).unwrap();
    let context = bowerbird_core::CallContext {
        caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let listed = registry
        .call(context, "download_list", serde_json::json!({}))
        .await
        .unwrap();
    assert_eq!(listed["client"], "off", "{listed}");
    assert_eq!(listed["items"], serde_json::json!([]));
}

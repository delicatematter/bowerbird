//! A Want through the engine with fake plugins: the state transitions are the contract.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::collections::BTreeMap;
use std::ops::{Deref, DerefMut};
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource, FakeProcessor};
use bowerbird_core::id::{IndexerId, PartId, ProfileId, TitleId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFile, IndexerProtocol, MetadataSource, PartMetadata, ReleaseDates,
    ShowStatus, TitleMetadata,
};
use bowerbird_core::{
    ErrorKind, Event, ExternalIds, Kind, OperationError, PartState, Release, Scope, TagOrigin,
    Want, WantState, WarningKind,
};
use bowerbird_engine::{EngineSettings, Indexers, Job, JobState, Stage, StepOutcome, StepResult};
use bowerbird_wants::want::{self, NewWant};
use common::{DAY, GB, Rig, Uncached, WEEK, World, levels};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};

/// `hd`: anything but a cam, never replaced. `up`: 1080p aiming at 4 GB an hour, then 720p.
/// Both choose at once, so a search takes what it finds.
fn profiles() -> Value {
    json!({
        "hd": levels(&["any"]),
        "up": { "levels": [
            { "resolution": "1080p", "target": "4GB/h" },
            { "resolution": "720p" },
        ]},
    })
}

fn indexers(releases: Vec<Release>) -> Arc<Indexers> {
    of_feed(&FakeFeed::finding(releases))
}

fn of_feed(feed: &Arc<FakeFeed>) -> Arc<Indexers> {
    common::indexers(vec![("fake", feed.clone())])
}

fn no_indexers() -> Arc<Indexers> {
    Arc::new(BTreeMap::new)
}

fn release(name: &str) -> Release {
    common::release_from("fake", name)
}

fn sized(name: &str, bytes: u64) -> Release {
    Release {
        bytes: Some(bytes),
        ..release(name)
    }
}

/// Two films named Dune, so a Want without a year is ambiguous.
fn two_dunes() -> Arc<dyn MetadataSource> {
    let film = |year: u16, tmdb_id: u64| TitleMetadata {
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
        ..TitleMetadata::new(Kind::Film, "Dune", Some(year))
    };
    Arc::new(FakeMetadataSource {
        titles: vec![film(2021, 438_631), film(1984, 841)],
    })
}

/// A show's name, year and tmdb id; its tvdb id is the next number.
type Show = (&'static str, u16, u64);
const SEVERANCE: Show = ("Severance", 2022, 95_396);
const NIGHT_FERRY: Show = ("Night Ferry", 2024, 900_011);
const AIRED: Option<&str> = Some("2022-02-18");

/// The source's `show` with these episodes, `None` for one with no air date.
fn source(
    (name, year, tmdb): Show,
    status: Option<ShowStatus>,
    episodes: &[(u32, u32, Option<&str>)],
) -> Arc<dyn MetadataSource> {
    let episode = |&(season, number, air): &(u32, u32, Option<&str>)| PartMetadata {
        season: Some(season),
        number: Some(number),
        release_dates: ReleaseDates {
            air: air.map(str::to_owned),
            ..ReleaseDates::default()
        },
        ..PartMetadata::default()
    };
    Arc::new(FakeMetadataSource {
        titles: vec![TitleMetadata {
            status,
            ids: ExternalIds {
                tmdb_id: Some(tmdb),
                tvdb_id: Some(tmdb + 1),
                ..ExternalIds::default()
            },
            parts: episodes.iter().map(episode).collect(),
            ..TitleMetadata::new(Kind::Show, name, Some(year))
        }],
    })
}

/// `show` with one season of `episodes`, all aired, its status not given.
fn season(show: Show, episodes: u32) -> Arc<dyn MetadataSource> {
    let episodes: Vec<_> = (1..=episodes).map(|number| (1, number, AIRED)).collect();
    source(show, None, &episodes)
}

struct Harness(Rig);

impl Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.0
    }
}

impl DerefMut for Harness {
    fn deref_mut(&mut self) -> &mut Rig {
        &mut self.0
    }
}

const FILM: &str = "Dune.2021.1080p.WEB-DL-GROUP";

impl Harness {
    /// Finds a cam of Dune and [`FILM`].
    fn film() -> Self {
        Self::over(indexers(vec![release("Dune.2021.CAM-X"), release(FILM)]))
    }

    fn over(indexers: Arc<Indexers>) -> Self {
        Self(Rig::with(World::new(), profiles(), |plugins| {
            plugins.metadata_source = two_dunes();
            plugins.indexers = indexers;
        }))
    }

    /// The Media path `shows` at `<dir>/films`.
    fn shows(feed: &Arc<FakeFeed>, metadata: Arc<dyn MetadataSource>) -> Self {
        let world = World::with_media_paths(|dir| vec![("shows", dir.join("films"))]);
        Self(Rig::with(world, profiles(), |plugins| {
            plugins.metadata_source = metadata;
            plugins.indexers = of_feed(feed);
        }))
    }

    /// Restarts with what the source answers from now on.
    fn answers(&mut self, metadata: Arc<dyn MetadataSource>) {
        self.plugins.metadata_source = metadata;
        self.restart();
    }

    fn finds(&mut self, indexers: Arc<Indexers>) {
        self.plugins.indexers = indexers;
        self.restart();
    }

    /// Dune (2021) wanted, then matched the way a metadata source leaves it: one missing Part.
    async fn matched_want(&self) -> WantId {
        let missing = PartState::Missing;
        let (want, _) = self.matched_film("Dune", 2021, "hd", missing, None).await;
        want.id
    }

    /// A Want no metadata source has matched yet.
    async fn add(&self, new: NewWant) -> Want {
        let bus = self.bus.clone();
        self.store
            .call(move |c| want::add(c, &bus, new, "local"))
            .await
            .unwrap()
    }

    async fn add_show(&self, (name, year, _): Show, scope: Scope, profile: &str) -> Want {
        self.add(NewWant {
            kind: Kind::Show,
            name: name.into(),
            year: Some(year),
            ids: ExternalIds::default(),
            scope,
            profile_id: ProfileId::new(profile),
        })
        .await
    }

    async fn add_film(&self, name: &str, year: Option<u16>, profile: &str) -> Want {
        self.add(NewWant {
            kind: Kind::Film,
            name: name.into(),
            year,
            ids: ExternalIds::default(),
            scope: Scope::default(),
            profile_id: ProfileId::new(profile),
        })
        .await
    }

    async fn cancel(&self, want: &Want) {
        let (bus, want_id) = (self.bus.clone(), want.id.clone());
        self.store
            .call(move |c| want::cancel(c, &bus, &want_id, "local"))
            .await
            .unwrap();
    }

    async fn want(&self, id: &WantId) -> Want {
        let id = id.clone();
        self.store.call(move |c| want::get(c, &id)).await.unwrap()
    }

    /// Each Part's season, number and state.
    async fn parts(&self, title_id: &TitleId) -> Vec<(u32, u32, PartState)> {
        let title_id = title_id.clone();
        let parts = self.store.call(move |c| want::parts(c, &title_id));
        (parts.await.unwrap().iter())
            .map(|p| (p.season.unwrap(), p.number.unwrap(), p.state))
            .collect()
    }

    /// The state of the Want's first Part.
    async fn part_state(&self, id: &WantId) -> PartState {
        let title_id = self.want(id).await.title.id;
        let parts = self.store.call(move |c| want::parts(c, &title_id));
        parts.await.unwrap()[0].state
    }

    async fn job(&self, job: &Job) -> (Job, Vec<StepResult>) {
        let output = self.world.job_output(&self.engine, job).await;
        assert!(
            !output.to_string().contains("secret"),
            "a download link leaked: {output}"
        );
        common::job_and_steps(&output)
    }

    /// The client's `n`th Download is complete.
    fn complete(&self, n: usize, files: Vec<DownloadFile>) {
        (self.client).complete(&ClientDownloadId::new(format!("fake-{n}")), files);
    }

    /// Ticks, completes every Download the client was handed, and ticks again.
    async fn place_all(&self) {
        self.engine.tick().await.unwrap();
        for (n, name) in self.taken().iter().enumerate() {
            self.complete(n + 1, video(name));
        }
        self.engine.tick().await.unwrap();
    }

    /// The paths placed, in order.
    fn placed(&self) -> Vec<PathBuf> {
        let placed = self.placer.destinations();
        placed.iter().map(|d| d.as_path().to_owned()).collect()
    }

    async fn events(&self, name: &'static str) -> i64 {
        self.store
            .call(move |c| {
                let sql = "SELECT count(*) FROM event WHERE name = ?1";
                Ok(c.query_row(sql, [name], |row| row.get(0))?)
            })
            .await
            .unwrap()
    }

    /// The Refreshes due a week after the last lookup.
    async fn refresh(&self) {
        let at = common::now() + WEEK;
        self.engine.refresh_titles_since(at).await.unwrap();
        self.engine.work_background_at(at).await.unwrap();
        self.engine.pace_at(at).await;
    }

    /// Calls `title_refresh` for the show.
    async fn refresh_asked(&self, title_id: &TitleId) {
        let mut registry = bowerbird_core::Registry::default();
        bowerbird_metadata::register(
            &mut registry,
            &self.plugins.metadata_source,
            &self.store,
            &self.bus,
            &self.library_config,
            &bowerbird_http::cache::Caches::new(self.path("cache")),
            &bowerbird_wants::testing::served(),
            self.mode,
            &bowerbird_wants::testing::no_refresh_queue(),
        )
        .unwrap();
        common::call(&registry, "title_refresh", json!({ "title_id": title_id })).await;
    }

    /// The source's requests so far after each Refresh run, one run on each of `days`
    /// counted from now, all on one Engine.
    async fn lookups(&mut self, days: &[i64]) -> Vec<u64> {
        let counted = Arc::new(Uncached::new(self.plugins.metadata_source.clone()));
        self.answers(counted.clone());
        let start = common::now();
        let mut seen = Vec::new();
        for day in days {
            let at = start + day * DAY;
            self.engine.refresh_titles_since(at).await.unwrap();
            self.engine.work_background_at(at).await.unwrap();
            seen.push(counted.requests_sent());
        }
        seen
    }

    /// `path` in `films`, recorded as the one Part's `available` 720p file.
    async fn held_720p(&self, path: &'static str) {
        let file = self.path("films").join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, b"720p").unwrap();
        self.store
            .call(move |c| {
                c.execute(
                    "UPDATE part SET body = json_set(body, '$.state', 'available')",
                    [],
                )?;
                let part: PartId = c.query_row("SELECT id FROM part", [], |r| r.get(0))?;
                let quality = r#"{"source":"web_dl","resolution":"720p","modifier":null}"#;
                common::hold(c, &part, "films", path, 4, quality)
            })
            .await
            .unwrap();
    }
}

fn file(path: &str, bytes: u64) -> DownloadFile {
    DownloadFile {
        path: PathBuf::from(path),
        bytes,
    }
}

/// One video named as its Release.
fn video(name: &str) -> Vec<DownloadFile> {
    vec![file(&format!("/downloads/{name}/{name}.mkv"), 1000)]
}

fn movie() -> Vec<DownloadFile> {
    movie_of(6 * GB)
}

fn movie_of(bytes: u64) -> Vec<DownloadFile> {
    vec![
        file("/downloads/Dune/sample.mkv", 10),
        file("/downloads/Dune/dune.mkv", bytes),
    ]
}

/// Asked, searched, sent, restarted while it downloads, placed, seeding. `download_list` at
/// each step names the Download's Title and its Release as the Tracker listed it, `name` being
/// the client's own.
#[tokio::test]
async fn a_film_goes_from_wanted_to_placed_across_a_restart() {
    let mut h = Harness::film();
    let processor = Arc::new(FakeProcessor::default());
    h.plugins.processor = Some(processor.clone());
    h.restart();
    let mut events = h.bus.subscribe();
    let listed = h.call("download_list", json!({})).await;
    assert_eq!(listed["client"], "ready", "before: {listed}");
    assert_eq!(listed["items"], json!([]), "before");

    let want_id = h.matched_want().await;
    assert_eq!(h.want(&want_id).await.progress.missing, 1, "wanted");
    let jobs = h.engine.search(want_id.clone()).await.unwrap();
    assert_eq!(jobs.len(), 1, "searching: {jobs:?}");
    let state = h.part_state(&want_id).await;
    assert_eq!(state, PartState::Searching, "searching");
    assert!(
        h.engine.search(want_id.clone()).await.unwrap().is_empty(),
        "searching: a part got a second job"
    );

    h.engine.tick().await.unwrap();
    assert_eq!(h.part_state(&want_id).await, PartState::Downloading, "sent");
    assert_eq!(h.taken(), [FILM], "sent");
    let listed = h.call("download_list", json!({})).await;
    let download = &listed["items"][0];
    assert_eq!(download["client_download_id"], "fake-1", "sent: {listed}");
    assert_eq!(download["name"], FILM, "sent");
    assert_eq!(download["state"], "queued", "sent");
    assert_eq!(download["title"]["name"], "Dune", "sent");
    assert!(download["job_id"].is_string(), "sent: {listed}");
    assert_eq!(download["seeding_since"], Value::Null, "sent");
    h.engine.tick().await.unwrap();
    assert_eq!(
        h.part_state(&want_id).await,
        PartState::Downloading,
        "sent: still queued"
    );
    let torrent = "Dune.2021.1080p.WEB-DL.DDP5.1.H.264-GROUP";
    let id = ClientDownloadId::new("fake-1");
    h.client.set_name(&id, torrent);
    let listed = h.call("download_list", json!({})).await;
    let job = &h.call("job_list", json!({})).await["items"][0];
    let download = &listed["items"][0];
    assert_eq!(download["name"], torrent, "renamed: {listed}");
    assert_eq!(download["release_name"], FILM, "renamed");
    assert_eq!(job["release_name"], FILM, "renamed: {job}");

    // Nothing left to search: the Job needs no Tracker to go on.
    h.finds(no_indexers());
    h.placer.report(6 * GB);
    h.client.complete(&id, movie());
    let before = common::now();
    h.engine.tick().await.unwrap();
    assert_eq!(h.part_state(&want_id).await, PartState::Available, "placed");
    let state = h.want(&want_id).await.state;
    assert_eq!(state, WantState::Available, "placed: Done, and it stays");
    assert_eq!(processor.runs(), 1, "placed");
    // The processor gave back the Download's own file, not one in an Unpack folder.
    let path = "Dune (2021)/Dune (2021) [WEBDL-1080p].mkv";
    assert_eq!(h.placed(), [h.path("films").join(path)], "placed");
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
        (path.to_owned(), 6_000_000_000, "fake".to_owned()),
        "placed: kept with the tracker it came from"
    );
    let mut published = None;
    while let Ok(logged) = events.try_recv() {
        if let Event::TitlePlaced { parts, .. } = logged.event {
            published = Some(parts[0].state);
        }
    }
    assert_eq!(published, Some(PartState::Available), "placed: its event");

    let (job, steps) = h.job(&jobs[0]).await;
    assert_eq!(job.state, JobState::Succeeded, "the job");
    assert_eq!(job.release_name.as_deref(), Some(FILM), "the job");
    let rejected = (steps.iter())
        .find(|s| s.outcome == StepOutcome::Rejected)
        .unwrap();
    assert_eq!(rejected.release_name.as_deref(), Some("Dune.2021.CAM-X"));
    assert!(
        rejected.reason.starts_with("meets no level of hd: CAM"),
        "the job: {}",
        rejected.reason
    );
    for stage in [Stage::Search, Stage::Decide, Stage::Fetch, Stage::Place] {
        assert!(
            steps.iter().any(|step| step.stage == stage),
            "the job: no step result for {stage}: {steps:?}"
        );
    }

    let listed = h.call("download_list", json!({})).await;
    let download = &listed["items"][0];
    assert_eq!(download["state"], "completed", "seeding: {listed}");
    assert_eq!(download["title"]["name"], "Dune", "seeding");
    assert_eq!(download["release_name"], FILM, "seeding");
    let since = download["seeding_since"].as_str().unwrap();
    let since = bowerbird_core::date::seconds(since).unwrap();
    assert!(
        (before - 1..=common::now()).contains(&since),
        "seeding: {listed}"
    );

    let refused = OperationError::new(ErrorKind::Unavailable, "connection refused");
    h.client.fail_lists(Some(refused));
    let listed = h.call("download_list", json!({})).await;
    assert_eq!(listed["client"], "down", "client down: {listed}");
    assert_eq!(listed["error"], "connection refused", "client down");
    assert_eq!(listed["items"], json!([]), "client down");

    h.plugins.download_client = Arc::new(|| None);
    h.restart();
    let listed = h.call("download_list", json!({})).await;
    assert_eq!(listed["client"], "off", "no client: {listed}");
    assert_eq!(listed["items"], json!([]), "no client");
}

/// A link the Indexer turns down (401, 403) is its fault: the Job waits, the Indexer is
/// marked failing once, and nothing is refused. Other refusals stay refusals. Nothing
/// calls a removed Indexer again to clear its failing, so the next tick closes its Warning, and
/// one added back under its name starts clean.
#[tokio::test]
async fn a_turned_down_link_marks_the_indexer_failing_until_it_is_removed() {
    let fake = || IndexerId::new("fake");
    for (kind, refuses, failing) in [
        (ErrorKind::Forbidden, false, true),
        (ErrorKind::InvalidInput, true, false),
        (ErrorKind::Unavailable, false, false),
    ] {
        let feed = FakeFeed::finding(vec![release("Dune.2021.CAM-X"), release(FILM)]);
        let mut h = Harness::over(of_feed(&feed));
        let mut events = h.bus.subscribe();
        let error = OperationError::new(kind, "fake.test answered 403");
        *feed.link_error.lock().unwrap() = Some(error);
        let want_id = h.matched_want().await;
        h.engine.search(want_id.clone()).await.unwrap();
        h.engine.tick().await.unwrap();
        h.engine.tick().await.unwrap();

        let refusals = h.count("SELECT count(*) FROM refusal").await;
        assert_eq!(refusals > 0, refuses, "{kind}: {refusals} refusals");
        let mut said = 0;
        while let Ok(logged) = events.try_recv() {
            if let Event::WarningRaised { warning } = logged.event
                && warning.kind == WarningKind::IndexerFailing
            {
                assert_eq!(warning.indexer_id, Some(fake()), "{kind}");
                said += 1;
            }
        }
        assert_eq!(said, u32::from(failing), "{kind}: indexer_failing warnings");
        let feeds = h.engine.feeds().await.unwrap();
        assert_eq!(
            feeds[0].failing.as_deref(),
            failing.then_some("fake.test answered 403"),
            "{kind}"
        );
        if !failing {
            continue;
        }
        let asked = feed.fetched.lock().unwrap().len();
        assert_eq!(asked, 1, "the job waits, not asks every tick");
        let state = h.part_state(&want_id).await;
        assert_eq!(state, PartState::Searching, "{kind}");
        assert_eq!(h.failing().await, [fake()], "before the removal");

        let back = h.plugins.indexers.clone();
        h.finds(no_indexers());
        h.engine.tick().await.unwrap();
        assert!(h.failing().await.is_empty(), "removed");
        let logged = events.try_recv().unwrap();
        assert!(
            matches!(&logged.event, Event::WarningClosed { warning, .. }
                if warning.indexer_id == Some(fake())),
            "removed: {:?}",
            logged.event
        );
        h.finds(back);
        let feeds = h.engine.feeds().await.unwrap();
        assert_eq!(feeds[0].failing, None, "added back");
    }
}

impl Harness {
    async fn failing(&self) -> Vec<IndexerId> {
        let failing = (self.store).call(|c| bowerbird_wants::warning::failing_indexers(c));
        failing.await.unwrap()
    }
}

#[tokio::test]
async fn a_part_leaving_the_scope_stops_its_download() {
    let h = Harness::film();
    let want_id = h.matched_want().await;
    let jobs = h.engine.search(want_id.clone()).await.unwrap();
    h.engine.tick().await.unwrap();
    assert_eq!(h.part_state(&want_id).await, PartState::Downloading);

    h.store
        .call(|c| {
            Ok(c.execute(
                "UPDATE part SET body = json_set(body, '$.state', 'skipped')",
                [],
            )?)
        })
        .await
        .unwrap();
    h.engine.tick().await.unwrap();
    let (job, steps) = h.job(&jobs[0]).await;
    assert_eq!((job.stage, job.state), (Stage::Fetch, JobState::Canceled));
    assert_eq!(h.client.removed(), [ClientDownloadId::new("fake-1")]);
    let reason = &steps.last().unwrap().reason;
    assert!(reason.contains("wanted"), "{reason}");
    assert_eq!(h.part_state(&want_id).await, PartState::Skipped);
    assert!(h.placed().is_empty());
}

#[tokio::test]
async fn a_failed_processor_ends_its_job_and_leaves_the_film_missing() {
    let mut h = Harness::film();
    let corrupt = OperationError::new(ErrorKind::Internal, "corrupt archive");
    h.plugins.processor = Some(Arc::new(FakeProcessor::failing(corrupt)));
    h.restart();
    let want_id = h.matched_want().await;
    let jobs = h.engine.search(want_id.clone()).await.unwrap();
    h.engine.tick().await.unwrap();
    h.complete(1, movie());
    h.engine.tick().await.unwrap();

    assert_eq!(h.part_state(&want_id).await, PartState::Missing);
    assert_eq!(h.want(&want_id).await.progress.missing, 1);
    let (job, steps) = h.job(&jobs[0]).await;
    assert_eq!(job.state, JobState::Failed);
    let last = steps.last().unwrap();
    assert_eq!(last.step, "processor");
    assert!(last.reason.contains("corrupt archive"), "{}", last.reason);
    let unpack_folder = h.path(format!("films/.bowerbird-unpack-{}", job.id));
    assert!(!unpack_folder.exists(), "the unpack folder was left behind");
}

/// BEHAVIORS.md 7.1: a film whose file cannot be placed reads failed. No timer searches it again;
/// asked for once nothing is in the way, it is placed.
#[tokio::test]
async fn a_film_it_could_not_place_waits_for_an_ask() {
    let feed = FakeFeed::finding(vec![release(FILM)]);
    let h = Harness::over(of_feed(&feed));
    let in_the_way = h.path("films/Dune (2021)");
    std::fs::write(&in_the_way, b"a file where its folder goes").unwrap();
    let want_id = h.matched_want().await;
    let jobs = h.engine.search(want_id.clone()).await.unwrap();
    h.engine.tick().await.unwrap();
    h.complete(1, movie());
    h.engine.tick().await.unwrap();
    assert_eq!(
        h.part_state(&want_id).await,
        PartState::Missing,
        "in the way"
    );
    let listed = h.call("job_list", json!({})).await;
    let job = &listed["items"][0];
    assert_eq!(job["id"], jobs[0].id.as_str(), "in the way: {listed}");
    assert_eq!(job["state"], "failed", "in the way: {job}");
    assert_eq!(job["outcome"], "failed", "in the way: {job}");

    #[allow(clippy::disallowed_methods, reason = "the file the test put there")]
    std::fs::remove_file(&in_the_way).unwrap();
    let searched = feed.searches();
    let later = common::now() + DAY;
    h.engine.pace_at(later).await;
    h.engine.tick().await.unwrap();
    assert_eq!(feed.searches(), searched, "out of it: no timer");
    h.engine.search(want_id.clone()).await.unwrap();
    h.engine.tick().await.unwrap();
    assert_eq!(feed.searches(), searched + 1, "out of it: asked for");
    h.complete(2, movie());
    h.engine.tick().await.unwrap();
    assert_eq!(
        h.part_state(&want_id).await,
        PartState::Available,
        "out of it"
    );
}

#[tokio::test]
async fn a_search_under_an_unknown_profile_sends_the_part_back_to_missing() {
    let h = Harness::film();
    let want_id = h.matched_want().await;
    let other = h.add_film("Other", None, "unknown").await;
    let pending = h.engine.search(other.id).await.unwrap_err();
    assert_eq!(pending.kind, ErrorKind::Conflict, "not matched yet");

    let id = want_id.clone();
    h.store
        .call(move |c| {
            Ok(c.execute(
                "UPDATE title SET body = json_set(body, '$.profile_id', 'unknown')
                 WHERE id = (SELECT title_id FROM want WHERE id = ?1)",
                [&id],
            )?)
        })
        .await
        .unwrap();
    let jobs = h.engine.search(want_id.clone()).await.unwrap();
    h.engine.tick().await.unwrap();
    assert_eq!(h.part_state(&want_id).await, PartState::Missing);
    let (job, steps) = h.job(&jobs[0]).await;
    assert_eq!(job.state, JobState::Failed);
    let last = &steps.last().unwrap().reason;
    assert!(last.contains("no profile named unknown"), "{steps:?}");
    let running = "SELECT count(*) FROM job WHERE json_extract(body, '$.state') = 'running'";
    assert_eq!(h.count(running).await, 0);
}

#[tokio::test]
async fn the_worker_matches_and_searches_on_its_own() {
    let h = Harness::film();
    let dated = h.add_film("dune", Some(2021), "hd").await.id;
    let undated = h.add_film("dune", None, "hd").await.id;

    h.engine.pace_at(bowerbird_core::date::now_seconds()).await;
    h.engine.tick().await.unwrap();
    assert!(!h.want(&undated).await.matched, "ambiguous");
    assert!(h.want(&dated).await.matched);
    let jobs = h.call("job_list", json!({})).await;
    let jobs: Vec<Job> = serde_json::from_value(jobs["items"].clone()).unwrap();
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(
        (jobs[0].want_id.clone(), jobs[0].state),
        (Some(dated), JobState::Running)
    );
    let attempts = h.call("match_attempt_list", json!({})).await;
    let attempts = &attempts["items"];
    assert_eq!(attempts.as_array().map(Vec::len), Some(1), "{attempts}");
    assert_eq!(attempts[0]["want_id"], undated.as_str());
    assert_eq!(attempts[0]["candidates"].as_array().map(Vec::len), Some(2));
}

/// Each answer says when its look-up starts: at once, whatever `start_spacing_seconds` is, and
/// after a try the source found nothing for, once its backoff ends.
#[tokio::test]
async fn a_pending_want_says_when_its_match_is_due() {
    let world = World::new();
    let settings = EngineSettings {
        start_spacing_seconds: 60,
        ..world.settings()
    };
    let rig = Rig::with_settings(world, settings, profiles(), |_| {});
    let at = |answer: &Value| {
        bowerbird_core::date::seconds(answer["match_at"].as_str().unwrap()).unwrap()
    };
    let before = common::now();
    let mut ids = Vec::new();
    for name in ["Dune", "Arrival", "Sicario"] {
        let input = json!({"kind": "film", "name": name, "profile_id": "hd"});
        let added = rig.call("title_create", input).await;
        ids.push(added["id"].clone());
        if name == "Dune" {
            assert!(at(&added) >= before, "{added}");
            assert!(at(&added) <= common::now(), "due now");
        }
    }
    let due = async || -> [i64; 3] {
        let listed = rig.call("title_list_wanted", json!({})).await;
        let items = listed["items"].as_array().unwrap();
        let due: Vec<i64> = (ids.iter())
            .map(|id| at(items.iter().find(|want| want["id"] == *id).unwrap()))
            .collect();
        due.try_into().unwrap()
    };

    // A second on, so the try is not older than the Want, which forgets it.
    let now = common::now() + 1;
    rig.engine.look_up_at(now).await.unwrap();
    let [dune, _, _] = due().await;
    assert!(dune > now + 60, "Dune waits out its backoff: {dune}");
    let got = rig.call("title_read", json!({"want_id": ids[0]})).await;
    assert_eq!(at(&got["want"]), dune, "the same on its own page");
}

/// With a 720p file on disk, a 1080p release short of the target is taken, then
/// one on target, and after that none that scores no more. Each
/// Job's `job_list` row names what it took and the file it replaced.
#[tokio::test]
async fn upgrades_climb_the_levels_to_the_target_and_retire_the_old_file() {
    let feed = FakeFeed::finding(Vec::new());
    let h = Harness::over(of_feed(&feed));
    // An episode of a running show, two hours long: its Want stays open, so it chases the
    // target as well as the Levels.
    let want = h
        .matched_show("Dune", 2021, "up", &[(1, 1)], Some(120))
        .await;
    let (want_id, title_id) = (want.id, want.title.id);
    let old_path = "Dune (2021)/Season 01/Dune - S01E01 [WEBDL-720p].mkv";
    h.held_720p(old_path).await;

    let rounds = [
        ("Dune.S01E01.1080p.WEB-DL-GROUP", "WEBDL-1080p", 6 * GB),
        ("Dune.S01E01.1080p.BluRay-GROUP", "Bluray-1080p", 8 * GB),
    ];
    for (round, (name, quality, bytes)) in rounds.into_iter().enumerate() {
        feed.find(vec![
            release("Dune.S01E01.720p.BluRay-GROUP"),
            sized(name, bytes),
            release("Dune.S01E01.2160p.BluRay-GROUP"),
        ]);
        let jobs = h.engine.search_title(title_id.clone()).await.unwrap();
        assert_eq!(jobs.len(), 1, "round {round}");
        assert_eq!(h.part_state(&want_id).await, PartState::Available);
        h.engine.tick().await.unwrap();
        let (_, steps) = h.job(&jobs[0]).await;
        assert_eq!(h.taken()[round], name, "round {round}: {steps:#?}");
        assert_eq!(h.part_state(&want_id).await, PartState::Available);
        h.placer.report(bytes);
        h.complete(round + 1, movie_of(bytes));
        h.engine.tick().await.unwrap();
        let (job, steps) = h.job(&jobs[0]).await;
        assert_eq!(job.state, JobState::Succeeded, "round {round}: {steps:#?}");
        let path = format!("films:Dune (2021)/Season 01/Dune - S01E01 [{quality}].mkv");
        assert_eq!(h.live().await, [path], "round {round}");
    }
    assert!(
        !h.path("films").join(old_path).exists(),
        "the 720p file is still in the library"
    );

    feed.find(vec![sized("Dune.S01E01.1080p.BluRay.REMUX-GROUP", 8 * GB)]);
    let past = h.engine.search_title(title_id.clone()).await.unwrap();
    assert_eq!(past.len(), 1, "searched past a file on target");
    h.engine.tick().await.unwrap();
    assert_eq!(h.taken().len(), 2, "it scores no more than the file");

    // The Title page's History, from `job_list`, newest first; it reads no step
    // result, so Retention's trim changes nothing. A replaced file names its Media path.
    // Only the Job whose file is held reads In Library; the 2nd replaced the 1st's.
    h.store
        .call(|c| Ok(c.execute("DELETE FROM step_result", [])?))
        .await
        .unwrap();
    let listed = h.call("job_list", json!({"title_id": title_id})).await;
    let rows: Vec<Value> = (listed["items"].as_array().unwrap().iter())
        .filter(|job| job["id"] != json!(past[0].id))
        .map(|job| {
            let replaced = &job["replaced"][0];
            json!([
                job["state"],
                job["release_name"],
                job["release_quality"]["resolution"],
                job["release_size"],
                job["indexer_id"],
                job["placed"],
                replaced["quality"]["resolution"],
                replaced["bytes"],
                replaced["media_path_id"],
            ])
        })
        .collect();
    let row = |name, size, placed, resolution, bytes| {
        json!([
            "succeeded",
            name,
            "1080p",
            size,
            "fake",
            placed,
            resolution,
            bytes,
            "films"
        ])
    };
    assert_eq!(
        rows,
        [
            row(rounds[1].0, "8GB", "held", "1080p", 6 * GB),
            row(rounds[0].0, "6GB", "replaced", "720p", 4),
        ],
        "{listed}"
    );
}

/// A gone file wanted again and placed elsewhere leaves the first Job Gone, not a
/// second In Library.
#[tokio::test]
async fn a_gone_file_placed_again_reads_gone_on_the_first_job() {
    let h = Harness::film();
    let want_id = h.matched_want().await;
    let title_id = h.want(&want_id).await.title.id;
    for round in 1..=2 {
        let jobs = h.engine.search_title(title_id.clone()).await.unwrap();
        assert_eq!(jobs.len(), 1, "round {round}");
        h.engine.tick().await.unwrap();
        h.placer.report(6 * GB);
        h.complete(round, movie());
        h.engine.tick().await.unwrap();
        let (job, steps) = h.job(&jobs[0]).await;
        assert_eq!(job.state, JobState::Succeeded, "round {round}: {steps:#?}");
        if round == 2 {
            break;
        }
        // A scan found it missing; moved so the next placement is a new row, not a takeover.
        for placed in h.placed() {
            #[allow(clippy::disallowed_methods, reason = "the file the fake placed")]
            std::fs::remove_file(placed).unwrap();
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

    let listed = h.call("job_list", json!({"title_id": title_id})).await;
    let items = listed["items"].as_array().unwrap();
    let placed: Vec<&Value> = items.iter().map(|job| &job["placed"]).collect();
    assert_eq!(placed, [&json!("held"), &json!("gone")], "{listed}");
}

/// A show its source names "Copper Street (US)", 2022, is searched by the bare name, and
/// what a search or the Feed brings under it is taken. Each name but the last is the same name
/// with another year or country, and better than the last, so only the title check keeps them
/// out.
#[tokio::test]
async fn a_show_named_with_its_country_is_searched_bare_and_taken() {
    const COPPER_STREET: Show = ("Copper Street (US)", 2022, 95_396);
    let found = [
        "Copper.Street.2009.S01E01.1080p.WEB-DL-GRP",
        "Copper.Street.UK.S01E01.1080p.WEB-DL-GRP",
        "Copper.Street.2022.S01E01.720p.HDTV.x264-GRP",
    ];
    for by_feed in [false, true] {
        let feed = FakeFeed::new(by_feed);
        if !by_feed {
            feed.find(found.map(release).to_vec());
        }
        let h = Harness::shows(&feed, season(COPPER_STREET, 1));
        let want = h.add_show(COPPER_STREET, Scope::default(), "hd").await;
        let start = common::now();
        h.run(start).await;
        assert!(h.want(&want.id).await.matched, "by_feed {by_feed}");
        assert_eq!(feed.queries()[0].name, "Copper Street");
        if by_feed {
            assert!(h.taken().is_empty(), "the search found nothing");
            feed.publish(found.map(release));
            h.engine.follow(start + 900).await;
            h.engine.tick_at(start + 900).await.unwrap();
        }
        assert_eq!(h.taken(), [found[2]], "by_feed {by_feed}");
    }
}

/// The worker matches a show, searches its one episode by season and
/// number, takes the Release that holds it, and places it in its season folder. The
/// Want stays while the show runs, and the episode a refresh finds later joins it.
#[tokio::test(start_paused = true)]
async fn a_show_episode_goes_from_want_to_its_season_folder() {
    let feed = FakeFeed::finding(vec![
        release("Severance.S01E02.1080p.WEB-DL-GROUP"),
        release("Severance.S01E01.1080p.WEB-DL-GROUP"),
        // Holds no more than the single for a one-episode season, so it loses the tie.
        release("Severance.S01.1080p.WEB-DL-GROUP"),
        release("Severance.S01E01.CAM-X"),
    ]);
    let mut h = Harness::shows(&feed, season(SEVERANCE, 1));
    let want = h.add_show(SEVERANCE, Scope::default(), "hd").await;

    h.engine.pace_at(bowerbird_core::date::now_seconds()).await;
    assert!(h.want(&want.id).await.matched);
    h.engine.tick().await.unwrap();
    let query = &feed.queries()[0];
    assert_eq!((query.season, query.number), (Some(1), Some(1)));
    assert_eq!(query.ids.tvdb_id, Some(SEVERANCE.2 + 1));
    assert_eq!(h.taken(), ["Severance.S01E01.1080p.WEB-DL-GROUP"]);

    h.complete(
        1,
        vec![
            file("/downloads/Severance.S01E01/sample.mkv", 10),
            file("/downloads/Severance.S01E01/Severance.S01E01.mkv", 1000),
        ],
    );
    h.engine.tick().await.unwrap();
    assert_eq!(h.part_state(&want.id).await, PartState::Available);
    assert_eq!(
        h.placed(),
        [h.path("films/Severance (2022)/Season 01/Severance - S01E01 [WEBDL-1080p].mkv")]
    );
    assert_eq!(h.want(&want.id).await.state, WantState::MayReturn);

    // E02 announced since: the Want's `future` takes it, and the worker searches it.
    h.answers(season(SEVERANCE, 2));
    h.refresh().await;
    assert_eq!(
        h.parts(&want.title.id).await,
        [(1, 1, PartState::Available), (1, 2, PartState::Searching)],
        "refreshed"
    );
    let wants = h.count("SELECT count(*) FROM want").await;
    assert_eq!(wants, 1, "refreshed: the same want, and no other");
    assert_eq!(h.want(&want.id).await.id, want.id, "refreshed");
}

/// A chosen season is the whole season. With new episodes off, its Want stays
/// while it is the last season listed, so an episode of it announced later joins and is
/// fetched; one of the next season is not.
#[tokio::test(start_paused = true)]
async fn a_chosen_season_fetches_its_episode_announced_later() {
    const HARBOUR_LIGHTS: Show = ("Harbour Lights", 2023, 900_001);
    let (e1, e2) = (
        "Harbour.Lights.S03E01.1080p.WEB-DL-GROUP",
        "Harbour.Lights.S03E02.1080p.WEB-DL-GROUP",
    );
    let feed = FakeFeed::finding(vec![
        release(e1),
        release(e2),
        release("Harbour.Lights.S04E01.1080p.WEB-DL-GROUP"),
    ]);
    let running = Some(ShowStatus::Continuing);
    let first = [(2, 1, AIRED), (3, 1, AIRED)];
    let mut h = Harness::shows(&feed, source(HARBOUR_LIGHTS, running, &first));
    let scope = Scope {
        selection: bowerbird_core::Selection::Chosen {
            seasons: [3].into(),
            seasonless: false,
        },
        future: false,
        specials: false,
    };
    let want = h.add_show(HARBOUR_LIGHTS, scope, "hd").await;

    h.engine.pace_at(bowerbird_core::date::now_seconds()).await;
    h.engine.tick().await.unwrap();
    assert_eq!(h.taken(), [e1]);
    h.complete(1, video(e1));
    h.engine.tick().await.unwrap();
    let state = h.want(&want.id).await.state;
    assert_eq!(state, WantState::MayReturn, "season 3 may still grow");

    let later = [first[0], first[1], (3, 2, AIRED), (4, 1, AIRED)];
    h.answers(source(HARBOUR_LIGHTS, running, &later));
    h.refresh().await;
    h.engine.tick().await.unwrap();
    assert_eq!(
        h.parts(&want.title.id).await,
        [
            (2, 1, PartState::Skipped),
            (3, 1, PartState::Available),
            (3, 2, PartState::Downloading),
            (4, 1, PartState::Skipped),
        ],
        "refreshed"
    );
    assert_eq!(h.taken(), [e1, e2], "refreshed");
    assert_eq!(h.want(&want.id).await.id, want.id, "refreshed");
}

/// Night Ferry wanted under `up` and matched to `episodes`, a 720p Release found of each
/// of `found`'s.
async fn night_ferry(
    found: &[(u32, u32)],
    status: ShowStatus,
    episodes: &[(u32, u32, Option<&str>)],
    future: bool,
) -> (Harness, Want) {
    let found = found.iter().map(|&(season, number)| {
        release(&format!(
            "Night.Ferry.S{season:02}E{number:02}.720p.WEB-DL-GROUP"
        ))
    });
    let metadata = source(NIGHT_FERRY, Some(status), episodes);
    let h = Harness::shows(&FakeFeed::finding(found.collect()), metadata);
    let scope = Scope {
        future,
        ..Scope::default()
    };
    let want = h.add_show(NIGHT_FERRY, scope, "up").await;
    h.engine.pace_at(bowerbird_core::date::now_seconds()).await;
    (h, want)
}

/// A show's Want is Done only once the source says it ended, and stays the same
/// Want; the show coming back reopens it. Done, it is not looked up by the run.
#[tokio::test(start_paused = true)]
async fn a_show_is_done_once_it_ends_and_reopens_when_it_returns() {
    let two = [(1, 1, AIRED), (2, 1, AIRED)];
    let found = [(1, 1), (2, 1), (3, 1)];
    let (mut h, want) = night_ferry(&found, ShowStatus::Continuing, &two, true).await;
    h.place_all().await;
    assert_eq!(
        h.parts(&want.title.id).await,
        [(1, 1, PartState::Available), (2, 1, PartState::Available)],
        "running"
    );
    let state = h.want(&want.id).await.state;
    assert_eq!(state, WantState::MayReturn, "running");
    assert_eq!(h.events("title.completed").await, 0, "running");

    h.answers(source(NIGHT_FERRY, Some(ShowStatus::Ended), &two));
    h.refresh().await;
    let state = h.want(&want.id).await.state;
    assert_eq!(state, WantState::Available, "ended");
    assert_eq!(h.events("title.completed").await, 1, "ended");
    assert_eq!(h.lookups(&[0, 1, 7]).await, [0, 0, 0], "ended: looked up");
    // Out and ended, it is looked up only by age: these are asked for.
    h.refresh_asked(&want.title.id).await;
    assert_eq!(h.events("title.completed").await, 1, "ended: logged once");

    let three = [two[0], two[1], (3, 1, AIRED)];
    h.answers(source(NIGHT_FERRY, Some(ShowStatus::Continuing), &three));
    h.refresh_asked(&want.title.id).await;
    h.engine.pace_at(bowerbird_core::date::now_seconds()).await;
    let state = h.want(&want.id).await.state;
    assert_ne!(state, WantState::Available, "returned");
    h.place_all().await;
    assert_eq!(
        h.parts(&want.title.id).await[2],
        (3, 1, PartState::Available),
        "returned"
    );
    let again = h.want(&want.id).await;
    assert_eq!(
        (again.id, again.state),
        (want.id, WantState::MayReturn),
        "returned: the same want throughout"
    );
}

/// Canceling while S03E01 downloads stops its Job; the held episodes stay and the
/// same Want reads Canceled. One episode a season, so each is its own search. The show is
/// looked up after, and its new episode is listed and not wanted.
#[tokio::test(start_paused = true)]
async fn a_cancel_stops_the_download_and_keeps_the_held_files() {
    let three = [(1, 1, AIRED), (2, 1, AIRED), (3, 1, AIRED)];
    let found = [(1, 1), (2, 1), (3, 1)];
    let (mut h, want) = night_ferry(&found, ShowStatus::Continuing, &three, true).await;
    h.engine.tick().await.unwrap();
    let mut s03 = None;
    for (n, name) in h.taken().iter().enumerate() {
        if name.contains("S03E01") {
            s03 = Some(ClientDownloadId::new(format!("fake-{}", n + 1)));
        } else {
            h.complete(n + 1, video(name));
        }
    }
    h.engine.tick().await.unwrap();
    let states = |third| {
        [
            (1, 1, PartState::Available),
            (2, 1, PartState::Available),
            (3, 1, third),
        ]
    };
    assert_eq!(
        h.parts(&want.title.id).await,
        states(PartState::Downloading),
        "before"
    );

    h.cancel(&want).await;
    h.engine.tick().await.unwrap();
    assert_eq!(h.client.removed(), [s03.unwrap()], "canceled: its job");
    assert_eq!(
        h.parts(&want.title.id).await,
        states(PartState::Skipped),
        "canceled: the held files stay"
    );
    let state = h.want(&want.id).await.state;
    assert_eq!(state, WantState::Canceled, "canceled");
    assert_eq!(h.events("title.request_canceled").await, 1, "canceled");
    let four = [three[0], three[1], three[2], (3, 2, AIRED)];
    h.answers(source(NIGHT_FERRY, Some(ShowStatus::Continuing), &four));
    assert_eq!(h.lookups(&[0, 1]).await, [0, 1], "looked up after");
    let listed = h.parts(&want.title.id).await;
    assert_eq!(listed.last(), Some(&(3, 2, PartState::Skipped)), "new");
}

/// A followed show an older store left held with no Want gets its one Want at the
/// first start, and the episode a refresh finds later joins it and is fetched.
#[tokio::test(start_paused = true)]
async fn the_first_start_gives_a_followed_show_its_want_and_new_episodes_join_it() {
    let two = [(1, 1, AIRED), (2, 1, AIRED)];
    let running = ShowStatus::Continuing;
    let (mut h, want) = night_ferry(&[(1, 1), (2, 1)], running, &two[..1], true).await;
    h.place_all().await;
    // As an older store left it: the Want deleted once fulfilled, `follow` on the Title.
    let title_id = want.title.id.clone();
    let want = h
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
    assert_eq!(want.state, WantState::MayReturn, "first start");
    assert!(want.scope.future, "first start");

    h.answers(source(NIGHT_FERRY, Some(running), &two));
    h.refresh().await;
    h.place_all().await;
    assert_eq!(
        h.parts(&want.title.id).await,
        [(1, 1, PartState::Available), (2, 1, PartState::Available)],
        "refreshed"
    );
    let again = h.want(&want.id).await;
    assert_eq!(
        (again.id, again.state),
        (want.id, WantState::MayReturn),
        "refreshed"
    );
}

/// An ended show with S02E05 missing. One answer with no episodes is a failed refresh: nothing
/// is dropped, and S02E05 is still searched. Once the source drops S02E05 and lists one
/// with no date, the Want is Done, and the dropped one is not searched again.
#[tokio::test(start_paused = true)]
async fn an_ended_show_is_done_once_its_missing_episode_is_dropped_not_at_an_empty_answer() {
    let listed = [(2, 4, AIRED), (2, 5, AIRED)];
    let (mut h, want) = night_ferry(&[(2, 4)], ShowStatus::Continuing, &listed, true).await;
    h.place_all().await;
    assert_eq!(
        h.parts(&want.title.id).await,
        [(2, 4, PartState::Available), (2, 5, PartState::Missing)],
        "nothing found for S02E05"
    );

    let ended = |episodes: &[(u32, u32, Option<&str>)]| {
        source(NIGHT_FERRY, Some(ShowStatus::Ended), episodes)
    };
    h.answers(ended(&[]));
    h.refresh().await;
    let state = h.want(&want.id).await.state;
    assert_ne!(state, WantState::Available, "empty answer: not Done");
    assert_eq!(
        h.parts(&want.title.id).await[1],
        (2, 5, PartState::Searching),
        "empty answer: S02E05 is searched again"
    );

    h.answers(ended(&listed));
    h.refresh().await;
    let state = h.want(&want.id).await.state;
    assert_ne!(state, WantState::Available, "ended: not Done");
    assert_eq!(h.events("title.completed").await, 0, "ended");
    h.engine.tick().await.unwrap();

    h.answers(ended(&[(2, 4, AIRED), (2, 6, None)]));
    h.refresh_asked(&want.title.id).await;
    let state = h.want(&want.id).await.state;
    assert_eq!(state, WantState::Available, "S02E05 dropped");
    assert_eq!(h.events("title.completed").await, 1, "S02E05 dropped");
    let searched = h.store.call(|c| want::missing(c)).await.unwrap();
    assert!(searched.is_empty(), "S02E05 dropped: searched");
    h.engine.tick().await.unwrap();
    let state = h.want(&want.id).await.state;
    assert_eq!(state, WantState::Available, "a round after");
    let title_id = want.title.id;
    let (plan, _) = h.engine.search_plan(title_id.clone()).await.unwrap();
    let parts = h.store.call(move |c| want::parts(c, &title_id));
    let planned: Vec<_> = (parts.await.unwrap().into_iter())
        .filter(|part| plan.contains(&part.id))
        .map(|part| (part.season, part.number))
        .collect();
    assert_eq!(
        planned,
        [(Some(2), Some(4))],
        "an ask searches a done want only for a higher level, never the dropped S02E05"
    );
}

/// 1.6 with 6.10: an undated episode before an aired one of an ended show aired, so the
/// Want is not done without it.
#[tokio::test(start_paused = true)]
async fn an_ended_show_is_not_done_without_an_undated_episode_before_an_aired_one() {
    let listed = [(2, 4, AIRED), (2, 5, None), (2, 6, AIRED)];
    let (h, want) = night_ferry(&[(2, 4), (2, 6)], ShowStatus::Ended, &listed, true).await;
    h.place_all().await;
    h.place_all().await;
    assert_eq!(
        h.parts(&want.title.id).await,
        [
            (2, 4, PartState::Available),
            (2, 5, PartState::Missing),
            (2, 6, PartState::Available)
        ],
        "nothing found for S02E05"
    );
    let state = h.want(&want.id).await.state;
    assert_ne!(state, WantState::Available, "not Done");
}

/// How often the Refresh runs look a show up. While it still airs: daily, counted from the
/// match, also between seasons and when its Want is done and takes no new episodes. Ended years
/// ago: at 180 days.
#[tokio::test(start_paused = true)]
async fn a_show_is_looked_up_as_often_as_it_may_change() {
    let two = [(1, 1, AIRED), (2, 1, AIRED)];
    let (running, ended) = (ShowStatus::Continuing, ShowStatus::Ended);
    for (case, status, listed, done, days, lookups) in [
        (
            "between seasons",
            running,
            two,
            false,
            &[0, 1, 2, 9][..],
            &[0, 1, 2, 3][..],
        ),
        (
            "ended, its want open",
            ended,
            [(1, 1, Some("2012-02-18")), (2, 1, Some("2013-02-18"))],
            false,
            &[0, 1, 7, 179, 180],
            &[0, 0, 0, 0, 1],
        ),
        (
            "done, taking no new episodes",
            running,
            two,
            true,
            &[0, 1],
            &[0, 1],
        ),
    ] {
        let found: &[(u32, u32)] = if done { &[(1, 1), (2, 1)] } else { &[] };
        let (mut h, want) = night_ferry(found, status, &listed, !done).await;
        if done {
            h.place_all().await;
        }
        let expected = if done {
            WantState::Available
        } else {
            WantState::Searching
        };
        assert_eq!(h.want(&want.id).await.state, expected, "{case}");
        assert_eq!(h.lookups(days).await, lookups, "{case}");
    }
}

/// The source renames a show whose Want takes new episodes. A refresh takes the
/// new name, a Feed upload under either name matches, and the new episodes go in the folder
/// its files are already in.
#[tokio::test]
async fn a_renamed_show_matches_either_name_and_keeps_its_folder() {
    const OLD_NAME: Show = ("Night Ferry", 2022, 95_396);
    let feed = FakeFeed::new(true);
    feed.find(vec![release("Night.Ferry.S01E01.1080p.WEB-DL-GROUP")]);
    let mut h = Harness::shows(&feed, season(OLD_NAME, 1));
    let start = common::now();
    h.engine.follow(start).await;
    let want = h.add_show(OLD_NAME, Scope::default(), "hd").await;
    h.engine.pace_at(bowerbird_core::date::now_seconds()).await;
    h.engine.tick().await.unwrap();
    h.complete(1, video("Night.Ferry.S01E01"));
    h.engine.tick().await.unwrap();
    let folder = h.path("films/Night Ferry (2022)/Season 01");
    let first = folder.join("Night Ferry - S01E01 [WEBDL-1080p].mkv");
    assert_eq!(h.placed(), std::slice::from_ref(&first), "the old name");

    // The search for the new episodes finds nothing: the Feed brings them.
    feed.find(Vec::new());
    h.answers(season(("The Night Ferry", OLD_NAME.1, OLD_NAME.2), 3));
    h.refresh().await;
    h.engine.tick().await.unwrap();
    let name = h.want(&want.id).await.title.name;
    assert_eq!(name, "The Night Ferry", "refreshed");

    for (at, name) in [
        (15, "Night.Ferry.S01E02.1080p.WEB-DL-GROUP"),
        (30, "The.Night.Ferry.S01E03.1080p.WEB-DL-GROUP"),
    ] {
        feed.publish([release(name)]);
        h.engine.follow(start + at * 60).await;
        h.engine.tick().await.unwrap();
        assert_eq!(h.taken().last().unwrap(), name);
    }
    h.complete(2, video("Night.Ferry.S01E02"));
    h.complete(3, video("The.Night.Ferry.S01E03"));
    h.engine.tick().await.unwrap();
    assert_eq!(
        h.placed(),
        [
            first,
            folder.join("The Night Ferry - S01E02 [WEBDL-1080p].mkv"),
            folder.join("The Night Ferry - S01E03 [WEBDL-1080p].mkv"),
        ],
        "the new episodes"
    );
}

/// One Feed pass brings an upload of each of two missing episodes. Each gets
/// its own Job and both are placed, also when each episode's best upload is one the client
/// will not take.
#[tokio::test(start_paused = true)]
async fn one_feed_pass_with_two_episodes_starts_a_job_for_each() {
    const LANTERN_BAY: Show = ("Lantern Bay", 2022, 95_396);
    for bad_first in [false, true] {
        let feed = FakeFeed::new(true);
        let h = Harness::shows(&feed, season(LANTERN_BAY, 2));
        let start = common::now();
        h.engine.follow(start).await;
        h.add_show(LANTERN_BAY, Scope::default(), "hd").await;
        h.engine.pace_at(bowerbird_core::date::now_seconds()).await;
        h.engine.tick().await.unwrap();
        assert!(h.taken().is_empty(), "the search finds nothing");

        // With no target, the larger wins: the 1080p is each episode's best.
        let names = |resolution: &str| {
            [1, 2].map(|n| format!("Lantern.Bay.S01E0{n}.{resolution}.WEB-DL-GROUP"))
        };
        let mut uploads: Vec<Release> = (names("1080p").iter())
            .map(|name| sized(name, 2 * GB))
            .collect();
        if bad_first {
            for upload in &uploads {
                let refused = OperationError::new(ErrorKind::InvalidInput, "not a torrent");
                h.client.fail_adds_of(&upload.name, refused);
            }
            uploads.extend(names("720p").iter().map(|name| sized(name, GB)));
        }
        // A refused add sends its Job back to search, which finds the uploads too.
        feed.find(uploads.clone());
        feed.publish(uploads);
        h.engine.follow(start + 15 * 60).await;
        h.engine.tick().await.unwrap();
        let taken = h.taken();
        assert_eq!(taken.len(), if bad_first { 4 } else { 2 }, "{taken:?}");

        let (resolution, bytes) = if bad_first {
            ("720p", GB)
        } else {
            ("1080p", 2 * GB)
        };
        for (episode, name) in names(resolution).iter().enumerate() {
            let index = taken.iter().position(|taken| taken == name);
            let index = index.unwrap_or_else(|| panic!("{bad_first}: {name} not in {taken:?}"));
            let path = format!("/downloads/Lantern.Bay.S01E0{}.mkv", episode + 1);
            h.complete(index + 1, vec![file(&path, bytes)]);
        }
        h.engine.tick().await.unwrap();
        let mut placed = h.placed();
        placed.sort();
        let folder = h.path("films/Lantern Bay (2022)/Season 01");
        assert_eq!(
            placed,
            [1, 2].map(|n| folder.join(format!("Lantern Bay - S01E0{n} [WEBDL-{resolution}].mkv"))),
            "{bad_first}"
        );
    }
}

/// A whole season missing is one Job that asks for the season, takes the pack
/// over the singles, and places one file per episode.
#[tokio::test]
async fn a_season_pack_goes_from_want_to_three_placed_files() {
    let feed = FakeFeed::finding(vec![
        release("Severance.S01E01.1080p.WEB-DL-GROUP"),
        release("Severance.S01.720p.WEB-DL-GROUP"),
        release("Severance.S01E02.1080p.WEB-DL-GROUP"),
    ]);
    let h = Harness::shows(&feed, season(SEVERANCE, 3));
    let want = h.add_show(SEVERANCE, Scope::default(), "hd").await;

    h.engine.pace_at(bowerbird_core::date::now_seconds()).await;
    h.engine.tick().await.unwrap();
    let queries = feed.queries();
    assert_eq!(queries.len(), 1, "one search for the season: {queries:?}");
    assert_eq!((queries[0].season, queries[0].number), (Some(1), None));
    assert_eq!(h.taken(), ["Severance.S01.720p.WEB-DL-GROUP"]);

    let files = [
        "Severance.S01E01.mkv",
        "Severance.S01E02.mkv",
        "Severance.S01E03.mkv",
        "Sample/Severance.S01E01.sample.mkv",
    ];
    let files = files.map(|path| file(&format!("/downloads/Severance.S01/{path}"), 1000));
    h.complete(1, files.to_vec());
    h.engine.tick().await.unwrap();
    let folder = h.path("films/Severance (2022)/Season 01");
    assert_eq!(
        h.placed(),
        [1, 2, 3].map(|n| folder.join(format!("Severance - S01E0{n} [WEBDL-720p].mkv")))
    );
    assert_eq!(
        h.parts(&want.title.id).await,
        [1, 2, 3].map(|n| (1, n, PartState::Available))
    );
    assert_eq!(h.count("SELECT count(*) FROM media_file").await, 3);
    let state = h.want(&want.id).await.state;
    assert_eq!(state, WantState::MayReturn, "the show may get more");
}

/// `title_create` with the Tag `daily` gives the show that Tag as a person's, and its first search
/// asks for each episode by air date, never for the season. Each takes the Release dated
/// that day, though the stand-in Tracker answers both dates to each search.
#[tokio::test(start_paused = true)]
async fn a_show_added_tagged_daily_takes_the_release_dated_each_air_date() {
    const DATED: [&str; 2] = [
        "Night.Desk.Tonight.2024.03.02.1080p.WEB-DL-GROUP",
        "Night.Desk.Tonight.2024.03.01.1080p.WEB-DL-GROUP",
    ];
    let feed = FakeFeed::finding(DATED.map(release).to_vec());
    let metadata = source(
        ("Night Desk Tonight", 2019, 900_021),
        Some(ShowStatus::Continuing),
        &[(1, 1, Some("2024-03-01")), (1, 2, Some("2024-03-02"))],
    );
    let h = Harness::shows(&feed, metadata);
    let input = json!({
        "kind": "show", "name": "Night Desk Tonight", "year": 2019, "profile_id": "hd",
        "tags": ["daily"],
    });
    let added = h.call("title_create", input).await;
    let title_id: TitleId = serde_json::from_value(added["title"]["id"].clone()).unwrap();
    let tags = (h.store).call(move |c| bowerbird_wants::tag::list(c, &title_id));
    let tags = tags.await.unwrap();
    assert!(
        (tags.iter()).any(|t| t.tag.as_str() == "daily" && t.origin == TagOrigin::Added),
        "added: {tags:?}"
    );

    h.engine.pace_at(bowerbird_core::date::now_seconds()).await;
    h.engine.tick().await.unwrap();
    let queries = feed.queries();
    assert!(
        queries.iter().all(|query| query.season.is_none()),
        "searched: {queries:?}"
    );
    let mut dates: Vec<_> = queries.into_iter().map(|query| query.air_date).collect();
    dates.sort();
    assert_eq!(
        dates,
        [Some("2024-03-01".into()), Some("2024-03-02".into())],
        "searched"
    );
    let mut taken = h.taken();
    taken.sort();
    assert_eq!(taken, [DATED[1], DATED[0]], "taken");
}

/// One Download of real files under the Harness's directory, read by `HeaderReader`: the
/// first Job's steps, the cause of its Refusal if any, and the media files' `unchecked`.
async fn read_and_place(
    name: &str,
    bytes: &[u8],
    allow_unchecked_files: bool,
) -> (Vec<StepResult>, Option<String>, Vec<Option<String>>) {
    let mut h = Harness::over(indexers(vec![release(FILM)]));
    h.world.storage.allow_unchecked_files = allow_unchecked_files;
    h.plugins.container_reader = Arc::new(bowerbird_files::process::HeaderReader);
    h.restart();
    let path = h.path("downloads").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    let want_id = h.matched_want().await;
    let jobs = h.engine.search(want_id).await.unwrap();
    h.engine.tick().await.unwrap();
    let bytes = bytes.len() as u64;
    h.complete(1, vec![DownloadFile { path, bytes }]);
    h.engine.tick().await.unwrap();
    let (_, steps) = h.job(&jobs[0]).await;
    let (cause, unchecked) = h
        .store
        .call(|c| {
            let cause = c
                .query_row(
                    "SELECT json_extract(payload, '$.cause') FROM event
                     WHERE name = 'title.refused'",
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
            &include_bytes!("fixtures/recorded/sample-1m00s-1280x720.mkv")[..],
            "1 min",
        ),
        (
            "dune.avi",
            include_bytes!("fixtures/recorded/sample-1m04s-576x432.avi"),
            "1 min 4 secs",
        ),
    ];
    for (name, bytes, runs) in samples {
        let (steps, cause, placed) = read_and_place(name, bytes, false).await;
        let reason = format!("{name}: sample · runs {runs} · shortest 20 mins");
        assert_eq!(
            verify_step(&steps),
            (StepOutcome::Rejected, reason.as_str()),
            "{steps:#?}"
        );
        assert_eq!(cause.as_deref(), Some("sample"), "{name}");
        assert!(placed.is_empty(), "{name} was placed");
        // Its table marks the running time.
        let refuse = steps.iter().find(|step| step.step == "refuse").unwrap();
        let detail = serde_json::to_value(&refuse.detail).unwrap();
        assert_eq!(detail["compared"]["decided"], "running", "{detail}");
    }
    let film = include_bytes!("fixtures/ffmpeg/film-1h52m-1920x800.avi");
    let (steps, cause, placed) = read_and_place("Dune/dune.avi", film, false).await;
    assert_eq!(
        verify_step(&steps),
        (StepOutcome::Ok, "dune.avi: 1 hr 52 mins, 1920x800"),
        "{steps:#?}"
    );
    assert_eq!(
        (cause, placed),
        (None, vec![None]),
        "checked, so not marked"
    );
}

/// A disc image, or a container Bowerbird does not read (WMV, MPEG-PS):
/// `allow_unchecked_files` alone decides, and a placed one is marked on its media file.
#[tokio::test]
async fn an_unread_file_is_placed_only_when_the_setting_allows() {
    let container = "a container Bowerbird does not read";
    for (name, bytes, why, mark) in [
        ("dune.vob", &b"CD001"[..], "a disc image, not read", "disc"),
        ("dune.wmv", &[0x47; 188], container, "container"),
        ("dune.mpg", &[0x47; 188], container, "container"),
    ] {
        let path = format!("Dune/{name}");
        let (steps, cause, placed) = read_and_place(&path, bytes, false).await;
        assert_eq!(
            verify_step(&steps),
            (StepOutcome::Rejected, format!("{name}: {why}").as_str()),
            "refused by default: {steps:#?}"
        );
        assert_eq!(cause.as_deref(), Some("unchecked"), "{name}: by default");
        assert!(placed.is_empty(), "{name}: by default");

        let (steps, cause, placed) = read_and_place(&path, bytes, true).await;
        let reason = format!("{name}: {why}: only its size was checked");
        assert_eq!(
            verify_step(&steps),
            (StepOutcome::Ok, reason.as_str()),
            "allowed: {steps:#?}"
        );
        assert_eq!(cause, None, "{name}: allowed");
        assert_eq!(placed, [Some(mark.to_owned())], "{name}: allowed");
    }
}

/// An upgrade deletes only the Part's own file. A second film beside it stays on disk
/// and a `videos_beside` Warning names it. Dismissed, it shows again when the next file placed
/// leaves the same one beside it (7.6).
#[tokio::test]
async fn an_upgrade_beside_a_second_film_leaves_it_and_warns() {
    let next = "Dune.2021.1080p.WEB-DL.H264-NEXT";
    let mut h = Harness::over(indexers(vec![sized(FILM, 6 * GB)]));
    let (want, _) = h
        .matched_film("Dune", 2021, "up", PartState::Missing, None)
        .await;
    let library = h.path("films");
    let one = "Dune (2021)/Dune (2021) Part 1 [WEBDL-720p].mkv";
    let two = "Dune (2021)/Dune (2021) Part 2 [WEBDL-720p].mkv";
    h.held_720p(one).await;
    std::fs::write(library.join(two), b"720p").unwrap();
    // macOS keeps one beside each file on exFAT.
    let hidden = "Dune (2021)/._Dune (2021) Part 2 [WEBDL-720p].mkv";
    std::fs::write(library.join(hidden), b"attributes").unwrap();

    let title_id = want.title.id;
    let jobs = h.engine.search_title(title_id.clone()).await.unwrap();
    h.engine.tick().await.unwrap();
    h.complete(1, movie());
    h.engine.tick().await.unwrap();
    let (job, steps) = h.job(&jobs[0]).await;
    assert_eq!(job.state, JobState::Succeeded, "{steps:#?}");

    assert!(
        !library.join(one).exists(),
        "the one file of an unjoined part is retired"
    );
    assert!(library.join(two).exists(), "a film deleted");
    assert_eq!(
        h.live().await,
        ["films:Dune (2021)/Dune (2021) [WEBDL-1080p].mkv"],
        "the old file is no longer the part's"
    );
    let warnings = (h.store).call(|c| bowerbird_wants::warning::list(c));
    let warnings = warnings.await.unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:#?}");
    assert_eq!(warnings[0].kind, WarningKind::VideosBeside);
    let message = &warnings[0].message;
    assert!(
        message.contains("Dune (2021) Part 2 [WEBDL-720p].mkv"),
        "{message}"
    );
    assert!(!message.contains("._"), "a hidden file: {message}");
    assert_eq!(warnings[0].answers, [bowerbird_core::WarningAnswer::Keep]);

    let shown = async |h: &Harness| {
        let input = json!({ "dismissed": false });
        h.call("warning_list", input).await["total"].clone()
    };
    let dismiss = json!({ "warning_id": warnings[0].id });
    h.call("warning_dismiss", dismiss).await;
    assert_eq!(shown(&h).await, 0, "dismissed");
    h.finds(indexers(vec![sized(next, 7 * GB)]));
    h.call("title_list_releases", json!({ "title_id": title_id }))
        .await;
    let pick = json!({ "title_id": title_id, "release_name": next });
    h.call("title_set_pick", pick).await;
    h.engine.tick().await.unwrap();
    h.complete(2, movie());
    h.engine.tick().await.unwrap();
    assert_eq!(h.taken(), [FILM, next], "picked");
    assert_eq!(shown(&h).await, 1, "beside the next file too");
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

/// A search that asked no Indexer says so, not that nothing was on offer, in `title_read`
/// and as the reason `job_list` gives for the failed Job. A Tracker that failed is
/// not counted as asked.
#[tokio::test]
async fn a_miss_says_how_many_indexers_were_asked() {
    for (indexers, asked, words) in [
        (no_indexers(), 0, "No tracker"),
        (indexers(Vec::new()), 1, "Nothing found"),
        (three_trackers_down(1), 2, "Nothing found"),
        (
            three_trackers_down(3),
            0,
            "Not searched: tracker-a, tracker-b, tracker-c",
        ),
    ] {
        let h = Harness::over(indexers);
        let want_id = h.matched_want().await;
        let jobs = h.engine.search(want_id.clone()).await.unwrap();
        h.engine.tick().await.unwrap();

        let answer = h.call("title_read", json!({ "want_id": want_id })).await;
        let missed = &answer["want"]["missed"][0];
        assert_eq!(missed["releases"], 0, "{answer}");
        assert_eq!(missed["asked"], asked, "{answer}");
        assert_eq!(missed["lead"], words, "{answer}");
        let (_, steps) = h.job(&jobs[0]).await;
        let choose = steps.iter().rfind(|step| step.step == "choose").unwrap();
        assert_eq!(choose.reason, words);
        let detail = serde_json::to_value(&choose.detail).unwrap();
        assert_eq!(detail["missed"]["asked"], asked, "{detail}");
        let job = &h.call("job_list", json!({})).await["items"][0];
        assert_eq!(job["state"], "failed", "{job}");
        assert_eq!(job["last_step"]["reason"], words, "{job}");
        assert_eq!(job["last_step"]["detail"]["name"], "missed", "{job}");
    }
}

/// BEHAVIORS.md 7.3: a search that takes nothing leaves the film missing, and `title_read`
/// says how many Releases there were, why they were turned down, and what the best lacked.
#[tokio::test]
async fn a_miss_says_how_many_releases_why_and_what_the_best_lacked() {
    let found = ["Dune.2021.720p.WEB-DL-B", "Dune.2021.1080p.WEB-DL-B"];
    let uhd = json!({ "uhd": levels(&["2160p"]) });
    let h = Harness(Rig::with(World::new(), uhd, |plugins| {
        plugins.indexers = indexers(found.map(release).to_vec());
    }));
    let (want, _) = h
        .matched_film("Dune", 2021, "uhd", PartState::Missing, None)
        .await;
    h.engine.search(want.id.clone()).await.unwrap();
    h.engine.tick().await.unwrap();

    let state = h.part_state(&want.id).await;
    assert_eq!(state, PartState::Missing, "still looked for");
    let answer = h.call("title_read", json!({ "want_id": want.id })).await;
    assert_eq!(answer["want"]["state"], "missing", "{answer}");
    let missed = &answer["want"]["missed"][0];
    assert_eq!(missed["releases"], 2, "{answer}");
    assert_eq!(
        missed["causes"],
        json!([{ "ruled_out": "no_level", "rule": null, "releases": 2 }])
    );
    assert_eq!(missed["best"]["release_name"], found[1], "{missed}");
    assert_eq!(missed["best"]["lacked"], "no level for 1080p", "{missed}");
    assert_eq!(missed["lead"], "2 found, outside the profile", "{missed}");
}

/// With no Indexer, `title_search` starts no Job and says why, and `title_create`,
/// `title_list_wanted` and `title_read` say it before any search; with one, none of them does once
/// the Want is matched. Before, `title_create` says `not_matched`.
#[tokio::test]
async fn with_no_tracker_operations_say_why_nothing_is_searched() {
    for (indexers, why) in [
        (no_indexers(), json!("no_tracker")),
        (indexers(Vec::new()), Value::Null),
    ] {
        let h = Harness::over(indexers.clone());
        // Not `Rig::registry`, which answers that there is always an Indexer.
        let mut registry = bowerbird_core::Registry::default();
        let config = bowerbird_settings::testing::no_config(&h.store);
        bowerbird_engine::register(&mut registry, &h.engine, &h.store, &config).unwrap();
        bowerbird_wants::register(
            &mut registry,
            &h.store,
            &h.bus,
            &h.profiles,
            h.library_config.config(),
            &h.engine.served(),
            &bowerbird_engine::tracker_order_of(indexers),
            &bowerbird_wants::testing::default_languages(),
            &h.engine.ask_again_of(),
            &h.engine.match_at_of(),
            &h.engine.search_at_of(),
            &bowerbird_library::media_file::adopt_kept_of(h.library_config.clone()),
            &h.engine.pick_of(),
            &bowerbird_wants::testing::no_remove_refused(),
            &bowerbird_settings::testing::no_files(),
        )
        .unwrap();
        let call = async |name: &str, input: Value| common::call(&registry, name, input).await;
        let input = json!({"kind": "film", "name": "Arrival", "profile_id": "hd"});
        let added = call("title_create", input).await;
        let before_match = if why.is_null() {
            json!("not_matched")
        } else {
            why.clone()
        };
        assert_eq!(added["not_searched"], before_match, "{added}");

        let want_id = h.matched_want().await;
        let got = call("title_read", json!({ "want_id": want_id })).await;
        assert_eq!(got["want"]["not_searched"], why, "{got}");
        let listed = call("title_list_wanted", json!({})).await;
        let mut matched = (listed["items"].as_array().unwrap().iter())
            .filter(|want| want["matched"] == true)
            .peekable();
        assert!(matched.peek().is_some(), "{listed}");
        assert!(matched.all(|want| want["not_searched"] == why), "{listed}");

        let searched = call("title_search", json!({ "title_id": got["title"]["id"] })).await;
        assert_eq!(searched["not_searched"], why, "{searched}");
        let jobs = call("job_list", json!({})).await;
        assert_eq!(
            jobs["total"],
            u32::from(why.is_null()),
            "a job only with an indexer: {jobs}"
        );
    }
}

/// `download_list` pages, by name.
#[tokio::test]
async fn download_list_pages_by_name() {
    use bowerbird_core::plugin::{DownloadClient, FetchedLink, TorrentFile};
    let h = Harness::film();
    for name in ["C", "A", "B"] {
        let link = FetchedLink::Torrent(TorrentFile(Vec::new()));
        (h.client
            .add(&release(name), link, std::path::Path::new("/downloads"))
            .await)
            .unwrap();
    }
    let names = |listed: &Value| -> Vec<String> {
        (listed["items"].as_array().unwrap().iter())
            .map(|download| download["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let first = h.call("download_list", json!({"limit": 2})).await;
    assert_eq!(names(&first), ["A", "B"], "{first}");
    assert_eq!(
        (&first["total"], &first["next_offset"]),
        (&json!(3), &json!(2))
    );
    let page = json!({"limit": 2, "offset": 2});
    let last = h.call("download_list", page).await;
    assert_eq!(names(&last), ["C"], "{last}");
    assert_eq!(last["next_offset"], Value::Null);
}

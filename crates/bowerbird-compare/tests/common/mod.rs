//! A stand-in Sonarr and Radarr serving hand-written answers, and a store to poll into.
#![allow(dead_code, reason = "each test binary uses its part")]
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use axum::response::IntoResponse as _;
use bowerbird_compare::import::ImportSource;
use bowerbird_compare::{CompareRecord, CompareSettings, Connection, Poller};
use bowerbird_config::Live;
use bowerbird_config::SavedSettings;
use bowerbird_core::fake::{
    FakeContainerReader, FakeDownloadClient, FakeFeed, FakeMetadataSource, FakePlacer,
};
use bowerbird_core::id::{
    EventId, IndexerId, JobId, LibraryId, MediaPathId, ProfileId, ReleaseId, UserId,
};
use bowerbird_core::plugin::{IndexerProtocol, PartMetadata, TitleMetadata};
use bowerbird_core::store::Store;
use bowerbird_core::{
    CallContext, Caller, Event, EventBus, ExternalIds, Kind, Library, MediaPath, Mode, Quality,
    Registry, Scope, date,
};
use bowerbird_engine::{DownloadSettings, Engine, EngineSettings, Plugins, ScheduleSettings};
use bowerbird_http::HttpClient;
use bowerbird_http::testing::{Answer, Call, replay};
use bowerbird_library::LiveLibrary;
use bowerbird_profiles::Profiles;
use bowerbird_secrets::{SecretName, Secrets};
use serde_json::Value;
use tokio::time::Instant;

pub const KEY: &str = "hand-written-key";

/// The stand-in: which numbered answer it gives, and each history call's `date`.
#[derive(Clone, Default)]
pub struct StandIn {
    answer: Arc<AtomicUsize>,
    asked: Arc<Mutex<Vec<(String, String)>>>,
    /// How many history calls are still to answer 503. A count, not a time: under load a
    /// real socket's answer can come back after the paused clock moved on.
    down_tries: Arc<AtomicUsize>,
    /// When each history call came, answered or not.
    tried: Arc<Mutex<Vec<Instant>>>,
    /// History leaves out records before the asked `date`, as Sonarr and Radarr do. The
    /// hand-written answers' records predate any read, so it is off for them.
    since_date: Arc<AtomicBool>,
}

impl StandIn {
    pub async fn serve(&self) -> String {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hand-written");
        self.serve_from(dir).await
    }

    /// [`Self::serve`] from answers in `dir`, laid out as the hand-written ones.
    pub async fn serve_from(&self, dir: PathBuf) -> String {
        let this = self.clone();
        let answers = dir.clone();
        replay(dir, move |call| this.answer(&answers, call))
            .await
            .unwrap()
    }

    /// History leaves out records before the asked `date` from now on.
    pub fn since_date(&self) {
        self.since_date.store(true, Ordering::SeqCst);
    }

    /// `/<source>/api/v3/<endpoint>` is `<source>/<endpoint>.json`; history and the film
    /// list are numbered.
    fn answer(&self, dir: &Path, call: &Call) -> Answer {
        let key = call.headers.get("x-api-key").and_then(|k| k.to_str().ok());
        if key != Some(KEY) {
            return Answer::Made(StatusCode::UNAUTHORIZED.into_response());
        }
        let n = self.answer.load(Ordering::SeqCst);
        let name = match call.path.split('/').collect::<Vec<_>>().as_slice() {
            ["", source, "api", "v3", "history", "since"] => {
                self.tried.lock().unwrap().push(Instant::now());
                let down = self
                    .down_tries
                    .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1));
                if down.is_ok() {
                    return Answer::Made(StatusCode::SERVICE_UNAVAILABLE.into_response());
                }
                let asked = call.query.get("date").cloned().unwrap_or_default();
                self.asked
                    .lock()
                    .unwrap()
                    .push((source.to_string(), asked.clone()));
                let name = format!("{source}/history-{n}.json");
                if !self.since_date.load(Ordering::SeqCst) {
                    return Answer::Recorded(name, StatusCode::OK);
                }
                let from = date::seconds(&asked).unwrap();
                let records: Vec<Value> =
                    serde_json::from_slice(&std::fs::read(dir.join(&name)).unwrap()).unwrap();
                let since: Vec<Value> = records
                    .into_iter()
                    .filter(|record| {
                        record["date"]
                            .as_str()
                            .and_then(date::seconds)
                            .is_some_and(|at| at >= from)
                    })
                    .collect();
                return Answer::Made(axum::Json(since).into_response());
            }
            ["", "radarr", "api", "v3", "movie"] => format!("radarr/movie-{n}.json"),
            ["", source, "api", "v3", endpoint] => format!("{source}/{endpoint}.json"),
            _ => return Answer::Made(StatusCode::NOT_FOUND.into_response()),
        };
        Answer::Recorded(name, StatusCode::OK)
    }

    pub fn set(&self, n: usize) {
        self.answer.store(n, Ordering::SeqCst);
    }

    /// The next `tries` history calls answer 503.
    pub fn down_tries(&self, tries: usize) {
        self.down_tries.store(tries, Ordering::SeqCst);
    }

    pub fn tried(&self) -> Vec<Instant> {
        self.tried.lock().unwrap().clone()
    }

    pub fn asked(&self) -> Vec<(String, String)> {
        std::mem::take(&mut self.asked.lock().unwrap())
    }
}

pub struct World {
    _dirs: (tempfile::TempDir, tempfile::TempDir),
    pub store: Store,
    pub secrets: Secrets,
    pub bus: EventBus,
    pub importer: bowerbird_compare::import::Importer,
    http: HttpClient,
    /// Bowerbird's one Tracker, which every search finds `found` on.
    pub tracker: Arc<FakeFeed>,
    engine: Engine,
}

impl World {
    /// A Library with no Media path.
    pub fn new() -> Self {
        Self::with_media_path(None)
    }

    /// A Library whose one Media path, `films`, is `media_path` and takes films and shows.
    pub fn with_media_path(media_path: Option<PathBuf>) -> Self {
        let store_dir = tempfile::tempdir().unwrap();
        let store = bowerbird_titles::testing::store(&store_dir);
        let (secrets_dir, secrets) = bowerbird_secrets::testing::secrets_with(&[
            ("compare.sonarr.api_key", KEY),
            ("compare.radarr.api_key", KEY),
        ]);
        let http = HttpClient::new().unwrap();
        let bus = EventBus::default();
        let libraries = tokio::sync::watch::channel(library(media_path)).1;
        let live_library = LiveLibrary::new(libraries);
        let profiles = Profiles::shipped();
        let importer = bowerbird_compare::import::Importer::new(
            &http,
            &store,
            &bus,
            &profiles,
            &live_library,
            std::sync::Arc::new(bowerbird_core::fake::FakeContainerReader),
        );
        let tracker = FakeFeed::finding(Vec::new());
        let indexer: Arc<dyn IndexerProtocol> = tracker.clone();
        let indexers = BTreeMap::from([(IndexerId::new("tracker"), indexer)]);
        let client = Arc::new(FakeDownloadClient::default());
        let plugins = Plugins {
            metadata_source: Arc::new(FakeMetadataSource {
                titles: vec![lantern_bay()],
            }),
            indexers: Arc::new(move || indexers.clone()),
            profiles,
            download_client: Arc::new(move || Some(client.clone() as _)),
            former_client: Arc::new(|_, _| None),
            processor: None,
            container_reader: Arc::new(FakeContainerReader),
            placer: Arc::new(FakePlacer::default()),
            seeding_rules: Arc::new(|_| bowerbird_core::SeedingRule::UNMANAGED),
            cross_seeding: Arc::new(|_| None),
            hit_and_run_threshold: Arc::new(|_| None),
        };
        let engine = Engine::new(
            Live::fixed(EngineSettings::default()),
            Live::fixed(Default::default()),
            Live::fixed(Default::default()),
            Live::fixed(Default::default()),
            Live::fixed(Default::default()),
            Live::fixed(DownloadSettings::default()),
            Live::fixed(ScheduleSettings::default()),
            Live::fixed(Default::default()),
            store.clone(),
            bus.clone(),
            plugins,
            live_library,
            Default::default(),
            Mode::Shadow,
        );
        Self {
            _dirs: (store_dir, secrets_dir),
            store,
            secrets,
            bus,
            importer,
            http,
            tracker,
            engine,
        }
    }

    /// A poller over `sonarr` and `radarr`, either left out when `None`: a new build
    /// started on the same store.
    pub fn poller(&self, sonarr: Option<String>, radarr: Option<String>) -> Poller {
        self.saved_poller(sonarr, radarr).2
    }

    /// [`Self::poller`], and the settings a save changes under it.
    pub fn saved_poller(
        &self,
        sonarr: Option<String>,
        radarr: Option<String>,
    ) -> (tempfile::TempDir, SavedSettings, Poller) {
        let (dir, saved, live) = bowerbird_config::testing::started(&settings(sonarr, radarr));
        let poller = Poller::new(
            live,
            &self.http,
            &self.secrets,
            &self.store,
            &self.bus,
            self.importer.clone(),
            &self.engine,
            &Profiles::shipped(),
        );
        (dir, saved, poller)
    }

    /// The worker's next round: the look-ups that are due, then the searches. How many Jobs
    /// there are after it.
    pub async fn engine_round(&self) -> u32 {
        let now = date::now_seconds();
        self.engine.pace_at(now).await;
        self.store
            .call(|c| Ok(c.query_row("SELECT count(*) FROM job", [], |row| row.get(0))?))
            .await
            .unwrap()
    }

    /// `import_run`'s answer.
    pub async fn import_run(&self, input: Value) -> Value {
        let mut registry = Registry::default();
        bowerbird_compare::import::register(&mut registry, &self.importer).unwrap();
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, "import_run", input).await.unwrap()
    }

    /// `compare_list`'s answer over this store, with `sonarr` and `radarr` stored as for
    /// [`Self::poller`].
    pub async fn compare_list(&self, sonarr: Option<String>, radarr: Option<String>) -> Value {
        self.compare_list_with(sonarr, radarr, serde_json::json!({}))
            .await
    }

    /// [`Self::compare_list`] given `input`.
    pub async fn compare_list_with(
        &self,
        sonarr: Option<String>,
        radarr: Option<String>,
        input: Value,
    ) -> Value {
        let (_dir, _saved, live) = bowerbird_config::testing::started(&settings(sonarr, radarr));
        let mut registry = Registry::default();
        let engine_settings =
            bowerbird_config::Live::fixed(bowerbird_engine::EngineSettings::default());
        bowerbird_compare::register(
            &mut registry,
            live,
            &self.http,
            &self.secrets,
            &self.store,
            (
                &bowerbird_profiles::Profiles::shipped(),
                bowerbird_engine::decide_of(
                    self.store.clone(),
                    engine_settings.clone(),
                    bowerbird_config::Live::fixed(Default::default()),
                    bowerbird_config::Live::fixed(bowerbird_engine::MatchingSettings::default()),
                    std::sync::Arc::new(std::collections::BTreeMap::new),
                    bowerbird_profiles::Profiles::shipped().clone(),
                ),
                bowerbird_engine::tracker_order_of(std::sync::Arc::new(
                    std::collections::BTreeMap::new,
                )),
            ),
            (
                engine_settings,
                bowerbird_config::Live::fixed(Default::default()),
                bowerbird_config::Live::fixed(bowerbird_engine::MatchingSettings::default()),
            ),
        )
        .unwrap();
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, "compare_list", input).await.unwrap()
    }

    pub async fn kept(&self, source: ImportSource) -> Vec<(i64, CompareRecord)> {
        let store = self.store.clone();
        let call = move |c: &mut rusqlite::Connection| bowerbird_compare::list(c, source);
        store.call(call).await.unwrap()
    }

    /// The open Warnings, as `warning_list` serves each.
    pub async fn warnings(&self) -> Vec<Value> {
        let listed = self
            .store
            .call(|c| bowerbird_titles::warning::list(c))
            .await;
        let listed = listed.unwrap().into_iter();
        listed.map(|w| serde_json::to_value(w).unwrap()).collect()
    }

    pub async fn ids(&self, source: ImportSource) -> Vec<i64> {
        self.kept(source)
            .await
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }

    /// Bowerbird's one Tracker answered a poll of its Feed.
    pub async fn feed_read(&self) {
        let body = serde_json::json!({
            "indexer_id": "tracker", "failing": null, "failed_at": null, "failing_cause": null,
            "unanswered_since": null, "unanswered_at": null, "refused_since": null,
            "worked_at": "2026-12-16T14:49:28Z",
            "row": {
                "cursor": null, "polled_at": "2026-12-16T14:49:28Z", "error": null,
                "succeeded_at": "2026-12-16T14:49:28Z", "seen": 0, "matched": 0, "dropped": {},
                "gap_opened_at": null, "quota_resets_at": null, "waits_until": null,
                "missing_searched_at": null, "pages": 0,
            },
        });
        let call = move |c: &mut rusqlite::Connection| {
            let insert = "INSERT INTO feed (indexer_id, body) VALUES ('tracker', ?1)";
            Ok(c.execute(insert, [body.to_string()]).map(drop)?)
        };
        self.store.call(call).await.unwrap();
    }

    /// Whether `source`'s grabs are compared from some moment on.
    pub async fn compares(&self, source: ImportSource) -> bool {
        let call = move |c: &mut rusqlite::Connection| {
            let sql = "SELECT EXISTS (SELECT 1 FROM compare_from WHERE source = ?1)";
            Ok(c.query_row(sql, [source.as_str()], |row| row.get(0))?)
        };
        self.store.call(call).await.unwrap()
    }

    /// Runs `update` with `?1` two polls and a minute ago.
    pub async fn back_date(&self, update: &'static str) {
        let back = date::timestamp(date::now_seconds() - 31 * 60);
        let call = move |c: &mut rusqlite::Connection| Ok(c.execute(update, [back]).map(drop)?);
        self.store.call(call).await.unwrap();
    }

    /// A wanted film with a Shadow choice of `release` an hour ago.
    pub async fn shadowed_film(&self, name: &str, tmdb_id: u64, release: &str) {
        let (name, release) = (name.to_owned(), release.to_owned());
        let call = move |c: &mut rusqlite::Connection| {
            let input = bowerbird_titles::want::NewWant {
                kind: Kind::Film,
                name,
                year: None,
                ids: ExternalIds {
                    tmdb_id: Some(tmdb_id),
                    ..ExternalIds::default()
                },
                scope: Scope::default(),
                profile_id: ProfileId::new("1080p-compressed"),
            };
            let title = bowerbird_titles::want::add(c, &EventBus::default(), input, "test")
                .unwrap()
                .title;
            bowerbird_titles::want::film_part(c, &title.id).unwrap();
            let parts = bowerbird_titles::want::parts(c, &title.id).unwrap();
            let indexer_id = IndexerId::new("tracker");
            let event = Event::TitleShadowMatched {
                job_id: JobId::generate(),
                title,
                want_id: None,
                parts,
                release_id: ReleaseId::of(&indexer_id, &release),
                release_name: release,
                indexer_id,
                level_name: None,
                quality: Quality::default(),
                size: None,
                replaces: None,
            };
            c.execute(
                "INSERT INTO event (id, seq, happened_at, name, payload)
                 VALUES (?1, (SELECT coalesce(max(seq), 0) + 1 FROM event), ?2, ?3, ?4)",
                (
                    EventId::generate(),
                    date::timestamp(date::now_seconds() - 3600),
                    event.name(),
                    serde_json::to_string(&event).unwrap(),
                ),
            )?;
            Ok(())
        };
        self.store.call(call).await.unwrap();
    }

    pub async fn read_to(&self, source: ImportSource) -> i64 {
        let store = self.store.clone();
        let read_to: String = store
            .call(move |c| {
                Ok(c.query_row(
                    "SELECT read_to FROM compare_read WHERE source = ?1",
                    [source.as_str()],
                    |row| row.get(0),
                )?)
            })
            .await
            .unwrap();
        date::seconds(&read_to).unwrap()
    }
}

/// The film of the stand-in's first answer.
fn lantern_bay() -> TitleMetadata {
    TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(910_001),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata::default()],
        ..TitleMetadata::new(Kind::Film, "Lantern Bay", Some(2025))
    }
}

fn settings(sonarr: Option<String>, radarr: Option<String>) -> CompareSettings {
    let connection = |url: Option<String>, source: &str| Connection {
        api_key: url
            .as_ref()
            .map(|_| SecretName::try_new(format!("compare.{source}.api_key")).unwrap()),
        url,
    };
    CompareSettings {
        sonarr: connection(sonarr, "sonarr"),
        radarr: connection(radarr, "radarr"),
    }
}

pub fn at(timestamp: &str) -> i64 {
    date::seconds(timestamp).unwrap()
}

pub fn since(timestamp: &str) -> String {
    date::timestamp(at(timestamp) - 60)
}

/// A Library of one Media path, `films`, taking films and shows; none without a path.
fn library(media_path: Option<PathBuf>) -> Arc<BTreeMap<LibraryId, Library>> {
    let Some(path) = media_path else {
        return Arc::new(BTreeMap::new());
    };
    let library = Library {
        media_paths: vec![MediaPath {
            id: MediaPathId::new("films"),
            path,
            download_folder: None,
            films: true,
            shows: true,
            tags: Vec::new(),
        }],
    };
    Arc::new(BTreeMap::from([(LibraryId::new(Library::ID), library)]))
}

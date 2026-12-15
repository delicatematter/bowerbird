//! A stand-in Sonarr and Radarr serving hand-written answers, and a store to poll into.
#![allow(dead_code, reason = "each test binary uses its part")]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::StatusCode;
use axum::response::IntoResponse as _;
use bowerbird_compare::{CompareRecord, CompareSettings, Connection, Poller};
use bowerbird_core::id::{EventId, IndexerId, JobId, ProfileId, ReleaseId, UserId};
use bowerbird_core::{
    CallContext, Caller, Event, EventBus, ExternalIds, Kind, Quality, Registry, Scope, date,
};
use bowerbird_http::HttpClient;
use bowerbird_http::testing::{Answer, Call, replay};
use bowerbird_import::ImportSource;
use bowerbird_secrets::{SecretName, Secrets};
use bowerbird_settings::SavedSettings;
use bowerbird_store::Store;
use serde_json::Value;
use tokio::time::Instant;

pub const KEY: &str = "hand-written-key";

/// The stand-in: which numbered answer it gives, and each history call's `date`.
#[derive(Clone, Default)]
pub struct StandIn {
    answer: Arc<AtomicUsize>,
    asked: Arc<Mutex<Vec<(String, String)>>>,
    /// History calls answer 503 until then, on the test's clock.
    down_until: Arc<Mutex<Option<Instant>>>,
    /// When each history call came, answered or not.
    tried: Arc<Mutex<Vec<Instant>>>,
}

impl StandIn {
    pub async fn serve(&self) -> String {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hand-written");
        let this = self.clone();
        replay(dir, move |call| this.answer(call)).await.unwrap()
    }

    /// `/<source>/api/v3/<endpoint>` is `<source>/<endpoint>.json`; history and the film
    /// list are numbered.
    fn answer(&self, call: &Call) -> Answer {
        let key = call.headers.get("x-api-key").and_then(|k| k.to_str().ok());
        if key != Some(KEY) {
            return Answer::Made(StatusCode::UNAUTHORIZED.into_response());
        }
        let n = self.answer.load(Ordering::SeqCst);
        let name = match call.path.split('/').collect::<Vec<_>>().as_slice() {
            ["", source, "api", "v3", "history", "since"] => {
                let now = Instant::now();
                self.tried.lock().unwrap().push(now);
                if self
                    .down_until
                    .lock()
                    .unwrap()
                    .is_some_and(|until| now < until)
                {
                    return Answer::Made(StatusCode::SERVICE_UNAVAILABLE.into_response());
                }
                let asked = call.query.get("date").cloned().unwrap_or_default();
                self.asked.lock().unwrap().push((source.to_string(), asked));
                format!("{source}/history-{n}.json")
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

    /// History calls answer 503 for `down` from now.
    pub fn down_for(&self, down: Duration) {
        *self.down_until.lock().unwrap() = Some(Instant::now() + down);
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
    importer: bowerbird_import::Importer,
    http: HttpClient,
}

impl World {
    pub fn new() -> Self {
        let store_dir = tempfile::tempdir().unwrap();
        let store = bowerbird_wants::testing::store(&store_dir);
        let (secrets_dir, secrets) = bowerbird_secrets::testing::secrets_with(&[
            ("compare.sonarr.api_key", KEY),
            ("compare.radarr.api_key", KEY),
        ]);
        let http = HttpClient::new().unwrap();
        let bus = EventBus::default();
        let libraries = tokio::sync::watch::channel(Arc::new(BTreeMap::new())).1;
        let importer = bowerbird_import::Importer::new(
            &http,
            &store,
            &bus,
            &bowerbird_rules::Profiles::builtin(),
            &bowerbird_library::LibraryConfig::new(libraries),
        );
        Self {
            _dirs: (store_dir, secrets_dir),
            store,
            secrets,
            bus,
            importer,
            http,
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
        let (dir, saved, live) = bowerbird_settings::testing::started(&settings(sonarr, radarr));
        let poller = Poller::new(
            live,
            &self.http,
            &self.secrets,
            &self.store,
            &self.bus,
            self.importer.clone(),
        );
        (dir, saved, poller)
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
        let (_dir, _saved, live) = bowerbird_settings::testing::started(&settings(sonarr, radarr));
        let mut registry = Registry::default();
        let languages = Arc::new(|| vec![bowerbird_core::Language::Original]);
        bowerbird_compare::register(
            &mut registry,
            live,
            &self.http,
            &self.secrets,
            &self.store,
            &bowerbird_rules::Profiles::builtin(),
            languages,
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
        let listed = self.store.call(|c| bowerbird_wants::warning::list(c)).await;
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
            let input = bowerbird_wants::want::NewWant {
                kind: Kind::Film,
                name,
                year: None,
                ids: ExternalIds {
                    tmdb_id: Some(tmdb_id),
                    ..ExternalIds::default()
                },
                scope: Scope::default(),
                profile_id: ProfileId::new("1080p"),
            };
            let title = bowerbird_wants::want::add(c, &EventBus::default(), input, "test")
                .unwrap()
                .title;
            bowerbird_wants::want::film_part(c, &title.id).unwrap();
            let parts = bowerbird_wants::want::parts(c, &title.id).unwrap();
            let indexer_id = IndexerId::new("tracker");
            let event = Event::ReleaseShadowed {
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

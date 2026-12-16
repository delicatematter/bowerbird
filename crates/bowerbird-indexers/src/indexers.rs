use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use bowerbird_core::KindReceiver;
use bowerbird_core::config::{foreign_secrets, nests};
use bowerbird_core::id::{ConfigItemId, IndexerId, TrackerScriptId};
use bowerbird_core::plugin::IndexerProtocol;
use bowerbird_core::{ConfigKind, ErrorKind, OperationError, ValidationError};
use bowerbird_http::{HttpClient, RateLimitKey};
use bowerbird_script::{ScriptHost, ScriptLimits};
use bowerbird_secrets::{Plaintext, SecretName, Secrets};
use bowerbird_store::Store;

use crate::recent_responses::RecentResponses;
use crate::script_protocol::{ScriptIndexer, WithAccess, config_access};
use crate::sign_in::{SiteSessions, StandingDetail};
use crate::tracker::Tracker;
use crate::tracker_script::{IndexerScripts, TrackerScript, check_source};

type Built = BTreeMap<IndexerId, Arc<dyn IndexerProtocol>>;

/// The id of every Tracker item on disk, loaded or not. `None` (the folder cannot be read)
/// forgets no Site session. Blocks on file I/O.
pub type TrackersOnDisk = Arc<dyn Fn() -> Option<BTreeSet<IndexerId>> + Send + Sync>;

/// The Indexers in Config, each built with its script. Rebuilt only when a save
/// replaces the Indexers or the Indexer scripts, so a search does not compile scripts.
pub struct Indexers {
    config: KindReceiver<Tracker>,
    scripts: IndexerScripts,
    host: Arc<ScriptHost>,
    http: HttpClient,
    secrets: Secrets,
    built: Mutex<Option<BuiltFrom>>,
    responses: RecentResponses,
    sessions: SiteSessions,
    store: Store,
}

struct BuiltFrom {
    items: Arc<BTreeMap<IndexerId, Tracker>>,
    scripts: Arc<BTreeMap<TrackerScriptId, TrackerScript>>,
    indexers: Built,
}

impl Indexers {
    /// Applies each Indexer's `rate_limit` now and, under a runtime, after every save: a
    /// grab fetches its link through that limit without building an Indexer (#201).
    pub fn new(
        config: KindReceiver<Tracker>,
        scripts: IndexerScripts,
        host: Arc<ScriptHost>,
        http: HttpClient,
        secrets: Secrets,
        store: Store,
        files: TrackersOnDisk,
    ) -> Self {
        // Seen before the apply below reads them: else a value it already applied wakes the
        // follower, which forgets Site sessions a second time at start (#2045).
        let mut followed = config.clone();
        followed.mark_unchanged();
        let mut script_config = scripts.config().clone();
        script_config.mark_unchanged();
        let items = Arc::clone(&config.borrow());
        let applied = apply_rate_limits(&http, &BTreeSet::new(), &items, &scripts);
        let sessions = SiteSessions::new(store.clone(), secrets.clone());
        // `app` also runs in plain tests, outside any runtime.
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(follow_config(
                followed,
                script_config,
                scripts.clone(),
                http.clone(),
                sessions.clone(),
                files,
                applied,
            ));
        }
        Self {
            config,
            scripts,
            host,
            http,
            secrets,
            built: Mutex::new(None),
            responses: RecentResponses::default(),
            sessions,
            store,
        }
    }

    pub fn indexers(&self) -> Built {
        let items = Arc::clone(&self.config.borrow());
        let scripts = Arc::clone(&self.scripts.config().borrow());
        // A poisoned lock only loses the cache: build afresh and leave it.
        let Ok(mut built) = self.built.lock() else {
            return self.build(&items);
        };
        if let Some(cached) = built.as_ref()
            && Arc::ptr_eq(&cached.items, &items)
            && Arc::ptr_eq(&cached.scripts, &scripts)
        {
            return cached.indexers.clone();
        }
        // Built under the lock; fine only while building does no I/O and compiling each
        // script stays cheap.
        let indexers = self.build(&items);
        *built = Some(BuiltFrom {
            items,
            scripts,
            indexers: indexers.clone(),
        });
        indexers
    }

    /// An off Tracker is left out, so nothing the engine runs can call it.
    fn build(&self, items: &BTreeMap<IndexerId, Tracker>) -> Built {
        let mut indexers = Built::new();
        for (id, indexer) in items.iter().filter(|(_, indexer)| indexer.site.on) {
            match self.script_indexer(id, indexer) {
                Ok(built) => {
                    indexers.insert(id.clone(), Arc::new(built));
                }
                Err(error) => tracing::warn!(indexer_id = %id, %error, "skipping an Indexer"),
            }
        }
        indexers
    }

    /// The Indexer's Config item.
    pub fn get(&self, id: &IndexerId) -> Option<Tracker> {
        self.config.borrow().get(id).cloned()
    }

    pub fn items(&self) -> Arc<BTreeMap<IndexerId, Tracker>> {
        Arc::clone(&self.config.borrow())
    }

    pub fn http(&self) -> &HttpClient {
        &self.http
    }

    pub fn responses(&self) -> &RecentResponses {
        &self.responses
    }

    pub fn scripts(&self) -> &IndexerScripts {
        &self.scripts
    }

    pub(crate) fn store(&self) -> &Store {
        &self.store
    }

    /// What every script call runs under.
    pub fn script_limits(&self) -> &ScriptLimits {
        self.host.limits()
    }

    /// The host every Indexer script runs on, with its limits.
    pub fn host(&self) -> &Arc<ScriptHost> {
        &self.host
    }

    /// Config loads an Indexer only once its Secrets are set; one deleted since is
    /// refused here.
    fn secret(&self, name: &SecretName) -> Result<Plaintext, OperationError> {
        self.secrets.get(name).ok_or_else(|| {
            OperationError::new(ErrorKind::InvalidInput, format!("Secret {name} is not set"))
                .with_hint("settings_save's `secrets` sets it")
        })
    }

    /// Its Site session, without calling the site. Settles it as a poll would, which may
    /// delete a stored hold made with another Access.
    pub(crate) async fn standing(&self, id: &IndexerId, indexer: &Tracker) -> StandingDetail {
        let Some(script) = self.scripts.get(&indexer.script) else {
            return StandingDetail::None;
        };
        let Some(values) = (indexer.site.access.iter())
            .map(|(access, name)| Some((access.clone(), self.secrets.get(name)?)))
            .collect::<Option<BTreeMap<String, Plaintext>>>()
        else {
            return StandingDetail::None;
        };
        let access = config_access(&values);
        if script.signs_in() {
            self.sessions.standing(id, &access).await
        } else {
            self.sessions.key_standing(id, &access)
        }
    }

    pub(crate) fn sessions(&self) -> &SiteSessions {
        &self.sessions
    }

    pub fn script_indexer(
        &self,
        id: &IndexerId,
        indexer: &Tracker,
    ) -> Result<ScriptIndexer, OperationError> {
        let script_id = &indexer.script;
        let script = self.scripts.get(script_id).ok_or_else(|| {
            OperationError::new(
                ErrorKind::NotFound,
                format!("no Tracker script {script_id}"),
            )
        })?;
        self.built_with(id, indexer, script)
    }

    /// `indexer_test`'s Indexer for one call: the unsaved `item` and `script`, each else
    /// the saved one's, under the limits a saved Indexer `id` has. It reads one page, names
    /// only Secrets under `tracker.<id>.`, and keeps the saved Indexer's Rate limit; with
    /// none saved, the item's, else the script's, applies to `id` from now on. `Ok(Err)`
    /// holds why the unsaved parts would not save.
    pub fn unsaved(
        &self,
        id: &IndexerId,
        item: Option<Tracker>,
        script: Option<TrackerScript>,
    ) -> Result<Result<ScriptIndexer, Vec<ValidationError>>, OperationError> {
        let saved = self.get(id);
        let mut errors = Vec::new();
        if let Some(item) = &item {
            errors.extend((item.validate().into_iter()).map(|error| {
                ValidationError::new(format!("tracker.{}", error.field), error.message)
            }));
            let config_id = ConfigItemId::from(id.clone());
            errors.extend(foreign_secrets(
                Tracker::KEY,
                &config_id,
                (item.site.access.iter())
                    .map(|(access, name)| (format!("tracker.site.access.{access}"), name.as_str())),
            ));
            if saved.is_none()
                && let Some(other) = (self.items().keys())
                    .find(|other| nests(&ConfigItemId::from((*other).clone()), &config_id))
            {
                errors.push(ValidationError::new(
                    "indexer_id",
                    format!("nests with Tracker {other}: pick one that does not"),
                ));
            }
        }
        let Some(mut item) = item.or_else(|| saved.clone()) else {
            return Err(
                OperationError::new(ErrorKind::NotFound, format!("no Tracker {id}"))
                    .with_hint("give tracker, an unsaved Tracker item, to test one not in Config"),
            );
        };
        let script = match script {
            Some(script) => {
                errors.extend(script.validate());
                errors.extend(check_source(&self.host, &script));
                script
            }
            None => self.scripts.get(&item.script).ok_or_else(|| {
                OperationError::new(
                    ErrorKind::NotFound,
                    format!("no Tracker script {}", item.script),
                )
                .with_hint("give script, an unsaved one, or name one tracker_list shows")
            })?,
        };
        for name in script.missing_access(|name| item.site.access.contains_key(name)) {
            errors.push(ValidationError::new(
                format!("tracker.site.access.{name}"),
                "the script needs it: name a Secret",
            ));
        }
        if !errors.is_empty() {
            return Ok(Err(errors));
        }
        item.searching.max_pages = 1;
        // Read again: a save since `saved` owns the limit now.
        if self.get(id).is_none() {
            let key = RateLimitKey::Indexer(id.clone());
            (self.http).set_rate_limit(&key, item.rate_limit.or(script.rate_limit));
        }
        self.built_with(id, &item, script).map(Ok)
    }

    fn built_with(
        &self,
        id: &IndexerId,
        indexer: &Tracker,
        script: TrackerScript,
    ) -> Result<ScriptIndexer, OperationError> {
        let values = indexer
            .site
            .access
            .iter()
            .map(|(access, name)| Ok((access.clone(), self.secret(name)?)))
            .collect::<Result<BTreeMap<String, Plaintext>, OperationError>>()?;
        // Every Site request and link fetch goes out through the ScriptIndexer's client.
        let http = match &indexer.site.proxy {
            Some(proxy) => self.http.through(proxy)?,
            None => self.http.clone(),
        };
        let with_access = WithAccess {
            id: id.clone(),
            indexer: indexer.clone(),
            values,
        };
        ScriptIndexer::new(
            with_access,
            script,
            Arc::clone(&self.host),
            http,
            self.responses.clone(),
            self.sessions.clone(),
        )
    }
}

/// Applies the Rate limits again whenever the Indexers or the Indexer scripts change, and
/// drops the Site session of each Tracker whose file is gone, now and after each change.
/// A file that fails to load keeps its session (#1993).
async fn follow_config(
    mut config: KindReceiver<Tracker>,
    mut script_config: KindReceiver<TrackerScript>,
    scripts: IndexerScripts,
    http: HttpClient,
    sessions: SiteSessions,
    files: TrackersOnDisk,
    mut applied: BTreeSet<IndexerId>,
) {
    forget_removed(&sessions, &files).await;
    loop {
        // Scripts whose sender is gone only stop being followed.
        let changed = tokio::select! {
            changed = config.changed() => changed.is_ok(),
            Ok(()) = script_config.changed() => true,
        };
        if !changed {
            return;
        }
        script_config.mark_unchanged();
        let items = Arc::clone(&config.borrow_and_update());
        applied = apply_rate_limits(&http, &applied, &items, &scripts);
        forget_removed(&sessions, &files).await;
    }
}

async fn forget_removed(sessions: &SiteSessions, files: &TrackersOnDisk) {
    let files = Arc::clone(files);
    match tokio::task::spawn_blocking(move || files()).await {
        Ok(Some(on_disk)) => sessions.forget_all_but(on_disk).await,
        Ok(None) => {}
        Err(error) => tracing::warn!(%error, "tracker items unreadable"),
    }
}

/// Each Indexer's own Rate limit, else its script's; a removed Indexer goes back to the
/// default.
fn apply_rate_limits(
    http: &HttpClient,
    applied: &BTreeSet<IndexerId>,
    items: &BTreeMap<IndexerId, Tracker>,
    scripts: &IndexerScripts,
) -> BTreeSet<IndexerId> {
    for id in applied.iter().filter(|id| !items.contains_key(*id)) {
        http.set_rate_limit(&RateLimitKey::Indexer(id.clone()), None);
    }
    for (id, indexer) in items {
        let script = || scripts.get(&indexer.script)?.rate_limit;
        let rate_limit = indexer.rate_limit.or_else(script);
        http.set_rate_limit(&RateLimitKey::Indexer(id.clone()), rate_limit);
    }
    items.keys().cloned().collect()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bowerbird_http::RateLimit;
    use bowerbird_script::ScriptLimits;
    use tokio::sync::watch;

    use super::*;
    use crate::tracker::{Searching, Site};

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("bowerbird.db"), &[crate::TABLES]).unwrap();
        (dir, store)
    }

    fn scripts() -> IndexerScripts {
        IndexerScripts::new(watch::channel(Arc::new(BTreeMap::new())).1)
    }

    fn host() -> Arc<ScriptHost> {
        Arc::new(ScriptHost::new(ScriptLimits::default()))
    }

    #[test]
    fn an_apply_reaches_the_next_search() {
        let (config, receiver) = watch::channel(Arc::new(BTreeMap::new()));
        let (_db, store) = store();
        let indexers = Indexers::new(
            receiver,
            scripts(),
            host(),
            HttpClient::new().unwrap(),
            bowerbird_secrets::testing::secrets().1,
            store,
            Arc::new(|| None),
        );
        assert!(indexers.indexers().is_empty());

        let indexer = Tracker {
            site: Site {
                on: true,
                url: "https://tracker-one.example/".to_owned(),
                proxy: None,
                access: BTreeMap::new(),
            },
            script: TrackerScriptId::new("tracker_one"),
            rate_limit: None,
            seeding: None,
            searching: Searching {
                max_pages: 1,
                ..Searching::default()
            },
        };
        let id = IndexerId::new("one");
        config.send_replace(Arc::new(BTreeMap::from([(id.clone(), indexer.clone())])));
        assert_eq!(indexers.indexers().keys().collect::<Vec<_>>(), [&id]);

        let mut off = indexer;
        off.site.on = false;
        config.send_replace(Arc::new(BTreeMap::from([(id.clone(), off)])));
        assert!(
            indexers.indexers().is_empty(),
            "an off Tracker is not built"
        );
        assert!(indexers.get(&id).is_some(), "it stays in Config");
    }

    /// Tracker One's: 5 calls at once, 100 in an hour, and the 101st waits for the next.
    #[tokio::test(start_paused = true)]
    async fn an_indexer_without_a_rate_limit_takes_its_scripts_100_an_hour() {
        let indexer: Tracker = serde_json::from_value(serde_json::json!({
            "script": "tracker_one", "site": {"url": "https://tracker-one.example/"},
        }))
        .unwrap();
        let id = IndexerId::new("one");
        let http = HttpClient::new().unwrap();
        let (_config, receiver) = watch::channel(Arc::new(BTreeMap::from([(id.clone(), indexer)])));
        let (_db, store) = store();
        let _indexers = Indexers::new(
            receiver,
            scripts(),
            host(),
            http.clone(),
            bowerbird_secrets::testing::secrets().1,
            store,
            Arc::new(|| None),
        );
        let key = RateLimitKey::Indexer(id);
        let hour = Duration::from_secs(60 * 60);
        let start = tokio::time::Instant::now();
        for _ in 0..5 {
            let _ = http.turn(&key).await.unwrap();
        }
        assert_eq!(start.elapsed(), Duration::ZERO, "the burst waited");
        for _ in 5..100 {
            let _ = http.turn(&key).await.unwrap();
        }
        assert!(start.elapsed() < hour, "100 in {:?}", start.elapsed());
        let _ = http.turn(&key).await.unwrap();
        assert!(
            start.elapsed() >= hour,
            "the 101st at {:?}",
            start.elapsed()
        );
    }

    /// No search runs: a grab after a restart or a save must see the Indexer's limit.
    #[tokio::test]
    async fn each_apply_sets_the_rate_limits_without_a_search() {
        let own = RateLimit::per_minute(2, 1);
        let id = IndexerId::new("one");
        let key = RateLimitKey::Indexer(id.clone());
        let config = |rate_limit: Option<RateLimit>| {
            let indexer = Tracker {
                site: Site {
                    on: true,
                    url: "https://tracker-one.example/".to_owned(),
                    proxy: None,
                    access: BTreeMap::new(),
                },
                script: TrackerScriptId::new("tracker_one"),
                rate_limit,
                seeding: None,
                searching: Searching {
                    max_pages: 1,
                    ..Searching::default()
                },
            };
            Arc::new(BTreeMap::from([(id.clone(), indexer)]))
        };
        let http = HttpClient::new().unwrap();
        let (sender, receiver) = watch::channel(config(Some(own)));
        let scripts = scripts();
        let (_db, store) = store();
        let _indexers = Indexers::new(
            receiver,
            scripts.clone(),
            host(),
            http.clone(),
            bowerbird_secrets::testing::secrets().1,
            store,
            Arc::new(|| None),
        );
        assert_eq!(http.rate_limit(&key), own, "at load");

        let script = scripts
            .get(&TrackerScriptId::new("tracker_one"))
            .and_then(|script| script.rate_limit)
            .unwrap();
        for (step, items, expected) in [
            ("unset", config(None), script),
            ("set again", config(Some(own)), own),
            ("removed", Arc::new(BTreeMap::new()), RateLimit::INDEXER),
        ] {
            sender.send_replace(items);
            let applied = tokio::time::timeout(Duration::from_secs(5), async {
                while http.rate_limit(&key) != expected {
                    tokio::task::yield_now().await;
                }
            })
            .await;
            assert!(applied.is_ok(), "{step}: {:?}", http.rate_limit(&key));
        }
    }

    #[test]
    fn an_unchanged_config_keeps_its_indexer_until_the_next_apply() {
        let indexer = Tracker {
            site: Site {
                on: true,
                url: "https://tracker-one.example/".to_owned(),
                proxy: None,
                access: BTreeMap::new(),
            },
            script: TrackerScriptId::new("tracker_one"),
            rate_limit: None,
            seeding: None,
            searching: Searching {
                max_pages: 1,
                ..Searching::default()
            },
        };
        let id = IndexerId::new("one");
        let items = || Arc::new(BTreeMap::from([(id.clone(), indexer.clone())]));
        let (config, receiver) = watch::channel(items());
        let (_db, store) = store();
        let indexers = Indexers::new(
            receiver,
            scripts(),
            host(),
            HttpClient::new().unwrap(),
            bowerbird_secrets::testing::secrets().1,
            store,
            Arc::new(|| None),
        );

        let first = indexers.indexers();
        assert!(Arc::ptr_eq(&first[&id], &indexers.indexers()[&id]));
        config.send_replace(items());
        assert!(!Arc::ptr_eq(&first[&id], &indexers.indexers()[&id]));
    }
}

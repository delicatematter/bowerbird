use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use crate::script::{ScriptHost, ScriptLimits};
use bowerbird_core::config::{foreign_secrets, nests};
use bowerbird_core::id::{AdapterId, ConfigItemId, IndexerId};
use bowerbird_core::plugin::IndexerProtocol;
use bowerbird_core::store::Store;
use bowerbird_core::{Access, KindReceiver};
use bowerbird_core::{
    ConfigKind, ErrorKind, FieldCause, Kind, OperationError, Percent, ValidationError,
};
use bowerbird_http::{HttpClient, RateLimitKey};
use bowerbird_secrets::{Plaintext, SecretName, SecretUse, Secrets};
use url::Url;

use crate::adapter::{Adapters, check_source};
use crate::adapter_config::Adapter;
use crate::listing::Hosts;
use crate::recent_responses::{RecentResponse, RecentResponses};
use crate::script_protocol::{AdapterIndexer, WithAccess, config_access};
use crate::sign_in::{SiteSessions, StandingDetail};
use crate::tracker_config::Tracker;

type Built = BTreeMap<IndexerId, Arc<dyn IndexerProtocol>>;

/// The id of every Tracker item on disk, loaded or not. `None` (the folder cannot be read)
/// forgets no Site session. Blocks on file I/O.
pub type TrackersOnDisk = Arc<dyn Fn() -> Option<BTreeSet<IndexerId>> + Send + Sync>;

/// The Indexers in Config, each built with its Adapter. Rebuilt only when a save
/// replaces the Indexers or the Adapters, so a search does not compile Adapters.
pub struct Indexers {
    config: KindReceiver<Tracker>,
    adapters: Adapters,
    host: Arc<ScriptHost>,
    http: HttpClient,
    secrets: Secrets,
    built: Mutex<Option<BuiltFrom>>,
    responses: RecentResponses,
    sessions: SiteSessions,
    /// Of an `indexer_test` with values, hosts or an Adapter its saved Tracker lacks.
    test_sessions: SiteSessions,
    store: Store,
}

/// What a Tracker's calls reach its site with. Once it changes, what earlier calls came to says
/// nothing of the Tracker.
#[derive(Clone, PartialEq, Eq)]
pub struct CalledWith {
    url: String,
    proxy: Option<String>,
    adapter: AdapterId,
    variables: BTreeMap<String, String>,
    access: Access,
}

struct BuiltFrom {
    items: Arc<BTreeMap<IndexerId, Tracker>>,
    adapters: Arc<BTreeMap<AdapterId, Adapter>>,
    indexers: Built,
}

impl Indexers {
    /// Applies each Indexer's `rate_limit` now and, under a runtime, after every save: a
    /// grab fetches its link through that limit without building an Indexer.
    pub fn new(
        config: KindReceiver<Tracker>,
        adapters: Adapters,
        host: Arc<ScriptHost>,
        http: HttpClient,
        secrets: Secrets,
        store: Store,
        files: TrackersOnDisk,
    ) -> Self {
        // Seen before the apply below reads them: else a value it already applied wakes the
        // follower, which forgets Site sessions a second time at start.
        let mut followed = config.clone();
        followed.mark_unchanged();
        let mut adapter_config = adapters.config().clone();
        adapter_config.mark_unchanged();
        let items = Arc::clone(&config.borrow());
        let applied = apply_rate_limits(&http, &BTreeSet::new(), &items, &adapters);
        let sessions = SiteSessions::new(store.clone(), secrets.clone());
        let test_sessions = sessions.apart();
        // `app` also runs in plain tests, outside any runtime.
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(follow_config(
                followed,
                adapter_config,
                adapters.clone(),
                http.clone(),
                [sessions.clone(), test_sessions.clone()],
                files,
                applied,
            ));
        }
        Self {
            config,
            adapters,
            host,
            http,
            secrets,
            built: Mutex::new(None),
            responses: RecentResponses::default(),
            sessions,
            test_sessions,
            store,
        }
    }

    pub fn indexers(&self) -> Built {
        let items = Arc::clone(&self.config.borrow());
        let adapters = Arc::clone(&self.adapters.config().borrow());
        // A poisoned lock only loses the cache: build afresh and leave it.
        let Ok(mut built) = self.built.lock() else {
            return self.build(&items);
        };
        if let Some(cached) = built.as_ref()
            && Arc::ptr_eq(&cached.items, &items)
            && Arc::ptr_eq(&cached.adapters, &adapters)
        {
            return cached.indexers.clone();
        }
        // Built under the lock; fine only while building does no I/O and compiling each
        // Adapter stays cheap.
        let indexers = self.build(&items);
        *built = Some(BuiltFrom {
            items,
            adapters,
            indexers: indexers.clone(),
        });
        indexers
    }

    /// An off Tracker is left out, so nothing the engine runs can call it.
    fn build(&self, items: &BTreeMap<IndexerId, Tracker>) -> Built {
        let mut indexers = Built::new();
        for (id, indexer) in items.iter().filter(|(_, indexer)| indexer.enabled) {
            match self.adapter_indexer(id, indexer) {
                Ok(built) => {
                    indexers.insert(id.clone(), Arc::new(built));
                }
                Err(error) => tracing::warn!(indexer_id = %id, %error, "skipping an indexer"),
            }
        }
        indexers
    }

    /// The Indexer's Config item.
    pub fn get(&self, id: &IndexerId) -> Option<Tracker> {
        self.config.borrow().get(id).cloned()
    }

    /// The share past which the Tracker's downloads must finish, its own, else its Adapter's,
    /// and its name; `None` when they may always be canceled.
    pub fn hit_and_run_threshold(&self, id: &IndexerId) -> Option<(Percent, String)> {
        let tracker = self.get(id)?;
        let adapters = || self.adapters().get(&tracker.adapter)?.hit_and_run_threshold;
        let at = tracker.hit_and_run_threshold.or_else(adapters)?;
        Some((at, self.name(id, &tracker)))
    }

    /// Each Tracker's points for Titles of `kind`, on or off, where they are not 0.
    pub fn points(&self, kind: Kind) -> HashMap<IndexerId, i64> {
        (self.items().iter())
            .map(|(id, tracker)| (id.clone(), tracker.points(kind)))
            .filter(|(_, points)| *points != 0)
            .collect()
    }

    /// What pages call the Tracker: its own name, else its Adapter's, else its id.
    pub fn name(&self, id: &IndexerId, tracker: &Tracker) -> String {
        let adapters = || self.adapters().get(&tracker.adapter)?.name;
        (tracker.name.clone().or_else(adapters)).unwrap_or_else(|| id.to_string())
    }

    pub fn items(&self) -> Arc<BTreeMap<IndexerId, Tracker>> {
        Arc::clone(&self.config.borrow())
    }

    /// The Trackers naming the Adapter, on or off.
    pub fn used_by(&self, adapter: &AdapterId) -> Vec<IndexerId> {
        (self.items().iter())
            .filter(|(_, tracker)| tracker.adapter == *adapter)
            .map(|(tracker, _)| tracker.clone())
            .collect()
    }

    pub fn http(&self) -> &HttpClient {
        &self.http
    }

    pub fn responses(&self) -> &RecentResponses {
        &self.responses
    }

    /// Its Recent Site responses, newest first, marked against a saved Tracker's Access as it
    /// is now.
    pub(crate) fn recent(&self, id: &IndexerId) -> Vec<RecentResponse> {
        if let Some(tracker) = self.get(id)
            && let Ok(built) = self.adapter_indexer(id, &tracker)
        {
            built.mark_recent();
        }
        self.responses.of(id)
    }

    /// One of its [`Self::recent`] answers, 0 the newest.
    pub(crate) fn recent_at(
        &self,
        id: &IndexerId,
        index: usize,
    ) -> Result<RecentResponse, OperationError> {
        (self.recent(id).into_iter().nth(index)).ok_or_else(|| {
            OperationError::new(
                ErrorKind::NotFound,
                format!("no recent answer {index} of tracker {id}"),
            )
            .with_hint("indexer_response lists them, 0 the newest")
        })
    }

    pub fn adapters(&self) -> &Adapters {
        &self.adapters
    }

    pub(crate) fn store(&self) -> &Store {
        &self.store
    }

    /// What every Adapter call runs under.
    pub fn script_limits(&self) -> &ScriptLimits {
        self.host.limits()
    }

    /// The host every Adapter runs on, with its limits.
    pub fn host(&self) -> &Arc<ScriptHost> {
        &self.host
    }

    /// Config loads an Indexer only once its Secrets are set; one deleted since is
    /// refused here.
    fn secret(&self, id: &IndexerId, name: &SecretName) -> Result<Plaintext, OperationError> {
        let by = SecretUse::item(Tracker::KEY, id.clone());
        self.secrets.get(name, by).ok_or_else(|| {
            OperationError::new(ErrorKind::InvalidInput, format!("Secret {name} is not set"))
                .with_hint("settings_save's `secrets` sets it")
        })
    }

    /// Its Site session, without calling the site. Settles it as a poll would, which may
    /// delete a stored hold made with another Access.
    pub(crate) async fn standing(&self, id: &IndexerId, indexer: &Tracker) -> StandingDetail {
        let Some(adapter) = self.adapters.get(&indexer.adapter) else {
            return StandingDetail::None;
        };
        let Some(values) = (indexer.access.iter())
            .map(|(access, name)| Some((access.clone(), self.secrets.peek(name)?)))
            .collect::<Option<BTreeMap<String, Plaintext>>>()
        else {
            return StandingDetail::None;
        };
        let access = config_access(&values);
        if adapter.signs_in() {
            self.sessions.standing(id, &access, &indexer.adapter).await
        } else {
            self.sessions.key_standing(id, &access)
        }
    }

    /// What each Tracker that is on calls its site with.
    pub fn called_with(&self) -> BTreeMap<IndexerId, CalledWith> {
        (self.items().iter())
            .filter(|(_, tracker)| tracker.enabled)
            .map(|(id, tracker)| {
                let values = (tracker.access.iter())
                    .filter_map(|(access, name)| Some((access.clone(), self.secrets.peek(name)?)))
                    .collect();
                let with = CalledWith {
                    url: tracker.url.clone(),
                    proxy: tracker.proxy.clone(),
                    adapter: tracker.adapter.clone(),
                    variables: tracker.variables.clone(),
                    access: config_access(&values),
                };
                (id.clone(), with)
            })
            .collect()
    }

    pub(crate) fn sessions(&self) -> &SiteSessions {
        &self.sessions
    }

    /// Bowerbird is stopping: a sign-in the stop cuts off records nothing. A proxy going
    /// down with us is not the site failing to answer.
    pub fn stop(&self) {
        self.sessions.stop();
    }

    pub fn adapter_indexer(
        &self,
        id: &IndexerId,
        indexer: &Tracker,
    ) -> Result<AdapterIndexer, OperationError> {
        let adapter_id = &indexer.adapter;
        let adapter = self.adapters.get(adapter_id).ok_or_else(|| {
            OperationError::new(ErrorKind::NotFound, format!("no adapter {adapter_id}"))
        })?;
        let values = self.saved_values(id, indexer)?;
        self.built_with(id, indexer, adapter, values, &self.sessions)
    }

    fn saved_values(
        &self,
        id: &IndexerId,
        indexer: &Tracker,
    ) -> Result<BTreeMap<String, Plaintext>, OperationError> {
        (indexer.access.iter())
            .map(|(access, name)| Ok((access.clone(), self.secret(id, name)?)))
            .collect()
    }

    /// `indexer_test`'s Indexer for one call: the unsaved `item` and `adapter`, each else
    /// the saved one's, under the limits a saved Indexer `id` has. It reads one page, names
    /// only Secrets under `tracker.<id>.`, and keeps the saved Indexer's Rate limit; with
    /// none saved, the item's, else the Adapter's, applies to `id` from now on. Its values
    /// come from `given`; a saved Secret is used only while the call reaches no host and no
    /// proxy but the saved Tracker's. `Ok(Err)` holds why nothing may run.
    pub fn unsaved(
        &self,
        id: &IndexerId,
        item: Option<Tracker>,
        adapter: Option<Adapter>,
        given: BTreeMap<SecretName, Plaintext>,
    ) -> Result<Result<AdapterIndexer, Vec<ValidationError>>, OperationError> {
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
                (item.access.iter())
                    .map(|(access, name)| (format!("tracker.{access}"), name.as_str())),
            ));
            if saved.is_none()
                && let Some(other) = (self.items().keys())
                    .find(|other| nests(&ConfigItemId::from((*other).clone()), &config_id))
            {
                errors.push(ValidationError::new(
                    "indexer_id",
                    format!("Pick an id that does not nest with tracker {other}."),
                ));
            }
        }
        let Some(mut item) = item.or_else(|| saved.clone()) else {
            return Err(
                OperationError::new(ErrorKind::NotFound, format!("no tracker {id}"))
                    .with_hint("give tracker, an unsaved tracker item, to test one not in config"),
            );
        };
        let adapter = match adapter {
            Some(adapter) => {
                errors.extend(adapter.validate());
                errors.extend(check_source(&self.host, &adapter));
                adapter
            }
            None => self.adapters.get(&item.adapter).ok_or_else(|| {
                OperationError::new(ErrorKind::NotFound, format!("no adapter {}", item.adapter))
                    .with_hint("give adapter, an unsaved one, or name one adapter_list shows")
            })?,
        };
        errors.extend(
            (adapter.tracker_errors(&item).into_iter()).map(|error| {
                ValidationError::new(format!("tracker.{}", error.field), error.message)
            }),
        );
        for name in given.keys() {
            if !item.access.values().any(|named| named == name) {
                errors.push(ValidationError::new(
                    format!("secrets.{name}"),
                    "the tracker names no such secret",
                ));
            }
        }
        if !errors.is_empty() {
            return Ok(Err(errors));
        }
        let withheld = match &saved {
            Some(saved) => self.beyond(saved, &item, &adapter)?,
            None => Some("only a saved tracker's secrets are sent".to_owned()),
        };
        let mut values = BTreeMap::new();
        for (access, name) in &item.access {
            let value = match (given.get(name), &withheld) {
                (Some(value), _) => value.clone(),
                (None, None) => self.secret(id, name)?,
                (None, Some(why)) => {
                    let message = format!(
                        "saved secret {name} not sent: {why}. Give its value in `secrets`, or save first"
                    );
                    errors.push(
                        ValidationError::new(format!("tracker.{access}"), message)
                            .because(FieldCause::SecretNotSent),
                    );
                    continue;
                }
            };
            values.insert(access.clone(), value);
        }
        if !errors.is_empty() {
            return Ok(Err(errors));
        }
        // Link Access is learned for one Adapter and Access: under others, the saved
        // Tracker's would be dropped.
        let as_saved = |saved: &Tracker| {
            withheld.is_none()
                && given.is_empty()
                && saved.adapter == item.adapter
                && saved.access == item.access
        };
        let sessions = if saved.as_ref().is_some_and(|saved| !as_saved(saved)) {
            &self.test_sessions
        } else {
            &self.sessions
        };
        item.pages_per_search = 1;
        // Read again: a save since `saved` owns the limit now.
        if self.get(id).is_none() {
            let key = RateLimitKey::Indexer(id.clone());
            (self.http).set_rate_limit(&key, item.rate_limit.or(adapter.rate_limit));
        }
        (self.built_with(id, &item, adapter, values, sessions)).map(Ok)
    }

    /// The saved Trackers a save of `adapters` and `trackers` lets reach a host they do not
    /// reach now, each with the first field whose stored Secret `given` lacks: an Adapter
    /// that gained a host, or a Tracker moved to another Adapter.
    pub fn reaching_further(
        &self,
        adapters: &[(AdapterId, Adapter)],
        trackers: &BTreeMap<IndexerId, Option<Tracker>>,
        given: impl Fn(&SecretName) -> bool,
    ) -> Vec<(IndexerId, String)> {
        let mut further = Vec::new();
        for (id, saved) in self.items().iter() {
            let Some(item) = trackers.get(id).map_or(Some(saved), Option::as_ref) else {
                continue;
            };
            let written = adapters
                .iter()
                .find(|(adapter, _)| *adapter == item.adapter);
            let Some(adapter) = (written.map(|(_, adapter)| adapter.clone()))
                .or_else(|| self.adapters.get(&item.adapter))
            else {
                // An id no Adapter has is refused by the Tracker's own check.
                continue;
            };
            let needed =
                (item.access.iter()).find(|(_, name)| self.secrets.is_set(name) && !given(name));
            if let Some((field, _)) = needed
                && !matches!(self.beyond(saved, item, &adapter), Ok(None))
            {
                further.push((id.clone(), field.clone()));
            }
        }
        further
    }

    /// How `item` with `adapter` reaches past what the `saved` Tracker does.
    fn beyond(
        &self,
        saved: &Tracker,
        item: &Tracker,
        adapter: &Adapter,
    ) -> Result<Option<String>, OperationError> {
        let hosts = |tracker: &Tracker, adapter: Option<&Adapter>| {
            let site = Url::parse(&tracker.url)
                .map_err(|error| OperationError::new(ErrorKind::InvalidInput, error.to_string()))?;
            let more = adapter.map(|adapter| adapter.hosts.clone());
            Ok::<_, OperationError>(Hosts::new(more.unwrap_or_default()).with_own(site))
        };
        let saved_adapter = self.adapters.get(&saved.adapter);
        let beyond = hosts(item, Some(adapter))?.beyond(&hosts(saved, saved_adapter.as_ref())?);
        Ok(if !beyond.is_empty() {
            Some(format!(
                "the saved tracker does not reach {}",
                beyond.join(", ")
            ))
        } else if item.proxy != saved.proxy
            && Url::parse(&item.url).is_ok_and(|url| url.scheme() == "http")
        {
            // Over https a proxy reads nothing.
            Some("the saved tracker uses another proxy".to_owned())
        } else {
            None
        })
    }

    fn built_with(
        &self,
        id: &IndexerId,
        indexer: &Tracker,
        adapter: Adapter,
        values: BTreeMap<String, Plaintext>,
        sessions: &SiteSessions,
    ) -> Result<AdapterIndexer, OperationError> {
        // Every Site request and link fetch goes out through the AdapterIndexer's client.
        let http = match &indexer.proxy {
            Some(proxy) => self.http.through(proxy)?,
            None => self.http.clone(),
        };
        let with_access = WithAccess {
            id: id.clone(),
            indexer: indexer.clone(),
            values,
        };
        AdapterIndexer::new(
            with_access,
            adapter,
            Arc::clone(&self.host),
            http,
            self.responses.clone(),
            sessions.clone(),
        )
    }
}

/// Applies the Rate limits again whenever the Indexers or the Adapters change, and
/// drops the Site session of each Tracker whose file is gone, now and after each change.
/// A file that fails to load keeps its session.
async fn follow_config(
    mut config: KindReceiver<Tracker>,
    mut adapter_config: KindReceiver<Adapter>,
    adapters: Adapters,
    http: HttpClient,
    sessions: [SiteSessions; 2],
    files: TrackersOnDisk,
    mut applied: BTreeSet<IndexerId>,
) {
    forget_removed(&sessions, &files).await;
    loop {
        // Adapters whose sender is gone only stop being followed.
        let changed = tokio::select! {
            changed = config.changed() => changed.is_ok(),
            Ok(()) = adapter_config.changed() => true,
        };
        if !changed {
            return;
        }
        adapter_config.mark_unchanged();
        let items = Arc::clone(&config.borrow_and_update());
        applied = apply_rate_limits(&http, &applied, &items, &adapters);
        forget_removed(&sessions, &files).await;
    }
}

async fn forget_removed(sessions: &[SiteSessions; 2], files: &TrackersOnDisk) {
    let files = Arc::clone(files);
    match tokio::task::spawn_blocking(move || files()).await {
        Ok(Some(on_disk)) => {
            for sessions in sessions {
                sessions.forget_all_but(on_disk.clone()).await;
            }
        }
        Ok(None) => {}
        Err(error) => tracing::warn!(%error, "tracker items unreadable"),
    }
}

/// Each Indexer's own Rate limit, else its Adapter's; a removed Indexer goes back to the
/// default.
fn apply_rate_limits(
    http: &HttpClient,
    applied: &BTreeSet<IndexerId>,
    items: &BTreeMap<IndexerId, Tracker>,
    adapters: &Adapters,
) -> BTreeSet<IndexerId> {
    for id in applied.iter().filter(|id| !items.contains_key(*id)) {
        http.set_rate_limit(&RateLimitKey::Indexer(id.clone()), None);
    }
    for (id, indexer) in items {
        let adapter = || adapters.get(&indexer.adapter)?.rate_limit;
        let rate_limit = indexer.rate_limit.or_else(adapter);
        http.set_rate_limit(&RateLimitKey::Indexer(id.clone()), rate_limit);
    }
    items.keys().cloned().collect()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crate::script::ScriptLimits;
    use bowerbird_http::RateLimit;
    use tokio::sync::watch;

    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("bowerbird.db"), &[crate::TABLES]).unwrap();
        (dir, store)
    }

    fn adapters() -> Adapters {
        Adapters::new(watch::channel(Arc::new(crate::adapter::shipped().clone())).1)
    }

    fn host() -> Arc<ScriptHost> {
        Arc::new(ScriptHost::new(ScriptLimits::default()))
    }

    fn keyed(rate_limit: Option<RateLimit>) -> Tracker {
        serde_json::from_value(serde_json::json!({
            "adapter": "example-key", "url": "https://api.example-key.test/",
            "rate_limit": rate_limit,
        }))
        .unwrap()
    }

    #[test]
    fn an_apply_reaches_the_next_search() {
        let (config, receiver) = watch::channel(Arc::new(BTreeMap::new()));
        let (_db, store) = store();
        let indexers = Indexers::new(
            receiver,
            adapters(),
            host(),
            HttpClient::new().unwrap(),
            bowerbird_secrets::testing::secrets().1,
            store,
            Arc::new(|| None),
        );
        assert!(indexers.indexers().is_empty());

        let indexer = keyed(None);
        let id = IndexerId::new("alpha");
        config.send_replace(Arc::new(BTreeMap::from([(id.clone(), indexer.clone())])));
        assert_eq!(indexers.indexers().keys().collect::<Vec<_>>(), [&id]);

        let mut off = indexer;
        off.enabled = false;
        config.send_replace(Arc::new(BTreeMap::from([(id.clone(), off)])));
        assert!(
            indexers.indexers().is_empty(),
            "an off tracker is not built"
        );
        assert!(indexers.get(&id).is_some(), "it stays in config");
    }

    /// Where a Tracker's downloads must finish is its own share, else its Adapter's.
    #[tokio::test]
    async fn a_tracker_takes_its_own_share_to_finish_from_else_its_adapters() {
        let tracker =
            |body: serde_json::Value| -> Tracker { serde_json::from_value(body).unwrap() };
        let url = "https://tracker.example/";
        let all = BTreeMap::from([
            (
                IndexerId::new("shipped"),
                tracker(serde_json::json!({"adapter": "example-key", "url": url})),
            ),
            (
                IndexerId::new("own"),
                tracker(serde_json::json!({
                    "adapter": "example-key", "url": url, "name": "Mine", "hit_and_run_threshold": "50%",
                })),
            ),
            (
                IndexerId::new("none"),
                tracker(serde_json::json!({"adapter": "unit3d", "url": url})),
            ),
        ]);
        let (_config, receiver) = watch::channel(Arc::new(all));
        let (_db, store) = store();
        let indexers = Indexers::new(
            receiver,
            adapters(),
            host(),
            HttpClient::new().unwrap(),
            bowerbird_secrets::testing::secrets().1,
            store,
            Arc::new(|| None),
        );
        let at = |id: &str| {
            let (at, name) = indexers.hit_and_run_threshold(&IndexerId::new(id))?;
            Some((at.to_string(), name))
        };
        let expected = |at: &str, name: &str| Some((at.to_owned(), name.to_owned()));
        assert_eq!(at("shipped"), expected("10%", "Example Key"));
        assert_eq!(at("own"), expected("50%", "Mine"));
        assert_eq!(at("none"), None);
    }

    /// 5 calls at once, 100 in an hour, and the 101st waits for the next.
    #[tokio::test(start_paused = true)]
    async fn an_indexer_without_a_rate_limit_takes_its_adapters_100_an_hour() {
        let indexer: Tracker = serde_json::from_value(serde_json::json!({
            "adapter": "example-key", "url": "https://api.example-key.test/",
        }))
        .unwrap();
        let id = IndexerId::new("alpha");
        let http = HttpClient::new().unwrap();
        let (_config, receiver) = watch::channel(Arc::new(BTreeMap::from([(id.clone(), indexer)])));
        let (_db, store) = store();
        let _indexers = Indexers::new(
            receiver,
            adapters(),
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
        let id = IndexerId::new("alpha");
        let key = RateLimitKey::Indexer(id.clone());
        let config = |rate_limit: Option<RateLimit>| {
            let indexer = keyed(rate_limit);
            Arc::new(BTreeMap::from([(id.clone(), indexer)]))
        };
        let http = HttpClient::new().unwrap();
        let (sender, receiver) = watch::channel(config(Some(own)));
        let adapters = adapters();
        let (_db, store) = store();
        let _indexers = Indexers::new(
            receiver,
            adapters.clone(),
            host(),
            http.clone(),
            bowerbird_secrets::testing::secrets().1,
            store,
            Arc::new(|| None),
        );
        assert_eq!(http.rate_limit(&key), own, "at load");

        let adapter = adapters
            .get(&AdapterId::new("example-key"))
            .and_then(|adapter| adapter.rate_limit)
            .unwrap();
        for (step, items, expected) in [
            ("unset", config(None), adapter),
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
        let indexer = keyed(None);
        let id = IndexerId::new("alpha");
        let items = || Arc::new(BTreeMap::from([(id.clone(), indexer.clone())]));
        let (config, receiver) = watch::channel(items());
        let (_db, store) = store();
        let indexers = Indexers::new(
            receiver,
            adapters(),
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

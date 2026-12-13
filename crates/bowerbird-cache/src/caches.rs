use std::collections::BTreeMap;
use std::hash::Hash;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::file_cache::FileCache;
use crate::lock;
use crate::memory_cache::MemoryCache;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct CacheSettings {
    /// Each File cache is a directory under this one: `cache/` under paths.data_dir.
    #[serde(skip)]
    pub dir: PathBuf,
    /// The most disk each metadata source's cache of answers may take. A sweep deletes the oldest
    /// answers until it fits, so it can grow past this between sweeps.
    pub file_cache_max_bytes: u64,
    /// How often Bowerbird deletes expired cached answers and trims each cache to its size. 0:
    /// never.
    pub sweep_interval_seconds: u64,
}

impl Default for CacheSettings {
    fn default() -> Self {
        Self {
            dir: PathBuf::from("cache"),
            file_cache_max_bytes: 1 << 30,
            sweep_interval_seconds: 600,
        }
    }
}

impl bowerbird_settings::SettingsSection for CacheSettings {
    const KEY: &'static str = "cache";

    fn resolve_paths(&mut self, data_dir: &Path) {
        self.dir = data_dir.join("cache");
    }
}

bowerbird_core::text_enum! {
    pub enum CacheKind ("cache kind") {
        Memory = "memory",
        File = "file",
    }
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CacheUsage {
    pub name: String,
    pub kind: CacheKind,
    /// Expired entries count until a read or the sweep removes them.
    pub entries: u64,
    /// File caches only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    pub ttl_seconds: u64,
    /// Since the process started.
    pub hits: u64,
    pub misses: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum CacheError {
    #[error("cache {0} created twice")]
    Duplicate(&'static str),
}

/// What `cache_stats`, `cache_clear` and the sweep need from any cache.
pub(crate) trait AnyCache: Send + Sync {
    fn usage(&self) -> BoxFuture<'_, io::Result<CacheUsage>>;
    fn clear(&self) -> BoxFuture<'_, io::Result<()>>;
    fn sweep(&self) -> BoxFuture<'_, io::Result<()>>;
}

/// Every cache in the process, by name. Create caches through it so the cache
/// operations and the sweep see them.
#[derive(Clone)]
pub struct Caches {
    inner: Arc<Inner>,
}

struct Inner {
    settings: CacheSettings,
    caches: Mutex<BTreeMap<&'static str, Arc<dyn AnyCache>>>,
}

impl Caches {
    /// Inside a tokio runtime this also starts the periodic sweep, which ends when the
    /// last clone is dropped.
    pub fn new(settings: CacheSettings) -> Self {
        let interval = Duration::from_secs(settings.sweep_interval_seconds);
        let caches = Self {
            inner: Arc::new(Inner {
                settings,
                caches: Mutex::default(),
            }),
        };
        if !interval.is_zero()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(sweep_loop(Arc::downgrade(&caches.inner), interval));
        }
        caches
    }

    pub fn memory_cache<K, V>(
        &self,
        name: &'static str,
        ttl: Duration,
        max_entries: usize,
    ) -> Result<MemoryCache<K, V>, CacheError>
    where
        K: Eq + Hash + Clone + Send + 'static,
        V: Clone + Send + 'static,
    {
        let cache = MemoryCache::new(name, ttl, max_entries);
        self.add(name, cache.erased())?;
        Ok(cache)
    }

    pub fn file_cache(&self, name: &'static str, ttl: Duration) -> Result<FileCache, CacheError> {
        let settings = &self.inner.settings;
        let cache = FileCache::new(
            name,
            settings.dir.join(name),
            ttl,
            settings.file_cache_max_bytes,
        );
        self.add(name, cache.erased())?;
        Ok(cache)
    }

    fn add(&self, name: &'static str, cache: Arc<dyn AnyCache>) -> Result<(), CacheError> {
        let mut caches = lock::lock_or_reset(&self.inner.caches);
        if caches.contains_key(name) {
            return Err(CacheError::Duplicate(name));
        }
        caches.insert(name, cache);
        Ok(())
    }

    /// A snapshot, so no lock is held across an await.
    pub(crate) fn all(&self) -> Vec<(&'static str, Arc<dyn AnyCache>)> {
        snapshot(&self.inner)
    }
}

fn snapshot(inner: &Inner) -> Vec<(&'static str, Arc<dyn AnyCache>)> {
    let caches = lock::lock_or_reset(&inner.caches);
    let mut all = Vec::with_capacity(caches.len());
    for (name, cache) in caches.iter() {
        all.push((*name, Arc::clone(cache)));
    }
    all
}

async fn sweep_loop(inner: Weak<Inner>, interval: Duration) {
    let mut ticker = tokio::time::interval(interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // The first tick is immediate; nothing has expired at startup.
    ticker.tick().await;
    loop {
        ticker.tick().await;
        let Some(inner) = inner.upgrade() else {
            return;
        };
        for (name, cache) in snapshot(&inner) {
            if let Err(error) = cache.sweep().await {
                tracing::warn!(cache = name, %error, "cache sweep failed");
            }
        }
    }
}

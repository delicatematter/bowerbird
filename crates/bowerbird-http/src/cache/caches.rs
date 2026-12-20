use std::collections::BTreeMap;
use std::hash::Hash;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use bowerbird_core::Span;
use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::Serialize;

use crate::cache::file_cache::FileCache;
use crate::cache::lock;
use crate::cache::memory_cache::MemoryCache;

/// The most disk each File cache may take. A sweep deletes the oldest answers until it fits,
/// so it can grow past this between sweeps.
const FILE_CACHE_MAX_BYTES: u64 = 1 << 30;
const SWEEP_INTERVAL: Duration = Duration::from_secs(600);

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
    pub ttl: Span,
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
    /// Each File cache is a directory under this one: the cache folder.
    dir: PathBuf,
    caches: Mutex<BTreeMap<&'static str, Arc<dyn AnyCache>>>,
}

impl Caches {
    /// Inside a tokio runtime this also starts the periodic sweep, which ends when the
    /// last clone is dropped.
    pub fn new(dir: PathBuf) -> Self {
        let caches = Self {
            inner: Arc::new(Inner {
                dir,
                caches: Mutex::default(),
            }),
        };
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(sweep_loop(Arc::downgrade(&caches.inner), SWEEP_INTERVAL));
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
        let cache = FileCache::new(name, self.inner.dir.join(name), ttl, FILE_CACHE_MAX_BYTES);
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

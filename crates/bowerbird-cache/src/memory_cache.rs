use std::collections::HashMap;
use std::hash::Hash;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::future::{self, BoxFuture};

use crate::caches::{AnyCache, CacheKind, CacheUsage};
use crate::lock;

/// Short-lived values in the process. Cloning shares the cache.
pub struct MemoryCache<K, V> {
    inner: Arc<Inner<K, V>>,
}

impl<K, V> Clone for MemoryCache<K, V> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

struct Inner<K, V> {
    name: &'static str,
    ttl: Duration,
    max_entries: usize,
    entries: Mutex<HashMap<K, Entry<V>>>,
    hits: AtomicU64,
    misses: AtomicU64,
}

struct Entry<V> {
    value: V,
    expires: Instant,
}

impl<K, V> MemoryCache<K, V>
where
    K: Eq + Hash + Clone + Send + 'static,
    V: Clone + Send + 'static,
{
    pub(crate) fn new(name: &'static str, ttl: Duration, max_entries: usize) -> Self {
        Self {
            inner: Arc::new(Inner {
                name,
                ttl,
                max_entries,
                entries: Mutex::default(),
                hits: AtomicU64::new(0),
                misses: AtomicU64::new(0),
            }),
        }
    }

    pub(crate) fn erased(&self) -> Arc<dyn AnyCache> {
        Arc::clone(&self.inner) as Arc<dyn AnyCache>
    }

    pub fn get(&self, key: &K) -> Option<V> {
        let mut entries = lock::lock_or_reset(&self.inner.entries);
        let value = match entries.get(key) {
            Some(entry) if entry.expires > Instant::now() => Some(entry.value.clone()),
            Some(_) => {
                entries.remove(key);
                None
            }
            None => None,
        };
        let counter = if value.is_some() {
            &self.inner.hits
        } else {
            &self.inner.misses
        };
        counter.fetch_add(1, Ordering::Relaxed);
        value
    }

    /// When full, drops expired entries, then the one closest to expiry.
    pub fn insert(&self, key: K, value: V) {
        self.insert_at(key, value, Instant::now());
    }

    fn insert_at(&self, key: K, value: V, now: Instant) {
        if self.inner.max_entries == 0 {
            return;
        }
        let mut entries = lock::lock_or_reset(&self.inner.entries);
        if entries.len() >= self.inner.max_entries && !entries.contains_key(&key) {
            entries.retain(|_, entry| entry.expires > now);
            if entries.len() >= self.inner.max_entries {
                let oldest = entries
                    .iter()
                    .min_by_key(|(_, entry)| entry.expires)
                    .map(|(key, _)| key.clone());
                if let Some(oldest) = oldest {
                    entries.remove(&oldest);
                }
            }
        }
        entries.insert(
            key,
            Entry {
                value,
                expires: now + self.inner.ttl,
            },
        );
    }

    /// What `pick` takes from each live entry, under the lock: a search over the cache that
    /// clones only what it keeps. Not counted as hits or misses.
    pub fn filter_map<T>(&self, mut pick: impl FnMut(&K, &V) -> Option<T>) -> Vec<T> {
        let now = Instant::now();
        let entries = lock::lock_or_reset(&self.inner.entries);
        entries
            .iter()
            .filter(|(_, entry)| entry.expires > now)
            .filter_map(|(key, entry)| pick(key, &entry.value))
            .collect()
    }

    pub fn remove(&self, key: &K) {
        lock::lock_or_reset(&self.inner.entries).remove(key);
    }
}

impl<K, V> Inner<K, V> {
    fn usage(&self) -> CacheUsage {
        CacheUsage {
            name: self.name.to_owned(),
            kind: CacheKind::Memory,
            entries: lock::lock_or_reset(&self.entries).len() as u64,
            bytes: None,
            ttl_seconds: self.ttl.as_secs(),
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
        }
    }
}

impl<K, V> AnyCache for Inner<K, V>
where
    K: Eq + Hash + Send + 'static,
    V: Send + 'static,
{
    fn usage(&self) -> BoxFuture<'_, io::Result<CacheUsage>> {
        Box::pin(future::ready(Ok(Inner::usage(self))))
    }

    fn clear(&self) -> BoxFuture<'_, io::Result<()>> {
        lock::lock_or_reset(&self.entries).clear();
        Box::pin(future::ready(Ok(())))
    }

    fn sweep(&self) -> BoxFuture<'_, io::Result<()>> {
        let now = Instant::now();
        lock::lock_or_reset(&self.entries).retain(|_, entry| entry.expires > now);
        Box::pin(future::ready(Ok(())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_cache_evicts_the_entry_closest_to_expiry() {
        let cache: MemoryCache<u32, u32> = MemoryCache::new("test", Duration::from_secs(60), 2);
        let now = Instant::now();
        cache.insert_at(1, 10, now);
        cache.insert_at(2, 20, now + Duration::from_millis(5));
        cache.insert_at(3, 30, now + Duration::from_millis(10));
        assert_eq!(cache.get(&1), None, "the first insert expires first");
        assert_eq!(cache.get(&2), Some(20), "the second entry stays");
        assert_eq!(cache.get(&3), Some(30), "the new entry is in");
    }

    #[test]
    fn expired_entries_miss() {
        let cache: MemoryCache<u32, u32> = MemoryCache::new("test", Duration::ZERO, 2);
        cache.insert(1, 10);
        assert_eq!(cache.get(&1), None, "a zero time-to-live expires at once");
        assert_eq!(
            cache.inner.usage().entries,
            0,
            "the expired read removed it"
        );
    }
}

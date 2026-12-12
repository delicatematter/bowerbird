use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use bowerbird_core::confined;
use futures::future::BoxFuture;
use sha2::{Digest, Sha256};

use crate::caches::{AnyCache, CacheKind, CacheUsage};

/// Prefix of a file still being written; readers and stats skip it.
const TEMP_PREFIX: &str = ".tmp-";
/// A temp file this old belongs to a writer that died.
const TEMP_MAX_AGE: Duration = Duration::from_secs(3600);

/// Bytes fetched from outside, one file per key, expiring by modification time.
/// Cloning shares the cache.
#[derive(Clone)]
pub struct FileCache {
    inner: Arc<Inner>,
}

struct Inner {
    name: &'static str,
    dir: PathBuf,
    ttl: Duration,
    max_bytes: u64,
    hits: AtomicU64,
    misses: AtomicU64,
    temp_counter: AtomicU64,
}

impl FileCache {
    pub(crate) fn new(name: &'static str, dir: PathBuf, ttl: Duration, max_bytes: u64) -> Self {
        Self {
            inner: Arc::new(Inner {
                name,
                dir,
                ttl,
                max_bytes,
                hits: AtomicU64::new(0),
                misses: AtomicU64::new(0),
                temp_counter: AtomicU64::new(0),
            }),
        }
    }

    pub(crate) fn erased(&self) -> Arc<dyn AnyCache> {
        Arc::clone(&self.inner) as Arc<dyn AnyCache>
    }

    /// A read error counts as a miss: the caller goes to the source instead.
    pub async fn get(&self, key: &str) -> Option<Vec<u8>> {
        let path = self.inner.dir.join(file_name(key));
        let value = match self.read(&path).await {
            Ok(value) => value,
            Err(error) => {
                tracing::warn!(cache = self.inner.name, %error, "file cache read failed");
                None
            }
        };
        let counter = if value.is_some() {
            &self.inner.hits
        } else {
            &self.inner.misses
        };
        counter.fetch_add(1, Ordering::Relaxed);
        value
    }

    async fn read(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        let metadata = match tokio::fs::metadata(path).await {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if age(&metadata) >= self.inner.ttl {
            remove_if_present(&self.inner.dir, path).await?;
            return Ok(None);
        }
        match tokio::fs::read(path).await {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Atomic: a reader sees the old file or the new one, never a partial write.
    pub async fn put(&self, key: &str, bytes: Vec<u8>) -> io::Result<()> {
        let dir = self.inner.dir.clone();
        let name = file_name(key);
        let temp = dir.join(format!(
            "{TEMP_PREFIX}{name}-{}-{}",
            std::process::id(),
            self.inner.temp_counter.fetch_add(1, Ordering::Relaxed)
        ));
        blocking(move || {
            fs::create_dir_all(&dir)?;
            let result = write_and_rename(&dir, &temp, &dir.join(name), &bytes);
            if result.is_err() {
                let _ = confined::remove_file(&dir, &temp);
            }
            result
        })
        .await
    }

    pub async fn remove(&self, key: &str) -> io::Result<()> {
        remove_if_present(&self.inner.dir, &self.inner.dir.join(file_name(key))).await
    }
}

/// Hashed so any key (a URL with an API key in it) is a safe, fixed-length file name.
fn file_name(key: &str) -> String {
    let digest = Sha256::digest(key.as_bytes());
    let mut name = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(name, "{byte:02x}");
    }
    name
}

fn age(metadata: &fs::Metadata) -> Duration {
    let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    // A modification time in the future reads as brand new.
    SystemTime::now()
        .duration_since(modified)
        .unwrap_or(Duration::ZERO)
}

fn write_and_rename(dir: &Path, temp: &Path, target: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create(temp)?;
    file.write_all(bytes)?;
    file.sync_data()?;
    confined::rename(dir, temp, target)
}

async fn remove_if_present(dir: &Path, path: &Path) -> io::Result<()> {
    let (dir, path) = (dir.to_owned(), path.to_owned());
    blocking(move || confined::remove_file(&dir, &path)).await
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(io::Error::other)?
}

struct CachedFile {
    path: PathBuf,
    age: Duration,
    len: u64,
}

/// The finished entries in `dir`. Calls `temp` with each temp file.
fn list(dir: &Path, mut temp: impl FnMut(&Path, Duration)) -> io::Result<Vec<CachedFile>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        // Gone between read_dir and here: a concurrent sweep, clear or rename.
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let path = entry.path();
        let age = age(&metadata);
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(TEMP_PREFIX) {
            temp(&path, age);
            continue;
        }
        // Only names `file_name` gives: a cache set to a folder that holds anything else
        // never counts or deletes it.
        if name.len() != 64 || !name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            continue;
        }
        files.push(CachedFile {
            path,
            age,
            len: metadata.len(),
        });
    }
    Ok(files)
}

/// Removes expired files and abandoned temp files, then the oldest files until the
/// cache fits its cap.
fn sweep(dir: &Path, ttl: Duration, max_bytes: u64) -> io::Result<()> {
    let mut files = list(dir, |path, age| {
        if age >= TEMP_MAX_AGE {
            let _ = confined::remove_file(dir, path);
        }
    })?;
    let mut kept = Vec::with_capacity(files.len());
    for file in files.drain(..) {
        if file.age >= ttl {
            confined::remove_file(dir, &file.path)?;
        } else {
            kept.push(file);
        }
    }
    let mut total: u64 = kept.iter().map(|file| file.len).sum();
    // Oldest first.
    kept.sort_by_key(|file| std::cmp::Reverse(file.age));
    for file in kept {
        if total <= max_bytes {
            break;
        }
        confined::remove_file(dir, &file.path)?;
        total -= file.len;
    }
    Ok(())
}

impl AnyCache for Inner {
    fn usage(&self) -> BoxFuture<'_, io::Result<CacheUsage>> {
        Box::pin(async move {
            let dir = self.dir.clone();
            let files = blocking(move || list(&dir, |_, _| {})).await?;
            Ok(CacheUsage {
                name: self.name.to_owned(),
                kind: CacheKind::File,
                entries: files.len() as u64,
                bytes: Some(files.iter().map(|file| file.len).sum()),
                ttl_seconds: self.ttl.as_secs(),
                hits: self.hits.load(Ordering::Relaxed),
                misses: self.misses.load(Ordering::Relaxed),
            })
        })
    }

    fn clear(&self) -> BoxFuture<'_, io::Result<()>> {
        Box::pin(async move {
            let dir = self.dir.clone();
            blocking(move || {
                for file in list(&dir, |_, _| {})? {
                    confined::remove_file(&dir, &file.path)?;
                }
                Ok(())
            })
            .await
        })
    }

    fn sweep(&self) -> BoxFuture<'_, io::Result<()>> {
        Box::pin(async move {
            let (dir, ttl, max_bytes) = (self.dir.clone(), self.ttl, self.max_bytes);
            blocking(move || sweep(&dir, ttl, max_bytes)).await
        })
    }
}

#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "tests clear their own scratch folders"
)]
mod tests {
    use super::*;

    fn scratch(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bowerbird-file-cache-{test}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[tokio::test]
    async fn a_put_survives_a_new_cache_on_the_same_directory() {
        let dir = scratch("restart");
        let cache = FileCache::new("test", dir.clone(), Duration::from_secs(60), 1 << 20);
        cache.put("key", b"value".to_vec()).await.unwrap();
        let reopened = FileCache::new("test", dir.clone(), Duration::from_secs(60), 1 << 20);
        assert_eq!(
            reopened.get("key").await.as_deref(),
            Some(&b"value"[..]),
            "the file outlives the cache value"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_sweep_removes_expired_files_and_temp_files_are_invisible() {
        let dir = scratch("sweep");
        let cache = FileCache::new("test", dir.clone(), Duration::ZERO, 1 << 20);
        cache.put("key", b"value".to_vec()).await.unwrap();
        fs::write(dir.join(format!("{TEMP_PREFIX}half-written")), b"x").unwrap();
        let usage = cache.inner.usage().await.unwrap();
        assert_eq!(usage.entries, 1, "the temp file is not an entry");
        cache.inner.sweep().await.unwrap();
        let usage = cache.inner.usage().await.unwrap();
        assert_eq!(usage.entries, 0, "the expired file is gone");
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_sweep_drops_the_oldest_files_over_the_cap() {
        let dir = scratch("cap");
        let cache = FileCache::new("test", dir.clone(), Duration::from_secs(60), 10);
        cache.put("old", vec![0; 6]).await.unwrap();
        let old = fs::File::options()
            .write(true)
            .open(dir.join(file_name("old")))
            .unwrap();
        old.set_modified(SystemTime::now() - Duration::from_secs(30))
            .unwrap();
        cache.put("new", vec![0; 6]).await.unwrap();
        cache.inner.sweep().await.unwrap();
        assert_eq!(cache.get("old").await, None, "the oldest file went first");
        assert!(cache.get("new").await.is_some(), "the newest file stays");
        let _ = fs::remove_dir_all(&dir);
    }
}

//! Answers on disk: one file per entry, a JSON header line then the body bytes.
//! The index lives in memory and is rebuilt from the headers at start.

#![allow(
    clippy::disallowed_methods,
    reason = "the relay's own cache folder; this binary has no Library"
)]

use std::collections::HashMap;
use std::io::{self, BufRead as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use hyper::body::Bytes;
use serde::{Deserialize, Serialize};

use crate::names::CacheKey;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Meta {
    pub key: String,
    pub status: u16,
    pub content_type: Option<String>,
    /// `gzip` when the body is stored compressed.
    #[serde(default)]
    pub content_encoding: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    /// Unix seconds when the upstream last gave or confirmed this answer.
    pub stored_at: u64,
    pub fresh_until: u64,
    pub size: u64,
}

impl Meta {
    pub fn cache_key(&self) -> CacheKey {
        CacheKey::from_stored(self.key.clone())
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub meta: Meta,
    pub body: Bytes,
}

struct Indexed {
    meta: Meta,
    used_at: u64,
    /// The whole file, header included: a long key with a small body is still disk.
    bytes: u64,
}

/// The index holds each entry's key in memory, so small answers need a bound of their own.
/// 1 GiB of average answers is about 90,000.
const MAX_ENTRIES: usize = 100_000;

#[derive(Clone, Copy)]
struct Limits {
    bytes: u64,
    entries: usize,
}

#[derive(Default)]
struct Index {
    by_file: HashMap<String, Indexed>,
    total: u64,
}

impl Index {
    fn remove(&mut self, file: &str) {
        if let Some(gone) = self.by_file.remove(file) {
            self.total = self.total.saturating_sub(gone.bytes);
        }
    }

    /// Past either limit, least recently used first, down to nine tenths so each put does
    /// not evict. The files to delete.
    fn evict(&mut self, limits: Limits) -> Vec<String> {
        if self.total <= limits.bytes && self.by_file.len() <= limits.entries {
            return Vec::new();
        }
        let mut by_use: Vec<(u64, String)> = self
            .by_file
            .iter()
            .map(|(file, i)| (i.used_at, file.clone()))
            .collect();
        by_use.sort();
        let (bytes, entries) = (limits.bytes / 10 * 9, limits.entries / 10 * 9);
        let mut victims = Vec::new();
        for (_, file) in by_use {
            if self.total <= bytes && self.by_file.len() <= entries {
                break;
            }
            self.remove(&file);
            victims.push(file);
        }
        victims
    }
}

pub struct FileCache {
    dir: PathBuf,
    limits: Limits,
    index: Mutex<Index>,
}

impl FileCache {
    pub async fn open(dir: PathBuf, max_bytes: u64) -> io::Result<Self> {
        let limits = Limits {
            bytes: max_bytes,
            entries: MAX_ENTRIES,
        };
        Self::open_within(dir, limits).await
    }

    async fn open_within(dir: PathBuf, limits: Limits) -> io::Result<Self> {
        let scan_dir = dir.clone();
        let index = tokio::task::spawn_blocking(move || scan(&scan_dir, limits))
            .await
            .map_err(io::Error::other)??;
        Ok(Self {
            dir,
            limits,
            index: Mutex::new(index),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Index> {
        self.index.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn meta(&self, key: &CacheKey, now: u64) -> Option<Meta> {
        let mut index = self.lock();
        let found = index.by_file.get_mut(&file_name(key))?;
        if found.meta.key != key.as_str() {
            return None;
        }
        found.used_at = now;
        Some(found.meta.clone())
    }

    pub async fn read(&self, key: &CacheKey) -> Option<Entry> {
        let file = file_name(key);
        let bytes = tokio::fs::read(self.dir.join(&file)).await.ok()?;
        let entry = parse(&bytes).filter(|e| e.meta.key == key.as_str());
        if entry.is_none() {
            self.lock().remove(&file);
        }
        entry
    }

    pub async fn put(&self, entry: &Entry) -> io::Result<()> {
        let file = file_name(&entry.meta.cache_key());
        let mut bytes = serde_json::to_vec(&entry.meta).map_err(io::Error::other)?;
        bytes.push(b'\n');
        bytes.extend_from_slice(&entry.body);
        let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let temp = self.dir.join(format!("{file}.tmp"));
        tokio::fs::write(&temp, &bytes).await?;
        tokio::fs::rename(&temp, self.dir.join(&file)).await?;

        let victims = {
            let mut index = self.lock();
            index.remove(&file);
            index.total = index.total.saturating_add(length);
            index.by_file.insert(
                file,
                Indexed {
                    meta: entry.meta.clone(),
                    used_at: entry.meta.stored_at,
                    bytes: length,
                },
            );
            index.evict(self.limits)
        };
        for victim in victims {
            let _ = tokio::fs::remove_file(self.dir.join(victim)).await;
        }
        Ok(())
    }

    pub async fn sweep(&self, keep: impl Fn(&Meta) -> bool) -> usize {
        let victims: Vec<String> = {
            let mut index = self.lock();
            let victims: Vec<String> = index
                .by_file
                .iter()
                .filter(|(_, i)| !keep(&i.meta))
                .map(|(file, _)| file.clone())
                .collect();
            for file in &victims {
                index.remove(file);
            }
            victims
        };
        for file in &victims {
            let _ = tokio::fs::remove_file(self.dir.join(file)).await;
        }
        victims.len()
    }

    pub fn bytes(&self) -> u64 {
        self.lock().total
    }
}

/// FNV-1a: stable across releases, unlike `DefaultHasher`. The header's key settles a collision.
fn file_name(key: &CacheKey) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.as_str().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn parse(bytes: &[u8]) -> Option<Entry> {
    let newline = bytes.iter().position(|b| *b == b'\n')?;
    let meta: Meta = serde_json::from_slice(&bytes[..newline]).ok()?;
    let body = &bytes[newline + 1..];
    (u64::try_from(body.len()).ok()? == meta.size).then(|| Entry {
        meta,
        body: Bytes::copy_from_slice(body),
    })
}

/// Reads only each file's header line. Leftover temp files and unreadable entries are deleted,
/// and entries past `limits` as they are found.
fn scan(dir: &Path, limits: Limits) -> io::Result<Index> {
    std::fs::create_dir_all(dir)?;
    let mut index = Index::default();
    for item in std::fs::read_dir(dir)? {
        let path = item?.path();
        let Some(file) = path.file_name().and_then(|f| f.to_str()).map(str::to_owned) else {
            continue;
        };
        match read_header(&path) {
            Some((meta, bytes)) if file_name(&meta.cache_key()) == file => {
                index.total = index.total.saturating_add(bytes);
                let used_at = meta.stored_at;
                index.by_file.insert(
                    file,
                    Indexed {
                        meta,
                        used_at,
                        bytes,
                    },
                );
                for victim in index.evict(limits) {
                    let _ = std::fs::remove_file(dir.join(victim));
                }
            }
            _ => {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    Ok(index)
}

/// The header and the file's length, if the body is exactly as long as the header says.
fn read_header(path: &Path) -> Option<(Meta, u64)> {
    let file = std::fs::File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    let mut line = Vec::new();
    io::BufReader::new(file).read_until(b'\n', &mut line).ok()?;
    let meta: Meta = serde_json::from_slice(line.strip_suffix(b"\n")?).ok()?;
    let expected = u64::try_from(line.len()).ok()?.checked_add(meta.size)?;
    (length == expected).then_some((meta, length))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a failure should be loud")]
mod tests {
    use super::*;

    fn entry(n: u64) -> Entry {
        let body = Bytes::from_static(b"{}");
        Entry {
            meta: Meta {
                key: format!("tmdb /movie/{n} "),
                status: 404,
                content_type: None,
                content_encoding: None,
                etag: None,
                last_modified: None,
                stored_at: n,
                fresh_until: n,
                size: 2,
            },
            body,
        }
    }

    /// Removed on a failed test too.
    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn held(cache: &FileCache) -> (usize, usize) {
        let files = std::fs::read_dir(&cache.dir).unwrap().count();
        (cache.lock().by_file.len(), files)
    }

    #[tokio::test]
    async fn many_distinct_requests_hold_no_more_than_the_entry_limit() {
        let folder =
            Folder(std::env::temp_dir().join(format!("relay-entries-{}", std::process::id())));
        let dir = &folder.0;
        let limits = |entries| Limits {
            bytes: u64::MAX,
            entries,
        };
        let cache = FileCache::open_within(dir.clone(), limits(20))
            .await
            .unwrap();
        for n in 0..200 {
            cache.put(&entry(n)).await.unwrap();
            // Asked for all along, so never the least recently used.
            assert!(cache.meta(&entry(0).meta.cache_key(), n).is_some(), "{n}");
            let (indexed, files) = held(&cache);
            assert!(indexed <= 20, "{indexed} after {n}");
            assert_eq!(files, indexed, "a dropped entry leaves the disk too");
        }
        assert!(cache.read(&entry(199).meta.cache_key()).await.is_some());
        assert!(cache.read(&entry(1).meta.cache_key()).await.is_none());

        let restarted = FileCache::open_within(dir.clone(), limits(10))
            .await
            .unwrap();
        let (indexed, files) = held(&restarted);
        assert!((1..=10).contains(&indexed), "{indexed} after a restart");
        assert_eq!(files, indexed);
    }
}

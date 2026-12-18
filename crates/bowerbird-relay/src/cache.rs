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
}

pub struct FileCache {
    dir: PathBuf,
    max_bytes: u64,
    index: Mutex<Index>,
}

impl FileCache {
    pub async fn open(dir: PathBuf, max_bytes: u64) -> io::Result<Self> {
        let scan_dir = dir.clone();
        let index = tokio::task::spawn_blocking(move || scan(&scan_dir))
            .await
            .map_err(io::Error::other)??;
        Ok(Self {
            dir,
            max_bytes,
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
            self.evict(&mut index)
        };
        for victim in victims {
            let _ = tokio::fs::remove_file(self.dir.join(victim)).await;
        }
        Ok(())
    }

    /// Least recently used first, down to nine tenths of the limit so each put does not evict.
    fn evict(&self, index: &mut Index) -> Vec<String> {
        if index.total <= self.max_bytes {
            return Vec::new();
        }
        let mut by_use: Vec<(u64, String)> = index
            .by_file
            .iter()
            .map(|(file, i)| (i.used_at, file.clone()))
            .collect();
        by_use.sort();
        let target = self.max_bytes / 10 * 9;
        let mut victims = Vec::new();
        for (_, file) in by_use {
            if index.total <= target {
                break;
            }
            index.remove(&file);
            victims.push(file);
        }
        victims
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

/// Reads only each file's header line. Leftover temp files and unreadable entries are deleted.
fn scan(dir: &Path) -> io::Result<Index> {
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

//! Rows on disk: one file each. The index lives in memory and is rebuilt from the files' first
//! lines at start. A relay on one server has no edge to purge.

#![allow(
    clippy::disallowed_methods,
    reason = "the relay's own cache folder; this binary has no Library"
)]

use std::collections::{BTreeMap, HashMap};
use std::io::{self, BufRead as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use hyper::body::Bytes;

use super::{Answered, Changes, Head, Position, Row, Store, StoreError};

struct Indexed {
    head: Head,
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

pub struct FileStore {
    entries: PathBuf,
    /// Beside the entries: how far each change feed is read.
    positions_file: PathBuf,
    limits: Limits,
    index: Mutex<Index>,
    positions: Mutex<BTreeMap<String, Position>>,
}

impl From<io::Error> for StoreError {
    fn from(error: io::Error) -> Self {
        Self(error.to_string())
    }
}

impl FileStore {
    pub async fn open(dir: &Path, max_bytes: u64) -> io::Result<Self> {
        let limits = Limits {
            bytes: max_bytes,
            entries: MAX_ENTRIES,
        };
        Self::open_within(dir, limits).await
    }

    async fn open_within(dir: &Path, limits: Limits) -> io::Result<Self> {
        let entries = dir.join("entries");
        let positions_file = dir.join("feeds.json");
        let (scanned, read) = (entries.clone(), positions_file.clone());
        let (index, positions) = tokio::task::spawn_blocking(move || {
            let index = scan(&scanned, limits)?;
            // Missing or damaged reads as never followed, which ends every row within a day.
            let positions = std::fs::read(read)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default();
            Ok::<_, io::Error>((index, positions))
        })
        .await
        .map_err(io::Error::other)??;
        Ok(Self {
            entries,
            positions_file,
            limits,
            index: Mutex::new(index),
            positions: Mutex::new(positions),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Index> {
        self.index.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Whether `key` has a row that has not ended by `now`; marks it used.
    fn holds(&self, key: &str, now: u64) -> bool {
        let mut index = self.lock();
        let found = (index.by_file.get_mut(&file_name(key)))
            .filter(|found| found.head.key == key && now < found.head.expires_at);
        found.map(|found| found.used_at = now).is_some()
    }

    async fn put(&self, row: &Row) -> Result<(), StoreError> {
        let file = file_name(&row.head.key);
        let bytes = row.to_bytes()?;
        let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        write_whole(&self.entries.join(&file), &bytes).await?;

        let victims = {
            let mut index = self.lock();
            index.remove(&file);
            index.total = index.total.saturating_add(length);
            index.by_file.insert(
                file,
                Indexed {
                    head: row.head.clone(),
                    used_at: row.head.asked_at,
                    bytes: length,
                },
            );
            index.evict(self.limits)
        };
        self.delete(victims).await;
        Ok(())
    }

    /// Drops the rows `gone` picks, from the index and the disk.
    async fn remove(&self, gone: impl Fn(&Head) -> bool) {
        let victims: Vec<String> = {
            let mut index = self.lock();
            let victims: Vec<String> = index
                .by_file
                .iter()
                .filter(|(_, indexed)| gone(&indexed.head))
                .map(|(file, _)| file.clone())
                .collect();
            for file in &victims {
                index.remove(file);
            }
            victims
        };
        self.delete(victims).await;
    }

    async fn delete(&self, files: Vec<String>) {
        for file in files {
            let _ = tokio::fs::remove_file(self.entries.join(file)).await;
        }
    }

    async fn load(&self, key: &str) -> Option<Row> {
        let bytes = tokio::fs::read(self.entries.join(file_name(key))).await;
        Row::parse(&Bytes::from(bytes.ok()?)).filter(|row| row.head.key == key)
    }
}

impl Store for FileStore {
    fn read<'a>(&'a self, key: &'a str, now: u64) -> Answered<'a, Option<Row>> {
        Box::pin(async move {
            if !self.holds(key, now) {
                return Ok(None);
            }
            let row = self.load(key).await;
            if row.is_none() {
                self.lock().remove(&file_name(key));
            }
            Ok(row)
        })
    }

    fn write(&self, row: Row) -> Answered<'_, ()> {
        Box::pin(async move { self.put(&row).await })
    }

    fn drop_changed(&self, changes: Changes) -> Answered<'_, ()> {
        Box::pin(async move {
            self.remove(|head| {
                let old = |at: Option<&u64>| at.is_some_and(|at| head.asked_at < *at);
                old(changes.titles.get(&head.key))
                    // The titles a search lists.
                    || (head.tags.iter()).any(|title| old(changes.titles.get(title)))
                    || (head.seasons.iter()).any(|id| old(changes.seasons.get(id)))
                    || (head.episodes.iter()).any(|id| old(changes.episodes.get(id)))
            })
            .await;
            Ok(())
        })
    }

    fn positions(&self) -> Answered<'_, BTreeMap<String, Position>> {
        let positions = self.positions.lock().unwrap_or_else(|p| p.into_inner());
        let positions = positions.clone();
        Box::pin(async move { Ok(positions) })
    }

    fn reached<'a>(&'a self, upstream: &'a str, position: Position) -> Answered<'a, ()> {
        Box::pin(async move {
            let bytes = {
                let mut positions = self.positions.lock().unwrap_or_else(|p| p.into_inner());
                positions.insert(upstream.to_owned(), position);
                serde_json::to_vec(&*positions)
            };
            let bytes = bytes.map_err(|e| StoreError(e.to_string()))?;
            Ok(write_whole(&self.positions_file, &bytes).await?)
        })
    }

    fn shorten(&self, until: u64) -> Answered<'_, ()> {
        Box::pin(async move {
            let long: Vec<String> = (self.lock().by_file.values())
                .filter(|indexed| indexed.head.expires_at > until)
                .map(|indexed| indexed.head.key.clone())
                .collect();
            for key in long {
                if let Some(mut row) = self.load(&key).await {
                    row.head.expires_at = until;
                    self.put(&row).await?;
                }
            }
            Ok(())
        })
    }

    fn sweep(&self, now: u64) -> Answered<'_, ()> {
        Box::pin(async move {
            self.remove(|head| now >= head.expires_at).await;
            Ok(())
        })
    }

    fn bytes(&self) -> u64 {
        self.lock().total
    }
}

/// A crash leaves the old file or the new one, never half of one.
async fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = path.with_extension("tmp");
    tokio::fs::write(&temp, bytes).await?;
    tokio::fs::rename(&temp, path).await
}

/// FNV-1a: stable across releases, unlike `DefaultHasher`. The header's key settles a collision.
fn file_name(key: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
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
            Some((head, bytes)) if file_name(&head.key) == file => {
                index.total = index.total.saturating_add(bytes);
                let used_at = head.asked_at;
                index.by_file.insert(
                    file,
                    Indexed {
                        head,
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
fn read_header(path: &Path) -> Option<(Head, u64)> {
    let file = std::fs::File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    let mut line = Vec::new();
    io::BufReader::new(file).read_until(b'\n', &mut line).ok()?;
    let head: Head = serde_json::from_slice(line.strip_suffix(b"\n")?).ok()?;
    let expected = u64::try_from(line.len()).ok()?.checked_add(head.size)?;
    (length == expected).then_some((head, length))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a failure should be loud")]
mod tests {
    use super::*;

    fn row(n: u64) -> Row {
        Row {
            head: Head {
                key: format!("/film/tmdb/{n}"),
                tags: vec![format!("/film/tmdb/{n}")],
                asked_at: n,
                expires_at: 1_000,
                names: None,
                seasons: Vec::new(),
                episodes: Vec::new(),
                size: 2,
            },
            body: Bytes::from_static(b"{}"),
        }
    }

    /// Removed on a failed test too.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            Self(std::env::temp_dir().join(format!("relay-{name}-{}", std::process::id())))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn held(store: &FileStore) -> (usize, usize) {
        let files = std::fs::read_dir(&store.entries).unwrap().count();
        (store.lock().by_file.len(), files)
    }

    async fn holds(store: &FileStore, n: u64, now: u64) -> bool {
        let key = row(n).head.key;
        store.read(&key, now).await.unwrap().is_some()
    }

    #[tokio::test]
    async fn many_distinct_requests_hold_no_more_than_the_entry_limit() {
        let folder = Folder::new("entries");
        let limits = |entries| Limits {
            bytes: u64::MAX,
            entries,
        };
        let store = FileStore::open_within(&folder.0, limits(20)).await.unwrap();
        for n in 0..200 {
            store.write(row(n)).await.unwrap();
            // Asked for all along, so never the least recently used.
            assert!(holds(&store, 0, n).await, "{n}");
            let (indexed, files) = held(&store);
            assert!(indexed <= 20, "{indexed} after {n}");
            assert_eq!(files, indexed, "a dropped row leaves the disk too");
        }
        assert!(holds(&store, 199, 200).await);
        assert!(!holds(&store, 1, 200).await);

        let restarted = FileStore::open_within(&folder.0, limits(10)).await.unwrap();
        let (indexed, files) = held(&restarted);
        assert!((1..=10).contains(&indexed), "{indexed} after a restart");
        assert_eq!(files, indexed);
    }

    #[tokio::test]
    async fn a_shortened_row_ends_early_after_a_restart_too() {
        let folder = Folder::new("shorten");
        let store = FileStore::open(&folder.0, u64::MAX).await.unwrap();
        store.write(row(1)).await.unwrap();
        store.shorten(500).await.unwrap();

        let restarted = FileStore::open(&folder.0, u64::MAX).await.unwrap();
        for store in [&store, &restarted] {
            assert!(holds(store, 1, 499).await);
            assert!(!holds(store, 1, 500).await);
        }
        restarted.sweep(500).await.unwrap();
        assert_eq!(held(&restarted), (0, 0), "swept");
    }
}

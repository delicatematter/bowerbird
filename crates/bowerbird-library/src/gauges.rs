//! The Library's bytes and each Media path's last scan and free space, for `/metrics` and
//! `media_path_list`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bowerbird_core::id::MediaPathId;
use bowerbird_core::store::{StoreError, record};
use bowerbird_core::{Library, date};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;
use tokio::time::Instant;

use crate::scan_refusal;

/// One Media path's last scan, as the gauges show it and `library_last_scan` stores it. Not the
/// `media_path.scanned` payload: that lacks `at`, and a scan that changed nothing logs no
/// Event.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Scanned {
    /// Unix seconds.
    #[serde(with = "date::stored")]
    pub at: i64,
    pub adopted: u32,
    pub known: u32,
    pub unmatched: u32,
    pub gone: u32,
    /// Absent from a scan an older build stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<u32>,
    /// How long the scan took, up to its commit.
    pub seconds: f64,
    /// So a Media path moved elsewhere shows no scan of the old place.
    pub path: PathBuf,
}

/// Every Media path's last scan, configured or not.
pub(crate) fn all(connection: &Connection) -> Result<Vec<(MediaPathId, Scanned)>, StoreError> {
    let mut statement = connection.prepare("SELECT media_path_id, body FROM library_last_scan")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut scans = Vec::new();
    for row in rows {
        let (media_path_id, body) = row?;
        let scanned: Scanned = record::decode("library_last_scan", &media_path_id, &body)?;
        scans.push((MediaPathId::new(media_path_id), scanned));
    }
    Ok(scans)
}

/// Each of `library`'s Media paths' last scan of the path it has now.
pub(crate) fn last_scanned(
    connection: &Connection,
    library: &Library,
) -> Result<BTreeMap<MediaPathId, Scanned>, StoreError> {
    Ok(all(connection)?
        .into_iter()
        .filter(|(id, scanned)| {
            library
                .media_path(id)
                .is_some_and(|media_path| scanned.path == media_path.path)
        })
        .collect())
}

/// The Media paths where a scan ended, well or refused, at `since` (Unix seconds) or later.
pub fn scanned_since(
    connection: &Connection,
    library: &Library,
    since: i64,
) -> Result<BTreeSet<MediaPathId>, StoreError> {
    let scanned = (last_scanned(connection, library)?.into_iter())
        .filter(|(_, scanned)| scanned.at >= since)
        .map(|(id, _)| id);
    let refused = (scan_refusal::kept(connection, library)?.into_iter())
        .filter(|(_, refusal)| date::seconds(&refusal.at).is_some_and(|at| at >= since))
        .map(|(id, _)| id);
    Ok(scanned.chain(refused).collect())
}

/// `now` is Unix seconds. Only Media paths in `library` get a series.
pub fn set(connection: &Connection, now: i64, library: Option<&Library>) -> Result<(), StoreError> {
    let bytes: u64 = crate::media_file::live_files_by_media_path(connection)?
        .values()
        .map(|held| held.bytes)
        .sum();
    metrics::gauge!("bowerbird_library_bytes").set(bytes as f64);

    let Some(library) = library else {
        return Ok(());
    };
    for (media_path_id, scanned) in last_scanned(connection, library)? {
        let media_path = media_path_id.to_string();
        for (outcome, files) in [
            ("adopted", scanned.adopted),
            ("known", scanned.known),
            ("unmatched", scanned.unmatched),
            ("gone", scanned.gone),
        ] {
            metrics::gauge!("bowerbird_library_scan_files", "media_path" => media_path.clone(), "outcome" => outcome)
                .set(f64::from(files));
        }
        metrics::gauge!("bowerbird_library_scan_duration_seconds", "media_path" => media_path.clone())
            .set(scanned.seconds);
        let age = now.saturating_sub(scanned.at).max(0);
        metrics::gauge!("bowerbird_library_scan_age_seconds", "media_path" => media_path)
            .set(age as f64);
    }
    Ok(())
}

/// How long a read of free space waits on its `statvfs`.
const STATVFS_WAIT: Duration = Duration::from_secs(2);

/// The paths whose `statvfs` is running now, and since when: a hung mount's call may never
/// return, so one running past [`STATVFS_WAIT`] is not started again until it does. One per
/// process, shared by all that read free space, so a hung mount never uses up the threads.
#[derive(Debug, Clone, Default)]
pub struct Statting(Arc<Mutex<HashMap<PathBuf, Instant>>>);

impl Statting {
    fn lock(&self) -> MutexGuard<'_, HashMap<PathBuf, Instant>> {
        // A panic while held leaves the map itself whole.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A filesystem's room, as `statvfs` gives it to an unprivileged writer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Space {
    pub free: u64,
    pub total: u64,
}

/// The [`Space`] where `path` is.
pub fn space(path: &Path) -> std::io::Result<Space> {
    let stat = rustix::fs::statvfs(path)?;
    Ok(Space {
        free: stat.f_bavail.saturating_mul(stat.f_frsize),
        total: stat.f_blocks.saturating_mul(stat.f_frsize),
    })
}

/// Each of `library`'s Media paths' [`Space`], for `/metrics` and `media_path_list`. One that
/// cannot be read, or does not answer in [`STATVFS_WAIT`] (a hung network mount), is left out,
/// so it stalls neither; see [`Statting`].
pub async fn spaces(library: &Library, statting: &Statting) -> BTreeMap<MediaPathId, Space> {
    statting.each(library, |path| space(path).ok()).await
}

impl Statting {
    /// What `read` says of each of `library`'s Media paths, as [`spaces`] reads them.
    pub async fn each<T: Send + 'static>(
        &self,
        library: &Library,
        read: impl Fn(&Path) -> Option<T> + Clone + Send + 'static,
    ) -> BTreeMap<MediaPathId, T> {
        let mut reads = JoinSet::new();
        for media_path in &library.media_paths {
            let (id, path) = (media_path.id.clone(), media_path.path.clone());
            let (statting, read) = (self.clone(), read.clone());
            reads.spawn(async move { Some((id, statting.one(path, read).await?)) });
        }
        reads.join_all().await.into_iter().flatten().collect()
    }

    /// What `read` says of `path`; `None` too where it does not answer in [`STATVFS_WAIT`], and at
    /// once where an earlier read still hangs.
    pub async fn one<T: Send + 'static>(
        &self,
        path: PathBuf,
        read: impl FnOnce(&Path) -> Option<T> + Send + 'static,
    ) -> Option<T> {
        let started = Instant::now();
        let oldest = *self.lock().entry(path.clone()).or_insert(started);
        // A read still under the wait is a healthy one another caller started: read again.
        if started.duration_since(oldest) >= STATVFS_WAIT {
            return None;
        }
        let (statting, at) = (self.clone(), path.clone());
        let read = tokio::task::spawn_blocking(move || {
            let found = read(&at);
            let mut running = statting.lock();
            if running.get(&at) == Some(&oldest) {
                running.remove(&at);
            }
            found
        });
        match tokio::time::timeout_at(started + STATVFS_WAIT, read).await {
            // `None` is unreadable or unmounted: `absent()` on the gauge shows it.
            Ok(Ok(found)) => found,
            Ok(Err(error)) => {
                tracing::warn!(%error, path = %path.display(), "reading free space");
                None
            }
            Err(_) => {
                tracing::warn!(path = %path.display(), "reading free space: no answer");
                None
            }
        }
    }
}

/// Sets each Media path's free bytes from [`spaces`].
pub fn set_free_bytes(spaces: &BTreeMap<MediaPathId, Space>) {
    for (id, space) in spaces {
        metrics::gauge!("bowerbird_media_path_free_bytes", "media_path" => id.to_string())
            .set(space.free as f64);
    }
}

/// Writes `media_path_id`'s last scan, in the scan's transaction.
pub(crate) fn store(
    connection: &Connection,
    media_path_id: &MediaPathId,
    scanned: &Scanned,
) -> Result<(), StoreError> {
    record::put(
        connection,
        "library_last_scan",
        "media_path_id",
        media_path_id.as_str(),
        scanned,
    )
}

//! The Library's bytes and each Root's last scan, for `/metrics` and `root_list`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bowerbird_core::Library;
use bowerbird_core::id::RootId;
use bowerbird_store::{StoreError, record};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

/// One Root's last scan, as the gauges show it and `library_last_scan` stores it. Not the
/// `library_scanned` payload: that lacks `at`, and a scan that changed nothing logs no
/// Event.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Scanned {
    /// Unix seconds.
    pub at: i64,
    pub adopted: u32,
    pub known: u32,
    pub unmatched: u32,
    pub gone: u32,
    /// How long the scan took, up to its commit. `None`: stored before #682, untimed.
    #[serde(default)]
    pub seconds: Option<f64>,
    /// So a Root moved elsewhere shows no scan of the old place. `None`: stored before
    /// #682, taken as the Root's path, as it was read then.
    #[serde(default)]
    pub path: Option<PathBuf>,
}

/// Each of `library`'s Roots' last scan of the path it has now.
pub(crate) fn last_scanned(
    connection: &Connection,
    library: &Library,
) -> Result<BTreeMap<RootId, Scanned>, StoreError> {
    let mut statement = connection.prepare("SELECT root_id, body FROM library_last_scan")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut scans = BTreeMap::new();
    for row in rows {
        let (root_id, body) = row?;
        let scanned: Scanned = record::decode("library_last_scan", &root_id, &body)?;
        let root_id = RootId::new(root_id);
        if library
            .root(&root_id)
            .is_some_and(|root| scanned.path.as_ref().is_none_or(|path| *path == root.path))
        {
            scans.insert(root_id, scanned);
        }
    }
    Ok(scans)
}

/// `now` is Unix seconds. Only Roots in `library` get a series.
pub fn set(connection: &Connection, now: i64, library: Option<&Library>) -> Result<(), StoreError> {
    // A multi-episode file is one row per Part.
    let bytes: i64 = connection.query_row(
        "SELECT coalesce(sum(bytes), 0) FROM (SELECT DISTINCT root_id, path,
                 json_extract(body, '$.bytes') AS bytes
             FROM media_file WHERE json_extract(body, '$.replaced_by') IS NULL
                 AND json_extract(body, '$.gone_at') IS NULL)",
        [],
        |row| row.get(0),
    )?;
    metrics::gauge!("bowerbird_library_bytes").set(bytes as f64);

    let Some(library) = library else {
        return Ok(());
    };
    for (root_id, scanned) in last_scanned(connection, library)? {
        let root = root_id.to_string();
        for (outcome, files) in [
            ("adopted", scanned.adopted),
            ("known", scanned.known),
            ("unmatched", scanned.unmatched),
            ("gone", scanned.gone),
        ] {
            metrics::gauge!("bowerbird_library_scan_files", "root" => root.clone(), "outcome" => outcome)
                .set(f64::from(files));
        }
        if let Some(seconds) = scanned.seconds {
            metrics::gauge!("bowerbird_library_scan_duration_seconds", "root" => root.clone())
                .set(seconds);
        }
        let age = now.saturating_sub(scanned.at).max(0);
        metrics::gauge!("bowerbird_library_scan_age_seconds", "root" => root).set(age as f64);
    }
    Ok(())
}

/// The free bytes where `path` is, as `statvfs` gives them to an unprivileged writer.
pub fn free_bytes(path: &Path) -> std::io::Result<u64> {
    let stat = rustix::fs::statvfs(path)?;
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

/// Sets each Root's [`free_bytes`], under the media path's name (#396 renames Root to Media
/// path).
pub fn set_free_bytes(free: Vec<(RootId, u64)>) {
    for (id, bytes) in free {
        metrics::gauge!("bowerbird_media_path_free_bytes", "media_path" => id.to_string())
            .set(bytes as f64);
    }
}

/// Whether the Library was ever scanned: a Root's scan logged, or a `library_scan` run. The
/// run table, not `schedule_ran`: a run that changed nothing logs no Event. Until then
/// Onboarding times the first scan, after Import.
pub fn scanned_before(connection: &Connection) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM event WHERE name = 'library_scanned')
             OR EXISTS (SELECT 1 FROM schedule_run JOIN schedule ON schedule.id = schedule_id
                 WHERE schedule.name = 'library_scan')",
        [],
        |row| row.get(0),
    )?)
}

/// Writes `root_id`'s last scan, in the scan's transaction.
pub(crate) fn store(
    connection: &Connection,
    root_id: &RootId,
    scanned: &Scanned,
) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO library_last_scan (root_id, body) VALUES (?1, ?2)
             ON CONFLICT (root_id) DO UPDATE SET body = excluded.body",
        (root_id.as_str(), record::encode(scanned)?),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_last_scan_stored_before_its_duration_and_path_reads() {
        let body = r#"{"at":1781300000,"adopted":1,"known":2,"unmatched":0,"gone":0}"#;
        let scanned: Scanned = record::decode("library_last_scan", "films", body).unwrap();
        assert_eq!(
            (scanned.known, scanned.seconds, scanned.path),
            (2, None, None)
        );
    }
}

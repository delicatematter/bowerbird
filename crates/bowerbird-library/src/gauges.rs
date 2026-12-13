//! The Library's bytes and each Media path's last scan, for `/metrics` and `media_path_list`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bowerbird_core::id::MediaPathId;
use bowerbird_core::{Library, date};
use bowerbird_store::{StoreError, record};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

/// One Media path's last scan, as the gauges show it and `library_last_scan` stores it. Not the
/// `library_scanned` payload: that lacks `at`, and a scan that changed nothing logs no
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
    /// How long the scan took, up to its commit.
    pub seconds: f64,
    /// So a Media path moved elsewhere shows no scan of the old place.
    pub path: PathBuf,
}

/// Each of `library`'s Media paths' last scan of the path it has now.
pub(crate) fn last_scanned(
    connection: &Connection,
    library: &Library,
) -> Result<BTreeMap<MediaPathId, Scanned>, StoreError> {
    let mut statement = connection.prepare("SELECT media_path_id, body FROM library_last_scan")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut scans = BTreeMap::new();
    for row in rows {
        let (media_path_id, body) = row?;
        let scanned: Scanned = record::decode("library_last_scan", &media_path_id, &body)?;
        let media_path_id = MediaPathId::new(media_path_id);
        if library
            .media_path(&media_path_id)
            .is_some_and(|media_path| scanned.path == media_path.path)
        {
            scans.insert(media_path_id, scanned);
        }
    }
    Ok(scans)
}

/// `now` is Unix seconds. Only Media paths in `library` get a series.
pub fn set(connection: &Connection, now: i64, library: Option<&Library>) -> Result<(), StoreError> {
    // A multi-episode file is one row per Part.
    let bytes: i64 = connection.query_row(
        "SELECT coalesce(sum(bytes), 0) FROM (SELECT DISTINCT media_path_id, path,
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

/// The free bytes where `path` is, as `statvfs` gives them to an unprivileged writer.
pub fn free_bytes(path: &Path) -> std::io::Result<u64> {
    let stat = rustix::fs::statvfs(path)?;
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

/// Sets each Media path's [`free_bytes`].
pub fn set_free_bytes(free: Vec<(MediaPathId, u64)>) {
    for (id, bytes) in free {
        metrics::gauge!("bowerbird_media_path_free_bytes", "media_path" => id.to_string())
            .set(bytes as f64);
    }
}

/// Whether the Library was ever scanned: a Media path's scan logged, or a `library_scan` run. The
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

/// Writes `media_path_id`'s last scan, in the scan's transaction.
pub(crate) fn store(
    connection: &Connection,
    media_path_id: &MediaPathId,
    scanned: &Scanned,
) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO library_last_scan (media_path_id, body) VALUES (?1, ?2)
             ON CONFLICT (media_path_id) DO UPDATE SET body = excluded.body",
        (media_path_id.as_str(), record::encode(scanned)?),
    )?;
    Ok(())
}

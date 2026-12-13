//! The Library's bytes and each Root's last scan, for `/metrics` and `root_list`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use bowerbird_core::id::RootId;
use bowerbird_core::{Event, Library};
use bowerbird_store::StoreError;
use rusqlite::Connection;

/// One Root's last scan as the gauges show it. Not the `library_scanned` payload:
/// that lacks `at`, and a scan that changed nothing logs no Event.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Scanned {
    /// Unix seconds.
    pub at: i64,
    pub adopted: u32,
    pub known: u32,
    pub unmatched: u32,
    pub gone: u32,
}

#[derive(Debug, Clone, Copy)]
struct TimedScan {
    scanned: Scanned,
    took: Option<Duration>,
}

/// Each Root's last scan in this process, by the path scanned. A scan that changed nothing
/// logs no `library_scanned`, so the Event alone would make its age grow until a false
/// alarm; the latest Event stands in only after a restart, until the startup scan. Kept
/// here rather than set at the scan, so a Root gone from Config drops out with the rest of
/// its series. The path keeps a Root moved elsewhere from showing the old place's scan, but
/// only within one process: the Event stand-in is keyed by Root alone.
static LAST_SCANS: Mutex<BTreeMap<(RootId, PathBuf), TimedScan>> = Mutex::new(BTreeMap::new());

pub(crate) fn scanned(root_id: &RootId, path: &Path, scanned: Scanned, took: Duration) {
    if let Ok(mut last) = LAST_SCANS.lock() {
        let took = Some(took);
        let key = (root_id.clone(), path.to_path_buf());
        last.insert(key, TimedScan { scanned, took });
    }
}

/// Each of `library`'s Roots' last scan: this process's, else its latest `library_scanned`.
fn last_scans(
    connection: &Connection,
    library: &Library,
) -> Result<BTreeMap<RootId, TimedScan>, StoreError> {
    let mut last = logged_scans(connection)?;
    last.retain(|root_id, _| library.roots.contains_key(root_id));
    if let Ok(scans) = LAST_SCANS.lock() {
        for ((root_id, path), scan) in scans.iter() {
            if library.root(root_id).is_some_and(|root| &root.path == path) {
                last.insert(root_id.clone(), *scan);
            }
        }
    }
    Ok(last)
}

/// [`last_scans`] without the durations, for `root_list`.
pub(crate) fn last_scanned(
    connection: &Connection,
    library: &Library,
) -> Result<BTreeMap<RootId, Scanned>, StoreError> {
    let last = last_scans(connection, library)?;
    Ok(last
        .into_iter()
        .map(|(id, scan)| (id, scan.scanned))
        .collect())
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
    for (root_id, TimedScan { scanned, took }) in last_scans(connection, library)? {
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
        if let Some(took) = took {
            metrics::gauge!("bowerbird_library_scan_duration_seconds", "root" => root.clone())
                .set(took.as_secs_f64());
        }
        let age = now.saturating_sub(scanned.at).max(0);
        metrics::gauge!("bowerbird_library_scan_age_seconds", "root" => root).set(age as f64);
    }
    Ok(())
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

/// Each Root's latest `library_scanned`; its duration is not logged.
fn logged_scans(connection: &Connection) -> Result<BTreeMap<RootId, TimedScan>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT payload, unixepoch(happened_at) FROM event WHERE seq IN (
             SELECT max(seq) FROM event WHERE name = 'library_scanned'
             GROUP BY json_extract(payload, '$.root_id'))",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    let mut scans = BTreeMap::new();
    for row in rows {
        let (payload, at) = row?;
        let Event::LibraryScanned {
            root_id,
            adopted,
            known,
            unmatched,
            gone,
            ..
        } = serde_json::from_str(&payload)?
        else {
            continue;
        };
        let scanned = Scanned {
            at,
            adopted,
            known,
            unmatched,
            gone,
        };
        scans.insert(
            root_id,
            TimedScan {
                scanned,
                took: None,
            },
        );
    }
    Ok(scans)
}

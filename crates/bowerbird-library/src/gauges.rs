//! The Library's bytes and each Root's last scan, as `/metrics` shows them.

use std::collections::BTreeMap;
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
struct LastScan {
    scanned: Scanned,
    took: Option<Duration>,
}

/// Each Root's last scan in this process. A scan that changed nothing logs no
/// `library_scanned`, so the Event alone would make its age grow until a false alarm; the
/// latest Event stands in only after a restart, until the startup scan. Kept here rather
/// than set at the scan, so a Root gone from Config drops out with the rest of its series.
static LAST_SCANS: Mutex<BTreeMap<RootId, LastScan>> = Mutex::new(BTreeMap::new());

pub(crate) fn scanned(root_id: &RootId, scanned: Scanned, took: Duration) {
    if let Ok(mut last) = LAST_SCANS.lock() {
        let took = Some(took);
        last.insert(root_id.clone(), LastScan { scanned, took });
    }
}

/// `now` is Unix seconds. Only Roots in `library` get a series.
pub fn set(connection: &Connection, now: i64, library: Option<&Library>) -> Result<(), StoreError> {
    // A multi-episode file is one row per Part.
    let bytes: i64 = connection.query_row(
        "SELECT coalesce(sum(bytes), 0) FROM (SELECT DISTINCT root_id, path, bytes
             FROM media_file WHERE replaced_by IS NULL AND gone_at IS NULL)",
        [],
        |row| row.get(0),
    )?;
    metrics::gauge!("bowerbird_library_bytes").set(bytes as f64);

    let Some(library) = library else {
        return Ok(());
    };
    let mut last = logged_scans(connection)?;
    if let Ok(scans) = LAST_SCANS.lock() {
        last.extend(scans.iter().map(|(root_id, scan)| (root_id.clone(), *scan)));
    }
    for (root_id, LastScan { scanned, took }) in last {
        if !library.roots.contains_key(&root_id) {
            continue;
        }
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

/// Each Root's latest `library_scanned`; its duration is not logged.
fn logged_scans(connection: &Connection) -> Result<BTreeMap<RootId, LastScan>, StoreError> {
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
            LastScan {
                scanned,
                took: None,
            },
        );
    }
    Ok(scans)
}

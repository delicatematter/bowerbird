//! The Library's bytes and each Root's last scan, as `/metrics` shows them. Read on a
//! scrape, so they survive a restart; the scan's duration is this process's own.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

use bowerbird_core::id::RootId;
use bowerbird_core::{Event, Library};
use bowerbird_store::StoreError;
use rusqlite::Connection;

/// Each Root's last scan duration. Kept here rather than set at the scan, so a Root gone
/// from Config drops out with the rest of its series.
static SCAN_DURATIONS: Mutex<BTreeMap<RootId, Duration>> = Mutex::new(BTreeMap::new());

pub(crate) fn scanned(root_id: &RootId, took: Duration) {
    if let Ok(mut durations) = SCAN_DURATIONS.lock() {
        durations.insert(root_id.clone(), took);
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
    if let Ok(durations) = SCAN_DURATIONS.lock() {
        for (root_id, took) in durations.iter() {
            if library.roots.contains_key(root_id) {
                metrics::gauge!("bowerbird_library_scan_duration_seconds", "root" => root_id.to_string())
                    .set(took.as_secs_f64());
            }
        }
    }
    let mut statement = connection.prepare(
        "SELECT payload, unixepoch(happened_at) FROM event WHERE seq IN (
             SELECT max(seq) FROM event WHERE name = 'library_scanned'
             GROUP BY json_extract(payload, '$.root_id'))",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    for row in rows {
        let (payload, happened_at) = row?;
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
        if !library.roots.contains_key(&root_id) {
            continue;
        }
        let root = root_id.to_string();
        for (outcome, files) in [
            ("adopted", adopted),
            ("known", known),
            ("unmatched", unmatched),
            ("gone", gone),
        ] {
            metrics::gauge!("bowerbird_library_scan_files", "root" => root.clone(), "outcome" => outcome)
                .set(f64::from(files));
        }
        let age = now.saturating_sub(happened_at).max(0);
        metrics::gauge!("bowerbird_library_scan_age_seconds", "root" => root).set(age as f64);
    }
    Ok(())
}

//! The Library's bytes and each Root's last scan, as `/metrics` shows them. Read on a
//! scrape, so they survive a restart.

use bowerbird_core::Event;
use bowerbird_store::StoreError;
use rusqlite::Connection;

/// `now` is Unix seconds.
pub fn set(connection: &Connection, now: i64) -> Result<(), StoreError> {
    // A multi-episode file is one row per Part.
    let bytes: i64 = connection.query_row(
        "SELECT coalesce(sum(bytes), 0) FROM (SELECT DISTINCT root_id, path, bytes
             FROM media_file WHERE replaced_by IS NULL AND gone_at IS NULL)",
        [],
        |row| row.get(0),
    )?;
    metrics::gauge!("bowerbird_library_bytes").set(bytes as f64);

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

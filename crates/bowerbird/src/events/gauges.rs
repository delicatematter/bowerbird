//! How far each Sink is behind the event log, as `/metrics` shows it. Read on a scrape.

use bowerbird_core::store::StoreError;
use rusqlite::Connection;

/// `now` is Unix seconds. Behind is the age of the oldest Event a Sink is not done with;
/// 0 when it has them all.
pub fn set(connection: &Connection, now: i64) -> Result<(), StoreError> {
    let mut statement = connection.prepare(
        "SELECT kind || '/' || id, (SELECT unixepoch(happened_at) FROM event
             WHERE seq > coalesce((SELECT seq FROM event WHERE id = json_extract(sink_cursor.body, '$.cursor')), 0)
             ORDER BY seq LIMIT 1)
         FROM sink_cursor",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?))
    })?;
    for row in rows {
        let (sink, oldest) = row?;
        let behind = oldest.map_or(0, |at| now.saturating_sub(at).max(0));
        metrics::gauge!("bowerbird_sink_behind_seconds", "sink" => sink).set(behind as f64);
    }
    Ok(())
}

//! Each Schedule's last success and whether its last run failed, as `/metrics` shows them.
//! Read on a scrape.

use bowerbird_core::store::StoreError;
use rusqlite::Connection;

/// `now` is Unix seconds. A Schedule that never succeeded has no age.
pub fn set(connection: &Connection, now: i64) -> Result<(), StoreError> {
    let mut statement = connection.prepare(
        "SELECT name,
             (SELECT max(unixepoch(json_extract(body, '$.finished_at'))) FROM schedule_run
                 WHERE schedule_id = schedule.id AND json_extract(body, '$.failed') = 0
                     AND json_extract(body, '$.finished_at') IS NOT NULL),
             (SELECT json_extract(body, '$.failed') FROM schedule_run
                 WHERE schedule_id = schedule.id
                     AND json_extract(body, '$.finished_at') IS NOT NULL
                 ORDER BY json_extract(body, '$.finished_at') DESC LIMIT 1)
         FROM schedule",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Option<i64>>(1)?,
            row.get::<_, Option<bool>>(2)?,
        ))
    })?;
    for row in rows {
        let (schedule, succeeded, failed) = row?;
        if let Some(at) = succeeded {
            let age = now.saturating_sub(at).max(0);
            metrics::gauge!("bowerbird_schedule_last_success_age_seconds", "schedule" => schedule.clone())
                .set(age as f64);
        }
        let failing = failed.unwrap_or(false);
        metrics::gauge!("bowerbird_schedule_failing", "schedule" => schedule)
            .set(f64::from(u8::from(failing)));
    }
    Ok(())
}

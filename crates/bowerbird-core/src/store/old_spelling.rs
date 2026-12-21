//! A build before #1344 logged `want_cancelled` and a Want state `cancelled`; the open
//! rewrites them as `want_canceled` and `canceled` once. Why: [store.md](../../../docs/architecture/store.md).

use rusqlite::Connection;

use crate::store::database::{StoreError, TABLES};

/// Only the `want_*` kinds carry a Want snapshot.
const OLD_STATE: &str = "name LIKE 'want\\_%' ESCAPE '\\'
    AND json_extract(payload, '$.want.state') = 'cancelled'";

pub(crate) fn rewrite(connection: &Connection) -> Result<(), StoreError> {
    let any: bool = connection.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM event WHERE name = 'want_cancelled' OR {OLD_STATE})"
        ),
        [],
        |row| row.get(0),
    )?;
    if !any {
        return Ok(());
    }
    // The one update the log allows. Running the tables again puts the trigger back.
    connection.execute_batch("DROP TRIGGER event_no_update")?;
    let states = connection.execute(
        &format!(
            "UPDATE event SET payload = json_set(payload, '$.want.state', 'canceled')
             WHERE {OLD_STATE}"
        ),
        [],
    )?;
    let names = connection.execute(
        "UPDATE event SET name = 'want_canceled',
             payload = json_set(payload, '$.name', 'want_canceled')
         WHERE name = 'want_cancelled'",
        [],
    )?;
    connection
        .execute_batch(TABLES.sql)
        .map_err(|source| StoreError::Tables {
            area: TABLES.area,
            source,
        })?;
    tracing::info!(
        states,
        names,
        "Events of an older build rewritten: cancelled as canceled"
    );
    Ok(())
}

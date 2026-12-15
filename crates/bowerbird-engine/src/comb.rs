//! The comb's one stored row (`comb`), read at its first use after a start.

use bowerbird_store::{StoreError, record};
use rusqlite::{Connection, OptionalExtension};

use crate::pacing::Comb;

/// The stored comb; a store that never combed reads as a comb that never searched. A row
/// that will not decode reads the same: it is only pacing, and an error would stop the comb
/// for good.
pub(crate) fn read(connection: &Connection) -> Result<Comb, StoreError> {
    let body: Option<String> = connection
        .query_row("SELECT body FROM comb WHERE id = 1", [], |row| row.get(0))
        .optional()?;
    let Some(body) = body else {
        return Ok(Comb::default());
    };
    Ok(
        record::decode("comb", "1", &body).unwrap_or_else(|error: StoreError| {
            tracing::warn!(%error, "the stored comb does not decode; starting afresh");
            Comb::default()
        }),
    )
}

pub(crate) fn write(connection: &Connection, comb: &Comb) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO comb (id, body) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET body = excluded.body",
        [record::encode(comb)?],
    )?;
    Ok(())
}

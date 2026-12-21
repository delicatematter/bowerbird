//! The backlog search's one stored row, read at its first use after a start. Its table keeps
//! the name it was stored under, `comb`.

use bowerbird_core::store::{StoreError, record};
use rusqlite::{Connection, OptionalExtension};

use crate::pacing::BacklogSearch;

/// The stored backlog search; a store without one reads as one that never searched. A row
/// that will not decode reads the same: it is only pacing, and an error would stop it for good.
pub(crate) fn read(connection: &Connection) -> Result<BacklogSearch, StoreError> {
    let body: Option<String> = connection
        .query_row("SELECT body FROM comb WHERE id = 1", [], |row| row.get(0))
        .optional()?;
    let Some(body) = body else {
        return Ok(BacklogSearch::default());
    };
    Ok(
        record::decode("comb", "1", &body).unwrap_or_else(|error: StoreError| {
            tracing::warn!(%error, "the stored backlog search does not decode; starting afresh");
            BacklogSearch::default()
        }),
    )
}

pub(crate) fn write(connection: &Connection, backlog: &BacklogSearch) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO comb (id, body) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET body = excluded.body",
        [record::encode(backlog)?],
    )?;
    Ok(())
}

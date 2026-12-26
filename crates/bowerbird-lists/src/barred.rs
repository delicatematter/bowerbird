//! The Titles a person kept Radarr's or Sonarr's lists from adding.

use std::collections::HashSet;

use bowerbird_core::store::StoreError;
use bowerbird_core::{ExternalIds, Kind};
use rusqlite::Connection;

/// Keeps each of `ids` from every List: a film's TMDB ids, or a show's TheTVDB ids.
pub fn bar(connection: &mut Connection, kind: Kind, ids: &[u64]) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    for id in ids {
        // An id past SQLite's is no real one.
        let Ok(id) = i64::try_from(*id) else { continue };
        transaction.execute(
            "INSERT OR IGNORE INTO list_barred (kind, id) VALUES (?1, ?2)",
            (kind.as_str(), id),
        )?;
    }
    Ok(transaction.commit()?)
}

pub fn barred_count(connection: &Connection) -> Result<u32, StoreError> {
    Ok(connection.query_row("SELECT COUNT(*) FROM list_barred", [], |row| row.get(0))?)
}

#[derive(Debug, Default)]
pub(crate) struct Barred(HashSet<(bool, u64)>);

impl Barred {
    pub(crate) fn read(connection: &Connection) -> Result<Self, StoreError> {
        let mut statement = connection.prepare("SELECT kind = 'show', id FROM list_barred")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get(0)?, row.get::<_, i64>(1)?.unsigned_abs()))
        })?;
        Ok(Self(rows.collect::<Result<_, _>>()?))
    }

    pub(crate) fn has(&self, kind: Kind, ids: &ExternalIds) -> bool {
        let id = match kind {
            Kind::Film => ids.tmdb_id,
            Kind::Show => ids.tvdb_id,
        };
        id.is_some_and(|id| self.0.contains(&(kind.is_show(), id)))
    }
}

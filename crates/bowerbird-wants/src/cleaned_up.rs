//! What Cleanup deleted in the last days: what `cleanup.delete_at_most` counts, whatever
//! `pruning.keep_activity` keeps of the Events. In Shadow, what it would have deleted.

use std::path::PathBuf;

use bowerbird_core::store::{StoreError, record};
use bowerbird_core::{CleanupReason, Per, date};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::cleanup::Unit;
use bowerbird_core::id::TitleId;

/// One `cleanup_deleted` row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deletion {
    pub title_id: TitleId,
    pub season: Option<u32>,
    /// Unix seconds.
    #[serde(with = "date::stored")]
    pub at: i64,
    pub bytes: u64,
    pub reason: CleanupReason,
    /// What it let go, absolute, each with its bytes; none once [`Self::ended`].
    #[serde(default)]
    pub files: Vec<(PathBuf, u64)>,
    /// The files that stay, each with why; none once [`Self::ended`].
    #[serde(default)]
    pub kept: Vec<String>,
    /// Its Event is logged. Not so after a restart between its commit and that.
    #[serde(default)]
    pub ended: bool,
    /// In Shadow: nothing was deleted.
    #[serde(default)]
    pub shadow: bool,
}

impl Deletion {
    pub fn unit(&self) -> Unit {
        Unit {
            title_id: self.title_id.clone(),
            season: self.season,
        }
    }
}

pub fn add(connection: &Connection, deletion: &Deletion) -> Result<i64, StoreError> {
    connection.execute(
        "INSERT INTO cleanup_deleted (body) VALUES (?1)",
        [record::encode(deletion)?],
    )?;
    Ok(connection.last_insert_rowid())
}

pub fn write(connection: &Connection, id: i64, deletion: &Deletion) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE cleanup_deleted SET body = ?2 WHERE id = ?1",
        (id, record::encode(deletion)?),
    )?;
    Ok(())
}

/// Every row, the oldest first.
pub fn all(connection: &Connection) -> Result<Vec<(i64, Deletion)>, StoreError> {
    let mut statement = connection.prepare("SELECT id, body FROM cleanup_deleted ORDER BY id")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?;
    let mut all = Vec::new();
    for row in rows {
        let (id, body): (i64, _) = row?;
        all.push((
            id,
            record::decode("cleanup_deleted", &id.to_string(), &body)?,
        ));
    }
    Ok(all)
}

/// The bytes deleted in the last day or week, or in `shadow` those it would have. One with a
/// time still to come, as after a clock set back, counts.
pub fn spent(deletions: &[(i64, Deletion)], per: Per, now: i64, shadow: bool) -> u64 {
    (deletions.iter())
        .filter(|(_, one)| one.shadow == shadow && now.saturating_sub(one.at) < per.seconds())
        .fold(0, |sum, (_, one)| sum.saturating_add(one.bytes))
}

/// Deletes the rows no limit counts any more. Shadow's stay while in it (`shadow`): each unit is
/// said once.
pub fn prune(connection: &Connection, now: i64, shadow: bool) -> Result<(), StoreError> {
    for (id, one) in all(connection)? {
        let old = now.saturating_sub(one.at) >= Per::Week.seconds();
        if (one.shadow && !shadow) || (!one.shadow && one.ended && old) {
            connection.execute("DELETE FROM cleanup_deleted WHERE id = ?1", [id])?;
        }
    }
    Ok(())
}

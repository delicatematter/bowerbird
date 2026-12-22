//! Refusals: a Release refused for a Part.

use std::collections::HashMap;

use bowerbird_core::id::{JobId, PartId, RefusalId, ReleaseId};
use bowerbird_core::plugin::ClientDownloadId;
use bowerbird_core::store::{StoreError, event_log, record};
use bowerbird_core::{Event, FileComparison, LoggedEvent, Part, PartState, date};
use bowerbird_wants::want;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::job;

// Decide matches it by name, not `release_id`: every Indexer that lists the same upload
// names it alike.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Refusal {
    pub id: RefusalId,
    pub part_id: PartId,
    /// The Job that refused it; its step results say more.
    pub job_id: JobId,
    pub release_id: ReleaseId,
    pub release_name: String,
    /// The Download's id in the client, a torrent's info hash; absent when it never got one.
    pub client_download_id: Option<ClientDownloadId>,
    pub reason: String,
    /// RFC 3339, UTC.
    pub refused_at: String,
    /// Blocked: who picked another over its Download. Best Release skips it, and a pick may
    /// still take it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked_by: Option<String>,
    /// A season pack whose file list is Unsure (#1734). Best Release skips it, and a pick may
    /// still take it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsure: bool,
    /// Its video against the held file, refused after download for a cause one of the
    /// video's facts decides (#2923).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compared: Option<FileComparison>,
}

/// A Refusal `job::apply` writes, one row per Part.
#[derive(Debug, Clone)]
pub(crate) struct NewRefusal {
    pub parts: Vec<PartId>,
    pub release_id: ReleaseId,
    pub release_name: String,
    pub client_download_id: Option<ClientDownloadId>,
    pub reason: String,
    pub blocked_by: Option<String>,
    pub unsure: bool,
    pub compared: Option<FileComparison>,
}

/// What Decide reads of one Refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refused {
    pub release_name: String,
    pub reason: String,
    /// A person canceled its Download: a pick may still take it.
    pub blocked: bool,
    /// Its file list is Unsure: a pick may still take it.
    pub unsure: bool,
}

impl Refused {
    pub fn is(&self, release_name: &str) -> bool {
        self.release_name.eq_ignore_ascii_case(release_name)
    }
}

pub(crate) fn record(
    connection: &Connection,
    job_id: &JobId,
    refusal: &NewRefusal,
) -> Result<(), StoreError> {
    for part_id in &refusal.parts {
        write(
            connection,
            &Refusal {
                id: RefusalId::generate(),
                part_id: part_id.clone(),
                job_id: job_id.clone(),
                release_id: refusal.release_id.clone(),
                release_name: refusal.release_name.clone(),
                client_download_id: refusal.client_download_id.clone(),
                reason: refusal.reason.clone(),
                refused_at: date::timestamp(date::now_seconds()),
                blocked_by: refusal.blocked_by.clone(),
                unsure: refusal.unsure,
                compared: refusal.compared.clone(),
            },
        )?;
    }
    Ok(())
}

/// The one write of a Refusal: `part_id` and `job_id` are copied from it.
fn write(connection: &Connection, refusal: &Refusal) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO refusal (id, part_id, job_id, body) VALUES (?1, ?2, ?3, ?4)",
        params![
            refusal.id.as_str(),
            refusal.part_id.as_str(),
            refusal.job_id.as_str(),
            record::encode(refusal)?
        ],
    )?;
    Ok(())
}

/// Each Part's Refusals, newest first; a Part with none is left out.
pub(crate) fn refused(
    connection: &Connection,
    parts: &[PartId],
) -> Result<HashMap<PartId, Vec<Refused>>, StoreError> {
    let mut refused: HashMap<PartId, Vec<Refused>> = HashMap::new();
    for refusal in list(connection, parts)? {
        refused.entry(refusal.part_id).or_default().push(Refused {
            release_name: refusal.release_name,
            reason: refusal.reason,
            blocked: refusal.blocked_by.is_some(),
            unsure: refusal.unsure,
        });
    }
    Ok(refused)
}

/// Newest first.
pub(crate) fn list(connection: &Connection, parts: &[PartId]) -> Result<Vec<Refusal>, StoreError> {
    let ids: Vec<&str> = parts.iter().map(|id| id.as_str()).collect();
    let mut statement = connection.prepare(
        "SELECT id, body FROM refusal WHERE part_id IN (SELECT value FROM json_each(?1))
         ORDER BY id DESC",
    )?;
    let found = statement
        .query_map([serde_json::to_string(&ids)?], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut refusals = Vec::new();
    for (id, body) in found {
        refusals.push(record::decode("refusal", &id, &body)?);
    }
    Ok(refusals)
}

/// Puts back to work every Part an earlier build left `needs_help`, a state no longer there:
/// a query reads the stored word. Answers how many.
pub(crate) fn back_to_work(connection: &mut Connection) -> Result<usize, StoreError> {
    let transaction = connection.transaction()?;
    let left: Vec<PartId> = {
        let mut statement = transaction
            .prepare("SELECT id FROM part WHERE json_extract(body, '$.state') = 'needs_help'")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        rows.collect::<Result<_, rusqlite::Error>>()?
    };
    for part_id in &left {
        job::settle(&transaction, part_id, PartState::Missing)?;
    }
    transaction.commit()?;
    Ok(left.len())
}

/// A logged Event and what it changed, in words.
pub(crate) type ClearedLog = (LoggedEvent, String);

/// Deletes one of the Part's Refusals, or all of them. Logs `refusal_cleared` with what
/// changed in words unless nothing did; publish it after commit.
pub(crate) fn clear(
    connection: &mut Connection,
    part_id: &PartId,
    id: Option<&RefusalId>,
    by: String,
) -> Result<(u32, Part, Option<ClearedLog>), StoreError> {
    let transaction = connection.transaction()?;
    let part = want::part(&transaction, part_id)?;
    let deleted = transaction.execute(
        "DELETE FROM refusal WHERE part_id = ?1 AND (?2 IS NULL OR id = ?2)",
        (part_id, id.map(RefusalId::as_str)),
    )?;
    if let Some(id) = id
        && deleted == 0
    {
        return Err(StoreError::NotFound(format!(
            "refusal {id} of part {part_id}"
        )));
    }
    let cleared = u32::try_from(deleted).unwrap_or(u32::MAX);
    let logged = if cleared > 0 {
        let s = if cleared == 1 { "" } else { "s" };
        let event = Event::RefusalCleared {
            by,
            title: want::title(&transaction, &part.title_id)?,
            part: part.clone(),
            cleared,
        };
        let change = format!("{cleared} refusal{s} forgotten");
        Some((event_log::append(&transaction, &event)?, change))
    } else {
        None
    };
    transaction.commit()?;
    Ok((cleared, part, logged))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Refusal stored before #1517 has no `blocked_by`, and one not Unsure omits `unsure`:
    /// refused, neither blocked nor Unsure.
    #[test]
    fn a_refusal_without_blocked_by_reads_as_not_blocked() {
        let body = r#"{"id": "refusal_0VdmV2s9Qk3RtYbZa", "part_id": "part_0VdmV2s9Qk3RtYbZa",
            "job_id": "job_0VdmV2s9Qk3RtYbZa", "release_id": "release_0VdmV2s9Qk3RtYbZa",
            "release_name": "Dune.2021.1080p-GRP", "client_download_id": null,
            "reason": "the download stalled", "refused_at": "2026-12-14T10:00:00Z"}"#;
        let refusal: Refusal =
            record::decode("refusal", "refusal_0VdmV2s9Qk3RtYbZa", body).expect("decodes");
        assert_eq!(refusal.blocked_by, None);
        assert!(!refusal.unsure);
    }
}

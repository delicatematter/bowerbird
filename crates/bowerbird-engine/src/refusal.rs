//! Refusal rows: a Release given up on for a Part, and when a Part has had enough.

use std::collections::HashMap;

use bowerbird_core::id::{JobId, PartId, RefusalId, ReleaseId};
use bowerbird_core::plugin::ClientDownloadId;
use bowerbird_core::{Event, LoggedEvent, Part, PartState};
use bowerbird_store::{StoreError, event_log, want};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

use crate::job::{self, JobState};

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Refusal {
    pub id: RefusalId,
    pub part_id: PartId,
    /// The Job that gave up on it; its step results say more.
    pub job_id: JobId,
    pub release_id: ReleaseId,
    pub release_name: String,
    /// The Download's id in the client, a torrent's info hash; absent when it never got one.
    pub client_download_id: Option<ClientDownloadId>,
    pub reason: String,
    /// RFC 3339, UTC.
    pub refused_at: String,
}

/// A Refusal `job::apply` writes, one row per Part.
#[derive(Debug, Clone)]
pub(crate) struct NewRefusal {
    pub parts: Vec<PartId>,
    pub release_id: ReleaseId,
    pub release_name: String,
    pub client_download_id: Option<ClientDownloadId>,
    pub reason: String,
}

/// What Decide and the needs-help count read of one Refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refused {
    pub job_id: JobId,
    pub release_name: String,
    pub reason: String,
}

impl Refused {
    pub fn is(&self, release_name: &str) -> bool {
        self.release_name.eq_ignore_ascii_case(release_name)
    }
}

/// Why a Part needs help: one reason, and the Releases given up on, newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NeedsHelp {
    pub reason: String,
    pub release_names: Vec<String>,
}

/// Why the Part needs help, when `refused` (newest first, the one just made included)
/// has `max_failures` or more since `last_success`, the Part's last Job that succeeded.
/// The same reason given each time is said once. `untried` acceptable Releases were left:
/// stopping bounds the downloads, so a person decides whether they are worth it.
pub(crate) fn needs_help(
    refused: &[Refused],
    last_success: Option<&JobId>,
    max_failures: u32,
    untried: usize,
) -> Option<NeedsHelp> {
    let in_a_row: Vec<&Refused> = refused
        .iter()
        .take_while(|refused| last_success.is_none_or(|success| refused.job_id > *success))
        .collect();
    let max = usize::try_from(max_failures.max(1)).unwrap_or(usize::MAX);
    if in_a_row.len() < max {
        return None;
    }
    let latest = &in_a_row[0].reason;
    let why = if in_a_row.iter().all(|refused| refused.reason == *latest) {
        format!(": {latest}")
    } else {
        format!("; the last: {latest}")
    };
    let given_up = crate::decide::releases_words(in_a_row.len());
    let reason = match untried {
        0 => format!("{given_up} given up on in a row{why}. Clear them to search again."),
        1 => format!(
            "Stopped after {given_up} given up on in a row{why}. 1 more acceptable Release \
             was on offer and not tried: Clear and search again to try it."
        ),
        n => format!(
            "Stopped after {given_up} given up on in a row{why}. {n} more acceptable \
             Releases were on offer and not tried: Clear and search again to try them."
        ),
    };
    Some(NeedsHelp {
        reason,
        release_names: in_a_row
            .iter()
            .map(|refused| refused.release_name.clone())
            .collect(),
    })
}

pub(crate) fn record(
    connection: &Connection,
    job_id: &JobId,
    refusal: &NewRefusal,
) -> Result<(), StoreError> {
    for part_id in &refusal.parts {
        connection.execute(
            "INSERT INTO refusal
                 (id, part_id, job_id, release_id, release_name, client_download_id, reason)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            (
                RefusalId::generate(),
                part_id,
                job_id,
                &refusal.release_id,
                &refusal.release_name,
                refusal
                    .client_download_id
                    .as_ref()
                    .map(ClientDownloadId::as_str),
                &refusal.reason,
            ),
        )?;
    }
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
            job_id: refusal.job_id,
            release_name: refusal.release_name,
            reason: refusal.reason,
        });
    }
    Ok(refused)
}

/// The Part's last Job that succeeded: Refusals before it are not in a row.
pub(crate) fn last_success(
    connection: &Connection,
    part_id: &PartId,
) -> Result<Option<JobId>, StoreError> {
    Ok(connection.query_row(
        "SELECT max(job.id) FROM job JOIN job_part ON job_part.job_id = job.id
         WHERE job_part.part_id = ?1 AND job.state = ?2",
        (part_id, JobState::Succeeded.as_str()),
        |row| row.get(0),
    )?)
}

/// The acceptable Releases the Job judged that are not among `refused`: what is left to
/// try when it stops. By name, as Decide matches Refusals.
pub(crate) fn untried(
    connection: &Connection,
    job_id: &JobId,
    refused: &[Refused],
) -> Result<Vec<String>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT release_name FROM step_result
         WHERE job_id = ?1 AND step = 'rule chain' AND outcome = 'accepted'
             AND release_name IS NOT NULL
         GROUP BY release_name ORDER BY min(id)",
    )?;
    let names = statement.query_map([job_id], |row| row.get::<_, String>(0))?;
    let mut untried: Vec<String> = Vec::new();
    for name in names {
        let name = name?;
        let known = |other: &String| other.eq_ignore_ascii_case(&name);
        if !refused.iter().any(|refused| refused.is(&name)) && !untried.iter().any(known) {
            untried.push(name);
        }
    }
    Ok(untried)
}

/// Newest first.
pub(crate) fn list(connection: &Connection, parts: &[PartId]) -> Result<Vec<Refusal>, StoreError> {
    let ids: Vec<&str> = parts.iter().map(|id| id.as_str()).collect();
    let mut statement = connection.prepare(
        "SELECT id, part_id, job_id, release_id, release_name, client_download_id, reason,
             refused_at
         FROM refusal WHERE part_id IN (SELECT value FROM json_each(?1)) ORDER BY id DESC",
    )?;
    let rows = statement.query_map([serde_json::to_string(&ids)?], |row| {
        let client_download_id: Option<String> = row.get(5)?;
        Ok(Refusal {
            id: row.get(0)?,
            part_id: row.get(1)?,
            job_id: row.get(2)?,
            release_id: row.get(3)?,
            release_name: row.get(4)?,
            client_download_id: client_download_id.map(ClientDownloadId::new),
            reason: row.get(6)?,
            refused_at: row.get(7)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<Refusal>, rusqlite::Error>>()?)
}

/// Deletes one of the Part's Refusals, or all of them, and takes the Part out of
/// `needs_help`; with `keep`, deletes none. Logs `refusal_cleared` unless nothing changed;
/// publish it after commit.
pub(crate) fn clear(
    connection: &mut Connection,
    part_id: &PartId,
    id: Option<&RefusalId>,
    keep: bool,
    by: String,
) -> Result<(u32, Part, Option<LoggedEvent>), StoreError> {
    let transaction = connection.transaction()?;
    let before = want::part(&transaction, part_id)?;
    let deleted = if keep {
        0
    } else {
        transaction.execute(
            "DELETE FROM refusal WHERE part_id = ?1 AND (?2 IS NULL OR id = ?2)",
            (part_id, id.map(RefusalId::as_str)),
        )?
    };
    if let Some(id) = id
        && deleted == 0
        && !keep
    {
        return Err(StoreError::NotFound(format!(
            "refusal {id} of part {part_id}"
        )));
    }
    let needed_help = before.state == PartState::NeedsHelp;
    if needed_help {
        job::settle(&transaction, part_id, PartState::Missing)?;
    }
    let cleared = u32::try_from(deleted).unwrap_or(u32::MAX);
    let part = want::part(&transaction, part_id)?;
    let logged = if cleared > 0 || needed_help {
        let event = Event::RefusalCleared {
            by,
            title: want::title(&transaction, &part.title_id)?,
            part: part.clone(),
            cleared,
        };
        Some(event_log::append(&transaction, &event)?)
    } else {
        None
    };
    transaction.commit()?;
    Ok((cleared, part, logged))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job_id(n: u32) -> JobId {
        format!("job_{n:017}").parse().unwrap()
    }

    fn refused(job: u32) -> Refused {
        refused_for(job, "stalled")
    }

    fn refused_for(job: u32, reason: &str) -> Refused {
        Refused {
            job_id: job_id(job),
            release_name: format!("Dune.2021.1080p-{job}"),
            reason: reason.into(),
        }
    }

    #[test]
    fn a_part_needs_help_after_max_failures_in_a_row() {
        let two = [refused(5), refused(4)];
        assert_eq!(needs_help(&two, None, 3, 0), None);
        let three = [refused(6), refused(5), refused(4)];
        let help = needs_help(&three, None, 3, 0).unwrap();
        assert_eq!(
            help.reason,
            "3 Releases given up on in a row: stalled. Clear them to search again."
        );
        assert_eq!(
            help.release_names,
            [
                "Dune.2021.1080p-6",
                "Dune.2021.1080p-5",
                "Dune.2021.1080p-4"
            ]
        );
        let mixed = [refused_for(6, "encrypted"), refused(5), refused(4)];
        assert_eq!(
            needs_help(&mixed, None, 3, 0).unwrap().reason,
            "3 Releases given up on in a row; the last: encrypted. Clear them to search again."
        );
        assert_eq!(
            needs_help(&three, None, 3, 1).unwrap().reason,
            "Stopped after 3 Releases given up on in a row: stalled. 1 more acceptable Release \
             was on offer and not tried: Clear and search again to try it."
        );
        // A success between them starts the count again.
        assert_eq!(needs_help(&three, Some(&job_id(4)), 3, 0), None);
        assert!(needs_help(&three, Some(&job_id(3)), 3, 0).is_some());
        // Zero would mean never trying; one is the least.
        assert!(needs_help(&three[..1], None, 0, 0).is_some());
    }
}

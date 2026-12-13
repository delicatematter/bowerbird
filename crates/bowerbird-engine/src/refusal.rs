//! Refusals: a Release refused for a Part, and when a Part has had enough.

use std::collections::HashMap;

use bowerbird_core::id::{JobId, PartId, RefusalId, ReleaseId};
use bowerbird_core::plugin::ClientDownloadId;
use bowerbird_core::{Event, LoggedEvent, Part, PartState, date};
use bowerbird_store::{StoreError, event_log, record, want};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::job::{self, JobState};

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

/// Why a Part needs help: one reason, and the Releases refused, newest first.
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
    // A phrase with its numbers, as the UI shows it: "3 failed: encrypted · 1 not tried".
    let latest = &in_a_row[0].reason;
    let failed = in_a_row.len();
    let mut reason = if in_a_row.iter().all(|refused| refused.reason == *latest) {
        format!("{failed} failed: {latest}")
    } else {
        format!("{failed} failed, last: {latest}")
    };
    if untried > 0 {
        reason.push_str(&format!(" · {untried} not tried"));
    }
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
         WHERE job_part.part_id = ?1 AND json_extract(job.body, '$.state') = ?2",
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
        "SELECT json_extract(body, '$.release_name') AS name FROM step_result
         WHERE job_id = ?1 AND json_extract(body, '$.step') = 'rule chain'
             AND json_extract(body, '$.outcome') = 'accepted' AND name IS NOT NULL
         GROUP BY name ORDER BY min(id)",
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

/// A logged Event and what it changed, in words.
pub(crate) type ClearedLog = (LoggedEvent, String);

/// Deletes one of the Part's Refusals, or all of them, and takes the Part out of
/// `needs_help`; with `keep`, deletes none. Logs `refusal_cleared` with what changed in
/// words unless nothing did; publish it after commit.
pub(crate) fn clear(
    connection: &mut Connection,
    part_id: &PartId,
    id: Option<&RefusalId>,
    keep: bool,
    by: String,
) -> Result<(u32, Part, Option<ClearedLog>), StoreError> {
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
        let mut change = Vec::new();
        if cleared > 0 {
            let s = if cleared == 1 { "" } else { "s" };
            change.push(format!("{cleared} refusal{s} forgotten"));
        }
        if needed_help {
            change.push("needs help → missing".to_owned());
        }
        let event = Event::RefusalCleared {
            by,
            title: want::title(&transaction, &part.title_id)?,
            part: part.clone(),
            cleared,
        };
        Some((event_log::append(&transaction, &event)?, change.join(" · ")))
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
        assert_eq!(help.reason, "3 failed: stalled");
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
            "3 failed, last: encrypted"
        );
        assert_eq!(
            needs_help(&three, None, 3, 1).unwrap().reason,
            "3 failed: stalled · 1 not tried"
        );
        // A success between them starts the count again.
        assert_eq!(needs_help(&three, Some(&job_id(4)), 3, 0), None);
        assert!(needs_help(&three, Some(&job_id(3)), 3, 0).is_some());
        // Zero would mean never trying; one is the least.
        assert!(needs_help(&three[..1], None, 0, 0).is_some());
    }
}

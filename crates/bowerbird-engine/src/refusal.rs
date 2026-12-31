//! Refusals: a Release refused for a Part.

use std::collections::HashMap;

use bowerbird_core::id::{IndexerId, JobId, PartId, RefusalId, ReleaseId, TitleId};
use bowerbird_core::plugin::ClientDownloadId;
use bowerbird_core::store::{StoreError, event_log, record};
use bowerbird_core::{Event, FileComparison, LoggedEvent, PartState, RefusalCause, Release, date};
use bowerbird_wants::want;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::job;

// Decide matches it by name, not `release_id`: every Indexer that lists the same upload
// names it alike. One with `link` is its Tracker's alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Refusal {
    pub id: RefusalId,
    pub part_id: PartId,
    /// The job that refused it; its step results say more.
    pub job_id: JobId,
    pub release_id: ReleaseId,
    pub release_name: String,
    /// The download's id in the client, a torrent's info hash; absent when it never got one.
    pub client_download_id: Option<ClientDownloadId>,
    pub reason: String,
    /// Absent when an older build stored it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<RefusalCause>,
    /// RFC 3339, UTC.
    pub refused_at: String,
    /// Blocked: who canceled its download, or picked another over it; `bowerbird` when stuck. Best skips it
    /// for the whole title, and a pick may still take it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked_by: Option<String>,
    /// A season pack whose file list is unsure. Best skips it, and a pick may
    /// still take it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsure: bool,
    /// Its video against the held file, refused after download for a cause one of the
    /// video's facts decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compared: Option<FileComparison>,
    /// Its link failed, on this tracker alone: another tracker's release of the name is not
    /// refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<FailedLink>,
}

/// The tracker a refusal is for alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FailedLink {
    pub indexer_id: IndexerId,
    /// The link failed again after the tracker had handed over another: refused until
    /// forgotten.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lasting: bool,
    /// The Tracker has handed over a link since: no longer refused, kept to tell a second
    /// failure. [`list`] leaves it out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(skip)]
    pub ended: bool,
}

impl Refusal {
    fn has_ended(&self) -> bool {
        self.link.as_ref().is_some_and(|link| link.ended)
    }

    fn is_same_link(&self, other: &Self) -> bool {
        let tracker = |one: &Self| one.link.as_ref().map(|link| link.indexer_id.clone());
        self.link.is_some()
            && tracker(self) == tracker(other)
            && self.part_id == other.part_id
            && (self.release_name).eq_ignore_ascii_case(&other.release_name)
    }
}

/// A Refusal `job::apply` writes, one row per Part.
#[derive(Debug, Clone)]
pub(crate) struct NewRefusal {
    pub parts: Vec<PartId>,
    pub release_id: ReleaseId,
    pub release_name: String,
    pub client_download_id: Option<ClientDownloadId>,
    pub reason: String,
    pub cause: RefusalCause,
    pub blocked_by: Option<String>,
    pub unsure: bool,
    pub compared: Option<FileComparison>,
    /// The Tracker whose link failed.
    pub link_of: Option<IndexerId>,
}

/// What Decide reads of one Refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refused {
    pub release_name: String,
    pub reason: String,
    pub cause: Option<RefusalCause>,
    /// Its Download was canceled, stuck, or picked over: a pick may still take it.
    pub blocked: bool,
    /// Its file list is Unsure: a pick may still take it.
    pub unsure: bool,
    /// The one Tracker it is refused on, when its link failed there.
    pub link_of: Option<IndexerId>,
}

impl Refused {
    pub fn is(&self, release: &Release) -> bool {
        self.release_name.eq_ignore_ascii_case(&release.name)
            && (self.link_of.as_ref()).is_none_or(|tracker| *tracker == release.indexer_id)
    }

    pub fn overruled_by_pick(&self) -> bool {
        self.blocked || self.unsure || self.cause.is_some_and(RefusalCause::overruled_by_pick)
    }
}

pub(crate) fn record(
    connection: &Connection,
    job_id: &JobId,
    refusal: &NewRefusal,
) -> Result<(), StoreError> {
    for part_id in &refusal.parts {
        let mut new = Refusal {
            id: RefusalId::generate(),
            part_id: part_id.clone(),
            job_id: job_id.clone(),
            release_id: refusal.release_id.clone(),
            release_name: refusal.release_name.clone(),
            client_download_id: refusal.client_download_id.clone(),
            reason: refusal.reason.clone(),
            cause: Some(refusal.cause),
            refused_at: date::timestamp(date::now_seconds()),
            blocked_by: refusal.blocked_by.clone(),
            unsure: refusal.unsure,
            compared: refusal.compared.clone(),
            link: (refusal.link_of.clone()).map(|indexer_id| FailedLink {
                indexer_id,
                lasting: false,
                ended: false,
            }),
        };
        if new.link.is_some() {
            let known = list_all(connection, std::slice::from_ref(part_id))?;
            let again = known.iter().any(|one| one.is_same_link(&new));
            if let Some(link) = &mut new.link {
                link.lasting = again;
            }
        }
        write(connection, &new)?;
    }
    Ok(())
}

/// The Tracker handed over a link: the Releases refused for theirs may be taken again, but
/// for one that failed twice.
pub(crate) fn links_work(
    connection: &Connection,
    indexer_id: &IndexerId,
) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE refusal SET body = json_set(body, '$.link.ended', json('true'))
         WHERE json_extract(body, '$.link.indexer_id') = ?1
           AND json_extract(body, '$.link.lasting') IS NOT TRUE
           AND json_extract(body, '$.link.ended') IS NOT TRUE",
        [indexer_id.as_str()],
    )?;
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

/// Each Part's Refusals, newest first; a Part with none is left out. `parts` are one Title's.
/// A Blocked one counts for each of them: the Release was turned down, not what it held for
/// one Part.
pub(crate) fn refused(
    connection: &Connection,
    parts: &[PartId],
) -> Result<HashMap<PartId, Vec<Refused>>, StoreError> {
    let mut refused: HashMap<PartId, Vec<Refused>> = HashMap::new();
    for refusal in list(connection, parts)? {
        let read = Refused {
            release_name: refusal.release_name,
            reason: refusal.reason,
            cause: refusal.cause,
            blocked: refusal.blocked_by.is_some(),
            unsure: refusal.unsure,
            link_of: refusal.link.map(|link| link.indexer_id),
        };
        let of = match read.blocked {
            true => parts,
            false => std::slice::from_ref(&refusal.part_id),
        };
        for part_id in of {
            (refused.entry(part_id.clone()).or_default()).push(read.clone());
        }
    }
    Ok(refused)
}

/// Those that stand, newest first.
pub(crate) fn list(connection: &Connection, parts: &[PartId]) -> Result<Vec<Refusal>, StoreError> {
    let mut refusals = list_all(connection, parts)?;
    refusals.retain(|refusal| !refusal.has_ended());
    Ok(refusals)
}

fn list_all(connection: &Connection, parts: &[PartId]) -> Result<Vec<Refusal>, StoreError> {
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

/// Deletes the Title's Refusals named, or with none all of them, and what is kept of the same
/// links' earlier failures. Answers how many, and a
/// `title.refusal_cleared` for each Part that lost one, to publish after commit.
pub(crate) fn clear(
    connection: &mut Connection,
    title_id: &TitleId,
    ids: &[RefusalId],
    by: &str,
) -> Result<(u32, Vec<LoggedEvent>), StoreError> {
    let transaction = connection.transaction()?;
    let title = want::title(&transaction, title_id)?;
    let parts = want::parts(&transaction, title_id)?;
    let part_ids: Vec<PartId> = parts.iter().map(|part| part.id.clone()).collect();
    let refusals = list_all(&transaction, &part_ids)?;
    if let Some(id) = (ids.iter()).find(|id| !refusals.iter().any(|one| one.id == **id)) {
        return Err(StoreError::NotFound(format!("refusal {id} of {title_id}")));
    }
    let named = |one: &Refusal| ids.is_empty() || ids.contains(&one.id);
    let (mut total, mut logged) = (0, Vec::new());
    for part in parts {
        let mut cleared = 0;
        for refusal in refusals.iter().filter(|one| one.part_id == part.id) {
            let goes = named(refusal)
                || (refusal.has_ended())
                    && (refusals.iter()).any(|one| named(one) && one.is_same_link(refusal));
            if goes {
                transaction.execute("DELETE FROM refusal WHERE id = ?1", [&refusal.id])?;
            }
            if named(refusal) && !refusal.has_ended() {
                cleared += 1;
            }
        }
        if cleared > 0 {
            total += cleared;
            let event = Event::TitleRefusalCleared {
                by: by.to_owned(),
                title: title.clone(),
                part,
                cleared,
            };
            logged.push(event_log::append(&transaction, &event)?);
        }
    }
    transaction.commit()?;
    Ok((total, logged))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Refusal stored by an older build has no `blocked_by`, no `cause` and no `link`, and one not Unsure
    /// omits `unsure`: refused on every Tracker, neither blocked nor Unsure.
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
        assert_eq!(refusal.link, None);
        assert_eq!(refusal.cause, None);
    }

    /// A season pack canceled while it brought E01 stays blocked when E02 is missing later. A
    /// Release refused for E01 may still hold a good E02.
    #[test]
    fn only_a_blocked_release_is_refused_for_every_part() {
        let connection = Connection::open_in_memory().expect("opens");
        connection
            .execute_batch(
                "CREATE TABLE refusal (id TEXT, part_id TEXT, job_id TEXT, body TEXT) STRICT",
            )
            .expect("creates");
        let parts = [PartId::generate(), PartId::generate()];
        for (release_name, blocked_by) in [("pack", Some("user:ada".to_owned())), ("short", None)] {
            let refusal = NewRefusal {
                parts: vec![parts[0].clone()],
                release_id: ReleaseId::of(
                    &bowerbird_core::id::IndexerId::new("fake"),
                    release_name,
                ),
                release_name: release_name.to_owned(),
                client_download_id: None,
                reason: String::new(),
                cause: RefusalCause::Canceled,
                blocked_by,
                unsure: false,
                compared: None,
                link_of: None,
            };
            record(&connection, &JobId::generate(), &refusal).expect("records");
        }
        let refused = refused(&connection, &parts).expect("reads");
        let names = |part: &PartId| {
            let mut names: Vec<_> = refused[part]
                .iter()
                .map(|r| r.release_name.as_str())
                .collect();
            names.sort_unstable();
            names
        };
        assert_eq!(
            names(&parts[0]),
            ["pack", "short"],
            "the part it was refused for"
        );
        assert_eq!(names(&parts[1]), ["pack"], "another part of the title");
    }
}

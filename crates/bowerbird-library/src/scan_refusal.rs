//! A scan's refusal of a Media path: kept for `media_path_list` and raised as a `scan_refused` Warning,
//! which a later scan of the Media path that succeeds closes.

use std::collections::{BTreeMap, BTreeSet};
use std::mem::discriminant;
use std::path::{Path, PathBuf};

use bowerbird_core::id::MediaPathId;
use bowerbird_core::store::{StoreError, record};
use bowerbird_core::{ErrorKind, Library, LoggedEvent, OperationError, WarningKind};
use bowerbird_wants::warning::{self, NewWarning, Subject};
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::absent::Absent;
use crate::media_file;

/// Why a scan refused a Media path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "cause", rename_all = "snake_case")]
pub enum ScanRefusalCause {
    /// Its folder reads and holds none of the media files recorded there: an unmounted disk.
    // An older build stored `empty`, and `too_many_gone` for a Media path with some files left:
    // that one is found loaded at the first look.
    #[serde(alias = "empty", alias = "too_many_gone")]
    NoneFound {
        /// Media files recorded there.
        recorded: u32,
    },
    /// Its folder does not exist.
    Missing,
    /// Bowerbird may not read it.
    Unreadable,
    /// It overlaps another Media path or one of Bowerbird's own folders.
    Overlap,
    /// Bowerbird failed while scanning it; the log says why.
    Failed,
}

/// Why a scan refused a Media path, changing nothing in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ScanRefusal {
    /// RFC 3339, UTC.
    pub at: String,
    #[serde(flatten)]
    pub cause: ScanRefusalCause,
    pub reason: String,
    /// What to do about it.
    pub hint: String,
}

impl ScanRefusal {
    pub(crate) fn new(cause: ScanRefusalCause, reason: String, hint: &str) -> Self {
        Self {
            at: bowerbird_core::date::timestamp(bowerbird_core::date::now_seconds()),
            cause,
            reason,
            hint: hint.to_owned(),
        }
    }

    pub(crate) fn overlap(why: String) -> Self {
        Self::new(
            ScanRefusalCause::Overlap,
            why,
            "move the Media path or the folder apart",
        )
    }

    pub(crate) fn failed(error: &OperationError) -> Self {
        let hint = error.hint.as_deref().unwrap_or("the log says more");
        Self::new(ScanRefusalCause::Failed, error.message.clone(), hint)
    }

    /// The operation's error when every Media path refused.
    pub(crate) fn error(&self, media_path_id: &MediaPathId) -> OperationError {
        let kind = match self.cause {
            ScanRefusalCause::Overlap => ErrorKind::Conflict,
            ScanRefusalCause::Missing => ErrorKind::NotFound,
            ScanRefusalCause::NoneFound { .. } | ScanRefusalCause::Unreadable => {
                ErrorKind::Unavailable
            }
            ScanRefusalCause::Failed => ErrorKind::Internal,
        };
        OperationError::new(kind, format!("media path {media_path_id}: {}", self.reason))
            .with_hint(&self.hint)
    }
}

/// A Media path's latest refusal as `library_scan_refusal` stores it, with the path refused: a
/// Media path moved elsewhere shows no refusal of the old place.
#[derive(Debug, Serialize, Deserialize)]
struct KeptRefusal {
    path: PathBuf,
    #[serde(flatten)]
    refusal: ScanRefusal,
}

fn decode_kept(media_path_id: &str, body: &str) -> Result<KeptRefusal, StoreError> {
    record::decode("library_scan_refusal", media_path_id, body)
}

/// The kept refusal of the Media path while it is at `path`.
fn kept_of(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &Path,
) -> Result<Option<ScanRefusal>, StoreError> {
    let body = connection
        .query_row(
            "SELECT body FROM library_scan_refusal WHERE media_path_id = ?1",
            [media_path_id.as_str()],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    let kept = body.map(|body| decode_kept(media_path_id.as_str(), &body));
    Ok((kept.transpose()?)
        .filter(|kept| kept.path == path)
        .map(|kept| kept.refusal))
}

/// Keeps the refusal and raises a `scan_refused` Warning, unless one with the same cause is
/// open: a scheduled scan refusing every interval raises it once. Run it under the store's
/// lock, so a scan that succeeds meanwhile cannot be overtaken.
pub(crate) fn refused(
    connection: &mut Connection,
    media_path_id: &MediaPathId,
    path: &Path,
    refusal: &ScanRefusal,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let transaction = connection.transaction()?;
    let before = kept_of(&transaction, media_path_id, path)?;
    let kept = KeptRefusal {
        path: path.to_path_buf(),
        refusal: refusal.clone(),
    };
    transaction.execute(
        "INSERT INTO library_scan_refusal (media_path_id, body) VALUES (?1, ?2)
             ON CONFLICT (media_path_id) DO UPDATE SET body = excluded.body",
        (media_path_id.as_str(), record::encode(&kept)?),
    )?;
    let says = |refusal: &ScanRefusal| format!("{}; {}", refusal.reason, refusal.hint);
    if before
        .as_ref()
        .is_none_or(|before| says(before) != says(refusal))
    {
        tracing::warn!(media_path = %media_path_id, refused = says(refusal), "library scan refused a Media path");
    }
    let subject = Subject::MediaPath(media_path_id.clone());
    let open = warning::open_about(&transaction, &subject, WarningKind::ScanRefused)?;
    // Counts that differ under the same cause do not raise the Warning again.
    let same =
        before.is_none_or(|before| discriminant(&before.cause) == discriminant(&refusal.cause));
    if !open.is_empty() && same {
        transaction.commit()?;
        return Ok(Vec::new());
    }
    let mut logged = Vec::new();
    for open in open {
        logged.push(warning::close(&transaction, &open.id)?);
    }
    let about = match refusal.cause {
        ScanRefusalCause::NoneFound { .. }
        | ScanRefusalCause::Missing
        | ScanRefusalCause::Unreadable => NOT_LOADED,
        ScanRefusalCause::Overlap | ScanRefusalCause::Failed => media_path_id.as_str(),
    };
    let message = format!("{about}: {}", says(refusal));
    logged.push(warning::raise(
        &transaction,
        &NewWarning {
            kind: WarningKind::ScanRefused,
            subject,
            want_id: None,
            part_ids: Vec::new(),
            paths: Vec::new(),
            reason: Some(refusal.reason.clone()),
            client: None,
            release_id: None,
            release_name: None,
            message,
        },
    )?);
    transaction.commit()?;
    Ok(logged)
}

/// The Media path is not loaded: keeps the refusal a scan makes of it, raises its Warning, and
/// shows its files as not found. An unreadable one says nothing of where its files are. Run it
/// under the store's lock.
pub fn refuse_absent(
    connection: &mut Connection,
    media_path_id: &MediaPathId,
    path: &Path,
    absent: &Absent,
) -> Result<Vec<LoggedEvent>, StoreError> {
    if !matches!(absent, Absent::Unreadable { .. }) {
        let live = media_file::live_paths(connection, media_path_id)?;
        media_file::set_not_found(connection, media_path_id, &live.into_iter().collect())?;
    }
    refused(connection, media_path_id, path, &absent_refusal(absent))
}

pub(crate) fn absent_refusal(absent: &Absent) -> ScanRefusal {
    let (cause, hint) = match absent {
        Absent::Missing { .. } => (ScanRefusalCause::Missing, CHECK_PATH),
        Absent::Unreadable { .. } => (ScanRefusalCause::Unreadable, CHECK_PATH),
        &Absent::NoneFound { recorded, .. } => {
            let recorded = u32::try_from(recorded).unwrap_or(u32::MAX);
            let hint = "check the Media path is mounted, or run library_scan with \
                        confirm_gone: true if its files are really gone";
            (ScanRefusalCause::NoneFound { recorded }, hint)
        }
    };
    ScanRefusal::new(cause, absent.to_string(), hint)
}

/// The title of the Warning for a Media path that is not loaded. The [`Absent`] after it begins
/// with the path.
const NOT_LOADED: &str = "Media path not loaded";

const CHECK_PATH: &str = "check the Media path's path exists and Bowerbird may read it";

/// The start of the hint on every refusal of a Media path that is not loaded.
pub const CHECK_MOUNTED: &str = "check the Media path is mounted";

/// The Media path is loaded: [`close`], if it was kept as not loaded. `None` if it was not.
pub fn loaded_again(
    connection: &mut Connection,
    library: &Library,
    media_path_id: &MediaPathId,
) -> Result<Option<Vec<LoggedEvent>>, StoreError> {
    let transaction = connection.transaction()?;
    if !absent_by_refusal(&transaction, library)?.contains(media_path_id) {
        return Ok(None);
    }
    let logged = close(&transaction, media_path_id)?;
    transaction.commit()?;
    Ok(Some(logged))
}

/// A scan of the Media path succeeded: closes its `scan_refused` Warning and drops its kept
/// refusal, in the scan's transaction.
pub(crate) fn close(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let forgotten = connection.execute(
        "DELETE FROM library_scan_refusal WHERE media_path_id = ?1",
        [media_path_id.as_str()],
    )?;
    if forgotten > 0 {
        tracing::info!(media_path = %media_path_id, "library scan no longer refuses a Media path");
    }
    let subject = Subject::MediaPath(media_path_id.clone());
    warning::open_about(connection, &subject, WarningKind::ScanRefused)?
        .iter()
        .map(|open| warning::close(connection, &open.id))
        .collect()
}

/// Closes the `scan_refused` and `read_only` Warnings of Media paths no longer in the Library,
/// and drops their kept refusals: nothing would scan or probe them again.
pub(crate) fn close_gone_media_paths(
    connection: &Connection,
    media_paths: &BTreeSet<MediaPathId>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let kept: Vec<String> = connection
        .prepare("SELECT media_path_id FROM library_scan_refusal")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    for media_path_id in kept {
        if !media_paths.contains(&MediaPathId::new(&media_path_id)) {
            connection.execute(
                "DELETE FROM library_scan_refusal WHERE media_path_id = ?1",
                [&media_path_id],
            )?;
        }
    }
    let mut logged = Vec::new();
    let about_media_path = [WarningKind::ScanRefused, WarningKind::ReadOnly];
    for open in warning::open_of_kinds(connection, &about_media_path)? {
        let gone = open
            .media_path_id
            .as_ref()
            .is_some_and(|id| !media_paths.contains(id));
        if gone {
            logged.push(warning::close(connection, &open.id)?);
        }
    }
    Ok(logged)
}

/// The kept refusal of each Media path at its configured path.
pub(crate) fn kept(
    connection: &Connection,
    library: &Library,
) -> Result<BTreeMap<MediaPathId, ScanRefusal>, StoreError> {
    let mut refusals = BTreeMap::new();
    for media_path in &library.media_paths {
        if let Some(refusal) = kept_of(connection, &media_path.id, &media_path.path)? {
            refusals.insert(media_path.id.clone(), refusal);
        }
    }
    Ok(refusals)
}

/// The Media paths kept as not loaded.
pub fn absent_by_refusal(
    connection: &Connection,
    library: &Library,
) -> Result<BTreeSet<MediaPathId>, StoreError> {
    Ok(kept(connection, library)?
        .into_iter()
        .filter(|(_, refusal)| {
            matches!(
                refusal.cause,
                ScanRefusalCause::Missing
                    | ScanRefusalCause::Unreadable
                    | ScanRefusalCause::NoneFound { .. }
            )
        })
        .map(|(id, _)| id)
        .collect())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn decoded(body: &serde_json::Value) -> KeptRefusal {
        decode_kept("standup", &body.to_string()).unwrap()
    }

    /// What older builds stored: every cause with its counts, and the two causes
    /// `none_found` took over.
    #[test]
    fn a_refusal_an_older_build_kept_still_reads() {
        let none_found = ScanRefusalCause::NoneFound { recorded: 100 };
        for (cause, reads) in [
            ("missing", ScanRefusalCause::Missing),
            ("empty", none_found.clone()),
            ("too_many_gone", none_found),
        ] {
            for limit in [json!({"max_gone_percent": 10}), json!({"max_gone": "10%"})] {
                let mut body = json!({
                    "path": "/library/standup", "at": "2026-12-13T20:46:06Z", "cause": cause,
                    "reason": "media files are missing", "hint": "check it is mounted",
                    "gone": 11, "recorded": 100,
                });
                let limit = limit.as_object().unwrap().clone();
                body.as_object_mut().unwrap().extend(limit);
                assert_eq!(decoded(&body).refusal.cause, reads, "{body}");
            }
        }
    }
}

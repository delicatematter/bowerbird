//! A scan's refusal of a Media path: kept for `media_path_list` and raised as a `scan_refused` Warning,
//! which a later scan of the Media path that succeeds closes.

use std::collections::{BTreeMap, BTreeSet};
use std::mem::discriminant;
use std::path::{Path, PathBuf};

use bowerbird_core::id::MediaPathId;
use bowerbird_core::store::{StoreError, record};
use bowerbird_core::{ErrorKind, Library, LoggedEvent, OperationError, Percent, WarningKind};
use bowerbird_wants::warning::{self, NewWarning, Subject};
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Why a scan refused a Media path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "cause", rename_all = "snake_case")]
pub enum ScanRefusalCause {
    /// More of its media files are missing than the Library's `ask_before_dropping_more_than` allows.
    TooManyGone(GoneCounts),
    /// It holds nothing, yet media files are recorded there: an unmounted disk.
    Empty(GoneCounts),
    /// Its folder does not exist.
    Missing,
    /// Bowerbird may not read it.
    Unreadable,
    /// It overlaps another Media path or one of Bowerbird's own folders.
    Overlap,
    /// Bowerbird failed while scanning it; the log says why.
    Failed,
}

/// The files behind a `too_many_gone` or `empty` refusal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GoneCounts {
    /// Media files missing from disk, less those whose every Part got a new file in the
    /// same scan.
    pub gone: u32,
    /// Media files recorded in the Media path.
    pub recorded: u32,
    /// The Library's `ask_before_dropping_more_than` when it refused. Kept under its older name: stored refusals hold it.
    pub max_gone: Percent,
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
            ScanRefusalCause::TooManyGone(_) | ScanRefusalCause::Overlap => ErrorKind::Conflict,
            ScanRefusalCause::Missing => ErrorKind::NotFound,
            ScanRefusalCause::Empty(_) | ScanRefusalCause::Unreadable => ErrorKind::Unavailable,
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

/// Bodies kept before #1290 hold `max_gone_percent: 10`; they read as `max_gone: "10%"`, and
/// the Media path's next scan overwrites or drops them.
fn decode_kept(media_path_id: &str, body: &str) -> Result<KeptRefusal, StoreError> {
    let table = "library_scan_refusal";
    let body: serde_json::Value = record::decode(table, media_path_id, body)?;
    let body = rewrite_max_gone_percent(&body).unwrap_or(body);
    record::decode(table, media_path_id, &body.to_string())
}

/// `None` without the old key, or with a value that is not a number 0 or more.
fn rewrite_max_gone_percent(item: &serde_json::Value) -> Option<serde_json::Value> {
    let mut item = item.clone();
    let map = item.as_object_mut()?;
    let percent = map
        .remove("max_gone_percent")?
        .as_f64()
        .and_then(Percent::new)?;
    map.insert("max_gone".to_owned(), percent.to_string().into());
    Some(item)
}

fn kept_refusals(connection: &Connection) -> Result<Vec<(MediaPathId, KeptRefusal)>, StoreError> {
    let mut statement =
        connection.prepare("SELECT media_path_id, body FROM library_scan_refusal")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut kept = Vec::new();
    for row in rows {
        let (media_path_id, body) = row?;
        let refusal = decode_kept(&media_path_id, &body)?;
        kept.push((MediaPathId::new(media_path_id), refusal));
    }
    Ok(kept)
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
    let before = transaction
        .query_row(
            "SELECT body FROM library_scan_refusal WHERE media_path_id = ?1",
            [media_path_id.as_str()],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(|body| decode_kept(media_path_id.as_str(), &body))
        .transpose()?
        .filter(|kept| kept.path == path)
        .map(|kept| kept.refusal);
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
    let message = format!("{media_path_id}: {}", says(refusal));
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
    Ok(kept_refusals(connection)?
        .into_iter()
        .filter(|(id, kept)| {
            library
                .media_path(id)
                .is_some_and(|media_path| media_path.path == kept.path)
        })
        .map(|(id, kept)| (id, kept.refusal))
        .collect())
}

/// Media paths whose last scan refused them as Absent.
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
                    | ScanRefusalCause::Empty(_)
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

    fn counts(gone: u32, max_gone: u8) -> GoneCounts {
        GoneCounts {
            gone,
            recorded: 100,
            max_gone: Percent::whole(max_gone),
        }
    }

    #[test]
    fn counts_only_on_the_causes_that_have_them() {
        // The kept-state fixture's row, as 4ae39ba5 wrote it: every cause carried the counts,
        // zero where unused. Its `max_gone_percent` is rewritten too, then ignored.
        let missing = decoded(&json!({
            "path": "/tmp/bowerbird-kept-state/library/standup", "at": "2026-12-13T20:46:06Z",
            "cause": "missing", "reason": "the folder is not there",
            "hint": "mount it, or change the Media path",
            "gone": 0, "recorded": 0, "max_gone_percent": 0,
        }));
        assert_eq!(missing.refusal.cause, ScanRefusalCause::Missing);
        let written = serde_json::to_value(&missing).unwrap();
        for count in ["gone", "recorded", "max_gone_percent", "max_gone"] {
            assert!(written.get(count).is_none(), "{written}");
        }

        let too_many = json!({
            "path": "/library/standup", "at": "2026-12-13T20:46:06Z", "cause": "too_many_gone",
            "reason": "11 of 100 media files are missing", "hint": "check it is mounted",
            "gone": 11, "recorded": 100, "max_gone": "10%",
        });
        let kept = decoded(&too_many);
        assert_eq!(
            kept.refusal.cause,
            ScanRefusalCause::TooManyGone(counts(11, 10))
        );
        assert_eq!(serde_json::to_value(&kept).unwrap(), too_many);
    }

    #[test]
    fn a_limit_kept_before_1290_reads_as_max_gone() {
        for (cause, gone) in [("too_many_gone", 11), ("empty", 100)] {
            let before = json!({
                "path": "/library/standup", "at": "2026-12-13T20:46:06Z", "cause": cause,
                "reason": "media files are missing", "hint": "check it is mounted",
                "gone": gone, "recorded": 100, "max_gone_percent": 10,
            });
            let kept = decoded(&before);
            let counts = counts(gone, 10);
            let expected = if cause == "empty" {
                ScanRefusalCause::Empty(counts)
            } else {
                ScanRefusalCause::TooManyGone(counts)
            };
            assert_eq!(kept.refusal.cause, expected);
            let written = serde_json::to_value(&kept).unwrap();
            assert_eq!(written["max_gone"], "10%", "{written}");
            assert!(written.get("max_gone_percent").is_none(), "{written}");
        }
    }
}

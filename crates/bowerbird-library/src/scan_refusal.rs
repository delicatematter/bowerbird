//! A scan's refusal of a Media path: kept for `media_path_list` and raised as a `scan_refused` Warning,
//! which a later scan of the Media path that succeeds closes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use bowerbird_core::id::MediaPathId;
use bowerbird_core::{ErrorKind, Library, LoggedEvent, OperationError, WarningKind, text_enum};
use bowerbird_store::warning::{self, NewWarning, Subject};
use bowerbird_store::{StoreError, record};
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

text_enum! {
    /// Why a scan refused a Media path.
    pub enum ScanRefusalCause ("scan refusal cause") {
        /// More of its media files are missing than `max_gone_percent` allows.
        TooManyGone = "too_many_gone",
        /// It holds nothing, yet media files are recorded there: an unmounted disk.
        Empty = "empty",
        /// Its folder does not exist.
        Missing = "missing",
        /// Bowerbird may not read it.
        Unreadable = "unreadable",
        /// It overlaps another Media path or one of Bowerbird's own folders.
        Overlap = "overlap",
        /// Bowerbird failed while scanning it; the log says why.
        Failed = "failed",
    }
}

/// Why a scan refused a Media path, changing nothing in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ScanRefusal {
    /// RFC 3339, UTC.
    pub at: String,
    pub cause: ScanRefusalCause,
    pub reason: String,
    /// What to do about it.
    pub hint: String,
    // #708: these three are zero on the other causes; they belong inside those two.
    /// Media files missing from disk, for `too_many_gone` and `empty`.
    pub gone: u32,
    /// Media files recorded in the Media path, for `too_many_gone` and `empty`.
    pub recorded: u32,
    /// The Library's limit when it refused.
    pub max_gone_percent: u8,
}

impl ScanRefusal {
    pub(crate) fn new(cause: ScanRefusalCause, reason: String, hint: &str) -> Self {
        Self {
            at: bowerbird_core::date::timestamp(bowerbird_core::date::now_seconds()),
            cause,
            reason,
            hint: hint.to_owned(),
            gone: 0,
            recorded: 0,
            max_gone_percent: 0,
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
            ScanRefusalCause::TooManyGone | ScanRefusalCause::Overlap => ErrorKind::Conflict,
            ScanRefusalCause::Missing => ErrorKind::NotFound,
            ScanRefusalCause::Empty | ScanRefusalCause::Unreadable => ErrorKind::Unavailable,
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

fn kept_refusals(connection: &Connection) -> Result<Vec<(MediaPathId, KeptRefusal)>, StoreError> {
    let mut statement =
        connection.prepare("SELECT media_path_id, body FROM library_scan_refusal")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut kept = Vec::new();
    for row in rows {
        let (media_path_id, body) = row?;
        let refusal = record::decode("library_scan_refusal", &media_path_id, &body)?;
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
        .map(|body| {
            record::decode::<KeptRefusal>("library_scan_refusal", media_path_id.as_str(), &body)
        })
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
    let same = before.is_none_or(|before| before.cause == refusal.cause);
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
    for open in warning::list(connection)? {
        let gone = open
            .media_path_id
            .as_ref()
            .is_some_and(|id| !media_paths.contains(id));
        let about_media_path =
            matches!(open.kind, WarningKind::ScanRefused | WarningKind::ReadOnly);
        if about_media_path && gone {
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

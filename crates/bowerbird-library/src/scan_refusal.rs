//! A scan's refusal of a Root: kept for `root_list` and raised as a `scan_refused` Warning,
//! which a later scan of the Root that succeeds closes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use bowerbird_core::id::RootId;
use bowerbird_core::{ErrorKind, LoggedEvent, OperationError, WarningKind, text_enum};
use bowerbird_store::StoreError;
use bowerbird_store::warning::{self, NewWarning, Subject};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

text_enum! {
    /// Why a scan refused a Root.
    pub enum ScanRefusalCause ("scan refusal cause") {
        /// More of its media files are missing than `max_gone_percent` allows.
        TooManyGone = "too_many_gone",
        /// It holds nothing, yet media files are recorded there: an unmounted disk.
        Empty = "empty",
        /// Its folder does not exist.
        Missing = "missing",
        /// Bowerbird may not read it.
        Unreadable = "unreadable",
        /// It overlaps another Root or one of Bowerbird's own folders.
        Overlap = "overlap",
        /// Bowerbird failed while scanning it; the log says why.
        Failed = "failed",
    }
}

/// Why a scan refused a Root, changing nothing in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ScanRefusal {
    /// RFC 3339, UTC.
    pub at: String,
    pub cause: ScanRefusalCause,
    pub reason: String,
    /// What to do about it.
    pub hint: String,
    /// Media files missing from disk, for `too_many_gone` and `empty`.
    pub gone: u32,
    /// Media files recorded in the Root, for `too_many_gone` and `empty`.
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
            "move the Root or the folder apart",
        )
    }

    pub(crate) fn failed(error: &OperationError) -> Self {
        let hint = error.hint.as_deref().unwrap_or("the log says more");
        Self::new(ScanRefusalCause::Failed, error.message.clone(), hint)
    }

    /// The operation's error when every Root refused.
    pub(crate) fn error(&self, root_id: &RootId) -> OperationError {
        let kind = match self.cause {
            ScanRefusalCause::TooManyGone | ScanRefusalCause::Overlap => ErrorKind::Conflict,
            ScanRefusalCause::Missing => ErrorKind::NotFound,
            ScanRefusalCause::Empty | ScanRefusalCause::Unreadable => ErrorKind::Unavailable,
            ScanRefusalCause::Failed => ErrorKind::Internal,
        };
        OperationError::new(kind, format!("root {root_id}: {}", self.reason)).with_hint(&self.hint)
    }
}

/// Each Root's refusal by the path scanned, until a scan of it succeeds. In memory, as
/// `gauges` keeps quiet scans: the Warning is what outlives a restart.
static REFUSED: Mutex<BTreeMap<(RootId, PathBuf), ScanRefusal>> = Mutex::new(BTreeMap::new());

/// Keeps the refusal and raises a `scan_refused` Warning, unless one with the same cause is
/// open: a scheduled scan refusing every interval raises it once. Run it under the store's
/// lock, so a scan that succeeds meanwhile cannot be overtaken.
pub(crate) fn refused(
    connection: &mut Connection,
    root_id: &RootId,
    path: &Path,
    refusal: &ScanRefusal,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let key = (root_id.clone(), path.to_path_buf());
    let before = REFUSED
        .lock()
        .ok()
        .and_then(|mut kept| kept.insert(key, refusal.clone()))
        .map(|before| before.cause);
    let transaction = connection.transaction()?;
    let subject = Subject::Root(root_id.clone());
    let open = warning::open_about(&transaction, &subject, WarningKind::ScanRefused)?;
    // After a restart nothing is kept: the open Warning stands.
    let same = before.is_none_or(|cause| cause == refusal.cause);
    if !open.is_empty() && same {
        return Ok(Vec::new());
    }
    let mut logged = Vec::new();
    for open in open {
        logged.push(warning::close(&transaction, &open.id)?);
    }
    let message = format!(
        "{root_id}: the scan was refused and changed nothing. {}; {}.",
        refusal.reason, refusal.hint
    );
    logged.push(warning::raise(
        &transaction,
        &NewWarning {
            kind: WarningKind::ScanRefused,
            subject,
            want_id: None,
            part_ids: Vec::new(),
            paths: Vec::new(),
            reason: Some(refusal.reason.clone()),
            message,
        },
    )?);
    transaction.commit()?;
    Ok(logged)
}

/// A scan of the Root succeeded: closes its `scan_refused` Warning, in the scan's transaction.
pub(crate) fn close(
    connection: &Connection,
    root_id: &RootId,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let subject = Subject::Root(root_id.clone());
    warning::open_about(connection, &subject, WarningKind::ScanRefused)?
        .iter()
        .map(|open| warning::close(connection, &open.id))
        .collect()
}

/// Forgets the kept refusal once the scan that closed the Warning has committed.
pub(crate) fn forget(root_id: &RootId, path: &Path) {
    if let Ok(mut kept) = REFUSED.lock() {
        kept.remove(&(root_id.clone(), path.to_path_buf()));
    }
}

/// Closes the `scan_refused` and `read_only` Warnings of Roots no longer in the Library:
/// nothing would scan or probe them again.
pub(crate) fn close_gone_roots(
    connection: &Connection,
    roots: &BTreeSet<RootId>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut logged = Vec::new();
    for open in warning::list(connection)? {
        let gone = open.root_id.as_ref().is_some_and(|id| !roots.contains(id));
        let about_root = matches!(open.kind, WarningKind::ScanRefused | WarningKind::ReadOnly);
        if about_root && gone {
            logged.push(warning::close(connection, &open.id)?);
        }
    }
    Ok(logged)
}

/// The kept refusal of each Root at its configured path.
pub(crate) fn kept(library: &bowerbird_core::Library) -> BTreeMap<RootId, ScanRefusal> {
    let Ok(kept) = REFUSED.lock() else {
        return BTreeMap::new();
    };
    kept.iter()
        .filter(|((id, path), _)| library.root(id).is_some_and(|root| &root.path == path))
        .map(|((id, _), refusal)| (id.clone(), refusal.clone()))
        .collect()
}

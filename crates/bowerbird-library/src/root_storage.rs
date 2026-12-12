//! What placing a file in each Root can do, as the worker's probe found it, and
//! `root_list`, which shows it beside what Config says.

use std::collections::BTreeMap;
use std::path::PathBuf;

use bowerbird_core::id::RootId;
use bowerbird_core::plugin::{PlacementMethod, StorageProbe};
use bowerbird_core::{CallContext, ErrorKind, NoInput, Operation, OperationError, Storage};
use bowerbird_store::{Store, StoreError};
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::Serialize;

use crate::library_scan::no_library;
use crate::placement_script::PlacementScript;
use crate::scan_refusal::{self, ScanRefusal};

/// A Root's last probe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct RootProbe {
    /// The path probed; a probe of another path says nothing about this one.
    pub path: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub found: Option<StorageProbe>,
    /// Why the probe could not write in the Root.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// RFC 3339, UTC.
    pub probed_at: String,
}

impl RootProbe {
    /// What the probe found usable, when it probed this path.
    pub fn methods_at(&self, path: &std::path::Path) -> Option<&[PlacementMethod]> {
        (self.path == path)
            .then_some(self.found.as_ref())
            .flatten()
            .map(|found| found.methods.as_slice())
    }
}

pub fn record(
    connection: &Connection,
    root_id: &RootId,
    path: &std::path::Path,
    probed: &Result<StorageProbe, String>,
) -> Result<(), StoreError> {
    let (found, error) = match probed {
        Ok(found) => (Some(serde_json::to_string(found)?), None),
        Err(error) => (None, Some(error.as_str())),
    };
    connection.execute(
        "INSERT INTO root_storage (root_id, path, found, error) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (root_id) DO UPDATE SET path = excluded.path, found = excluded.found,
             error = excluded.error, probed_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
        (root_id.as_str(), path.to_string_lossy(), found, error),
    )?;
    Ok(())
}

pub fn get(connection: &Connection, root_id: &RootId) -> Result<Option<RootProbe>, StoreError> {
    let row = connection
        .query_row(
            "SELECT path, found, error, probed_at FROM root_storage WHERE root_id = ?1",
            [root_id.as_str()],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((path, found, error, probed_at)) = row else {
        return Ok(None);
    };
    Ok(Some(RootProbe {
        path: PathBuf::from(path),
        found: found.map(|f| serde_json::from_str(&f)).transpose()?,
        error,
        probed_at,
    }))
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RootListOutput {
    pub roots: BTreeMap<RootId, RootStatus>,
    /// The Library's `scan_interval_hours`; 0 means the worker never scans.
    pub scan_interval_hours: f64,
}

/// A Root's last scan, whether or not it changed anything.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct LastScan {
    /// RFC 3339, UTC.
    pub at: String,
    pub adopted: u32,
    pub known: u32,
    pub unmatched: u32,
    pub gone: u32,
}

/// The gauges' record as `root_list` shows it; the fields are meant to match.
impl From<crate::gauges::Scanned> for LastScan {
    fn from(scan: crate::gauges::Scanned) -> Self {
        Self {
            at: bowerbird_core::date::timestamp(scan.at),
            adopted: scan.adopted,
            known: scan.known,
            unmatched: scan.unmatched,
            gone: scan.gone,
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RootStatus {
    pub path: PathBuf,
    /// As Config gives it; unset fields mean the probe decides.
    pub storage: Storage,
    /// Absent until the worker of a running `serve` has probed this path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub probe: Option<RootProbe>,
    /// What a placement here tries, in order: Config's, else the probe's, else `zfs`'s.
    /// Empty while the probe found the Root read-only: nothing can be placed there.
    pub effective_methods: Vec<PlacementMethod>,
    /// This process's last scan of the path, else the last logged one. Absent until scanned.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_scan: Option<LastScan>,
    /// Why scans refuse the path: the latest scan's refusal, kept by this process only
    /// while its `scan_refused` Warning outlives a restart; or, as the disk is now, an
    /// overlap with another Root or one of Bowerbird's own folders, which placements refuse
    /// too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<ScanRefusal>,
}

pub struct RootList {
    pub(crate) store: Store,
    pub(crate) placement: PlacementScript,
}

impl Operation for RootList {
    const NAME: &'static str = "root_list";
    const DESCRIPTION: &'static str = "List the Library's Roots with the filesystem under each \
        and what placing a file there can do (block_share, reflink, hardlink, copy), as \
        `serve` found by trying each once with a small file in the Root at startup and after \
        a Config change, and the methods a placement uses: Config's storage when it names \
        them, else what the probe found. Block sharing on ZFS cannot be told from a copy by \
        trying it; it is assumed on ZFS only. Each Root also says when it was last scanned and \
        what that scan found, even a scan that changed nothing, and why scans refuse it: the \
        latest scan's refusal, or an overlap with another Root or one of Bowerbird's own \
        folders, which no scan or placement touches.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = RootListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<RootListOutput, OperationError> {
        let Some(library) = self.placement.library() else {
            return Err(no_library());
        };
        let ids: Vec<RootId> = library.roots.keys().cloned().collect();
        let scanned_library = library.clone();
        let (probes, mut scans) = self
            .store
            .call(move |connection| {
                let probes = ids
                    .into_iter()
                    .map(|id| Ok((get(connection, &id)?, id)))
                    .collect::<Result<Vec<_>, StoreError>>()?;
                let scans = crate::gauges::last_scanned(connection, &scanned_library)?;
                Ok((probes, scans))
            })
            .await?;
        let mut overlaps = {
            let (own, library) = (self.placement.own_folders().clone(), library.clone());
            tokio::task::spawn_blocking(move || own.overlaps(&library))
                .await
                .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?
        };
        let mut refusals = scan_refusal::kept(&library);
        let mut roots = BTreeMap::new();
        for (probe, id) in probes {
            let last_scan = scans.remove(&id).map(LastScan::from);
            let refused = match overlaps.remove(&id) {
                Some(why) => Some(ScanRefusal::overlap(why)),
                None => refusals.remove(&id),
            };
            let Some(root) = library.root(&id) else {
                continue;
            };
            let detected = probe.as_ref().and_then(|p| p.methods_at(&root.path));
            let read_only = probe.as_ref().is_some_and(|p| {
                p.path == root.path && p.found.as_ref().is_some_and(|found| found.read_only)
            });
            roots.insert(
                id,
                RootStatus {
                    path: root.path.clone(),
                    storage: root.storage.clone(),
                    effective_methods: if read_only {
                        Vec::new()
                    } else {
                        root.storage.methods_with(detected).to_vec()
                    },
                    probe,
                    last_scan,
                    refused,
                },
            );
        }
        Ok(RootListOutput {
            roots,
            scan_interval_hours: library.scan_interval_hours,
        })
    }
}

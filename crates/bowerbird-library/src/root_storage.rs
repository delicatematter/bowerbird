//! What placing a file in each Root can do, as the worker's probe found it, and
//! `root_list`, which shows it beside what Config says.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::id::{RootId, TitleId};
use bowerbird_core::plugin::{PlacementMethod, StorageProbe};
use bowerbird_core::{
    CallContext, ErrorKind, Library, LoggedEvent, NoInput, Operation, OperationError, Storage, Tag,
    Title, WarningKind, date,
};
use bowerbird_store::record::{decode, encode};
use bowerbird_store::want::{self, ReadOnlyRoot, ReadOnlyRootOf};
use bowerbird_store::warning::{self, NewWarning, Subject};
use bowerbird_store::{Store, StoreError};
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::media_file::{self, RootHeld};
use crate::root_choice::{self, RootChoice, RootChooser, RootReason};
use crate::scan_refusal::{self, ScanRefusal};

/// A Root's last probe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RootProbe {
    pub root_id: RootId,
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

    /// Whether it found `path` read-only, when it probed that path.
    pub fn read_only_at(&self, path: &std::path::Path) -> bool {
        self.path == path && self.found.as_ref().is_some_and(|found| found.read_only)
    }
}

/// Records a probe. One that finds the Root read-only where the last did not raises its
/// `read_only` Warning, so one a person kept stays closed across retries and restarts; one
/// that could write there closes it.
pub fn record(
    connection: &mut Connection,
    root_id: &RootId,
    path: &std::path::Path,
    probed: &Result<StorageProbe, String>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let (found, error) = match probed {
        Ok(found) => (Some(found.clone()), None),
        Err(error) => (None, Some(error.clone())),
    };
    let probe = RootProbe {
        root_id: root_id.clone(),
        path: path.to_owned(),
        found,
        error,
        probed_at: date::timestamp(date::now_seconds()),
    };
    let transaction = connection.transaction()?;
    // #799: a probe error between two read-only probes loses this, re-raising a kept one.
    let was_read_only = get(&transaction, root_id)?.is_some_and(|last| last.read_only_at(path));
    write(&transaction, &probe)?;
    let subject = Subject::Root(root_id.clone());
    let open = warning::open_about(&transaction, &subject, WarningKind::ReadOnly)?;
    let mut logged = Vec::new();
    match probed {
        Ok(found) if found.read_only => {
            if !was_read_only && open.is_empty() {
                let root = ReadOnlyRoot {
                    root_id: root_id.clone(),
                    path: path.to_owned(),
                    holds_files: false,
                };
                logged.push(warning::raise(
                    &transaction,
                    &NewWarning {
                        kind: WarningKind::ReadOnly,
                        subject,
                        want_id: None,
                        part_ids: Vec::new(),
                        paths: Vec::new(),
                        reason: None,
                        message: root.fact(),
                    },
                )?);
            }
        }
        Ok(_) => {
            for open in open {
                logged.push(warning::close(&transaction, &open.id)?);
            }
        }
        Err(_) => {}
    }
    transaction.commit()?;
    Ok(logged)
}

/// The Roots of `library` whose last probe found their path read-only.
fn read_only_roots(
    connection: &Connection,
    library: &Library,
) -> Result<BTreeSet<RootId>, StoreError> {
    let mut read_only = BTreeSet::new();
    for (id, root) in &library.roots {
        if get(connection, id)?.is_some_and(|probe| probe.read_only_at(&root.path)) {
            read_only.insert(id.clone());
        }
    }
    Ok(read_only)
}

/// Where `title`'s files would go, when that Root is read-only.
fn read_only_choice(
    connection: &Connection,
    library: &Library,
    read_only: &BTreeSet<RootId>,
    title: &Title,
) -> Result<Option<RootChoice>, StoreError> {
    if read_only.is_empty() {
        return Ok(None);
    }
    let placed = media_file::roots_of_title(connection, &title.id)?;
    let choice = root_choice::choose(library, title, &placed);
    Ok(read_only.contains(&choice.root_id).then_some(choice))
}

fn read_only_root(choice: &RootChoice) -> ReadOnlyRoot {
    ReadOnlyRoot {
        root_id: choice.root_id.clone(),
        path: choice.path.clone(),
        holds_files: choice.reason == RootReason::AlreadyThere,
    }
}

/// Why nothing is added or started for a Title that would go to `choice`'s read-only Root.
pub fn read_only_refusal(choice: &RootChoice) -> String {
    read_only_root(choice).refusal()
}

/// The read-only Root a Title's files would go to: `want_add` refuses it, and its Want
/// reads `read_only`.
pub fn read_only_root_of(placement: RootChooser) -> ReadOnlyRootOf {
    Arc::new(move |connection, title| {
        let Some(library) = placement.library() else {
            return Ok(None);
        };
        let read_only = read_only_roots(connection, &library)?;
        let choice = read_only_choice(connection, &library, &read_only, title)?;
        Ok(choice.as_ref().map(read_only_root))
    })
}

/// The Titles among `title_ids` whose files would go to a read-only Root, with where. No
/// Job starts for them. A read: the probe raises the Root's Warning.
pub fn unplaceable(
    connection: &Connection,
    library: &Library,
    title_ids: &BTreeSet<TitleId>,
) -> Result<BTreeMap<TitleId, RootChoice>, StoreError> {
    let read_only = read_only_roots(connection, library)?;
    let mut unplaceable = BTreeMap::new();
    if read_only.is_empty() {
        return Ok(unplaceable);
    }
    for title_id in title_ids {
        let title = want::title(connection, title_id)?;
        if let Some(choice) = read_only_choice(connection, library, &read_only, &title)? {
            unplaceable.insert(title_id.clone(), choice);
        }
    }
    Ok(unplaceable)
}

/// The one write of a probe; its column is a copy from `probe`.
fn write(connection: &Connection, probe: &RootProbe) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO root_storage (root_id, body) VALUES (?1, ?2)
         ON CONFLICT (root_id) DO UPDATE SET body = excluded.body",
        (probe.root_id.as_str(), encode(probe)?),
    )?;
    Ok(())
}

pub fn get(connection: &Connection, root_id: &RootId) -> Result<Option<RootProbe>, StoreError> {
    connection
        .query_row(
            "SELECT body FROM root_storage WHERE root_id = ?1",
            [root_id.as_str()],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(|body| decode("root_storage", root_id.as_str(), &body))
        .transpose()
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RootListOutput {
    pub roots: BTreeMap<RootId, RootStatus>,
    /// Config's `default_root`. Absent with no Library.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_root: Option<RootId>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holds: Option<Tag>,
    /// As Config gives it; unset fields mean the probe decides.
    pub storage: Storage,
    /// Absent until the worker of a running `serve` has probed this path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub probe: Option<RootProbe>,
    /// What a placement here tries, in order: Config's, else the probe's, else `zfs`'s.
    /// Empty while the probe found the Root read-only: nothing can be placed there.
    pub effective_methods: Vec<PlacementMethod>,
    /// The last scan of the path. Absent until scanned.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_scan: Option<LastScan>,
    /// Why scans refuse the path: the latest scan's refusal, kept while its `scan_refused`
    /// Warning is open; or, as the disk is now, an overlap with another Root or one of
    /// Bowerbird's own folders, which placements refuse too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<ScanRefusal>,
    /// What the store holds in it now, not what the last scan saw.
    pub held: RootHeld,
}

pub struct RootList {
    pub(crate) store: Store,
    pub(crate) placement: RootChooser,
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
        folders, which no scan or placement touches. `held` counts the Held Titles with a live \
        file in the Root and its live files. `default_root` is the Root a Title goes to when \
        none holds its Tags. With no Library yet, there is no Root.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = RootListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<RootListOutput, OperationError> {
        let Some(library) = self.placement.library() else {
            return Ok(RootListOutput {
                roots: BTreeMap::new(),
                default_root: None,
            });
        };
        let ids: Vec<RootId> = library.roots.keys().cloned().collect();
        let scanned_library = library.clone();
        let (probes, mut scans, mut refusals, mut held) = self
            .store
            .call(move |connection| {
                let probes = ids
                    .into_iter()
                    .map(|id| Ok((get(connection, &id)?, id)))
                    .collect::<Result<Vec<_>, StoreError>>()?;
                let scans = crate::gauges::last_scanned(connection, &scanned_library)?;
                let refusals = scan_refusal::kept(connection, &scanned_library)?;
                let held = media_file::held_by_root(connection)?;
                Ok((probes, scans, refusals, held))
            })
            .await?;
        let mut overlaps = {
            let (own, library) = (self.placement.own_folders().clone(), library.clone());
            tokio::task::spawn_blocking(move || own.overlaps(&library))
                .await
                .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?
        };
        let mut roots = BTreeMap::new();
        for (probe, id) in probes {
            let last_scan = scans.remove(&id).map(LastScan::from);
            let held = held.remove(&id).unwrap_or_default();
            let refused = match overlaps.remove(&id) {
                Some(why) => Some(ScanRefusal::overlap(why)),
                None => refusals.remove(&id),
            };
            let Some(root) = library.root(&id) else {
                continue;
            };
            let detected = probe.as_ref().and_then(|p| p.methods_at(&root.path));
            let read_only = probe.as_ref().is_some_and(|p| p.read_only_at(&root.path));
            roots.insert(
                id,
                RootStatus {
                    path: root.path.clone(),
                    holds: root.holds.clone(),
                    storage: root.storage.clone(),
                    effective_methods: if read_only {
                        Vec::new()
                    } else {
                        root.storage.methods_with(detected).to_vec()
                    },
                    probe,
                    last_scan,
                    refused,
                    held,
                },
            );
        }
        Ok(RootListOutput {
            roots,
            default_root: Some(library.default_root),
        })
    }
}

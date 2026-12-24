//! What placing a file in each Media path can do, as the worker's probe found it, and
//! `media_path_list`, which shows it beside what Config says.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::id::{MediaPathId, TitleId};
use bowerbird_core::plugin::StorageProbe;
use bowerbird_core::store::record::{decode, encode};
use bowerbird_core::store::{Store, StoreError};
use bowerbird_core::{
    CallContext, ErrorKind, Kind, Library, LoggedEvent, Mode, NoInput, Operation, OperationError,
    Size, Tag, Title, WarningKind, date,
};
use bowerbird_wants::tag;
use bowerbird_wants::want::{
    self, NoMediaPath, NotLoadedMediaPath, ReadOnlyMediaPath, Unplaceable, UnplaceableOf,
};
use bowerbird_wants::warning::{self, KeepReadOnly, NewWarning, Subject};
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::library_config::LibraryConfig;
use crate::library_scan::ScanProgress;
use crate::media_file::{self, MediaPathHeld};
use crate::media_path_choice::{self, MediaPathChoice, MediaPathReason};
use crate::scan_refusal::{self, ScanRefusal};

/// A Media path's last probe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MediaPathProbe {
    pub media_path_id: MediaPathId,
    /// The path probed; a probe of another path says nothing about this one.
    pub path: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub found: Option<StorageProbe>,
    /// Why the probe could not write in the Media path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// RFC 3339, UTC.
    pub probed_at: String,
    /// A person answered `keep` to its `read_only` Warning; a probe that can write there
    /// clears it. Set by [`keep_read_only`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
}

impl MediaPathProbe {
    /// Whether it found `path` read-only, when it probed that path.
    pub fn read_only_at(&self, path: &std::path::Path) -> bool {
        self.path == path && self.found.as_ref().is_some_and(|found| found.read_only)
    }
}

/// Records a probe. One that finds the Media path read-only raises its `read_only` Warning
/// unless one is open or a person kept it; one that could write there closes it and forgets
/// the `keep`. A probe error changes neither, so a mount that comes up late keeps both.
pub fn record(
    connection: &mut Connection,
    media_path_id: &MediaPathId,
    path: &std::path::Path,
    probed: &Result<StorageProbe, String>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let (found, error) = match probed {
        Ok(found) => (Some(found.clone()), None),
        Err(error) => (None, Some(error.clone())),
    };
    let transaction = connection.transaction()?;
    let writable = matches!(probed, Ok(found) if !found.read_only);
    let kept = !writable
        && get(&transaction, media_path_id)?.is_some_and(|last| last.kept && last.path == path);
    let probe = MediaPathProbe {
        media_path_id: media_path_id.clone(),
        path: path.to_owned(),
        found,
        error,
        probed_at: date::timestamp(date::now_seconds()),
        kept,
    };
    write(&transaction, &probe)?;
    let subject = Subject::MediaPath(media_path_id.clone());
    let open = warning::open_about(&transaction, &subject, WarningKind::ReadOnly)?;
    let mut logged = Vec::new();
    match probed {
        Ok(found) if found.read_only => {
            if !kept && open.is_empty() {
                let media_path = ReadOnlyMediaPath {
                    media_path_id: media_path_id.clone(),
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
                        reason: found.denied.clone(),
                        client: None,
                        release_id: None,
                        release_name: None,
                        message: media_path.fact(),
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

/// The Media paths of `library` whose last probe found their path read-only. None in Shadow,
/// where no Probe runs, so a stale row from an Active run counts for nothing.
fn read_only_media_paths(
    connection: &Connection,
    library: &Library,
    mode: Mode,
) -> Result<BTreeSet<MediaPathId>, StoreError> {
    let mut read_only = BTreeSet::new();
    if mode.is_shadow() {
        return Ok(read_only);
    }
    for media_path in &library.media_paths {
        let id = &media_path.id;
        if get(connection, id)?.is_some_and(|probe| probe.read_only_at(&media_path.path)) {
            read_only.insert(id.clone());
        }
    }
    Ok(read_only)
}

pub fn any_read_only(
    connection: &Connection,
    library: &Library,
    mode: Mode,
) -> Result<bool, StoreError> {
    Ok(!read_only_media_paths(connection, library, mode)?.is_empty())
}

/// The Media paths nothing is downloaded for now.
#[derive(Debug, Default)]
struct Closed {
    /// Kept as not loaded by the last look at each (BEHAVIORS.md 8.4).
    not_loaded: BTreeSet<MediaPathId>,
    /// [`read_only_media_paths`].
    read_only: BTreeSet<MediaPathId>,
}

impl Closed {
    fn read(connection: &Connection, library: &Library, mode: Mode) -> Result<Self, StoreError> {
        Ok(Self {
            not_loaded: scan_refusal::absent_by_refusal(connection, library)?,
            read_only: read_only_media_paths(connection, library, mode)?,
        })
    }
}

fn no_media_path(title: &Title, none_at_all: bool) -> Unplaceable {
    Unplaceable::NoMediaPath(NoMediaPath {
        kind: title.kind,
        tags: title.tags.clone(),
        none_at_all,
    })
}

/// Whether the Library has no Media path: every way a Want is made is refused then.
pub fn no_media_path_at_all(library: Option<&Library>) -> bool {
    library.is_none_or(|library| library.media_paths.is_empty())
}

/// Why `title`'s files have nowhere to go, if they have not: no Media path takes it, or the one
/// that does is not loaded or read-only. `placed` is where its files are and its pick.
fn unplaceable_title(
    library: &Library,
    closed: &Closed,
    title: &Title,
    placed: &want::TitleMediaPaths,
) -> Option<Unplaceable> {
    let Some(choice) = media_path_choice::choose(library, title, placed) else {
        return Some(no_media_path(title, no_media_path_at_all(Some(library))));
    };
    if closed.not_loaded.contains(&choice.media_path_id) {
        return Some(Unplaceable::NotLoaded(NotLoadedMediaPath {
            media_path_id: choice.media_path_id,
            path: choice.path,
        }));
    }
    if !closed.read_only.contains(&choice.media_path_id) {
        return None;
    }
    Some(Unplaceable::ReadOnly(ReadOnlyMediaPath {
        holds_files: choice.reason == MediaPathReason::AlreadyThere,
        media_path_id: choice.media_path_id,
        path: choice.path,
    }))
}

/// [`unplaceable_title`] of each of `titles`, the probes and Media paths read once for all.
fn unplaceable_titles(
    connection: &Connection,
    library: &Library,
    closed: &Closed,
    titles: &[&Title],
    placed: Option<&HashMap<TitleId, want::TitleMediaPaths>>,
) -> Result<HashMap<TitleId, Unplaceable>, StoreError> {
    let read;
    let placed = match placed {
        Some(placed) => placed,
        None => {
            let ids: Vec<&TitleId> = titles.iter().map(|title| &title.id).collect();
            read = want::media_paths_of_titles(connection, &ids)?;
            &read
        }
    };
    Ok(titles
        .iter()
        .filter_map(|title| {
            let placed = placed.get(&title.id).cloned().unwrap_or_default();
            unplaceable_title(library, closed, title, &placed).map(|why| (title.id.clone(), why))
        })
        .collect())
}

/// A Media path a person may pick for a Title at title_create.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct MediaPathOffer {
    pub media_path_id: MediaPathId,
    /// Its last probe found it read-only: title_create refuses it.
    pub read_only: bool,
}

/// [`media_path_choice::offered`], each with its state.
pub fn offers_with_state(
    connection: &Connection,
    library: &Library,
    mode: Mode,
    title: &Title,
    choice: Option<&MediaPathChoice>,
) -> Result<Vec<MediaPathOffer>, StoreError> {
    let read_only = read_only_media_paths(connection, library, mode)?;
    Ok(media_path_choice::offered(library, title, choice)
        .into_iter()
        .map(|media_path_id| MediaPathOffer {
            read_only: read_only.contains(&media_path_id),
            media_path_id,
        })
        .collect())
}

/// Why a Title is [`Unplaceable`]: `title_create` refuses it, unless its Media path is only not
/// loaded, and its Want reads `not_loaded`, `read_only` or `no_place`.
pub fn unplaceable_of(library_config: LibraryConfig, mode: Mode) -> UnplaceableOf {
    Arc::new(move |connection, titles, placed| {
        let Some(library) = library_config.library() else {
            return Ok((titles.iter())
                .map(|title| (title.id.clone(), no_media_path(title, true)))
                .collect());
        };
        let closed = Closed::read(connection, &library, mode)?;
        unplaceable_titles(connection, &library, &closed, titles, placed)
    })
}

/// The Titles among `title_ids` no Job starts for, and why. A read: the probe raises a read-only
/// Media path's Warning, the Engine's look one's that is not loaded, [`warn_no_media_path`] the
/// rest.
pub fn unplaceable(
    connection: &Connection,
    library: &Library,
    mode: Mode,
    title_ids: &BTreeSet<TitleId>,
) -> Result<BTreeMap<TitleId, Unplaceable>, StoreError> {
    let closed = Closed::read(connection, library, mode)?;
    let titles = titles_of(connection, title_ids)?;
    let titles: Vec<&Title> = titles.iter().collect();
    Ok(
        unplaceable_titles(connection, library, &closed, &titles, None)?
            .into_iter()
            .collect(),
    )
}

fn titles_of(
    connection: &Connection,
    title_ids: &BTreeSet<TitleId>,
) -> Result<Vec<Title>, StoreError> {
    (title_ids.iter())
        .map(|title_id| want::title(connection, title_id))
        .collect()
}

/// The Media paths the files of `title_ids` go to.
pub fn media_paths_for(
    connection: &Connection,
    library: &Library,
    title_ids: &BTreeSet<TitleId>,
) -> Result<BTreeSet<MediaPathId>, StoreError> {
    let titles = titles_of(connection, title_ids)?;
    let ids: Vec<&TitleId> = title_ids.iter().collect();
    let mut placed = want::media_paths_of_titles(connection, &ids)?;
    Ok((titles.iter())
        .filter_map(|title| {
            let placed = placed.remove(&title.id).unwrap_or_default();
            media_path_choice::choose(library, title, &placed)
        })
        .map(|choice| choice.media_path_id)
        .collect())
}

/// Raises one `no_media_path` Warning per [`NoMediaPath::cause`] among the Titles of matched Wants, and closes
/// those whose cause no Title has now. Logs in the caller's transaction. Unfinished Onboarding
/// has not reached the Media paths yet: none is raised.
pub fn warn_no_media_path(
    connection: &Connection,
    library: &Library,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut causes: BTreeMap<String, Vec<Title>> = BTreeMap::new();
    if crate::onboarding::unfinished(connection, Some(library.media_paths.len()))? {
        return warning::no_media_path(connection, &causes);
    }
    let titles = want::matched_titles(connection)?;
    let mut unplaceable = unplaceable_titles(
        connection,
        library,
        &Closed::default(),
        &titles.iter().collect::<Vec<_>>(),
        None,
    )?;
    for title in titles {
        if let Some(Unplaceable::NoMediaPath(none)) = unplaceable.remove(&title.id) {
            causes
                .entry(none.cause().to_owned())
                .or_default()
                .push(title);
        }
    }
    warning::no_media_path(connection, &causes)
}

/// Marks the Media path's last probe `kept`, for `warning_answer` `keep` on its `read_only`
/// Warning.
pub fn keep_read_only() -> KeepReadOnly {
    Arc::new(|connection, media_path_id| {
        if let Some(mut probe) = get(connection, media_path_id)? {
            probe.kept = true;
            write(connection, &probe)?;
        }
        Ok(())
    })
}

/// The one write of a probe; its column is a copy from `probe`.
fn write(connection: &Connection, probe: &MediaPathProbe) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO media_path_storage (media_path_id, body) VALUES (?1, ?2)
         ON CONFLICT (media_path_id) DO UPDATE SET body = excluded.body",
        (probe.media_path_id.as_str(), encode(probe)?),
    )?;
    Ok(())
}

pub fn get(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<Option<MediaPathProbe>, StoreError> {
    connection
        .query_row(
            "SELECT body FROM media_path_storage WHERE media_path_id = ?1",
            [media_path_id.as_str()],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(|body| decode("media_path_storage", media_path_id.as_str(), &body))
        .transpose()
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MediaPathListOutput {
    /// In Config's order: a new Title goes to the first with a rule it matches.
    pub media_paths: Vec<MediaPathStatus>,
    /// What the store holds in all the Media paths together: a Title in two counts once.
    pub held: MediaPathHeld,
    /// Every Tag some Title shows: what a placement rule may name.
    pub tags: Vec<Tag>,
}

#[cfg(test)]
impl MediaPathListOutput {
    pub(crate) fn status(&self, id: &str) -> &MediaPathStatus {
        self.media_paths
            .iter()
            .find(|status| status.media_path_id.as_str() == id)
            .expect("listed")
    }
}

/// A Media path's last scan, whether or not it changed anything.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct LastScan {
    /// RFC 3339, UTC.
    pub at: String,
    pub adopted: u32,
    pub known: u32,
    pub unmatched: u32,
    pub gone: u32,
    /// The films' and episodes' files it saw, however deep they lie, taken in or not. Absent
    /// from a scan of an older version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<u32>,
    /// How long the scan took.
    pub seconds: f64,
}

/// The gauges' record as `media_path_list` shows it; the fields are meant to match.
impl From<crate::gauges::Scanned> for LastScan {
    fn from(scan: crate::gauges::Scanned) -> Self {
        Self {
            at: bowerbird_core::date::timestamp(scan.at),
            adopted: scan.adopted,
            known: scan.known,
            unmatched: scan.unmatched,
            gone: scan.gone,
            files: scan.files,
            seconds: scan.seconds,
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MediaPathStatus {
    pub media_path_id: MediaPathId,
    pub path: PathBuf,
    /// Where qBittorrent saves its downloads, as Config gives it; absent when none is its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_folder: Option<PathBuf>,
    /// Whether new films go here, as Config gives it.
    pub films: bool,
    /// Whether new shows go here, as Config gives it.
    pub shows: bool,
    /// Which of them go here, by their Tags, as Config gives them.
    pub tags: Vec<Vec<Tag>>,
    /// The Kinds it is the last to take: a Title no other takes goes here.
    pub default_for: Vec<Kind>,
    /// What a save without it would refuse; empty when it can be removed. Not the scan's `refused`.
    pub remove_refused: Vec<String>,
    /// What placing a file here can do, found by trying each method once with a small file
    /// at startup and after a Config change. Placement does not read it: it tries again for each
    /// file. Absent until the worker of a running `serve` has probed this path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub probe: Option<MediaPathProbe>,
    /// The probe found it read-only: nothing can be placed there.
    pub read_only: bool,
    /// Files are copied here from its download folder, so each takes its space twice. False also
    /// until the copy check has an answer.
    pub copies: bool,
    /// A scan of it runs now; `last_scan` is the one before.
    pub scanning: bool,
    /// How far that scan is; absent while none runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<ScanProgress>,
    /// The last scan of the path. Absent until scanned.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_scan: Option<LastScan>,
    /// Why scans refuse the path: the latest scan's refusal, kept until a scan of it
    /// succeeds; or, as the disk is now, an overlap with another Media path or one of
    /// Bowerbird's own folders, which placements refuse too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<ScanRefusal>,
    /// What the store holds in it now, not what the last scan saw.
    pub held: MediaPathHeld,
    /// Room left on its filesystem ([`crate::gauges::Space`]), read on each call. Absent when
    /// the folder cannot be read or does not answer in 2 s.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub free: Option<Size>,
    /// Its filesystem's size; absent with `free`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<Size>,
}

pub struct MediaPathList {
    pub(crate) store: Store,
    pub(crate) library_config: LibraryConfig,
    pub(crate) statting: crate::gauges::Statting,
    pub(crate) remove_refused_of: bowerbird_core::RemoveRefusedOf<MediaPathId>,
    pub(crate) scanning: crate::library_scan::Scanning,
    pub(crate) copy_checks: crate::copy_checks::CopyChecks,
}

impl Operation for MediaPathList {
    const NAME: &'static str = "media_path_list";
    const DESCRIPTION: &'static str = "The Library's Media paths in order, each with its \
        placement rules (a new Title goes to the first with a rule it matches: its Kind and \
        every Tag the rule names), what placing a file there can do, its last scan and why scans \
        refuse it, what it holds and its free room. `tags` is every Tag a rule may name.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = MediaPathListOutput;

    async fn call(
        &self,
        _: CallContext,
        _: NoInput,
    ) -> Result<MediaPathListOutput, OperationError> {
        let Some(library) = self.library_config.library() else {
            let tags = self
                .store
                .read(|connection| tag::in_use(connection))
                .await?;
            return Ok(MediaPathListOutput {
                media_paths: Vec::new(),
                held: MediaPathHeld::default(),
                tags,
            });
        };
        let ids: Vec<MediaPathId> = library.media_path_ids().cloned().collect();
        let scanned_library = library.clone();
        let (
            probes,
            mut scans,
            mut refusals,
            media_file::Held {
                mut by_media_path,
                all,
            },
            tags,
        ) = self
            .store
            // A read of every live file: requests sent with it, each signed in on the writer,
            // never wait for it.
            .read(move |connection| {
                let held = media_file::held_by_media_path(connection, &ids)?;
                let probes = ids
                    .into_iter()
                    .map(|id| Ok((get(connection, &id)?, id)))
                    .collect::<Result<Vec<_>, StoreError>>()?;
                let scans = crate::gauges::last_scanned(connection, &scanned_library)?;
                let refusals = scan_refusal::kept(connection, &scanned_library)?;
                let tags = tag::in_use(connection)?;
                Ok((probes, scans, refusals, held, tags))
            })
            .await?;
        let mut remove_refused =
            (self.remove_refused_of)(library.media_path_ids().cloned().collect()).await?;
        let mut spaces = crate::gauges::spaces(&library, &self.statting).await;
        let mut overlaps = {
            let (own, library) = (self.library_config.own_folders().clone(), library.clone());
            tokio::task::spawn_blocking(move || own.overlaps(&library))
                .await
                .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?
        };
        let mut media_paths = Vec::new();
        for (probe, id) in probes {
            let last_scan = scans.remove(&id).map(LastScan::from);
            let progress = self.scanning.progress(&id);
            let held = by_media_path.remove(&id).unwrap_or_default();
            let refused = match overlaps.remove(&id) {
                Some(why) => Some(ScanRefusal::overlap(why)),
                None => refusals.remove(&id),
            };
            let Some(media_path) = library.media_path(&id) else {
                continue;
            };
            let space = spaces.remove(&id);
            let read_only = probe
                .as_ref()
                .is_some_and(|p| p.read_only_at(&media_path.path));
            media_paths.push(MediaPathStatus {
                media_path_id: id,
                path: media_path.path.clone(),
                download_folder: media_path.own_download_folder().map(Into::into),
                films: media_path.films,
                shows: media_path.shows,
                tags: media_path.tags.clone(),
                default_for: library.defaults_of(&media_path.id),
                remove_refused: remove_refused.remove(&media_path.id).unwrap_or_default(),
                read_only,
                probe,
                copies: self.copy_checks.copies(&media_path.id),
                scanning: progress.is_some(),
                progress,
                last_scan,
                refused,
                held,
                free: space.map(|s| Size::from_bytes(s.free)),
                total: space.map(|s| Size::from_bytes(s.total)),
            });
        }
        Ok(MediaPathListOutput {
            media_paths,
            held: all,
            tags,
        })
    }
}

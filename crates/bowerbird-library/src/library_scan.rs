use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque, btree_map};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bowerbird_core::confined;
use bowerbird_core::id::{MediaPathId, PartId, TitleId};
use bowerbird_core::plugin::{Container, ContainerReader, Parser, ReadFailure, placing_for};
use bowerbird_core::store::{Store, StoreError, event_log, record};
use bowerbird_core::title::comparable;
use bowerbird_core::{
    CallContext, ConfigKind, ErrorKind, Event, EventBus, ExternalIds, Library, LibraryPath, Limit,
    LoggedEvent, MediaPath, Nudge, Numbering, Offset, Operation, OperationError, Page,
    ParsedRelease, PartState, ReplacedFile, Resolution, WarningKind,
};
use bowerbird_profiles::parser::ShowParser;
use bowerbird_wants::warning::{self, NewWarning, Subject};
use bowerbird_wants::{cleanup, want};
use regex::Regex;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::absent::{self, Absent};
use crate::copy_checks::CopyChecks;
use crate::doctor::{self, FactsOf, FileCopy};
use crate::file_warnings;
use crate::files::FileAt;
use crate::files_name::{self, FilesName};
use crate::film_matcher::{
    self, Clues, Unmatchable, is_disc_file, is_disc_folder, is_extras_folder, is_main_video,
    named_folder, regex,
};
use crate::found::{FoundOnDisk, StoredFound};
use crate::gauges::{self, Scanned};
use crate::in_flight;
use crate::library_config::LibraryConfig;
use crate::media_file::{
    self, Adopted, Adoption, FoundEpisode, FoundFilm, FoundShow, Joins, Piece,
};
use crate::moved;
use crate::re_added;
use crate::recognize;
use crate::same_file;
use crate::scan_refusal::{self, ScanRefusal, absent_refusal};
use crate::unmatched;
use crate::{episode_matcher, folder_id};

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LibraryScanInput {
    /// Default: every media path.
    #[serde(default)]
    pub media_path_id: Option<MediaPathId>,
    /// Mark a media path's files gone when none of them is there. Check it is mounted first.
    #[serde(default)]
    pub confirm_gone: bool,
    /// Only one no scan has ended in yet; none is no error.
    #[serde(default)]
    pub unscanned: bool,
}

#[derive(Debug)]
pub struct LibraryScanOutput {
    pub media_paths: BTreeMap<MediaPathId, MediaPathScan>,
}

/// What a scan found in one Media path.
#[derive(Debug, Default)]
pub struct MediaPathScan {
    /// Parts adopted: a multi-episode file counts once for each episode it holds, and a
    /// file marked gone that is back counts again.
    pub adopted: u32,
    /// Files already recorded by an earlier scan or placement.
    pub known: u32,
    /// Recorded files found at another path, here or in another Media path: each record
    /// moved with its file, keeping its Title, Part and quality.
    pub moved: u32,
    /// Files it could not match.
    pub unmatched: u32,
    /// Media files missing from disk, now marked gone. Each Title that lost its file
    /// raises a `file_gone` Warning; nothing is fetched until a person answers it.
    pub gone: u32,
    pub adopted_list: Vec<Adopted>,
    /// By path.
    pub unmatched_list: Vec<Unmatched>,
    pub gone_list: Vec<LibraryPath>,
    /// Why this Media path was not scanned, changing nothing in it. The other Media paths are
    /// scanned regardless.
    pub refused: Option<ScanRefusal>,
}

impl MediaPathScan {
    fn new(adoption: Adoption, gone: Vec<LibraryPath>) -> Self {
        Self {
            adopted: count(adoption.adopted.len()),
            known: adoption.known,
            moved: 0,
            unmatched: counted(&adoption.unmatched),
            gone: count(gone.len()),
            adopted_list: adoption.adopted,
            unmatched_list: adoption.unmatched,
            gone_list: gone,
            refused: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Unmatched {
    pub path: LibraryPath,
    pub reason: Unmatchable,
}

/// What a `library_scan` call started.
#[derive(Debug, Serialize, JsonSchema)]
pub struct LibraryScanStarted {
    /// RFC 3339, UTC.
    pub started_at: String,
    /// The media paths it scans.
    pub media_paths: Vec<MediaPathId>,
}

/// Scans the Library's Media paths: the operation, and the worker's timer.
#[derive(Clone)]
pub struct LibraryScan {
    pub(crate) store: Store,
    bus: EventBus,
    library_config: LibraryConfig,
    /// Reads what a file says about itself when its name places nothing.
    reader: Arc<dyn ContainerReader>,
    reads: ReadCount,
    scanning: Scanning,
    copy_checks: CopyChecks,
    /// Awaited after each chunk of [`adopt_chunk`] commits.
    #[cfg(test)]
    between_chunks: Option<BetweenChunks>,
}

#[cfg(test)]
type BetweenChunks =
    Arc<dyn Fn() -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// The Media paths a scan is in now, as `media_path_list` serves them: a page opened mid-scan
/// missed the start Nudge. Counted, since a scan for moved files may overlap a scan Task; the
/// first one's progress is served.
#[derive(Debug, Clone, Default)]
pub(crate) struct Scanning(Arc<Mutex<BTreeMap<MediaPathId, (usize, Progress)>>>);

impl Scanning {
    /// How far the scan of it is; `None` while none runs.
    pub(crate) fn progress(&self, media_path_id: &MediaPathId) -> Option<ScanProgress> {
        (self.lock().get(media_path_id)).map(|(_, progress)| progress.get())
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<MediaPathId, (usize, Progress)>> {
        // A panic while held leaves the map itself whole.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// How far a running scan is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ScanProgress {
    /// The video files found so far; all of them once `done` is there.
    pub files: u32,
    /// How many of `files` it is done with. Absent until every folder is listed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<u32>,
}

/// One scan's [`ScanProgress`], sent to open pages at most once a [`Progress::EVERY`]. The first
/// with the total and the last are always sent: a scan of a second or less is shown by little else.
#[derive(Debug, Clone, Default)]
struct Progress {
    at: Arc<Mutex<(ScanProgress, Option<Instant>)>>,
    /// `None` for a scan no page shows.
    shown: Option<(EventBus, MediaPathId)>,
}

impl Progress {
    const EVERY: Duration = Duration::from_millis(250);

    fn get(&self) -> ScanProgress {
        self.at.lock().unwrap_or_else(PoisonError::into_inner).0
    }

    fn set(&self, files: usize, done: Option<usize>) {
        let now = ScanProgress {
            files: count(files),
            done: done.map(count),
        };
        let mut at = self.at.lock().unwrap_or_else(PoisonError::into_inner);
        let total_known = now.done.is_some() && at.0.done.is_none();
        let last = now.done == Some(now.files);
        at.0 = now;
        let Some((bus, media_path_id)) = &self.shown else {
            return;
        };
        if total_known || last || at.1.is_none_or(|sent| sent.elapsed() >= Self::EVERY) {
            at.1 = Some(Instant::now());
            bus.nudge(Nudge::ScanProgress {
                media_path_id: media_path_id.clone(),
                files: now.files,
                done: now.done,
            });
        }
    }
}

/// The Media paths a scan of `media_path_id`, or of all, walks.
fn scanned<'a>(
    library: &'a Library,
    media_path_id: Option<&MediaPathId>,
) -> Result<Vec<&'a MediaPath>, OperationError> {
    match media_path_id {
        Some(id) => match library.media_path(id) {
            Some(media_path) => Ok(vec![media_path]),
            None => Err(no_media_path(library, id)),
        },
        None => Ok(library.media_paths.iter().collect()),
    }
}

/// What every operation that needs the Library answers when there is none.
pub(crate) fn no_library() -> OperationError {
    OperationError::new(ErrorKind::NotFound, "no library is configured").with_hint(format!(
        "create the {} item {} with settings_save; config_list with kind library shows its errors",
        <Library as ConfigKind>::KEY,
        Library::ID
    ))
}

/// What every operation that names a Media path answers when the Library has no such Media path.
pub(crate) fn no_media_path(library: &Library, id: &MediaPathId) -> OperationError {
    let names: Vec<&str> = library.media_path_ids().map(MediaPathId::as_str).collect();
    OperationError::new(ErrorKind::NotFound, format!("no media path {id}"))
        .with_hint(format!("the media paths are {}", names.join(", ")))
}

impl LibraryScan {
    pub fn new(
        store: Store,
        bus: EventBus,
        library_config: LibraryConfig,
        reader: Arc<dyn ContainerReader>,
    ) -> Self {
        Self {
            store,
            bus,
            library_config,
            reader,
            reads: ReadCount::default(),
            scanning: Scanning::default(),
            copy_checks: CopyChecks::default(),
            #[cfg(test)]
            between_chunks: None,
        }
    }

    pub(crate) fn reader(&self) -> Arc<dyn ContainerReader> {
        Arc::clone(&self.reader)
    }

    /// This scan with its reads counted in `reads`, apart from every other scan's.
    #[must_use]
    pub fn counting(&self, reads: &ReadCount) -> Self {
        Self {
            reader: Arc::new(Counted(Arc::clone(&self.reader), reads.clone())),
            reads: reads.clone(),
            ..self.clone()
        }
    }

    /// What the last copy checks found; every clone of this scan shares it.
    pub fn copy_checks(&self) -> &CopyChecks {
        &self.copy_checks
    }

    /// What `media_path_list` reads; every clone of this scan shares it.
    pub(crate) fn scanning(&self) -> Scanning {
        self.scanning.clone()
    }

    /// `library_unmatched`, reading extra videos with this scan's reader.
    pub(crate) fn unmatched(&self, facts_of: &FactsOf) -> LibraryUnmatched {
        LibraryUnmatched {
            store: self.store.clone(),
            library_config: self.library_config.clone(),
            reader: Arc::clone(&self.reader),
            facts_of: Arc::clone(facts_of),
        }
    }

    /// The Media paths a scan of `media_path_id`, or of all, walks, in order.
    pub fn media_paths(
        &self,
        media_path_id: Option<&MediaPathId>,
    ) -> Result<Vec<MediaPathId>, OperationError> {
        let library = self.library_config.library().ok_or_else(no_library)?;
        Ok(scanned(&library, media_path_id)?
            .into_iter()
            .map(|media_path| media_path.id.clone())
            .collect())
    }

    /// Closes the Warnings of Media paths no longer in the Library, and takes what their scans
    /// listed off the Import tab: at a change of the Library, and before a scan of every Media
    /// path.
    pub async fn close_gone_media_paths(&self) {
        let Some(library) = self.library_config.library() else {
            return;
        };
        let configured: BTreeSet<MediaPathId> = library.media_path_ids().cloned().collect();
        let bus = self.bus.clone();
        let closed = self
            .store
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let mut logged = scan_refusal::close_gone_media_paths(&transaction, &configured)?;
                let unlisted = unmatched::unlist_all_but(&transaction, &configured)?;
                if !unlisted.is_empty() {
                    logged.extend(unmatched::warn_not_imported(&transaction)?);
                }
                transaction.commit()?;
                for event in logged {
                    bus.publish(event);
                }
                for media_path_id in unlisted {
                    bus.nudge(Nudge::Scan {
                        media_path_id,
                        running: false,
                    });
                }
                Ok(())
            })
            .await;
        if let Err(error) = closed {
            tracing::error!(%error, "closing the warnings of media paths no longer configured");
        }
    }

    /// Scans `media_path_id`, or every Media path one at a time. A Media path that refuses is reported in
    /// its `refused` and the rest go on; only when every Media path refused is it an error.
    pub async fn scan(&self, input: LibraryScanInput) -> Result<LibraryScanOutput, OperationError> {
        self.scan_by(input, None).await
    }

    /// [`Self::scan`] for `by`, the Caller its `media_path.scanned` names.
    pub async fn scan_by(
        &self,
        input: LibraryScanInput,
        by: Option<String>,
    ) -> Result<LibraryScanOutput, OperationError> {
        let Some(library) = self.library_config.library() else {
            return Err(no_library());
        };
        let LibraryScanInput {
            media_path_id,
            confirm_gone,
            unscanned: _,
        } = input;
        let media_paths = scanned(&library, media_path_id.as_ref())?;
        if media_path_id.is_none() {
            self.close_gone_media_paths().await;
        }
        // Before following: a record still under the removed id would be off every Media path.
        // A failure stops the scan, since scanning without it lists the films as second videos.
        let config = library.clone();
        let taken = self
            .store
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let taken = re_added::take_over(&transaction, &config)?;
                transaction.commit()?;
                Ok(taken)
            })
            .await
            .map_err(OperationError::from)?;
        for re_added::TakenOver { from, to, rows } in taken {
            tracing::info!(%from, %to, rows, "a media path added again took over its folder's records");
        }
        // Config refused this at load; a symlink changed since is caught here.
        let overlaps = {
            let (own, library) = (self.library_config.own_folders().clone(), library.clone());
            bowerbird_core::blocking(move || own.overlaps(&library)).await?
        };
        let scanning: BTreeSet<MediaPathId> = media_paths.iter().map(|m| m.id.clone()).collect();
        let left_out: BTreeSet<MediaPathId> = overlaps.keys().cloned().collect();
        let reader = self.reader.as_ref();
        let followed = moved::follow(
            &self.store,
            &self.bus,
            reader,
            &self.reads,
            &library,
            &scanning,
            &left_out,
            confirm_gone,
        )
        .await;
        // A failed follow leaves moved files to be marked gone and adopted anew.
        let moved::Followed {
            mut moved,
            mut awaiting_confirm,
        } = followed.unwrap_or_else(|error| {
            tracing::error!(%error, "finding moved files");
            moved::Followed::default()
        });
        tracing::debug!(
            media_paths = scanning.len(),
            left_out = left_out.len(),
            confirm_gone,
            moved = moved.len(),
            awaiting_confirm = awaiting_confirm.len(),
            "library scan started"
        );
        let mut scanned = BTreeMap::new();
        let mut first_refusal = None;
        for media_path in media_paths {
            let (media_path_id, path) = (media_path.id.clone(), media_path.path.clone());
            let options = ScanOptions {
                shows_only: media_path.takes_only(true),
                confirm_gone,
                by: by.clone(),
            };
            let in_scan = InScan::start(&self.bus, &self.scanning, &media_path_id);
            let stopped = match overlaps.get(&media_path_id) {
                Some(why) => Err(Stopped::Refused(ScanRefusal::overlap(why.clone()))),
                None => {
                    let awaiting = awaiting_confirm.remove(&media_path_id).unwrap_or_default();
                    let progress = in_scan.progress.clone();
                    self.scan_media_path(media_path, options, awaiting, progress)
                        .await
                }
            };
            let scanned_media_path = match stopped {
                Ok(scan) => Ok(scan),
                Err(Stopped::Recorded(refusal)) => Err(refusal),
                Err(Stopped::Refused(refusal)) => {
                    self.record_refusal(&media_path_id, path, &refusal).await;
                    Err(refusal)
                }
            };
            // Listed by another Media path's scan before this one took the same file in.
            if scanned_media_path
                .as_ref()
                .is_ok_and(|scan| scan.adopted > 0)
                && let Err(error) =
                    unmatched::settle_same_files(&self.store, &self.bus, &library).await
            {
                tracing::error!(%error, "taking files a title holds off the Import tab");
            }
            // Only now: its Nudge has the Library page read media_path_list again.
            drop(in_scan);
            let moved = moved.remove(&media_path_id).unwrap_or(0);
            match scanned_media_path {
                Ok(scan) => {
                    scanned.insert(media_path_id, MediaPathScan { moved, ..scan });
                }
                Err(refusal) => {
                    first_refusal.get_or_insert(refusal.error(&media_path_id));
                    let refused = Some(refusal);
                    scanned.insert(
                        media_path_id,
                        MediaPathScan {
                            moved,
                            refused,
                            ..MediaPathScan::default()
                        },
                    );
                }
            }
        }
        if let Some(error) = first_refusal
            && scanned.values().all(|scan| scan.refused.is_some())
        {
            return Err(error);
        }
        Ok(LibraryScanOutput {
            media_paths: scanned,
        })
    }
}

impl LibraryScan {
    async fn record_refusal(
        &self,
        media_path_id: &MediaPathId,
        path: PathBuf,
        refusal: &ScanRefusal,
    ) {
        let id = media_path_id.clone();
        let refusal = refusal.clone();
        let (bus, library_config) = (self.bus.clone(), self.library_config.clone());
        let recorded = self
            .store
            .call(move |connection| {
                if removed(&library_config, &id) {
                    return Ok(());
                }
                for event in scan_refusal::refused(connection, &id, &path, &refusal)? {
                    bus.publish(event);
                }
                Ok(())
            })
            .await;
        if let Err(error) = recorded {
            tracing::error!(media_path = %media_path_id, %error, "keeping a scan's refusal");
        }
    }
}

/// Whether the Library lost the Media path since.
fn removed(library_config: &LibraryConfig, media_path_id: &MediaPathId) -> bool {
    (library_config.library()).is_some_and(|library| library.media_path(media_path_id).is_none())
}

/// Why `scan_media_path` stopped short.
#[derive(Debug)]
enum Stopped {
    /// Already kept and warned about, under the store's lock.
    Recorded(ScanRefusal),
    /// Still to keep and warn about.
    Refused(ScanRefusal),
}

impl From<OperationError> for Stopped {
    fn from(error: OperationError) -> Self {
        Self::Refused(ScanRefusal::failed(&error))
    }
}

impl From<StoreError> for Stopped {
    fn from(error: StoreError) -> Self {
        OperationError::from(error).into()
    }
}

/// One Media path's scan in [`Scanning`], with its `scan` Nudges. Ends even when the call is
/// dropped mid-scan (a client gone), so the Library page does not show it scanning forever.
struct InScan<'a> {
    bus: &'a EventBus,
    scanning: &'a Scanning,
    media_path_id: &'a MediaPathId,
    progress: Progress,
}

impl<'a> InScan<'a> {
    fn start(bus: &'a EventBus, scanning: &'a Scanning, media_path_id: &'a MediaPathId) -> Self {
        let progress = match scanning.lock().entry(media_path_id.clone()) {
            btree_map::Entry::Vacant(first) => {
                let shown = Some((bus.clone(), media_path_id.clone()));
                let at = Arc::default();
                first.insert((1, Progress { at, shown })).1.clone()
            }
            btree_map::Entry::Occupied(mut other) => {
                other.get_mut().0 += 1;
                Progress::default()
            }
        };
        bus.nudge(Nudge::Scan {
            media_path_id: media_path_id.clone(),
            running: true,
        });
        Self {
            bus,
            scanning,
            media_path_id,
            progress,
        }
    }
}

impl Drop for InScan<'_> {
    fn drop(&mut self) {
        {
            let mut scanning = self.scanning.lock();
            if let Some((count, _)) = scanning.get_mut(self.media_path_id) {
                *count -= 1;
                if *count == 0 {
                    scanning.remove(self.media_path_id);
                }
            }
        }
        self.bus.nudge(Nudge::Scan {
            media_path_id: self.media_path_id.clone(),
            running: false,
        });
    }
}

#[derive(Debug, Clone, Default)]
struct ScanOptions {
    confirm_gone: bool,
    /// It takes only shows, so a video outside a show folder is unmatched, never a film.
    shows_only: bool,
    by: Option<String>,
}

impl LibraryScan {
    async fn scan_media_path(
        &self,
        media_path_config: &MediaPath,
        options: ScanOptions,
        awaiting: HashSet<LibraryPath>,
        progress: Progress,
    ) -> Result<MediaPathScan, Stopped> {
        let media_path_id = &media_path_config.id;
        let media_path = media_path_config.path.clone();
        let mut awaiting = awaiting;
        let started = Instant::now();
        let id = media_path_id.clone();
        let (recorded, mut known, recorded_bytes) = self
            .store
            .call(move |connection| {
                Ok((
                    media_file::live_paths(connection, &id)?,
                    media_file::known_paths(connection, &id)?,
                    media_file::recorded_bytes(connection, &id)?,
                ))
            })
            .await?;
        let live: HashSet<LibraryPath> = recorded.iter().cloned().collect();
        // Off the store's lock: only the adoption below holds it. A Media path holds anything,
        // so the walk tells film folders from show folders itself.
        let walk_media_path = media_path.clone();
        let confirm_gone = options.confirm_gone;
        let reads = self.reads.clone();
        let walked = bowerbird_core::blocking(move || {
            let mut placing = Vec::new();
            let top = entries(&walk_media_path, &walk_media_path, &reads, &mut placing)
                .map_err(|error| absent::unreadable(&walk_media_path, &error))?;
            if top.is_empty() && !recorded.is_empty() && !confirm_gone {
                return Err(absent::none_found(&walk_media_path, recorded.len()));
            }
            let recorded_count = recorded.len();
            let mut walked = walk(&walk_media_path, top, &reads, progress);
            walked.placing.extend(placing);
            let on_disk = on_disk(&walk_media_path, recorded);
            walked.none_found =
                (recorded_count > 0 && on_disk.found.is_none()).then_some(recorded_count);
            Ok((walked, on_disk))
        })
        .await?;
        let (
            mut walked,
            OnDisk {
                missing,
                modified,
                found,
            },
        ) = match walked {
            Ok(walked) => walked,
            Err(absent) => {
                (self.library_config.looks()).not_loaded(media_path_config, absent.clone());
                let (id, bus) = (media_path_id.clone(), self.bus.clone());
                let library_config = self.library_config.clone();
                let refusal = absent_refusal(&absent);
                self.store
                    .call(move |connection| {
                        if removed(&library_config, &id) {
                            return Ok(());
                        }
                        for event in
                            scan_refusal::refuse_absent(connection, &id, &media_path, &absent)?
                        {
                            bus.publish(event);
                        }
                        Ok(())
                    })
                    .await?;
                return Err(Stopped::Recorded(refusal));
            }
        };
        self.remove_left_behind(media_path_config, &mut walked)
            .await?;
        self.leave_out_same_files(media_path_id, &walked, &live, &mut known, &mut awaiting)
            .await?;
        let id = media_path_id.clone();
        let read_modified = modified.clone();
        let mut to_read = self
            .store
            .call(move |connection| media_file::to_read(connection, &id, &read_modified))
            .await?;
        walked.resized = (walked.sizes())
            .filter(|(path, bytes)| recorded_bytes.get(path).is_some_and(|was| was != bytes))
            .collect();
        // Read as a new file is: its Header and resolution go on the file recorded in its place.
        to_read.extend(walked.resized.keys().cloned());
        let mut held = HeldReads {
            media_path_id,
            to_read,
            modified,
            read: 0,
        };
        self.recognize(
            &media_path,
            &known,
            &mut held,
            options.shows_only,
            &awaiting,
            &mut walked,
        )
        .await?;
        let held_read = held.read;
        let new_headers_read = (walked.reads.iter())
            .filter(|(_, read)| matches!(read, Ok(Some(_))))
            .count();
        let walk_ms = started.elapsed().as_millis();
        // With a file missing, the commit adopts in its one transaction: a file moved within the
        // Media path keeps its Part available. With none found, a refused scan adopts nothing.
        walked.titles = self.store.call(|connection| titles(connection)).await?;
        if missing.is_empty() && walked.none_found.is_none() {
            for chunk in walked.chunks() {
                if removed(&self.library_config, media_path_id) {
                    break;
                }
                let (id, path) = (media_path_id.clone(), media_path.clone());
                let (adopted, left) = self
                    .store
                    .call(move |connection| adopt_chunk(connection, &id, &path, chunk))
                    .await?;
                walked.adopted.extend(adopted);
                walked.put_back(left);
                #[cfg(test)]
                if let Some(gate) = &self.between_chunks {
                    gate().await;
                }
            }
        }
        let id = media_path_id.clone();
        let bus = self.bus.clone();
        let library_config = self.library_config.clone();
        let committed = self
            .store
            .call(move |connection| {
                // Under the store's lock, so what `close_gone_media_paths` took off its list stays
                // off.
                if removed(&library_config, &id) {
                    let gone =
                        OperationError::new(ErrorKind::NotFound, format!("no media path {id}"));
                    return Ok(Err(Stopped::Recorded(ScanRefusal::failed(&gone))));
                }
                // Under the store's lock: a placement's file is in flight from before the rename
                // until its Job's next transition commits, so here it is in flight or recorded,
                // never adopted as new.
                let in_flight = in_flight::paths(connection, &id)?;
                let left_out = walked.leave_out(&in_flight);
                walked.resized.retain(|path, _| !in_flight.contains(path));
                if left_out > 0 {
                    tracing::debug!(media_path = %id, left_out, "a scan left files being placed to their placement");
                }
                Ok(commit_scan(
                    connection,
                    &bus,
                    &id,
                    &media_path,
                    walked,
                    &known,
                    missing,
                    options,
                    started,
                ))
            })
            .await?;
        let (adoption, gone) = committed?;
        self.library_config
            .looks()
            .scanned(media_path_config, found);
        tracing::info!(
            media_path = %media_path_id,
            adopted = adoption.adopted.len(),
            known = adoption.known,
            unmatched = counted(&adoption.unmatched),
            gone = gone.len(),
            new_headers_read,
            held_read,
            walk_ms,
            total_ms = started.elapsed().as_millis(),
            "library scan finished"
        );
        Ok(MediaPathScan::new(adoption, gone))
    }

    /// Removes each placing file the walk found that no Job or Task in flight is to rename, with
    /// the folders it alone was in. In one store call: a placement names its destination before it
    /// writes.
    async fn remove_left_behind(
        &self,
        media_path: &MediaPath,
        walked: &mut Walked,
    ) -> Result<(), StoreError> {
        let placing = std::mem::take(&mut walked.placing);
        if placing.is_empty() || walked.none_found.is_some() {
            return Ok(());
        }
        let (id, root) = (media_path.id.clone(), media_path.path.clone());
        let emptied: HashSet<LibraryPath> = (self.store)
            .call(move |connection| {
                let in_flight = in_flight::paths(connection, &id)?;
                let mut emptied = HashSet::new();
                for left in placing {
                    if in_flight.contains(&left.destination) {
                        continue;
                    }
                    if let Err(error) = confined::remove_file(&root, &left.file) {
                        tracing::warn!(%error, path = %left.file.display(), "removing a placing file left behind");
                        continue;
                    }
                    let Some((folder, _)) = left.destination.as_str().rsplit_once('/') else {
                        continue;
                    };
                    confined::remove_empty_dirs(&root, &root.join(folder));
                    let title = folder.split('/').next().unwrap_or(folder);
                    if !root.join(title).exists() {
                        emptied.insert(LibraryPath::new(title));
                    }
                }
                Ok(emptied)
            })
            .await?;
        (walked.unmatched).retain(|unmatched| !emptied.contains(&unmatched.path));
        Ok(())
    }

    /// Adds to `left_out` each new file that is one a Title holds elsewhere. Held in a Media path
    /// since removed, its record moves here instead, and the file is `known`.
    async fn leave_out_same_files(
        &self,
        media_path_id: &MediaPathId,
        walked: &Walked,
        live: &HashSet<LibraryPath>,
        known: &mut HashSet<LibraryPath>,
        left_out: &mut HashSet<LibraryPath>,
    ) -> Result<(), OperationError> {
        let Some(library) = self.library_config.library() else {
            return Ok(());
        };
        let new = (walked.sizes().map(|(path, _)| path))
            .chain(walked.unmatched.iter().map(|u| u.path.clone()))
            .filter(|path| !live.contains(path) && !left_out.contains(path))
            .map(|path| (media_path_id.clone(), path))
            .collect();
        for (to, from) in same_file::held_elsewhere(&self.store, &library, new).await? {
            let path = to.1.clone();
            let moved = library.media_path(&from.0).is_none()
                && (self.store)
                    .call(move |connection| {
                        let transaction = connection.transaction()?;
                        let rows = media_file::live_rows_at(&transaction, &from.0, &from.1)?;
                        let ids: Vec<_> = rows.into_iter().map(|row| row.id).collect();
                        let from = (&from.0, &from.1);
                        let moved = media_file::follow(&transaction, &ids, from, (&to.0, &to.1))?;
                        transaction.commit()?;
                        Ok(moved)
                    })
                    .await?;
            if moved {
                known.insert(path);
            } else {
                left_out.insert(path);
            }
        }
        Ok(())
    }

    /// Looks inside each new film: its ids join it to a Title the name alone would not,
    /// and a film whose name places nothing may be placed by what it carries. Every new file
    /// is opened for its [`Header`], and takes its picture's resolution over its name's. Files already recorded are read again only when `held` lists them, or they
    /// are in a numbered set: its lengths decide, at every scan, whether it is one film. In a
    /// Media path that takes only shows, new films and unplaced files are not read: they are
    /// `no_show_folder`.
    async fn recognize(
        &self,
        media_path: &Path,
        known: &HashSet<LibraryPath>,
        held: &mut HeldReads<'_>,
        shows_only: bool,
        awaiting: &HashSet<LibraryPath>,
        walked: &mut Walked,
    ) -> Result<(), StoreError> {
        let reader = self.reader.as_ref();
        let mut lengths = HashMap::new();
        for path in walked.sets.iter().flat_map(NumberedSet::paths) {
            let read = self.reader.read(&media_path.join(path.as_str())).await;
            if let Ok(Some(Container {
                duration: Some(duration),
                ..
            })) = read
            {
                lengths.insert(path, duration);
            }
        }
        walked.settle_sets(&lengths);
        // Neither adopted, listed nor read.
        walked.leave_out(awaiting);
        walked.shows.retain(|show| !show.episodes.is_empty());
        (walked.unplaced).retain(|film| !any_at(awaiting, &film.path, film.pieces.as_deref()));
        if shows_only {
            // A film here would be a Title in a Media path that never takes it, however
            // sure its name is.
            let (known_films, new): (Vec<_>, Vec<_>) = std::mem::take(&mut walked.films)
                .into_iter()
                .partition(|film| known.contains(&film.path));
            walked.films = known_films;
            for film in new {
                walked.no_show_folder(&film.path, film.pieces.as_deref());
            }
        }
        let files_of = |pieces: Option<&[Piece]>| 1 + pieces.map_or(0, <[Piece]>::len);
        let left = (walked.films.iter().map(|film| film.pieces.as_deref()))
            .chain(walked.unplaced.iter().map(|film| film.pieces.as_deref()))
            .map(files_of)
            .chain(walked.shows.iter().map(|show| show.episodes.len()))
            .sum::<usize>();
        // The files the walk settled by name alone are done.
        let (files, progress) = (walked.files, walked.progress.clone());
        let mut done = files.saturating_sub(left);
        let mut begin = |files_begun: usize| {
            progress.set(files, Some(done));
            done += files_begun;
        };
        let mut looked = Looked::default();
        for film in &mut walked.films {
            begin(files_of(film.pieces.as_deref()));
            let named = film.film.parsed.quality.resolution;
            if known.contains(&film.path) {
                for path in film_paths(&film.path, film.pieces.as_deref()) {
                    if held.to_read.remove(&path) {
                        let resized = walked.resized.contains_key(&path);
                        self.look_again(media_path, held, path, resized, &mut looked)
                            .await?;
                    }
                }
                continue;
            }
            let read = recognize::read(reader, media_path, &film.path).await;
            let container = looked.read(&film.path, read);
            if film.folder_ids.is_none() {
                film.ids = recognize::clues(container.as_ref(), media_path, &film.path)
                    .await
                    .ids;
            }
            film.film.parsed.quality.resolution = recognize::resolution(named, container.as_ref());
            for piece in film.pieces.iter().flatten() {
                self.look(media_path, &piece.path, None, &mut looked).await;
            }
        }
        for unplaced in std::mem::take(&mut walked.unplaced) {
            begin(files_of(unplaced.pieces.as_deref()));
            // A file adopted on its tags or .nfo stays known even if those can no longer
            // be read.
            if known.contains(&unplaced.path) {
                if !walked.resized.contains_key(&unplaced.path) {
                    walked.known_unplaced.push(unplaced.path.clone());
                }
                for path in film_paths(&unplaced.path, unplaced.pieces.as_deref()) {
                    if held.to_read.remove(&path) {
                        let resized = walked.resized.contains_key(&path);
                        self.look_again(media_path, held, path, resized, &mut looked)
                            .await?;
                    }
                }
                continue;
            }
            if shows_only {
                walked.no_show_folder(&unplaced.path, unplaced.pieces.as_deref());
                continue;
            }
            let read = recognize::read(reader, media_path, &unplaced.path).await;
            let container = looked.read(&unplaced.path, read);
            let mut clues = recognize::clues(container.as_ref(), media_path, &unplaced.path).await;
            if let Some(ids) = &unplaced.folder_ids {
                clues.ids.clone_from(ids);
            }
            let identified = (clues != Default::default())
                .then(|| film_matcher::identify(unplaced.folder.as_deref(), &unplaced.file, &clues))
                .and_then(Result::ok);
            match identified {
                Some(mut film) => {
                    let quality = &mut film.parsed.quality;
                    quality.resolution =
                        recognize::resolution(quality.resolution, container.as_ref());
                    for piece in unplaced.pieces.iter().flatten() {
                        self.look(media_path, &piece.path, None, &mut looked).await;
                    }
                    walked.films.push(FoundFilm {
                        path: unplaced.path,
                        bytes: unplaced.bytes,
                        pieces: unplaced.pieces,
                        film,
                        ids: clues.ids,
                        folder_ids: unplaced.folder_ids,
                    });
                }
                None => walked.unmatched.push(Unmatched {
                    path: unplaced.path,
                    reason: unplaced.reason,
                }),
            }
        }
        for show in &mut walked.shows {
            for episode in &mut show.episodes {
                begin(1);
                let named = episode.quality.resolution;
                if !known.contains(&episode.path) {
                    episode.quality.resolution = self
                        .look(media_path, &episode.path, named, &mut looked)
                        .await;
                } else if held.to_read.remove(&episode.path) {
                    let path = episode.path.clone();
                    let resized = walked.resized.contains_key(&path);
                    self.look_again(media_path, held, path, resized, &mut looked)
                        .await?;
                }
            }
        }
        progress.set(files, Some(files));
        walked.reads = looked.reads;
        Ok(())
    }

    /// Opens a new file once: its picture's resolution, else `named`; its Header goes in
    /// `looked`.
    async fn look(
        &self,
        media_path: &Path,
        path: &LibraryPath,
        named: Option<Resolution>,
        looked: &mut Looked,
    ) -> Option<Resolution> {
        let read = recognize::read(self.reader.as_ref(), media_path, path).await;
        let container = looked.read(path, read);
        recognize::resolution(named, container.as_ref())
    }

    /// [`Self::look`] for a recorded file. A `resized` one is read as a new file is; what
    /// any other's read found is recorded at once. Those writes stand even if the scan's
    /// commit later refuses: each is a true read of a file on disk.
    async fn look_again(
        &self,
        media_path: &Path,
        held: &mut HeldReads<'_>,
        path: LibraryPath,
        resized: bool,
        looked: &mut Looked,
    ) -> Result<(), StoreError> {
        if resized {
            self.look(media_path, &path, None, looked).await;
            return Ok(());
        }
        let read = recognize::read(self.reader.as_ref(), media_path, &path).await;
        let id = held.media_path_id.clone();
        let modified = held.modified.get(&path).copied();
        self.store
            .call(move |connection| {
                let transaction = connection.transaction()?;
                media_file::fill_read(&transaction, &id, &path, &read, modified)?;
                transaction.commit()?;
                Ok(())
            })
            .await?;
        held.read += 1;
        Ok(())
    }
}

/// Recorded files whose headers a scan reads, each at most once, recorded as it is made so
/// a scan stopped part way loses none.
struct HeldReads<'a> {
    media_path_id: &'a MediaPathId,
    /// Left to read in this scan.
    to_read: HashSet<LibraryPath>,
    /// Each recorded file's modified time, as the walk found it.
    modified: HashMap<LibraryPath, u64>,
    read: usize,
}

/// What `LibraryScan::recognize` read from new and resized files' headers, for the commit
/// to record.
#[derive(Default)]
struct Looked {
    reads: Vec<(LibraryPath, Result<Option<Container>, ReadFailure>)>,
}

impl Looked {
    /// Keeps what reading `path` found; the container, when there is one.
    fn read(
        &mut self,
        path: &LibraryPath,
        read: Result<Option<Container>, ReadFailure>,
    ) -> Option<Container> {
        let container = read.as_ref().ok().cloned().flatten();
        self.reads.push((path.clone(), read));
        container
    }
}

/// A film's path, then its pieces'.
fn film_paths(first: &LibraryPath, pieces: Option<&[Piece]>) -> impl Iterator<Item = LibraryPath> {
    let rest = pieces.into_iter().flatten();
    std::iter::once(first.clone()).chain(rest.map(|piece| piece.path.clone()))
}

/// Whether a film's path or one of its pieces' is in `paths`.
fn any_at(paths: &HashSet<LibraryPath>, first: &LibraryPath, pieces: Option<&[Piece]>) -> bool {
    film_paths(first, pieces).any(|path| paths.contains(&path))
}

/// Only `NotFound` counts: a file the process may not read is still there.
pub fn missing_from_disk(media_path: &Path, recorded: Vec<LibraryPath>) -> Vec<LibraryPath> {
    on_disk(media_path, recorded).missing
}

/// What the disk says of recorded files.
#[derive(Default)]
struct OnDisk {
    /// Recorded files gone from disk.
    missing: Vec<LibraryPath>,
    /// Each present file's modified time.
    modified: HashMap<LibraryPath, u64>,
    /// The first of them on disk.
    found: Option<LibraryPath>,
}

fn on_disk(media_path: &Path, recorded: Vec<LibraryPath>) -> OnDisk {
    let mut on_disk = OnDisk::default();
    for path in recorded {
        match fs::metadata(media_path.join(path.as_str())) {
            Ok(metadata) => {
                on_disk.found.get_or_insert_with(|| path.clone());
                if let Some(modified) = media_file::modified(&metadata) {
                    on_disk.modified.insert(path, modified);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => on_disk.missing.push(path),
            Err(_) => {}
        }
    }
    on_disk
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// What a scan reports as not recognized. A removed Title's kept file waits on nobody
/// (8.27): listed, never counted.
pub(crate) fn counted(unmatched: &[Unmatched]) -> u32 {
    count(
        unmatched
            .iter()
            .filter(|u| u.reason != Unmatchable::Removed)
            .count(),
    )
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LibraryUnmatchedInput {
    /// Only this media path's.
    #[serde(default)]
    pub media_path_id: Option<MediaPathId>,
    /// Default: every reason that waits on a person, so not `removed`.
    #[serde(default)]
    pub reasons: Vec<Unmatchable>,
    /// Only this path and those inside it.
    #[serde(default)]
    pub under: Option<LibraryPath>,
    /// Read each film's running time off its file.
    #[serde(default)]
    pub running: bool,
    #[serde(default)]
    pub offset: Offset,
    #[serde(default)]
    pub limit: Limit,
}

/// An `Unmatched` with its media path, as library_unmatched lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MediaPathUnmatched {
    pub media_path_id: MediaPathId,
    pub path: LibraryPath,
    pub reason: Unmatchable,
    /// For a `removed` file, the title it was kept from. Read when listed, never stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_id: Option<TitleId>,
    /// For an `extra_video`, the parts already holding its film or episode, as its scan
    /// found them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub held_parts: Vec<PartId>,
    /// For an `extra_video`: the held file, then this one, to keep one of with `file.keep`.
    /// Read when listed, never stored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileCopy>,
    /// For a `not_imported` path, what its files are, for its import.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub stored: Option<StoredFound>,
    /// For a `not_imported` path: what its names say it is, and what it holds. Read when
    /// listed, never stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found: Option<FoundOnDisk>,
    /// With `running`: what its headers say, a film's pieces added up. None for a show, or
    /// while a file is unread. Never stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running_seconds: Option<u32>,
}

impl MediaPathUnmatched {
    pub(crate) fn new(media_path_id: &MediaPathId, unmatched: &Unmatched) -> Self {
        Self {
            media_path_id: media_path_id.clone(),
            path: unmatched.path.clone(),
            reason: unmatched.reason,
            title_id: None,
            held_parts: Vec::new(),
            files: Vec::new(),
            stored: None,
            found: None,
            running_seconds: None,
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct LibraryUnmatchedOutput {
    #[serde(flatten)]
    pub page: Page<MediaPathUnmatched>,
    /// Each media path's count of the rows `reasons` (or its default) lists, whatever
    /// `media_path_id`; one with none is absent.
    pub media_paths: BTreeMap<MediaPathId, u32>,
    /// Each reason's count within `media_path_id`, whatever `reasons`; one with none is
    /// absent.
    pub reasons: BTreeMap<Unmatchable, u32>,
    /// Within `media_path_id`, those that wait on a person: what the default `reasons` lists.
    pub waiting: u32,
    /// What library_ignore set aside, by media path of the library, whatever the filters.
    pub ignored: BTreeMap<MediaPathId, Vec<LibraryPath>>,
}

pub struct LibraryUnmatched {
    pub(crate) store: Store,
    pub(crate) library_config: LibraryConfig,
    pub(crate) reader: Arc<dyn ContainerReader>,
    pub(crate) facts_of: FactsOf,
}

impl Operation for LibraryUnmatched {
    const NAME: &'static str = "library_unmatched";
    const DESCRIPTION: &'static str = "What each media path's last library_scan could not match \
        and why, with counts by media path and by reason, and the paths library_ignore set aside \
        (`ignored`).";
    const READ_ONLY: bool = true;
    type Input = LibraryUnmatchedInput;
    type Output = LibraryUnmatchedOutput;

    async fn call(
        &self,
        _: CallContext,
        input: LibraryUnmatchedInput,
    ) -> Result<LibraryUnmatchedOutput, OperationError> {
        let running = input.running;
        let media_path_id = input.media_path_id.clone();
        let mut output = (self.store)
            .call(move |connection| unmatched_page(connection, &input))
            .await?;
        if let (0, Some(id)) = (output.page.total, &media_path_id) {
            self.library_config.media_path(id)?;
        }
        // A removed Media path's stay stored, for its folder added again (`re_added`).
        if let Some(library) = self.library_config.library() {
            (output.ignored).retain(|id, _| library.media_path(id).is_some());
        }
        if running {
            self.read_running(&mut output.page.items).await;
        }
        for item in &mut output.page.items {
            item.stored = None;
        }
        self.weigh_extras(&mut output.page.items).await?;
        Ok(output)
    }
}

impl LibraryUnmatched {
    /// Over no Library: lists what the store holds, weighing no file.
    #[cfg(test)]
    pub(crate) fn bare(store: &Store) -> Self {
        let (_, receiver) = tokio::sync::watch::channel(Arc::new(BTreeMap::new()));
        Self {
            store: store.clone(),
            library_config: LibraryConfig::new(receiver),
            reader: Arc::new(tests::Pictures::default()),
            facts_of: Arc::new(|_, _, _| Ok(None)),
        }
    }

    async fn read_running(&self, items: &mut [MediaPathUnmatched]) {
        let Some(library) = self.library_config.library() else {
            return;
        };
        for item in items {
            let Some(media_path) = library.media_path(&item.media_path_id) else {
                continue;
            };
            let files = match &item.stored {
                Some(stored) => stored.film_paths().unwrap_or_default(),
                None => vec![item.path.clone()],
            };
            let mut sum = None;
            for file in &files {
                let read = recognize::read(self.reader.as_ref(), &media_path.path, file).await;
                let container = read.ok().flatten();
                let seconds =
                    container.and_then(|read| media_file::Header::from(&read).running_seconds);
                let Some(seconds) = seconds else {
                    sum = None;
                    break;
                };
                sum = Some(sum.unwrap_or(0u32).saturating_add(seconds));
            }
            item.running_seconds = sum;
        }
    }

    /// Each `extra_video`'s held files and itself, read off disk now: no scan keeps its headers.
    async fn weigh_extras(&self, items: &mut [MediaPathUnmatched]) -> Result<(), StoreError> {
        let library = self.library_config.library();
        for item in items.iter_mut() {
            // Stored for this read, not served.
            let held_parts = std::mem::take(&mut item.held_parts);
            let Some(part_id) = held_parts.first().cloned() else {
                continue;
            };
            if item.reason != Unmatchable::ExtraVideo {
                continue;
            }
            let Some(media_path) =
                (library.as_ref()).and_then(|library| library.media_path(&item.media_path_id))
            else {
                continue;
            };
            let read = recognize::read(self.reader.as_ref(), &media_path.path, &item.path).await;
            let bytes =
                fs::metadata(media_path.path.join(item.path.as_str())).map_or(0, |m| m.len());
            let facts_of = self.facts_of.clone();
            let at = FileAt {
                media_path_id: item.media_path_id.clone(),
                path: item.path.clone(),
            };
            item.files = (self.store)
                .call(move |connection| {
                    let mut files = Vec::new();
                    let mut seen = HashSet::new();
                    for part_id in &held_parts {
                        let title_id = Some(want::part(connection, part_id)?.title_id);
                        for held in media_file::live(connection, part_id)? {
                            if seen.insert((held.media_path_id.clone(), held.path.clone())) {
                                files.push(FileCopy::of(
                                    connection,
                                    &facts_of,
                                    &held,
                                    title_id.clone(),
                                )?);
                            }
                        }
                    }
                    let video = doctor::beside_file(connection, &part_id, &at, bytes, &read)?;
                    let video = media_file::unrecorded(&video, &read);
                    files.push(FileCopy::of(connection, &facts_of, &video, None)?);
                    Ok(files)
                })
                .await?;
        }
        Ok(())
    }
}

fn unmatched_page(
    connection: &mut Connection,
    input: &LibraryUnmatchedInput,
) -> Result<LibraryUnmatchedOutput, StoreError> {
    let mut media_paths = BTreeMap::new();
    let mut reasons = BTreeMap::new();
    let mut waiting = 0;
    let mut statement = connection.prepare(&format!(
        "SELECT media_path_id, json_extract(body, '$.reason') AS reason, count(*)
         FROM library_unmatched WHERE {} GROUP BY media_path_id, reason",
        unmatched::NOT_IGNORED
    ))?;
    let counts = statement.query_map([], |row| {
        Ok((
            MediaPathId::new(row.get::<_, String>(0)?),
            record::parsed::<Unmatchable>(row, 1)?,
            row.get::<_, u32>(2)?,
        ))
    })?;
    let media_path_id = input.media_path_id.as_ref().map(MediaPathId::as_str);
    let listed: Vec<Unmatchable> = if input.reasons.is_empty() {
        Unmatchable::ALL
            .iter()
            .copied()
            .filter(|r| r.waits())
            .collect()
    } else {
        input.reasons.clone()
    };
    // Each filter's counts follow the other filter, so a count beside an option is what
    // choosing it lists.
    for count in counts {
        let (place, reason, n) = count?;
        if media_path_id.is_none_or(|id| id == place.as_str()) {
            *reasons.entry(reason).or_insert(0) += n;
            if reason.waits() {
                waiting += n;
            }
        }
        if listed.contains(&reason) {
            *media_paths.entry(place).or_insert(0) += n;
        }
    }
    let reasons_filter = serde_json::to_string(&listed)?;
    // Agents pass "Heat (1995)/" as often as "Heat (1995)"; "" or "/" means no folder.
    let under = input
        .under
        .as_ref()
        .map(|under| under.as_str().trim_end_matches('/'))
        .filter(|under| !under.is_empty());
    // As settle reads a folder: not a sibling sharing its name's start.
    let condition = format!(
        "(?1 IS NULL OR media_path_id = ?1)
        AND json_extract(body, '$.reason') IN (SELECT value FROM json_each(?2))
        AND (?3 IS NULL OR path = ?3 OR substr(path, 1, length(?3) + 1) = ?3 || '/')
        AND {}",
        unmatched::NOT_IGNORED
    );
    let total: u32 = connection.query_row(
        &format!("SELECT count(*) FROM library_unmatched WHERE {condition}"),
        (media_path_id, reasons_filter.as_str(), under),
        |row| row.get(0),
    )?;
    let mut items = read_unmatched(
        connection,
        &format!(
            "SELECT path, body FROM library_unmatched WHERE {condition}
             ORDER BY media_path_id, path LIMIT ?4 OFFSET ?5"
        ),
        (
            media_path_id,
            reasons_filter.as_str(),
            under,
            input.limit.get(),
            input.offset.get(),
        ),
    )?;
    for item in &mut items {
        item.found = item.stored.as_ref().map(StoredFound::served);
        if item.reason == Unmatchable::Removed {
            item.title_id =
                media_file::removed_title_at(connection, &item.media_path_id, &item.path)?;
        }
    }
    let mut ignored: BTreeMap<MediaPathId, Vec<LibraryPath>> = BTreeMap::new();
    let mut statement = connection
        .prepare("SELECT media_path_id, path FROM library_ignored ORDER BY media_path_id, path")?;
    let rows = statement.query_map([], |row| {
        Ok((
            MediaPathId::new(row.get::<_, String>(0)?),
            LibraryPath::new(row.get::<_, String>(1)?),
        ))
    })?;
    for row in rows {
        let (media_path_id, path) = row?;
        ignored.entry(media_path_id).or_default().push(path);
    }
    Ok(LibraryUnmatchedOutput {
        page: Page::new(items, total, input.offset),
        media_paths,
        reasons,
        waiting,
        ignored,
    })
}

/// The walk's `missing` paths count as gone only if, under the store's lock, a live row
/// still holds each and it is still off disk. A placement retires the file it replaces in
/// the commit that records the new one and deletes the old file under the same lock, so a
/// replaced file is never gone or warned about.
/// A walked file at a path `known` at the scan's start that only replaced rows hold now
/// was replaced during the walk: it is left out, and a file the guard kept is adopted by
/// the next scan.
#[allow(clippy::too_many_arguments, reason = "one scan's parts, passed once")]
fn commit_scan(
    connection: &mut Connection,
    bus: &EventBus,
    media_path_id: &MediaPathId,
    media_path: &Path,
    mut walked: Walked,
    known: &HashSet<LibraryPath>,
    missing: Vec<LibraryPath>,
    options: ScanOptions,
    started: Instant,
) -> Result<(Adoption, Vec<LibraryPath>), Stopped> {
    let live: HashSet<LibraryPath> = media_file::live_paths(connection, media_path_id)?
        .into_iter()
        .collect();
    let candidates: Vec<LibraryPath> = missing
        .into_iter()
        .filter(|path| live.contains(path))
        .collect();
    // An empty walk is a Media path not loaded the caller confirmed: re-stat'ing all of it would
    // hold the store's lock on a possibly hung mount, for an answer already known.
    let candidate_count = candidates.len();
    let gone = if walked.empty {
        candidates
    } else {
        missing_from_disk(media_path, candidates)
    };
    if gone.len() < candidate_count {
        // One is back since the walk.
        walked.none_found = None;
    }
    let replaced = media_file::replaced_paths(connection, media_path_id)?;
    walked.leave_out(&(&replaced & known));
    let outcome = record_scan(
        connection,
        bus,
        media_path_id,
        media_path,
        walked,
        &gone,
        &options,
        started,
    )?;
    match outcome {
        Ok(adoption) => Ok((adoption, gone)),
        Err(absent) => {
            for event in
                scan_refusal::refuse_absent(connection, media_path_id, media_path, &absent)?
            {
                bus.publish(event);
            }
            Err(Stopped::Recorded(absent_refusal(&absent)))
        }
    }
}

/// Whether a new file stands in for one of `lost`, so the disk is there though no recorded file
/// is: Sonarr and Radarr upgrade under a new name, and this scan or an Import before it may
/// have taken the new file in. A gone file counts once its every Part holds another live file in
/// the Media path; a file of another Part stands in for nothing.
fn one_stood_in(
    connection: &Connection,
    media_path_id: &MediaPathId,
    lost: &[(PartId, LibraryPath)],
) -> Result<bool, StoreError> {
    let mut stood_in: HashMap<&LibraryPath, bool> = HashMap::new();
    for (part_id, path) in lost {
        let held = media_file::stood_in(connection, media_path_id, part_id, path)?;
        *stood_in.entry(path).or_insert(true) &= held;
    }
    Ok(stood_in.into_values().any(|held| held))
}

/// Adopts what the walk found, marks `gone` files gone and raises their Warnings, closes
/// the Warnings of files that are back, replaces the Media path's unmatched list and appends
/// `media_path.scanned` if any of that changed something, in one transaction. A Media path not
/// loaded rolls it all back without `confirm_gone`: only after adopting is it known whether a
/// gone file got a new file.
#[allow(clippy::too_many_arguments, reason = "one scan's parts, passed once")]
fn record_scan(
    connection: &mut Connection,
    bus: &EventBus,
    media_path_id: &MediaPathId,
    media_path: &Path,
    mut walked: Walked,
    gone: &[LibraryPath],
    options: &ScanOptions,
    started: Instant,
) -> Result<Result<Adoption, Absent>, StoreError> {
    let walked_files = walked.files;
    let transaction = connection.transaction()?;
    // Before `leave_out_settled`, so the pieces split off are listed as extra videos.
    for set in &walked.unjoined {
        let split = media_file::split(&transaction, media_path_id, set)?;
        if !split.is_empty() {
            tracing::info!(media_path = %media_path_id, film = %set[0], ?split,
                "split files no longer certainly one film");
        }
    }
    // An import may have made a film's or show's Title since its chunk looked for it.
    if walked.titles != titles(&transaction)? {
        for (path, stored) in std::mem::take(&mut walked.adopted.found) {
            let (films, shows) = stored.into_found(&path);
            walked.films.extend(films);
            walked.shows.extend(shows);
        }
    }
    leave_out_settled(&transaction, media_path_id, &mut walked)?;
    let (in_place, replaced) =
        record_resized(&transaction, media_path_id, media_path, &mut walked)?;
    let reads = std::mem::take(&mut walked.reads);
    let mut adoption = walked.adopted;
    adoption.extend(media_file::adopt(
        &transaction,
        media_path_id,
        walked.films,
        walked.shows,
        Joins::Named,
        gone,
    )?);
    // After adopting, so a new file's rows are there to fill.
    for (path, read) in reads {
        // Under the store's lock, as `record_resized` checks a size.
        let modified = fs::metadata(media_path.join(path.as_str()))
            .ok()
            .and_then(|metadata| media_file::modified(&metadata));
        media_file::fill_read(&transaction, media_path_id, &path, &read, modified)?;
    }
    adoption.adopted.extend(in_place);
    for path in walked.known_unplaced {
        adoption.known_at(&transaction, media_path_id, path)?;
    }
    adoption.unmatched.extend(walked.unmatched);
    let beside = walked.beside;
    // A film moved into a subfolder of its own is held below a folder the walk saw empty.
    let live = media_file::live_paths(&transaction, media_path_id)?;
    adoption.unmatched.retain(|u| {
        let folder = format!("{}/", u.path);
        !matches!(u.reason, Unmatchable::NoVideo | Unmatchable::TitlesBelow)
            || !live.iter().any(|p| p.as_str().starts_with(&folder))
    });
    for (path, held_parts) in unmatched::still_beside(&transaction, media_path_id)? {
        adoption.beside_still(path, held_parts);
    }
    for path in adoption.found.keys().cloned() {
        adoption.unmatched.push(Unmatched {
            path,
            reason: Unmatchable::NotImported,
        });
    }
    adoption.unmatched.sort_by(|a, b| a.path.cmp(&b.path));
    // After adopting: a file moved within the Media path keeps its Part available.
    let lost = media_file::mark_gone(&transaction, media_path_id, gone)?;
    if let Some(recorded) = walked.none_found
        && !options.confirm_gone
        && !one_stood_in(&transaction, media_path_id, &lost)?
    {
        transaction.rollback()?;
        return Ok(Err(absent::none_found(media_path, recorded)));
    }
    media_file::set_not_found(&transaction, media_path_id, &HashSet::new())?;
    let mut logged = warn_gone(&transaction, lost)?;
    logged.extend(warning::close_back(&transaction, None)?);
    logged.extend(file_warnings::warn_incomplete(&transaction, media_path_id)?);
    logged.extend(file_warnings::warn_longer(&transaction, media_path_id)?);
    logged.extend(scan_refusal::close(&transaction, media_path_id)?);
    let listed_before = listed_unmatched(&transaction, media_path_id)?;
    transaction.execute(
        "DELETE FROM library_unmatched WHERE media_path_id = ?1",
        [media_path_id.as_str()],
    )?;
    for skipped in &adoption.unmatched {
        let held_parts = match (
            adoption.held_parts.get(&skipped.path),
            beside.get(&skipped.path),
        ) {
            (Some(parts), _) => parts.clone(),
            (None, Some(file)) => media_file::live_at(&transaction, media_path_id, file)?,
            (None, None) => Vec::new(),
        };
        let mut row = MediaPathUnmatched::new(media_path_id, skipped);
        row.held_parts = held_parts;
        row.stored = adoption.found.remove(&skipped.path);
        write_unmatched(&transaction, &row)?;
    }
    unmatched::settle_held(&transaction, media_path_id)?;
    // Written above but not listed: see `unmatched::NOT_IGNORED`.
    let ignored = unmatched::ignored(&transaction, media_path_id)?;
    adoption.unmatched.retain(|u| !ignored.covers(&u.path));
    let titles: BTreeSet<_> = adoption
        .adopted
        .iter()
        .map(|a| a.title_id.clone())
        .collect();
    let scanned = Scanned {
        at: bowerbird_core::date::now_seconds(),
        adopted: count(adoption.adopted.len()),
        known: adoption.known,
        unmatched: counted(&adoption.unmatched),
        gone: count(gone.len()),
        files: count(walked_files),
        seconds: started.elapsed().as_secs_f64(),
        path: media_path.to_path_buf(),
    };
    gauges::store(&transaction, media_path_id, &scanned)?;
    let event = Event::MediaPathScanned {
        by: options.by.clone(),
        media_path_id: media_path_id.clone(),
        titles: count(titles.len()),
        adopted: scanned.adopted,
        known: scanned.known,
        unmatched: scanned.unmatched,
        gone: scanned.gone,
        replaced,
    };
    // A scan that changed nothing would bury Activity under identical lines every
    // interval; its `scan` Nudge still says it ran, and `library_last_scan` holds it. The
    // first per Media path is logged.
    let changed = !adoption.adopted.is_empty()
        || !gone.is_empty()
        || listed_before != listed_unmatched(&transaction, media_path_id)?
        || !scan_logged(&transaction, media_path_id)?;
    if changed {
        logged.push(event_log::append(&transaction, &event)?);
    }
    logged.extend(unmatched::warn_not_imported(&transaction)?);
    transaction.commit()?;
    // After the commit: subscribers must never see an Event the log rolled back.
    for event in logged {
        bus.publish(event);
    }
    Ok(Ok(adoption))
}

/// Records each resized file still at its walked size as the new file it is, and leaves
/// every resized file out of adopting. One that changed again since the walk waits for the
/// next scan, and is not given what was read of it. Returns the files recorded, and those
/// they replaced as they were, one per path.
fn record_resized(
    connection: &Connection,
    media_path_id: &MediaPathId,
    media_path: &Path,
    walked: &mut Walked,
) -> Result<(Vec<Adopted>, Vec<ReplacedFile>), StoreError> {
    let resized = std::mem::take(&mut walked.resized);
    let mut named = HashMap::new();
    for film in &walked.films {
        let parsed = &film.film.parsed;
        for path in film_paths(&film.path, film.pieces.as_deref()) {
            named.insert(path, (parsed.quality, parsed.revision));
        }
    }
    for episode in walked.shows.iter().flat_map(|show| &show.episodes) {
        named.insert(episode.path.clone(), (episode.quality, episode.revision));
    }
    let mut adopted = Vec::new();
    let mut replaced: Vec<ReplacedFile> = Vec::new();
    let mut changed_again = HashSet::new();
    for (path, &bytes) in &resized {
        // Under the store's lock: a file changed since the walk waits for the next scan.
        let now = fs::metadata(media_path.join(path.as_str())).map(|metadata| metadata.len());
        if now.ok() != Some(bytes) {
            changed_again.insert(path);
            continue;
        }
        let rows = media_file::replace_in_place(
            connection,
            media_path_id,
            path,
            bytes,
            named.get(path).copied(),
        )?;
        for (old, new) in rows {
            if !replaced.iter().any(|file| file.path == old.path) {
                replaced.push(ReplacedFile {
                    media_path_id: old.media_path_id,
                    path: old.path,
                    quality: old.quality,
                    bytes: old.bytes,
                });
            }
            adopted.push(new);
        }
    }
    walked
        .reads
        .retain(|(path, _)| !changed_again.contains(path));
    walked
        .films
        .retain(|film| !resized.contains_key(&film.path));
    for show in &mut walked.shows {
        show.episodes
            .retain(|episode| !resized.contains_key(&episode.path));
    }
    walked.shows.retain(|show| !show.episodes.is_empty());
    replaced.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((adopted, replaced))
}

fn listed_unmatched(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<Vec<MediaPathUnmatched>, StoreError> {
    read_unmatched(
        connection,
        &format!(
            "SELECT path, body FROM library_unmatched WHERE media_path_id = ?1 AND {}
             ORDER BY path",
            unmatched::NOT_IGNORED
        ),
        [media_path_id.as_str()],
    )
}

/// The one write of an unmatched path; its columns are copies from `unmatched`. The
/// first reason for a path stands.
pub(crate) fn write_unmatched(
    connection: &Connection,
    unmatched: &MediaPathUnmatched,
) -> Result<(), StoreError> {
    connection.execute(
        "INSERT OR IGNORE INTO library_unmatched (media_path_id, path, body) VALUES (?1, ?2, ?3)",
        (
            unmatched.media_path_id.as_str(),
            unmatched.path.as_str(),
            record::encode(unmatched)?,
        ),
    )?;
    Ok(())
}

/// `sql` selects `path, body`.
pub(crate) fn read_unmatched(
    connection: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<MediaPathUnmatched>, StoreError> {
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map(params, |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut listed = Vec::new();
    for row in rows {
        let (path, body) = row?;
        listed.push(record::decode("library_unmatched", &path, &body)?);
    }
    Ok(listed)
}

fn scan_logged(connection: &Connection, media_path_id: &MediaPathId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM event WHERE name = 'media_path.scanned'
             AND json_extract(payload, '$.media_path_id') = ?1)",
        [media_path_id.as_str()],
        |row| row.get(0),
    )?)
}

/// What a person already settled from the unmatched list: an ignored path is never adopted,
/// and a file adopted by hand is not listed again under the reason the names gave. An
/// ignored film or episode is still written, so Restore lists it at once: under the
/// reason a scan last gave it, such as `extra_video`, else `not_imported` when the whole film or
/// show is ignored, else `unscanned`.
fn leave_out_settled(
    connection: &Connection,
    media_path_id: &MediaPathId,
    walked: &mut Walked,
) -> Result<(), StoreError> {
    let ignored = unmatched::ignored(connection, media_path_id)?;
    let known = media_file::known_paths(connection, media_path_id)?;
    let keep = |path: &LibraryPath| known.contains(path) || !ignored.covers(path);
    let last: HashMap<_, _> = read_unmatched(
        connection,
        "SELECT path, body FROM library_unmatched WHERE media_path_id = ?1",
        [media_path_id.as_str()],
    )?
    .into_iter()
    .filter(|u| !matches!(u.reason, Unmatchable::Unscanned | Unmatchable::NotImported))
    .map(|u| (u.path, u.reason))
    .collect();
    let mut passed = Vec::new();
    for film in std::mem::take(&mut walked.films) {
        if keep(&film.path) {
            walked.films.push(film);
        } else if last.contains_key(&film.path) {
            passed.extend(film_paths(&film.path, film.pieces.as_deref()));
        } else {
            walked.adopted.find_film(film);
        }
    }
    for show in &mut walked.shows {
        let shell = show.without_episodes();
        let whole = ignored.covers(&show.folder);
        for episode in std::mem::take(&mut show.episodes) {
            if keep(&episode.path) {
                show.episodes.push(episode);
            } else if whole && !last.contains_key(&episode.path) {
                walked.adopted.find_episode(&shell, episode);
            } else {
                passed.push(episode.path);
            }
        }
    }
    walked.shows.retain(|show| !show.episodes.is_empty());
    // A gone row's file is there again: the disk did not delete it, or it was put back.
    let live: HashSet<_> = (media_file::live_paths(connection, media_path_id)?)
        .into_iter()
        .collect();
    walked.unmatched.retain(|u| !live.contains(&u.path));
    walked
        .unmatched
        .extend(passed.into_iter().map(|path| Unmatched {
            reason: (last.get(&path).copied()).unwrap_or(Unmatchable::Unscanned),
            path,
        }));
    Ok(())
}

/// A Part left without a live file is no longer wanted until a person answers: `skipped`,
/// not `missing`, so nothing is fetched by itself (BEHAVIORS.md 8.4), and its Want reads Needs
/// help instead of Done. One `file_gone` Warning per Title; a removed Title's files raise none.
fn warn_gone(
    connection: &Connection,
    lost: Vec<(PartId, LibraryPath)>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut by_title: BTreeMap<TitleId, (Vec<PartId>, Vec<LibraryPath>)> = BTreeMap::new();
    for (part_id, path) in lost {
        let part = want::part(connection, &part_id)?;
        if !media_file::live(connection, &part_id)?.is_empty() {
            continue;
        }
        if part.state == PartState::Available {
            want::set_part_state(connection, &part_id, PartState::Skipped)?;
        }
        let (parts, paths) = by_title.entry(part.title_id).or_default();
        if !parts.contains(&part_id) {
            parts.push(part_id);
        }
        // A multi-episode file is one row per Part.
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    let mut logged = Vec::new();
    for (title_id, (part_ids, paths)) in by_title {
        cleanup::settle(connection, &title_id)?;
        let title = want::title(connection, &title_id)?;
        if title.removed {
            continue;
        }
        let what = match (title.kind.is_show(), part_ids.len()) {
            (false, _) => "file".to_owned(),
            (true, 1) => "1 episode".to_owned(),
            (true, n) => format!("{n} episodes"),
        };
        let paths: Vec<String> = paths.iter().map(|p| p.as_str().to_owned()).collect();
        let message = format!("{}: {what} gone · {}", title.name, paths.join(", "));
        logged.push(warning::raise(
            connection,
            &NewWarning {
                part_ids,
                paths,
                ..NewWarning::new(
                    WarningKind::FileGone,
                    Subject::Title(title_id.clone()),
                    message,
                )
            },
        )?);
        // After the Warning: a gone Part it names keeps a done Want from being `available`.
        logged.extend(want::fulfill(connection, &title_id)?);
    }
    Ok(logged)
}

#[derive(Debug, Default)]
struct Walked {
    films: Vec<FoundFilm>,
    shows: Vec<FoundShow>,
    unmatched: Vec<Unmatched>,
    /// Each `extra_video` by the file of this walk it lost to.
    beside: HashMap<LibraryPath, LibraryPath>,
    /// Films whose names give no title or year, for `LibraryScan::recognize`.
    unplaced: Vec<Unplaced>,
    /// Unplaced films already recorded, counted as known without being read again.
    known_unplaced: Vec<LibraryPath>,
    /// The media path's top held nothing `entries` lists.
    empty: bool,
    /// How many files are recorded there, when none of them is on disk.
    none_found: Option<usize>,
    /// Its films' and episodes' files, taken in or not. No extra, no disc.
    files: usize,
    progress: Progress,
    /// For `settle_sets`, once their lengths are read.
    sets: Vec<NumberedSet>,
    /// Sets found not to be one film, largest first: any earlier join of them is split.
    unjoined: Vec<Vec<LibraryPath>>,
    /// What reading new files and resized ones found: their Header, or why they could not
    /// be read.
    reads: Vec<(LibraryPath, Result<Option<Container>, ReadFailure>)>,
    /// Recorded paths whose file is now another size, and that size: each is a new file.
    resized: HashMap<LibraryPath, u64>,
    /// How many Titles there were before [`adopt_chunk`].
    titles: i64,
    /// What [`adopt_chunk`] adopted ahead of the commit.
    adopted: Adoption,
    placing: Vec<PlacingFile>,
}

/// A placing file in the folders the walk reads.
#[derive(Debug)]
pub(crate) struct PlacingFile {
    file: PathBuf,
    destination: LibraryPath,
}

impl Walked {
    /// Drops the films, episodes and unmatched files at `paths`, and says how many: a film goes
    /// whole when any of its pieces is there.
    fn leave_out(&mut self, paths: &HashSet<LibraryPath>) -> usize {
        let mut left_out = 0;
        let mut keep = |kept: bool| {
            left_out += usize::from(!kept);
            kept
        };
        self.films
            .retain(|film| keep(!any_at(paths, &film.path, film.pieces.as_deref())));
        for show in &mut self.shows {
            show.episodes
                .retain(|episode| keep(!paths.contains(&episode.path)));
        }
        self.unmatched
            .retain(|unmatched| keep(!paths.contains(&unmatched.path)));
        left_out
    }

    /// Takes the films and episodes that need nothing of the commit before adopting: not
    /// resized, and not of a set no longer one film, which the commit splits first.
    fn chunks(&mut self) -> Vec<Chunk> {
        let unjoined: HashSet<LibraryPath> = self.unjoined.iter().flatten().cloned().collect();
        let mut chunks = Vec::new();
        let mut chunk = Chunk::default();
        for film in std::mem::take(&mut self.films) {
            if self.resized.contains_key(&film.path) || unjoined.contains(&film.path) {
                self.films.push(film);
                continue;
            }
            chunk.files += 1 + film.pieces.as_ref().map_or(0, Vec::len);
            chunk.films.push(film);
            chunk.cut_into(&mut chunks);
        }
        for mut show in std::mem::take(&mut self.shows) {
            for episode in std::mem::take(&mut show.episodes) {
                if self.resized.contains_key(&episode.path) {
                    show.episodes.push(episode);
                    continue;
                }
                chunk.files += 1;
                chunk.push_episode(&show, episode);
                chunk.cut_into(&mut chunks);
            }
            if !show.episodes.is_empty() {
                self.shows.push(show);
            }
        }
        if chunk.files > 0 {
            chunks.push(chunk);
        }
        let chunk_of: HashMap<LibraryPath, usize> = (chunks.iter().enumerate())
            .flat_map(|(at, chunk)| chunk.paths().into_iter().map(move |path| (path, at)))
            .collect();
        for (path, read) in std::mem::take(&mut self.reads) {
            match chunk_of.get(&path).and_then(|&at| chunks.get_mut(at)) {
                Some(chunk) => chunk.reads.push((path, read)),
                None => self.reads.push((path, read)),
            }
        }
        chunks
    }

    /// What [`adopt_chunk`] left for the commit.
    fn put_back(&mut self, left: Chunk) {
        self.films.extend(left.films);
        self.shows.extend(left.shows);
        self.reads.extend(left.reads);
    }
}

/// Files one store call adopts ahead of the commit: thousands in one call held the store for
/// minutes, every read in the app waiting. Retention bounds its store calls the same
/// way with `BATCH`.
const CHUNK: usize = if cfg!(test) { 3 } else { 250 };

/// About [`CHUNK`] files, with what reading them found.
#[derive(Debug, Default)]
struct Chunk {
    films: Vec<FoundFilm>,
    shows: Vec<FoundShow>,
    reads: Vec<(LibraryPath, Result<Option<Container>, ReadFailure>)>,
    files: usize,
}

impl Chunk {
    fn paths(&self) -> HashSet<LibraryPath> {
        let films =
            (self.films.iter()).flat_map(|film| film_paths(&film.path, film.pieces.as_deref()));
        let episodes = (self.shows.iter())
            .flat_map(|show| &show.episodes)
            .map(|episode| episode.path.clone());
        films.chain(episodes).collect()
    }

    /// Puts `episode` last, under `show` if the last show is not already it.
    fn push_episode(&mut self, show: &FoundShow, episode: FoundEpisode) {
        match self.shows.last_mut() {
            Some(last) if last.folder == show.folder => last.episodes.push(episode),
            _ => self.shows.push(FoundShow {
                episodes: vec![episode],
                ..show.without_episodes()
            }),
        }
    }

    /// Moves this chunk to `chunks` once it holds [`CHUNK`] files.
    fn cut_into(&mut self, chunks: &mut Vec<Chunk>) {
        if self.files >= CHUNK {
            chunks.push(std::mem::take(self));
        }
    }
}

fn titles(connection: &Connection) -> Result<i64, StoreError> {
    Ok(connection.query_row("SELECT count(*) FROM title", [], |row| row.get(0))?)
}

/// Adopts `chunk` in a transaction of its own, and records what reading its files found.
/// Files being placed, ignored, or at a path only replaced rows hold are left for the commit,
/// which handles them as for any scan. Run only when the scan found no file missing, so
/// `adopt` has no gone file.
fn adopt_chunk(
    connection: &mut Connection,
    media_path_id: &MediaPathId,
    media_path: &Path,
    chunk: Chunk,
) -> Result<(Adoption, Chunk), StoreError> {
    let transaction = connection.transaction()?;
    let in_flight = in_flight::paths(&transaction, media_path_id)?;
    let ignored = unmatched::ignored(&transaction, media_path_id)?;
    // Every replaced path, not only known ones as the commit leaves out: the commit decides.
    let replaced = media_file::replaced_paths(&transaction, media_path_id)?;
    let left_out = |path: &LibraryPath| {
        in_flight.contains(path) || ignored.covers(path) || replaced.contains(path)
    };
    let mut left = Chunk::default();
    let (films, left_films) = (chunk.films.into_iter())
        .partition(|film| !film_paths(&film.path, film.pieces.as_deref()).any(|p| left_out(&p)));
    left.films = left_films;
    let mut shows = Vec::new();
    for show in chunk.shows {
        let shell = show.without_episodes();
        let (kept, out): (Vec<_>, Vec<_>) =
            (show.episodes.into_iter()).partition(|episode| !left_out(&episode.path));
        for (episodes, to) in [(out, &mut left.shows), (kept, &mut shows)] {
            if !episodes.is_empty() {
                to.push(FoundShow {
                    episodes,
                    ..shell.clone()
                });
            }
        }
    }
    let adoption = media_file::adopt(&transaction, media_path_id, films, shows, Joins::Named, &[])?;
    let left_paths = left.paths();
    for (path, read) in chunk.reads {
        if left_paths.contains(&path) {
            left.reads.push((path, read));
            continue;
        }
        let modified = fs::metadata(media_path.join(path.as_str()))
            .ok()
            .and_then(|metadata| media_file::modified(&metadata));
        media_file::fill_read(&transaction, media_path_id, &path, &read, modified)?;
    }
    transaction.commit()?;
    Ok((adoption, left))
}

/// A film video the names could not place.
#[derive(Debug)]
struct Unplaced {
    path: LibraryPath,
    /// Without its id, which is in `folder_ids`.
    folder: Option<String>,
    folder_ids: Option<ExternalIds>,
    file: String,
    bytes: u64,
    pieces: Option<Vec<Piece>>,
    reason: Unmatchable,
}

impl Walked {
    /// Every video walked, with its size.
    fn sizes(&self) -> impl Iterator<Item = (LibraryPath, u64)> + '_ {
        let with_pieces = |path: &LibraryPath, bytes: u64, pieces: Option<&[Piece]>| {
            let pieces = pieces.into_iter().flatten();
            std::iter::once((path.clone(), bytes))
                .chain(pieces.map(|piece| (piece.path.clone(), piece.bytes)))
                .collect::<Vec<_>>()
        };
        let films = (self.films.iter())
            .flat_map(move |film| with_pieces(&film.path, film.bytes, film.pieces.as_deref()));
        let unplaced = (self.unplaced.iter())
            .flat_map(move |film| with_pieces(&film.path, film.bytes, film.pieces.as_deref()));
        let sets = (self.sets.iter())
            .flat_map(|set| (set.files.iter()).map(|(file, bytes)| (set.path(file), *bytes)));
        let episodes = (self.shows.iter())
            .flat_map(|show| &show.episodes)
            .map(|episode| (episode.path.clone(), episode.bytes));
        films.chain(unplaced).chain(sets).chain(episodes)
    }

    fn unmatched(&mut self, path: impl Into<String>, reason: Unmatchable) {
        let path = LibraryPath::new(path);
        self.unmatched.push(Unmatched { path, reason });
    }

    /// A film's video and its pieces, in a Media path that takes only shows.
    fn no_show_folder(&mut self, first: &LibraryPath, pieces: Option<&[Piece]>) {
        for path in film_paths(first, pieces) {
            self.unmatched.push(Unmatched {
                path,
                reason: Unmatchable::NoShowFolder,
            });
        }
    }

    fn film(&mut self, folder: Option<&str>, file: &str, bytes: u64, pieces: Option<Vec<Piece>>) {
        let path = match folder {
            Some(folder) => format!("{folder}/{file}"),
            None => file.to_owned(),
        };
        let path = LibraryPath::new(path);
        let (folder, folder_ids) = match folder.map(folder_id::read) {
            Some((name, ids)) => (Some(name), ids),
            None => (None, None),
        };
        match film_matcher::identify(folder.as_deref(), file, &Clues::default()) {
            Ok(film) => self.films.push(FoundFilm {
                path,
                bytes,
                pieces,
                film,
                ids: Default::default(),
                folder_ids,
            }),
            Err(reason @ (Unmatchable::NoTitle | Unmatchable::NoYear)) => {
                self.unplaced.push(Unplaced {
                    path,
                    folder,
                    folder_ids,
                    file: file.to_owned(),
                    bytes,
                    pieces,
                    reason,
                });
            }
            Err(reason) => self.unmatched.push(Unmatched { path, reason }),
        }
    }

    /// Joins each numbered set that is certainly one film. Otherwise its largest file is
    /// the film and the others are extra videos, as any unnumbered folder's.
    fn settle_sets(&mut self, lengths: &HashMap<LibraryPath, Duration>) {
        for set in std::mem::take(&mut self.sets) {
            let read: Vec<Option<Duration>> = set
                .paths()
                .map(|path| lengths.get(&path).copied())
                .collect();
            if certain(set.joined, &read) {
                let mut files = set.files.iter();
                let Some((first, bytes)) = files.next() else {
                    continue;
                };
                let rest = files
                    .map(|(file, bytes)| Piece {
                        path: set.path(file),
                        bytes: *bytes,
                    })
                    .collect();
                self.film(Some(&set.folder), first, *bytes, Some(rest));
                continue;
            }
            let Some((film, bytes)) = set.files.get(set.largest) else {
                continue;
            };
            self.film(Some(&set.folder), film, *bytes, None);
            let mut unjoined = vec![set.path(film)];
            for (index, (file, _)) in set.files.iter().enumerate() {
                if index != set.largest {
                    let path = set.path(file);
                    self.unmatched.push(Unmatched {
                        path: path.clone(),
                        reason: Unmatchable::ExtraVideo,
                    });
                    self.beside.insert(path.clone(), set.path(film));
                    unjoined.push(path);
                }
            }
            self.unjoined.push(unjoined);
        }
    }
}

/// `Season 01`, `Season 1`, `S01`, `Specials`: the season a show's subfolder holds.
static SEASON_FOLDER: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)^(?:(?:season|series|s)[ ._-]*(?P<season>\d{1,4})|(?P<specials>specials?))$")
});

/// `S01E02`, `1x02` or an air date: a file names an episode, so its folder is a show's.
pub(crate) static EPISODE_MARK: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)(?:^|[^a-z0-9])(?:s\d{1,4}e\d{1,4}|\d{1,2}x\d{2,3}|(?:19|20)\d\d[-._]\d\d[-._]\d\d)(?:[^0-9]|$)",
    )
});

pub(crate) fn season_folder(name: &str) -> Option<u32> {
    let found = SEASON_FOLDER.captures(name)?;
    if found.name("specials").is_some() {
        return Some(0);
    }
    found["season"].parse().ok()
}

/// One level of film or show folders under the media path, from its `top`, plus films loose there. A
/// folder holding a season folder or a file named like an episode is a show's, and so is one
/// [`only_seasons_of`] finds. A film folder's subfolders hold extras, so they are not entered.
fn walk(media_path: &Path, top: Vec<Entry>, reads: &ReadCount, progress: Progress) -> Walked {
    let mut walked = Walked {
        empty: top.is_empty(),
        progress,
        ..Walked::default()
    };
    for entry in top {
        walked.progress.set(walked.files, None);
        let Some(name) = entry.name.to_str() else {
            walked.unmatched(entry.name.to_string_lossy(), Unmatchable::NotUtf8);
            continue;
        };
        if entry.leads_outside {
            if entry.is_dir || is_main_video(Path::new(name)) {
                walked.unmatched(name, Unmatchable::LeadsOutside);
            }
            continue;
        }
        if entry.is_dir {
            let Ok(inside) = entries(
                media_path,
                &media_path.join(name),
                reads,
                &mut walked.placing,
            ) else {
                walked.unmatched(name, Unmatchable::Unreadable);
                continue;
            };
            if looks_like_show(&inside) {
                let folders = folders_of_show(media_path, name, &inside, reads);
                show_folder(name, inside, folders, &mut walked);
            } else if let Some(folders) = only_seasons_of(media_path, name, &inside, reads) {
                show_folder(name, inside, folders, &mut walked);
            } else {
                film_folder(media_path, name, inside, &mut walked, reads);
            }
        } else if is_main_video(Path::new(name)) {
            walked.files += 1;
            if EPISODE_MARK.is_match(name) {
                walked.unmatched(name, Unmatchable::NoShowFolder);
                continue;
            }
            walked.film(None, name, entry.bytes, None);
        }
    }
    walked
}

fn looks_like_show(inside: &[Entry]) -> bool {
    inside.iter().any(|entry| {
        let Some(name) = entry.name.to_str() else {
            return false;
        };
        if entry.is_dir {
            season_folder(name).is_some()
        } else {
            is_main_video(Path::new(name)) && EPISODE_MARK.is_match(name)
        }
    })
}

/// What lies in the folders of a folder with no video of its own.
#[derive(Default)]
struct Below {
    /// A video, a disc or a season (`Unmatchable::TitlesBelow`).
    titles: bool,
    files: usize,
}

/// Reads `folder`'s folders to the last one, each once: a symlink may lead back up. In a folder
/// with a video or a disc of its own only the seasons are read, as `walk` does.
fn below(
    media_path: &Path,
    folder: &Path,
    inside: &[Entry],
    reads: &ReadCount,
    placing: &mut Vec<PlacingFile>,
) -> Below {
    let folders_of = |folder: &Path, inside: &[Entry], seasons_only: bool| -> Vec<PathBuf> {
        (inside.iter())
            .filter(|entry| entry.is_dir && !entry.leads_outside)
            .filter(|entry| !seasons_only || entry.name.to_str().and_then(season_folder).is_some())
            .map(|entry| folder.join(&entry.name))
            .collect()
    };
    let mut found = Below::default();
    let mut read: HashSet<PathBuf> = fs::canonicalize(folder).into_iter().collect();
    let mut left = folders_of(folder, inside, false);
    while let Some(folder) = left.pop() {
        if !fs::canonicalize(&folder).is_ok_and(|real| read.insert(real)) {
            continue;
        }
        let Ok(inside) = entries(media_path, &folder, reads, placing) else {
            continue;
        };
        let disc = holds_disc(&inside);
        let videos = (inside.iter())
            .filter(|entry| {
                !entry.is_dir
                    && !entry.leads_outside
                    && is_main_video(Path::new(&entry.name))
                    && !entry.name.to_str().is_some_and(is_disc_file)
            })
            .count();
        found.titles |= disc || videos > 0 || looks_like_show(&inside);
        found.files += videos;
        left.extend(folders_of(&folder, &inside, disc || videos > 0));
    }
    found
}

fn holds_disc(entries: &[Entry]) -> bool {
    entries.iter().any(|entry| {
        let Some(entry_name) = entry.name.to_str() else {
            return false;
        };
        if entry.is_dir {
            is_disc_folder(entry_name)
        } else {
            is_disc_file(entry_name)
        }
    })
}

fn film_folder(
    media_path: &Path,
    name: &str,
    entries: Vec<Entry>,
    walked: &mut Walked,
    reads: &ReadCount,
) {
    let disc = holds_disc(&entries);
    let (videos, rest): (Vec<Entry>, Vec<Entry>) = entries.into_iter().partition(|entry| {
        let path = Path::new(&entry.name);
        !entry.is_dir && is_main_video(path) && !entry.name.to_str().is_some_and(is_disc_file)
    });
    let (outside, mut videos): (Vec<Entry>, Vec<Entry>) =
        videos.into_iter().partition(|entry| entry.leads_outside);
    for entry in &outside {
        let path = format!("{name}/{}", entry.name.to_string_lossy());
        walked.unmatched(path, Unmatchable::LeadsOutside);
    }
    if videos.is_empty() && !outside.is_empty() {
        return;
    }
    walked.files += videos.len();
    // Largest first: that one is the film, or the set it is a piece of; any other is a
    // second cut or a stray.
    videos.sort_by_key(|entry| std::cmp::Reverse(entry.bytes));
    if videos.is_empty() {
        let reason = if disc {
            Unmatchable::DiscFolder
        } else {
            let folder = media_path.join(name);
            let below = below(media_path, &folder, &rest, reads, &mut walked.placing);
            walked.files += below.files;
            if below.titles {
                Unmatchable::TitlesBelow
            } else {
                Unmatchable::NoVideo
            }
        };
        walked.unmatched(name, reason);
        return;
    }
    let names: Vec<&str> = videos
        .iter()
        .map(|entry| entry.name.to_str().unwrap_or_default())
        .collect();
    let (joined, set) = match numbered_set(&names) {
        Some((joined, set)) => (Some(joined), set),
        None => (None, vec![0]),
    };
    let mut pieces = Vec::with_capacity(set.len());
    // The largest: the film, or a piece of it.
    let film = (videos.first()).map(|entry| format!("{name}/{}", entry.name.to_string_lossy()));
    for (index, entry) in videos.into_iter().enumerate() {
        match set.iter().position(|&i| i == index) {
            Some(at) => pieces.push((at, entry)),
            None => {
                let path = format!("{name}/{}", entry.name.to_string_lossy());
                if let Some(film) = &film {
                    (walked.beside).insert(LibraryPath::new(path.clone()), LibraryPath::new(film));
                }
                walked.unmatched(path, Unmatchable::ExtraVideo);
            }
        }
    }
    pieces.sort_by_key(|(at, _)| *at);
    let Some(joined) = joined else {
        let Some((_, film)) = pieces.pop() else {
            return;
        };
        let Some(file) = film.name.to_str() else {
            let path = format!("{name}/{}", film.name.to_string_lossy());
            walked.unmatched(path, Unmatchable::NotUtf8);
            return;
        };
        walked.film(Some(name), file, film.bytes, None);
        return;
    };
    // A set's names matched the piece mark, so they are UTF-8.
    let files = pieces
        .into_iter()
        .map(|(_, entry)| (entry.name.to_string_lossy().into_owned(), entry.bytes))
        .collect();
    walked.sets.push(NumberedSet {
        folder: name.to_owned(),
        joined,
        files,
        largest: set.iter().position(|&i| i == 0).unwrap_or(0),
    });
}

/// `cd1`, `CD 2`, `disc1`, `part.2`, `pt3`: a piece of a film stored in several files.
static PIECE: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)(?:^|[ ._\-\[(])(?P<word>cd|dis[ck]|dvd|part|pt)[ ._-]?(?P<number>\d{1,2})(?:$|[ ._\-\])])",
    )
});

/// One piece mark in a name: its word, lowercased, and where its number is.
struct Mark<'a> {
    word: String,
    number: regex::Match<'a>,
}

impl Mark<'_> {
    /// The name without this mark's number, lowercased: what the set's names share.
    fn rest(&self, name: &str) -> String {
        format!(
            "{}{}",
            &name[..self.number.start()],
            &name[self.number.end()..]
        )
        .to_lowercase()
    }
}

/// Every piece mark in `name`, in order. A title may carry one too (`Part 2`).
fn marks(name: &str) -> Vec<Mark<'_>> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(captures) = PIECE.captures_at(name, at) {
        let (Some(word), Some(number)) = (captures.name("word"), captures.name("number")) else {
            break;
        };
        found.push(Mark {
            word: word.as_str().to_lowercase(),
            number,
        });
        // The next mark may begin with the separator this one ended on.
        at = number.end();
    }
    found
}

/// The set the film `names[0]` (the largest video) may be a piece of, by index in piece
/// order: names alike but for one `cd1`-style mark, with the same word, numbered 1 to n
/// with none missing or twice. With it, what would make the set certainly one film.
/// Different titles or years differ outside the mark, so they never form a set. When two
/// of the name's marks each number a set, which is the piece is unknown: no set.
pub fn numbered_set(names: &[&str]) -> Option<(Joined, Vec<usize>)> {
    let first = names.first()?;
    let mut sets = marks(first)
        .into_iter()
        .filter_map(|mark| set_by(names, &mark.word, &mark.rest(first)));
    let set = sets.next()?;
    sets.next().is_none().then_some(set)
}

/// The set of `names` alike but for a mark of `word` where the largest has `rest`.
fn set_by(names: &[&str], word: &str, rest: &str) -> Option<(Joined, Vec<usize>)> {
    let mut set: Vec<(usize, usize)> = names
        .iter()
        .enumerate()
        .filter_map(|(index, name)| {
            let number = marks(name)
                .into_iter()
                .find(|mark| mark.word == word && mark.rest(name) == rest)?
                .number;
            Some((number.as_str().parse().ok()?, index))
        })
        .collect();
    set.sort_unstable();
    let numbered = set.iter().map(|(number, _)| *number).eq(1..=set.len());
    if set.len() < 2 || !numbered {
        return None;
    }
    // "Part 1" and "Part 2" are as often two films of one story as one film cut in two.
    let joined = match word {
        "part" | "pt" => Joined::Length,
        _ => Joined::Disc,
    };
    Some((joined, set.into_iter().map(|(_, index)| index).collect()))
}

/// Whether `name` carries a disc mark (`cd2`, `Disc 1`, `dvd1`): one piece of something
/// cut for several discs. Not `part`, which titles use; not `disk`, which names mount
/// points (`/mnt/disk2`); not `dvd5` or `dvd9`, which name a disc's size.
pub fn disc_mark(name: &str) -> bool {
    marks(name).iter().any(|mark| {
        let size = mark.word == "dvd" && matches!(mark.number.as_str(), "5" | "9");
        matches!(mark.word.as_str(), "cd" | "disc" | "dvd") && !size
    })
}

/// Why numbered files are one film and not several. Anything less is never joined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Joined {
    /// Numbered by disc (`cd`, `disc`, `dvd`), with no two of them feature length.
    Disc,
    /// Numbered by `part`/`pt`, and every one read as well under a feature's length.
    Length,
}

/// A film runs at least this long, so two numbered files this long are two films.
pub const FEATURE_LENGTH: Duration = Duration::from_secs(60 * 60);
/// Numbered `part` files are one film only when every one runs under this.
const PIECE_LENGTH: Duration = Duration::from_secs(45 * 60);

/// Whether a set `joined` would join is certainly one film, given each file's length as
/// its container gives it. A length that cannot be read proves nothing.
pub fn certain(joined: Joined, lengths: &[Option<Duration>]) -> bool {
    let features = lengths
        .iter()
        .filter(|length| length.is_some_and(|length| length >= FEATURE_LENGTH))
        .count();
    if features > 1 {
        return false;
    }
    match joined {
        Joined::Disc => true,
        Joined::Length => lengths
            .iter()
            .all(|length| length.is_some_and(|length| length < PIECE_LENGTH)),
    }
}

/// A film folder's videos numbered alike, before their lengths say whether they are one
/// film.
#[derive(Debug)]
struct NumberedSet {
    folder: String,
    /// What would join them.
    joined: Joined,
    /// File names and sizes, in piece order.
    files: Vec<(String, u64)>,
    /// The largest, by index in `files`.
    largest: usize,
}

impl NumberedSet {
    fn path(&self, file: &str) -> LibraryPath {
        LibraryPath::new(format!("{}/{file}", self.folder))
    }

    fn paths(&self) -> impl Iterator<Item = LibraryPath> + '_ {
        self.files.iter().map(|(file, _)| self.path(file))
    }
}

/// A video in a show folder as walked, before the Episode matcher names its Parts; one
/// that it names becomes a `FoundEpisode`.
struct EpisodeFile {
    path: String,
    bytes: u64,
    season: Option<u32>,
    parsed: ParsedRelease,
}

impl EpisodeFile {
    /// Its own name says which episode it is, whatever folder it lies in.
    fn names_episode(&self) -> bool {
        episode_matcher::identify(Numbering::Seasons, None, &self.parsed).is_ok()
    }
}

/// A folder of a show folder, read to the last one below it.
#[derive(Default)]
struct ShowSubfolder {
    path: String,
    season: Option<u32>,
    files: Vec<EpisodeFile>,
    unmatched: Vec<(String, Unmatchable)>,
    placing: Vec<PlacingFile>,
}

/// The show folder's own folders but those of extras, its season folders first. Each real folder
/// is read once: a symlink may lead back up.
fn folders_of_show(
    media_path: &Path,
    name: &str,
    inside: &[Entry],
    reads: &ReadCount,
) -> Vec<ShowSubfolder> {
    let mut folders = Vec::new();
    for entry in inside.iter().filter(|entry| entry.is_dir) {
        let path = format!("{name}/{}", entry.name.to_string_lossy());
        let mut folder = ShowSubfolder {
            path,
            ..ShowSubfolder::default()
        };
        match entry.name.to_str() {
            None => {
                let row = (folder.path.clone(), Unmatchable::NotUtf8);
                folder.unmatched.push(row);
            }
            Some(name) if is_extras_folder(name) => continue,
            Some(_) if entry.leads_outside => {
                let row = (folder.path.clone(), Unmatchable::LeadsOutside);
                folder.unmatched.push(row);
            }
            Some(name) if is_disc_folder(name) => {
                let row = (folder.path.clone(), Unmatchable::DiscFolder);
                folder.unmatched.push(row);
            }
            Some(name) => folder.season = season_folder(name),
        }
        folders.push(folder);
    }
    folders.sort_by_key(|folder| folder.season.is_none());
    let mut read = fs::canonicalize(media_path.join(name))
        .into_iter()
        .collect();
    for folder in folders.iter_mut().filter(|f| f.unmatched.is_empty()) {
        read_show_subfolder(media_path, folder, &mut read, reads);
    }
    folders
}

/// A file takes the season of the nearest season folder over it. Outside one a bare number says
/// nothing, since each folder may count from 1 again.
fn read_show_subfolder(
    media_path: &Path,
    into: &mut ShowSubfolder,
    read: &mut HashSet<PathBuf>,
    reads: &ReadCount,
) {
    let mut left = VecDeque::from([(into.path.clone(), into.season)]);
    while let Some((folder, season)) = left.pop_front() {
        let at = media_path.join(&folder);
        if fs::canonicalize(&at).is_ok_and(|real| !read.insert(real)) {
            continue;
        }
        let Ok(inside) = entries(media_path, &at, reads, &mut into.placing) else {
            into.unmatched.push((folder, Unmatchable::Unreadable));
            continue;
        };
        if holds_disc(&inside) {
            into.unmatched
                .push((folder.clone(), Unmatchable::DiscFolder));
        }
        for entry in inside {
            let path = format!("{folder}/{}", entry.name.to_string_lossy());
            let Some(name) = entry.name.to_str() else {
                into.unmatched.push((path, Unmatchable::NotUtf8));
                continue;
            };
            let passed = if entry.is_dir {
                is_extras_folder(name) || is_disc_folder(name)
            } else {
                !is_main_video(Path::new(name)) || is_disc_file(name)
            };
            if passed {
                continue;
            }
            if entry.leads_outside {
                into.unmatched.push((path, Unmatchable::LeadsOutside));
            } else if entry.is_dir {
                left.push_back((path, season_folder(name).or(season)));
            } else {
                let mut parsed = ShowParser.parse_file(name);
                if season.is_none() {
                    parsed.absolute_numbers.clear();
                }
                into.files.push(EpisodeFile {
                    path,
                    bytes: entry.bytes,
                    season,
                    parsed,
                });
            }
        }
    }
}

/// The names `folder` gives its show, [`comparable`]: as written, and read as a Release's.
fn names_of_folder(folder: &str) -> HashSet<String> {
    let (named, _) = folder_id::read(folder);
    let written = named_folder(&named).map_or_else(|| named.clone(), |(name, _)| name);
    let read = ShowParser.parse(folder);
    (std::iter::once(written.as_str()).chain(read.title()))
        .map(comparable)
        .filter(|name| !name.is_empty())
        .collect()
}

/// The folders of a show whose folder has neither a season folder nor a video of its own:
/// `Dark (2017)/Staffel 1`. The files must name episodes, and the folder must name their show or
/// read `Title (Year)`; a folder of many shows does neither.
fn only_seasons_of(
    media_path: &Path,
    name: &str,
    inside: &[Entry],
    reads: &ReadCount,
) -> Option<Vec<ShowSubfolder>> {
    let video = |entry: &Entry| !entry.is_dir && is_main_video(Path::new(&entry.name));
    if inside.iter().any(video) || holds_disc(inside) {
        return None;
    }
    let folders = folders_of_show(media_path, name, inside, reads);
    let mut episodes = (folders.iter())
        .flat_map(|folder| &folder.files)
        .filter(|file| file.names_episode())
        .peekable();
    episodes.peek()?;
    let (named, ids) = folder_id::read(name);
    let titled = ids.is_some() || named_folder(&named).is_some();
    let own = names_of_folder(name);
    let is_show = match files_name::of_parsed(episodes.map(|file| &file.parsed)) {
        FilesName::One { name, .. } => titled || own.contains(&comparable(&name)),
        FilesName::Several(names) => names.iter().any(|name| own.contains(&comparable(name))),
        FilesName::Nothing => titled,
    };
    is_show.then_some(folders)
}

/// Lists each of `folders` but the season folders that holds another show than the one `show`
/// names: the episodes in it all say so, and its own name does not say otherwise.
fn leave_out_other_shows(
    show: &str,
    loose: &[EpisodeFile],
    folders: &mut Vec<ShowSubfolder>,
    walked: &mut Walked,
) {
    let named = |files: &[EpisodeFile]| -> Vec<String> {
        (files.iter())
            .filter(|file| file.names_episode())
            .filter_map(|file| file.parsed.title().map(comparable))
            .filter(|name| !name.is_empty())
            .collect()
    };
    let every: HashSet<String> = (folders.iter())
        .flat_map(|folder| named(&folder.files))
        .chain(named(loose))
        .collect();
    if every.len() < 2 {
        return;
    }
    let mut own = names_of_folder(show);
    own.extend(named(loose));
    for folder in folders.iter().filter(|folder| folder.season.is_some()) {
        own.extend(named(&folder.files));
    }
    folders.retain(|folder| {
        let names = named(&folder.files);
        let last = folder.path.rsplit('/').next().unwrap_or_default();
        let another = folder.season.is_none()
            && !names.is_empty()
            && !(names.iter()).any(|n| own.contains(n) || episode_matcher::abbreviates(show, n))
            && names_of_folder(last).is_disjoint(&own);
        if another {
            walked.unmatched(folder.path.clone(), Unmatchable::TitlesBelow);
        }
        !another
    });
}

/// The folder names the show, as Sonarr chose it: `Show (Year)` or `Show`. Episodes sit
/// in `folders`, its own, or loose beside them.
fn show_folder(
    name: &str,
    inside: Vec<Entry>,
    mut folders: Vec<ShowSubfolder>,
    walked: &mut Walked,
) {
    let mut files = Vec::new();
    for entry in inside.into_iter().filter(|entry| !entry.is_dir) {
        let Some(file) = entry.name.to_str() else {
            let path = format!("{name}/{}", entry.name.to_string_lossy());
            walked.unmatched(path, Unmatchable::NotUtf8);
            continue;
        };
        if !is_main_video(Path::new(file)) {
            continue;
        }
        if entry.leads_outside {
            walked.unmatched(format!("{name}/{file}"), Unmatchable::LeadsOutside);
            continue;
        }
        files.push(EpisodeFile {
            path: format!("{name}/{file}"),
            bytes: entry.bytes,
            season: None,
            parsed: ShowParser.parse_file(file),
        });
    }
    leave_out_other_shows(name, &files, &mut folders, walked);
    for folder in folders {
        files.extend(folder.files);
        walked.placing.extend(folder.placing);
        for (path, reason) in folder.unmatched {
            walked.unmatched(path, reason);
        }
    }
    if files.is_empty() {
        walked.unmatched(name, Unmatchable::NoVideo);
        return;
    }
    walked.files += files.len();
    let (named, folder_ids) = folder_id::read(name);
    let (show, year) = match named_folder(&named) {
        Some((show, year)) => (show, Some(year)),
        // A folder without a year takes the one its files agree on: it tells apart two
        // shows of one name.
        None => {
            let (files_name, files_year) =
                match files_name::of_parsed(files.iter().map(|f| &f.parsed)) {
                    FilesName::One { name, year } => (Some(name), year),
                    FilesName::Several(_) | FilesName::Nothing => (None, None),
                };
            let show = named.trim().trim_end_matches("()").trim_end();
            // A folder named `()` names nothing: the files' name, or unmatched.
            let show = match (show.is_empty(), files_name) {
                (false, _) => show.to_owned(),
                (true, Some(files_name)) => files_name,
                (true, None) => {
                    walked.unmatched(name, Unmatchable::NoShowFolder);
                    return;
                }
            };
            (show, files_year)
        }
    };
    let numbering = show_numbering(&files);
    // Largest first: of two files for one episode, the larger is the episode.
    files.sort_by_key(|file| std::cmp::Reverse(file.bytes));
    let mut taken = HashMap::new();
    let mut episodes = Vec::new();
    for file in files {
        match episode_matcher::identify(numbering, file.season, &file.parsed) {
            Ok(mut parts) => {
                // A multi-episode file still holds the episodes no larger file took.
                let first = parts.first().and_then(|part| taken.get(part)).cloned();
                parts.retain(|part| !taken.contains_key(part));
                if parts.is_empty() {
                    if let Some(larger) = first {
                        (walked.beside).insert(LibraryPath::new(file.path.clone()), larger);
                    }
                    walked.unmatched(file.path, Unmatchable::ExtraVideo);
                    continue;
                }
                let path = LibraryPath::new(file.path.clone());
                taken.extend(parts.iter().map(|part| (part.clone(), path.clone())));
                episodes.push(FoundEpisode {
                    path: LibraryPath::new(file.path),
                    bytes: file.bytes,
                    parts,
                    quality: file.parsed.quality,
                    revision: file.parsed.revision,
                });
            }
            Err(reason) => walked.unmatched(file.path, reason),
        }
    }
    if episodes.is_empty() {
        return;
    }
    episodes.sort_by(|a, b| a.path.cmp(&b.path));
    walked.shows.push(FoundShow {
        folder: LibraryPath::new(name),
        numbering,
        name: show,
        year,
        folder_ids,
        episodes,
    });
}

/// How a new Title's files are numbered, from what the names say. A wrong guess costs
/// little: a person removes the Tag.
fn show_numbering(files: &[EpisodeFile]) -> Numbering {
    let mut unnumbered = files.iter().filter(|file| file.parsed.numbers.is_empty());
    if unnumbered.clone().any(|f| f.parsed.air_date.is_some()) {
        return Numbering::AirDate;
    }
    if unnumbered.any(|f| !f.parsed.matchable_absolutes().is_empty()) {
        return Numbering::Absolute;
    }
    Numbering::Seasons
}

pub(crate) struct Entry {
    pub(crate) name: std::ffi::OsString,
    pub(crate) is_dir: bool,
    pub(crate) bytes: u64,
    /// A symlink out of the Media path: listed, never followed.
    pub(crate) leads_outside: bool,
}

/// How many folder entries and file headers one scan has read: standing still, the scan is
/// stuck. A clone counts into the same number.
#[derive(Debug, Clone, Default)]
pub struct ReadCount(Arc<AtomicU64>);

impl ReadCount {
    pub fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    fn add(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

/// Counts each header read.
struct Counted(Arc<dyn ContainerReader>, ReadCount);

impl ContainerReader for Counted {
    fn read<'a>(
        &'a self,
        path: &'a Path,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<Option<Container>, ReadFailure>> + Send + 'a>>
    {
        Box::pin(async move {
            let read = self.0.read(path).await;
            self.1.add();
            read
        })
    }
}

/// Sorted by name so a report reads in order. Hidden names and dangling symlinks are skipped:
/// a bare mount point may hold them; of those, placing files go to `placing`. Follows symlinks that
/// stay inside `media_path`.
pub(crate) fn entries(
    media_path: &Path,
    dir: &Path,
    reads: &ReadCount,
    placing: &mut Vec<PlacingFile>,
) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        reads.add();
        let name = entry.file_name();
        if name.as_encoded_bytes().starts_with(b".") {
            if let Some(destination) = placing_for(&name) {
                let at = dir
                    .strip_prefix(media_path)
                    .unwrap_or(dir)
                    .join(destination);
                placing.push(PlacingFile {
                    file: entry.path(),
                    destination: LibraryPath::new(at.to_string_lossy()),
                });
            }
            continue;
        }
        let Ok(metadata) = fs::metadata(entry.path()) else {
            continue;
        };
        let link = entry.file_type().is_ok_and(|kind| kind.is_symlink());
        entries.push(Entry {
            leads_outside: link && confined::leads_outside(media_path, &entry.path()),
            name,
            is_dir: metadata.is_dir(),
            bytes: metadata.len(),
        });
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(entries)
}

/// The folders in `dir`, as the scan's walk reads them: neither hidden, nor a symlink leading out
/// of `media_path`. Blocks on file I/O.
pub fn folders_in(media_path: &Path, dir: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = entries(media_path, dir, &ReadCount::default(), &mut Vec::new())?;
    Ok(entries
        .into_iter()
        .filter(|entry| entry.is_dir && !entry.leads_outside)
        .map(|entry| dir.join(entry.name))
        .collect())
}

#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "tests set up and remove their own files"
)]
mod tests {
    use bowerbird_core::id::{ProfileId, TitleId};
    use bowerbird_core::plugin::{
        Container, PartMetadata, Picture, ReleaseDates, TitleMetadata, Unchecked,
    };
    use bowerbird_core::{EventBus, Kind, PartNumber, PartState, Scope, Tag};
    use bowerbird_core::{ExternalIds, FileNumbering, WarningCause};
    use bowerbird_wants::want::{self, NewWant};

    use std::sync::Mutex;

    use super::*;
    use crate::ScanRefusalCause;
    use bowerbird_profiles::Profiles;
    use rusqlite::OptionalExtension;

    fn shipped() -> Profiles {
        let shipped = Arc::new(bowerbird_profiles::shipped_profiles());
        Profiles::new(tokio::sync::watch::channel(shipped).1)
    }

    fn touch(media_path: &Path, path: &str, bytes: u64) {
        let path = media_path.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::File::create(&path).unwrap().set_len(bytes).unwrap();
    }

    fn walk_all(media_path: &Path) -> Walked {
        let reads = ReadCount::default();
        let top = entries(media_path, media_path, &reads, &mut Vec::new()).unwrap();
        walk(media_path, top, &reads, Progress::default())
    }

    async fn scan(store: &Store, bus: &EventBus, media_path: &Path) -> (Adoption, Vec<Unmatched>) {
        let (mut adoption, mut unmatched) = scan_only(store, bus, media_path).await;
        let taken = store
            .call(|c| crate::testing::take_found(c, &MediaPathId::new("films")))
            .await
            .unwrap();
        unmatched.retain(|u| u.reason != Unmatchable::NotImported);
        unmatched.extend(taken.unmatched.iter().cloned());
        unmatched.sort_by(|a, b| a.path.cmp(&b.path));
        adoption.extend(taken);
        adoption.unmatched.clone_from(&unmatched);
        (adoption, unmatched)
    }

    /// A scan without looking inside files: what the names place, and no guard. What it found is
    /// left to import.
    async fn scan_only(
        store: &Store,
        bus: &EventBus,
        media_path: &Path,
    ) -> (Adoption, Vec<Unmatched>) {
        let mut walked = walk_all(media_path);
        walked.settle_sets(&HashMap::new());
        for unplaced in std::mem::take(&mut walked.unplaced) {
            walked.unmatched.push(Unmatched {
                path: unplaced.path,
                reason: unplaced.reason,
            });
        }
        let media_path_id = MediaPathId::new("films");
        let bus = bus.clone();
        let media_path = media_path.to_owned();
        store
            .call(move |connection| {
                let recorded = media_file::live_paths(connection, &media_path_id)?;
                let gone = missing_from_disk(&media_path, recorded);
                let options = ScanOptions {
                    confirm_gone: true,
                    ..ScanOptions::default()
                };
                let adoption = record_scan(
                    connection,
                    &bus,
                    &media_path_id,
                    &media_path,
                    walked,
                    &gone,
                    &options,
                    Instant::now(),
                )?
                .unwrap();
                let unmatched = adoption.unmatched.clone();
                Ok((adoption, unmatched))
            })
            .await
            .unwrap()
    }

    /// An upgrade that lands while a scan walks: the old file was there for the walk, then
    /// the placement replaced it, and deleted it or kept it, before the scan commits.
    #[tokio::test]
    async fn a_file_an_upgrade_replaced_during_the_scan_is_not_gone() {
        for deleted in [true, false] {
            an_upgrade_during_the_scan(deleted).await;
        }
    }

    #[test]
    fn a_film_is_left_out_whole_when_one_of_its_pieces_is() {
        let dir = tempfile::tempdir().unwrap();
        for piece in ["Heat (1995) cd1.avi", "Heat (1995) cd2.avi"] {
            touch(dir.path(), &format!("Heat (1995)/{piece}"), 1000);
        }
        touch(dir.path(), "Dune (2021)/Dune (2021).mkv", 1000);
        let mut walked = walk_all(dir.path());
        walked.settle_sets(&HashMap::new());
        let second = LibraryPath::new("Heat (1995)/Heat (1995) cd2.avi");
        assert_eq!(walked.leave_out(&HashSet::from([second])), 1);
        let left: Vec<&str> = walked.films.iter().map(|film| film.path.as_str()).collect();
        assert_eq!(left, ["Dune (2021)/Dune (2021).mkv"]);
    }

    async fn an_upgrade_during_the_scan(deleted: bool) {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("films");
        let old = "Dune (2021)/Dune (2021) [HDTV-720p].mkv";
        let new = "Dune (2021)/Dune (2021) [Bluray-1080p].mkv";
        touch(&media_path, old, 1000);
        let store = store_in(dir.path());
        let bus = EventBus::default();
        let (adopted, _) = scan(&store, &bus, &media_path).await;
        let part_id = adopted.adopted[0].part_id.clone();

        let media_path_id = MediaPathId::new("films");
        let id = media_path_id.clone();
        let (recorded, known) = store
            .call(move |connection| {
                Ok((
                    media_file::live_paths(connection, &id)?,
                    media_file::known_paths(connection, &id)?,
                ))
            })
            .await
            .unwrap();
        let walked = walk_all(&media_path);

        touch(&media_path, new, 2000);
        let part = part_id.clone();
        store
            .call(move |connection| {
                let file = media_file::NewMediaFile {
                    part_id: part.clone(),
                    media_path_id: MediaPathId::new("films"),
                    path: LibraryPath::new(new),
                    bytes: 2000,
                    quality: Default::default(),
                    revision: Default::default(),
                    resolution: Err(Unchecked::Unreadable),
                    unchecked: None,
                    judged_bytes: None,
                    header: Default::default(),
                    tracks: None,
                    piece: None,
                };
                let id = media_file::record(connection, &file)?;
                media_file::retire(connection, &part, &id)?;
                Ok(())
            })
            .await
            .unwrap();
        if deleted {
            fs::remove_file(media_path.join(old)).unwrap();
        }

        let missing = missing_from_disk(&media_path, recorded);
        let mut events = bus.subscribe();
        let options = ScanOptions {
            ..ScanOptions::default()
        };
        let commit_bus = bus.clone();
        let (_, gone) = store
            .call(move |connection| {
                Ok(commit_scan(
                    connection,
                    &commit_bus,
                    &media_path_id,
                    &media_path,
                    walked,
                    &known,
                    missing,
                    options,
                    Instant::now(),
                ))
            })
            .await
            .unwrap()
            .unwrap();
        assert!(gone.is_empty(), "{gone:?}");
        let live = store
            .call(|connection| media_file::live_paths(connection, &MediaPathId::new("films")))
            .await
            .unwrap();
        assert_eq!(live, [LibraryPath::new(new)], "deleted {deleted}");
        assert_eq!(
            part_states(&store, &[part_id]).await,
            [PartState::Available]
        );
        assert!(open_warnings(&store).await.is_empty());
        let scanned = std::iter::from_fn(|| events.try_recv().ok()).find_map(|e| match e.event {
            Event::MediaPathScanned { gone, .. } => Some(gone),
            _ => None,
        });
        assert_eq!(scanned, None, "nothing changed, so nothing is logged");
    }

    /// Places an upgrade of `old` while the scan reads `old`'s headers: after the walk,
    /// before the scan adopts.
    struct UpgradeOnRead {
        store: Store,
        media_path: PathBuf,
        old: &'static str,
        new: &'static str,
    }

    impl ContainerReader for UpgradeOnRead {
        fn read<'a>(
            &'a self,
            path: &'a Path,
        ) -> std::pin::Pin<
            Box<dyn Future<Output = Result<Option<Container>, ReadFailure>> + Send + 'a>,
        > {
            Box::pin(async move {
                if path != self.media_path.join(self.old) {
                    return Ok(None);
                }
                touch(&self.media_path, self.new, 2000);
                let (old, new) = (LibraryPath::new(self.old), LibraryPath::new(self.new));
                self.store
                    .call(move |connection| {
                        let films = MediaPathId::new("films");
                        let part_id = media_file::live_at(connection, &films, &old)?.remove(0);
                        let file = media_file::NewMediaFile {
                            part_id: part_id.clone(),
                            media_path_id: films,
                            path: new,
                            bytes: 2000,
                            quality: Default::default(),
                            revision: Default::default(),
                            resolution: Err(Unchecked::Unreadable),
                            unchecked: None,
                            judged_bytes: None,
                            header: Default::default(),
                            tracks: None,
                            piece: None,
                        };
                        let id = media_file::record(connection, &file)?;
                        media_file::retire(connection, &part_id, &id)
                    })
                    .await
                    .unwrap();
                Ok(None)
            })
        }
    }

    /// The file an upgrade replaced during the walk, kept on disk, is neither adopted again
    /// nor listed when the scan adopts in chunks: a path only replaced rows hold is the
    /// commit's to leave out.
    #[tokio::test]
    async fn a_file_an_upgrade_replaced_during_a_chunked_scan_is_not_adopted_again() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("films");
        let old = "Paper Lantern (2011)/Paper Lantern (2011) [HDTV-720p].mkv";
        let new = "Paper Lantern (2011)/Paper Lantern (2011) [Bluray-1080p].mkv";
        touch(&media_path, old, 1000);
        let store = store_in(dir.path());
        scan(&store, &EventBus::default(), &media_path).await;

        let reader = UpgradeOnRead {
            store: store.clone(),
            media_path: media_path.clone(),
            old,
            new,
        };
        scanner(&store, &[("films", media_path.clone())], reader)
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        let live = store
            .call(|connection| media_file::live_paths(connection, &MediaPathId::new("films")))
            .await
            .unwrap();
        assert_eq!(live, [LibraryPath::new(new)]);
        assert_eq!(listed(&store).await, Vec::<String>::new());
    }

    /// Each recorded file's id, path, size and resolution, by path.
    async fn files(store: &Store) -> Vec<(String, String, i64, Option<String>)> {
        store
            .call(|connection| {
                let mut statement = connection.prepare(
                    "SELECT id, path, json_extract(body, '$.bytes'),
                         json_extract(body, '$.quality.resolution')
                     FROM media_file ORDER BY path",
                )?;
                let rows = statement
                    .query_map([], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                    })?
                    .collect::<Result<_, _>>()?;
                Ok(rows)
            })
            .await
            .unwrap()
    }

    /// Sonarr or Radarr replacing a file at its own path. A file of another size there
    /// is a new file, read and recorded under a new id; the one before is in `replaced`.
    #[tokio::test]
    async fn a_file_replaced_at_its_path_is_a_new_file() {
        let dir = tempfile::tempdir().unwrap();
        let films = dir.path().join("films");
        let film = "Night Ferry (2003)/Night Ferry (2003).mkv";
        let episode = "Quiet Harbour (2025)/Season 01/Quiet Harbour - S01E01.mkv";
        let kept = "Long Field (2010)/Long Field (2010).mkv";
        for path in [film, episode, kept] {
            touch(&films, path, 2000);
        }
        let store = store_in(dir.path());
        let pictures = |size| Pictures {
            sizes: BTreeMap::from([
                ("Night Ferry (2003).mkv", size),
                ("Quiet Harbour - S01E01.mkv", size),
                ("Long Field (2010).mkv", size),
            ]),
            ..Default::default()
        };
        let reader = pictures((1920, 1080));
        let media_paths = [("films", films.clone())];
        scanner(&store, &media_paths, reader)
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        let before = files(&store).await;
        let p1080 = Some("1080p".to_owned());
        assert!(before.iter().all(|file| file.3 == p1080), "{before:?}");

        // Same paths, other files: the reader now finds 2160p in each.
        touch(&films, film, 3000);
        touch(&films, episode, 2500);
        let scan = scanner(&store, &media_paths, pictures((3840, 2160)));
        let scanned = scan.scan_taking(LibraryScanInput::default()).await.unwrap();
        let media_path = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!((media_path.adopted, media_path.known), (2, 1));
        let after = files(&store).await;
        let p2160 = Some("2160p".to_owned());
        assert_eq!(after.len(), 3, "one row per path: {after:?}");
        for (was, now) in before.iter().zip(&after) {
            assert_eq!(was.1, now.1);
            if now.1 == kept {
                assert_eq!(now, was, "the same size is the same file");
            } else {
                assert_ne!(now.0, was.0, "a new id: {now:?}");
                assert_eq!(now.3, p2160, "measured: {now:?}");
            }
        }
        let logged = store
            .call(|connection| event_log::after(connection, None, 100))
            .await
            .unwrap();
        let replaced: Vec<_> = (logged.iter())
            .filter_map(|logged| match &logged.event {
                Event::MediaPathScanned { replaced, .. } => Some(replaced.clone()),
                _ => None,
            })
            .collect();
        let was = |path: &str, bytes| ReplacedFile {
            media_path_id: MediaPathId::new("films"),
            path: LibraryPath::new(path),
            quality: bowerbird_core::Quality {
                resolution: Some(Resolution::P1080),
                ..Default::default()
            },
            bytes,
        };
        assert_eq!(
            replaced,
            [Vec::new(), vec![was(film, 2000), was(episode, 2000)]]
        );

        let settled = files(&store).await;
        scan.scan_taking(LibraryScanInput::default()).await.unwrap();
        assert_eq!(files(&store).await, settled, "recorded once");

        // Gone, then back as another file.
        fs::remove_file(films.join(film)).unwrap();
        let confirmed = LibraryScanInput {
            confirm_gone: true,
            ..LibraryScanInput::default()
        };
        scan.scan_taking(confirmed).await.unwrap();
        touch(&films, film, 4000);
        scan.scan_taking(LibraryScanInput::default()).await.unwrap();
        let back = files(&store).await;
        assert_ne!(back[1].0, settled[1].0);
        assert_eq!((back[1].1.as_str(), back[1].2), (film, 4000));
        let film_part: PartId = store
            .call(move |connection| {
                Ok(connection.query_row(
                    "SELECT part_id FROM media_file WHERE path = ?1",
                    [film],
                    |row| row.get(0),
                )?)
            })
            .await
            .unwrap();
        assert_eq!(
            part_states(&store, &[film_part]).await,
            [PartState::Available]
        );
    }

    /// An upgrade's file renamed back to the path of the file it replaced keeps its
    /// record. The replaced row there gives way: one row per path and Part.
    #[tokio::test]
    async fn a_file_renamed_to_a_replaced_files_path_keeps_its_record() {
        let dir = tempfile::tempdir().unwrap();
        let films = dir.path().join("films");
        let old = "Dune (2021)/Dune (2021) [HDTV-720p].mkv";
        let new = "Dune (2021)/Dune (2021) [Bluray-1080p].mkv";
        touch(&films, old, 1000);
        let store = store_in(dir.path());
        let media_paths = [("films", films.clone())];
        let scan = scanner(&store, &media_paths, Pictures::default());
        scan.scan_taking(LibraryScanInput::default()).await.unwrap();
        let upgraded = store
            .call(move |connection| {
                let part_id: PartId =
                    connection.query_row("SELECT part_id FROM media_file", [], |row| row.get(0))?;
                let file = media_file::NewMediaFile {
                    part_id: part_id.clone(),
                    media_path_id: MediaPathId::new("films"),
                    path: LibraryPath::new(new),
                    bytes: 2000,
                    quality: Default::default(),
                    revision: Default::default(),
                    resolution: Err(Unchecked::Unreadable),
                    unchecked: None,
                    judged_bytes: None,
                    header: Default::default(),
                    tracks: None,
                    piece: None,
                };
                let id = media_file::record(connection, &file)?;
                media_file::retire(connection, &part_id, &id)?;
                Ok(id)
            })
            .await
            .unwrap();
        fs::remove_file(films.join(old)).unwrap();
        touch(&films, new, 2000);

        fs::rename(films.join(new), films.join(old)).unwrap();
        scan.scan_taking(LibraryScanInput::default()).await.unwrap();
        let after: Vec<_> = (files(&store).await.into_iter())
            .map(|(id, path, bytes, _)| (id, path, bytes))
            .collect();
        assert_eq!(after, [(upgraded.to_string(), old.to_owned(), 2000)]);
    }

    async fn listed(store: &Store) -> Vec<String> {
        let input = LibraryUnmatchedInput {
            media_path_id: Some(MediaPathId::new("films")),
            ..Default::default()
        };
        let listed = store
            .call(move |connection| unmatched_page(connection, &input))
            .await
            .unwrap();
        listed
            .page
            .items
            .into_iter()
            .map(|u| u.path.as_str().to_owned())
            .collect()
    }

    #[tokio::test]
    async fn a_folder_of_title_folders_is_listed_as_titles_below() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("library");
        touch(
            &media_path,
            "films/Paper Kite (2001)/Paper Kite (2001).mkv",
            900,
        );
        touch(
            &media_path,
            "shows/Night Ferry/Season 01/Night Ferry S01E01.mkv",
            300,
        );
        touch(&media_path, "standup/An Evening (2010)/An Evening.mkv", 400);
        touch(
            &media_path,
            "discs/Old Reel (1950)/VIDEO_TS/VTS_01_1.VOB",
            500,
        );
        touch(
            &media_path,
            "downloads/Lamp.Light.2019.1080p.WEB-x264/lamp.light.mkv",
            800,
        );
        touch(&media_path, "Empty (2020)/Empty (2020).nfo", 1);
        touch(&media_path, "Bare (2004)/Sample/bare-sample.mkv", 10);

        let store = bowerbird_wants::testing::store(&dir);
        let (adoption, unmatched) = scan(&store, &EventBus::default(), &media_path).await;
        assert_eq!(adoption.adopted, Vec::new());
        let unmatched: Vec<(&str, Unmatchable)> = unmatched
            .iter()
            .map(|u| (u.path.as_str(), u.reason))
            .collect();
        assert_eq!(
            unmatched,
            vec![
                ("Bare (2004)", Unmatchable::NoVideo),
                ("Empty (2020)", Unmatchable::NoVideo),
                ("discs", Unmatchable::TitlesBelow),
                ("downloads", Unmatchable::TitlesBelow),
                ("films", Unmatchable::TitlesBelow),
                ("shows", Unmatchable::TitlesBelow),
                ("standup", Unmatchable::TitlesBelow),
            ]
        );
    }

    #[test]
    fn a_scan_counts_each_video_however_deep_it_lies() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("library");
        let files = |media_path: &Path| walk_all(media_path).files;
        fs::create_dir_all(&media_path).unwrap();
        assert_eq!(files(&media_path), 0);
        touch(&media_path, "Heat (1995)/Heat (1995).mkv", 900);
        touch(&media_path, "Heat (1995)/Featurettes/Making Of.mkv", 90);
        touch(&media_path, "Loose Film.mkv", 900);
        assert_eq!(files(&media_path), 2, "an extra is no film");
        touch(&media_path, "Fargo/Season 01/Fargo.S01E01.mkv", 300);
        touch(&media_path, "Fargo/Fargo.S02E01.mkv", 300);
        assert_eq!(files(&media_path), 4);
        touch(&media_path, "films/Up (2009)/Up (2009).mkv", 900);
        touch(&media_path, "films/Up (2009)/Featurettes/Making Of.mkv", 90);
        assert_eq!(files(&media_path), 5, "one folder deeper");
        touch(&media_path, "a/b/c/Flow (2024)/Flow (2024).mkv", 900);
        touch(&media_path, "a/shows/Andor/Season 01/Andor.S01E01.mkv", 300);
        touch(&media_path, "a/shows/Andor/Andor.S02E01.mkv", 300);
        assert_eq!(files(&media_path), 8, "deeper still");
        touch(
            &media_path,
            "discs/Old Reel (1950)/BDMV/STREAM/00001.m2ts",
            9,
        );
        assert_eq!(files(&media_path), 8, "a disc is no file");
        std::os::unix::fs::symlink(media_path.join("a"), media_path.join("a/b/again")).unwrap();
        assert_eq!(files(&media_path), 8, "a folder is read once");
    }

    #[tokio::test]
    async fn adopts_film_folders_and_lists_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("films");
        touch(
            &media_path,
            "Dune (2021)/Dune (2021) [Bluray-1080p].mkv",
            2000,
        );
        touch(&media_path, "Dune (2021)/Dune (2021)-trailer.mkv", 50);
        touch(&media_path, "Dune (2021)/Dune (2021) [Bluray-1080p].nfo", 1);
        touch(
            &media_path,
            "Arrival (2016)/Arrival.2016.1080p.BluRay.x264-SPARKS.mkv",
            1500,
        );
        touch(&media_path, "Arrival (2016)/Sample/arrival-sample.mkv", 10);
        touch(
            &media_path,
            "Heat (1995)/Heat (1995) [Remux-2160p].mkv",
            9000,
        );
        touch(&media_path, "Heat (1995)/Heat (1995) [DVD].avi", 700);
        touch(&media_path, "Alien (1979) [Bluray-1080p].mkv", 1200);
        touch(&media_path, "Empty (2020)/Empty (2020).nfo", 1);
        touch(&media_path, "Home Videos/birthday.mp4", 100);
        touch(
            &media_path,
            "Silver Tide (2009)/Silver Tide (2009).ISO",
            2500,
        );
        touch(&media_path, "Brazil (1985)/VIDEO_TS/VTS_01_1.VOB", 1000);
        touch(&media_path, "Fight Club (1999)/VIDEO_TS.VOB", 10);
        touch(&media_path, "Fight Club (1999)/VTS_01_1.VOB", 1000);
        touch(&media_path, "Fight Club (1999)/vts_01_2.vob", 900);
        touch(&media_path, ".DS_Store", 1);

        let store = bowerbird_wants::testing::store(&dir);
        let wanted = store
            .call(|connection| {
                let input = NewWant {
                    kind: Kind::Film,
                    name: "Dune".into(),
                    year: Some(2021),
                    ids: bowerbird_core::ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                };
                want::add(connection, &EventBus::default(), input, "local")
            })
            .await
            .unwrap();

        let bus = EventBus::default();
        let mut events = bus.subscribe();
        let (adoption, unmatched) = scan(&store, &bus, &media_path).await;
        let adopted: Vec<(&str, bool)> = adoption
            .adopted
            .iter()
            .map(|a| (a.path.as_str(), a.title_created))
            .collect();
        assert_eq!(
            adopted,
            vec![
                ("Dune (2021)/Dune (2021) [Bluray-1080p].mkv", false),
                ("Alien (1979) [Bluray-1080p].mkv", true),
                (
                    "Arrival (2016)/Arrival.2016.1080p.BluRay.x264-SPARKS.mkv",
                    true
                ),
                ("Heat (1995)/Heat (1995) [Remux-2160p].mkv", true),
                ("Silver Tide (2009)/Silver Tide (2009).ISO", true),
            ]
        );
        assert_eq!(
            adoption.adopted[0].title_id, wanted.title.id,
            "Dune reuses the want's title"
        );
        let unmatched: Vec<(&str, Unmatchable)> = unmatched
            .iter()
            .map(|u| (u.path.as_str(), u.reason))
            .collect();
        assert_eq!(
            unmatched,
            vec![
                ("Brazil (1985)", Unmatchable::DiscFolder),
                ("Empty (2020)", Unmatchable::NoVideo),
                ("Fight Club (1999)", Unmatchable::DiscFolder),
                ("Heat (1995)/Heat (1995) [DVD].avi", Unmatchable::ExtraVideo),
                ("Home Videos/birthday.mp4", Unmatchable::NoYear),
            ]
        );

        let title_id = wanted.title.id;
        let parts = store
            .call(move |connection| want::parts(connection, &title_id))
            .await
            .unwrap();
        assert_eq!(parts.len(), 1, "{parts:?}");
        assert_eq!(parts[0].state, PartState::Available);

        let summary = Event::MediaPathScanned {
            by: None,
            media_path_id: MediaPathId::new("films"),
            titles: 1,
            adopted: 1,
            known: 0,
            unmatched: 9,
            gone: 0,
            replaced: Vec::new(),
        };
        assert_eq!(events.try_recv().unwrap().event, summary);
        scan(&store, &bus, &media_path).await;
        while events.try_recv().is_ok() {}

        let (again, _) = scan(&store, &bus, &media_path).await;
        assert_eq!(again.adopted, Vec::new());
        assert_eq!(again.known, 5);
        assert!(
            events.try_recv().is_err(),
            "a scan that changed nothing logs nothing"
        );
        let logged = store
            .call(|connection| {
                event_log::recent(
                    connection,
                    &event_log::Recent {
                        limit: 10,
                        ..Default::default()
                    },
                )
            })
            .await
            .unwrap()
            .items;
        let scans = logged
            .iter()
            .filter(|e| e.event.name() == "media_path.scanned");
        assert_eq!(scans.count(), 2, "the log agrees");

        assert_eq!(listed(&store).await.len(), 5);
        fs::remove_dir_all(media_path.join("Empty (2020)")).unwrap();
        scan(&store, &bus, &media_path).await;
        assert_eq!(
            listed(&store).await,
            vec![
                "Brazil (1985)",
                "Fight Club (1999)",
                "Heat (1995)/Heat (1995) [DVD].avi",
                "Home Videos/birthday.mp4",
            ],
            "a rescan replaces the library's list"
        );
    }

    #[tokio::test]
    async fn library_unmatched_filters_and_pages() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path());
        store
            .call(|connection| {
                connection.execute_batch(
                    "INSERT INTO library_unmatched (media_path_id, path, body)
                     SELECT column1, column2,
                         json_object('media_path_id', column1, 'path', column2, 'reason', column3)
                     FROM (VALUES
                     ('films', 'Heat (1995)/sample.mkv', 'extra_video'),
                     ('films', 'Heat (1995)/trailer.mkv', 'extra_video'),
                     ('films', 'Heat (1995) Extended/x.mkv', 'extra_video'),
                     ('films', 'Junk', 'no_video'),
                     ('shows', 'Gone/s01e01.mkv', 'removed'))",
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let read = |input: LibraryUnmatchedInput| {
            let store = store.clone();
            async move {
                store
                    .call(move |connection| unmatched_page(connection, &input))
                    .await
                    .unwrap()
            }
        };
        let paths = |listed: &LibraryUnmatchedOutput| -> Vec<String> {
            let items = listed.page.items.iter();
            items.map(|u| u.path.as_str().to_owned()).collect()
        };

        let under = read(LibraryUnmatchedInput {
            media_path_id: Some(MediaPathId::new("films")),
            reasons: vec![Unmatchable::ExtraVideo],
            under: Some(LibraryPath::new("Heat (1995)")),
            ..Default::default()
        })
        .await;
        assert_eq!(
            paths(&under),
            ["Heat (1995)/sample.mkv", "Heat (1995)/trailer.mkv"],
            "a sibling sharing the folder's name is not inside it"
        );
        assert_eq!(
            under.media_paths,
            BTreeMap::from([(MediaPathId::new("films"), 3)]),
            "Media paths count within the reasons asked"
        );
        assert_eq!(under.reasons[&Unmatchable::ExtraVideo], 3);
        assert_eq!(under.waiting, 4, "a removed title's file waits on nobody");

        let slashed = read(LibraryUnmatchedInput {
            under: Some(LibraryPath::new("Heat (1995)/")),
            ..Default::default()
        })
        .await;
        assert_eq!(
            paths(&slashed),
            paths(&under),
            "a trailing slash is the same folder"
        );
        let file = read(LibraryUnmatchedInput {
            under: Some(LibraryPath::new("Junk")),
            ..Default::default()
        })
        .await;
        assert_eq!(paths(&file), ["Junk"], "a path is inside itself");

        let first = read(LibraryUnmatchedInput {
            limit: Limit::try_from(2).unwrap(),
            ..Default::default()
        })
        .await;
        assert_eq!(
            (first.page.total, first.page.next_offset),
            (4, Some(2)),
            "a removed title's file is listed only when asked"
        );
        assert_eq!(
            paths(&first),
            ["Heat (1995) Extended/x.mkv", "Heat (1995)/sample.mkv"]
        );
    }

    /// What a pick of a film's match is held against. A plain list opens no film.
    #[tokio::test]
    async fn an_unimported_films_running_time_is_read_only_when_asked() {
        use bowerbird_core::{CallContext, Caller};

        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        let shown = "Fargo/Season 01/Fargo.S01E01.720p.mkv";
        for path in [
            "Alien (1979)/Alien (1979).mkv",
            "Dune (2021)/Dune (2021).mkv",
            "Heat (1995)/Heat CD1.mkv",
            "Heat (1995)/Heat CD2.mkv",
            "Holiday.mkv",
            shown,
        ] {
            touch(&media_path, path, 2000);
        }
        let read = [
            "Alien (1979).mkv",
            "Heat CD1.mkv",
            "Heat CD2.mkv",
            "Holiday.mkv",
            "Fargo.S01E01.720p.mkv",
        ];
        let reader = Pictures {
            sizes: read.map(|name| (name, (1920, 1080))).into(),
            minutes: read.into_iter().zip([117, 55, 50, 12, 50]).collect(),
            ..Default::default()
        };
        let opened = Arc::clone(&reader.opened);
        let store = store_in(dir.path());
        let scan = scanner(&store, &[("media", media_path)], reader);
        scan.scan(LibraryScanInput::default()).await.unwrap();
        opened.lock().unwrap().clear();
        let facts_of: FactsOf = Arc::new(|_, _, _| Ok(None));
        let listed = async |running| {
            let context = CallContext {
                caller: Caller::User(bowerbird_core::id::UserId::generate()),
            };
            let input = LibraryUnmatchedInput {
                running,
                ..Default::default()
            };
            let output = scan
                .unmatched(&facts_of)
                .call(context, input)
                .await
                .unwrap();
            let items = output.page.items.into_iter();
            assert!(items.as_slice().iter().all(|item| item.stored.is_none()));
            items
                .map(|item| (item.path.to_string(), item.running_seconds.map(|s| s / 60)))
                .collect::<Vec<_>>()
        };
        assert!(listed(false).await.iter().all(|(_, read)| read.is_none()));
        assert_eq!(*opened.lock().unwrap(), Vec::<String>::new());
        let minutes: BTreeMap<_, _> = listed(true).await.into_iter().collect();
        let expected = [
            ("Alien (1979)/Alien (1979).mkv", Some(117)),
            ("Dune (2021)/Dune (2021).mkv", None),
            ("Fargo", None),
            ("Heat (1995)/Heat CD1.mkv", Some(105)),
            ("Holiday.mkv", Some(12)),
        ];
        assert_eq!(
            minutes,
            expected.map(|(path, m)| (path.to_owned(), m)).into()
        );
    }

    /// The Import tab's number is the total over every reason, and its list is those rows.
    #[tokio::test]
    async fn library_unmatched_counts_agree_with_what_each_filter_lists() {
        use bowerbird_core::{CallContext, Caller};

        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path());
        store
            .call(|connection| {
                connection.execute_batch(
                    "INSERT INTO library_unmatched (media_path_id, path, body)
                     SELECT column1, column2,
                         json_object('media_path_id', column1, 'path', column2, 'reason', column3)
                     FROM (VALUES
                     ('films', 'Quiet Orchard (1931)/sample.mkv', 'extra_video'),
                     ('films', 'home video.mkv', 'no_year'),
                     ('films', 'Lantern Bay (1958)/lantern.mkv', 'removed'),
                     ('shows', 'Garden Fete/s01e01.mkv', 'removed'),
                     ('shows', 'loose.mkv', 'no_show_folder'),
                     ('shows', 'Extras/clip.mkv', 'no_title'));
                     INSERT INTO library_ignored (media_path_id, path) VALUES ('shows', 'Extras');",
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let read = |media_path_id: Option<&str>, reasons: Vec<Unmatchable>| {
            let input = LibraryUnmatchedInput {
                media_path_id: media_path_id.map(MediaPathId::new),
                reasons,
                ..Default::default()
            };
            let operation = LibraryUnmatched::bare(&store);
            async move {
                let context = CallContext {
                    caller: Caller::User(bowerbird_core::id::UserId::generate()),
                };
                operation.call(context, input).await.unwrap()
            }
        };

        let every = read(None, vec![]).await;
        assert_eq!(every.page.total, 3, "removed rows wait on nobody");
        assert_eq!(every.waiting, every.page.total);
        assert_eq!(every.media_paths.values().sum::<u32>(), every.page.total);
        for (place, n) in &every.media_paths {
            let one = read(Some(place.as_str()), vec![]).await;
            assert_eq!(one.page.total, *n, "{place} counts what choosing it lists");
            assert_eq!(one.waiting, *n, "{place}'s Every reason");
        }
        for (reason, n) in &every.reasons {
            let one = read(None, vec![*reason]).await;
            assert_eq!(one.page.total, *n, "{reason} counts what choosing it lists");
            assert_eq!(
                one.media_paths.values().sum::<u32>(),
                *n,
                "{reason}'s Every place"
            );
        }
        assert_eq!(every.reasons[&Unmatchable::Removed], 2);
        let whole = read(None, every.reasons.keys().copied().collect()).await;
        assert_eq!(whole.page.total, 5, "all but the ignored one");
        assert_eq!(whole.page.items.len(), 5);
        assert_eq!(every.reasons.values().sum::<u32>(), 5);

        let films = read(Some("films"), vec![]).await;
        assert_eq!(
            films.reasons,
            BTreeMap::from([
                (Unmatchable::NoYear, 1),
                (Unmatchable::ExtraVideo, 1),
                (Unmatchable::Removed, 1),
            ]),
            "reasons count within the media path asked"
        );
        assert_eq!(
            films.ignored,
            BTreeMap::from([(MediaPathId::new("shows"), vec![LibraryPath::new("Extras")])]),
            "every media path's ignores"
        );
        let removed = read(Some("films"), vec![Unmatchable::Removed]).await;
        assert_eq!(removed.page.total, films.reasons[&Unmatchable::Removed]);
        assert_eq!(
            removed.media_paths,
            BTreeMap::from([
                (MediaPathId::new("films"), 1),
                (MediaPathId::new("shows"), 1)
            ]),
            "Media paths count within the reason asked"
        );
    }

    fn store_in(dir: &Path) -> Store {
        bowerbird_wants::testing::store(dir)
    }

    async fn open_warnings(store: &Store) -> Vec<bowerbird_core::Warning> {
        store
            .call(|connection| warning::list(connection))
            .await
            .unwrap()
    }

    async fn part_states(store: &Store, ids: &[PartId]) -> Vec<PartState> {
        let ids = ids.to_vec();
        store
            .call(move |connection| {
                ids.iter()
                    .map(|id| Ok(want::part(connection, id)?.state))
                    .collect::<Result<Vec<_>, StoreError>>()
            })
            .await
            .unwrap()
    }

    /// A file deleted by hand is a question for a person, never a download
    /// (BEHAVIORS.md 8.4): its Part is not `missing` again, and the file
    /// coming back closes the Warning.
    #[tokio::test]
    async fn a_deleted_file_raises_a_warning_and_is_not_wanted_again() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        let dune = "Dune (2021)/Dune (2021) [Bluray-1080p].mkv";
        let heat = "Heat (1995)/Heat (1995) [Bluray-1080p].mkv";
        let double = "Fargo/Season 01/Fargo.S01E01E02.720p.mkv";
        let single = "Fargo/Season 01/Fargo.S01E02.1080p.mkv";
        for path in [dune, heat] {
            touch(&media_path, path, 2000);
        }
        // The larger file takes S01E02, so that episode keeps a file.
        touch(&media_path, double, 900);
        touch(&media_path, single, 1000);
        let store = store_in(dir.path());
        let bus = EventBus::default();
        let (adoption, _) = scan(&store, &bus, &media_path).await;
        let part_of = |path: &str| {
            let adopted = adoption.adopted.iter().filter(|a| a.path.as_str() == path);
            adopted.map(|a| a.part_id.clone()).collect::<Vec<_>>()
        };
        let mut ids = vec![part_of(dune)[0].clone(), part_of(heat)[0].clone()];
        ids.extend(part_of(double));
        ids.extend(part_of(single));

        let mut events = bus.subscribe();
        for path in [dune, double] {
            fs::remove_file(media_path.join(path)).unwrap();
        }
        let (gone, _) = scan(&store, &bus, &media_path).await;
        assert!(gone.adopted.is_empty());
        use PartState::{Available, Skipped};
        assert_eq!(
            part_states(&store, &ids).await,
            [Skipped, Available, Skipped, Available],
            "Dune and S01E01 wait on a person, Heat and S01E02 are on disk"
        );
        let warnings = open_warnings(&store).await;
        let raised: Vec<(&str, WarningKind, usize)> = warnings
            .iter()
            .map(|w| {
                (
                    w.title.as_ref().unwrap().name.as_str(),
                    w.kind,
                    w.parts.len(),
                )
            })
            .collect();
        assert_eq!(
            raised,
            [
                ("Dune", WarningKind::FileGone, 1),
                ("Fargo", WarningKind::FileGone, 1)
            ]
        );
        assert!(
            warnings[0].message.contains(dune),
            "{}",
            warnings[0].message
        );
        let names: Vec<&str> = std::iter::from_fn(|| events.try_recv().ok())
            .map(|e| e.event.name())
            .collect();
        assert_eq!(
            names,
            ["warning.raised", "warning.raised", "media_path.scanned"]
        );

        let (again, _) = scan(&store, &bus, &media_path).await;
        assert!(again.adopted.is_empty(), "gone stays gone");
        assert_eq!(open_warnings(&store).await.len(), 2, "asked once per file");

        touch(&media_path, dune, 2000);
        let (back, _) = scan(&store, &bus, &media_path).await;
        let paths: Vec<&str> = back.adopted.iter().map(|a| a.path.as_str()).collect();
        assert_eq!(paths, [dune], "a file that is back is adopted again");
        assert_eq!(part_states(&store, &ids).await[0], Available);
        let left: Vec<String> = open_warnings(&store)
            .await
            .into_iter()
            .map(|w| w.title.unwrap().name)
            .collect();
        assert_eq!(left, ["Fargo"], "Dune's warning closed itself");
        let names: Vec<&str> = std::iter::from_fn(|| events.try_recv().ok())
            .map(|e| e.event.name())
            .collect();
        assert!(names.contains(&"warning.closed"), "{names:?}");
    }

    #[tokio::test]
    async fn a_gone_multi_episode_file_is_one_path() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        let double = "Fargo/Season 01/Fargo.S01E01E02.720p.mkv";
        touch(&media_path, double, 900);
        let store = store_in(dir.path());
        let bus = EventBus::default();
        scan(&store, &bus, &media_path).await;
        fs::remove_file(media_path.join(double)).unwrap();
        scan(&store, &bus, &media_path).await;
        let warnings = open_warnings(&store).await;
        let raised: Vec<(WarningKind, usize, &[String])> = warnings
            .iter()
            .map(|w| (w.kind, w.parts.len(), w.paths.as_slice()))
            .collect();
        assert_eq!(
            raised,
            [(WarningKind::FileGone, 2, [double.to_owned()].as_slice())]
        );
    }

    /// A scan lists a film or show no Title has, once each, and takes in by itself only a known
    /// file that is back and a new file of a Title it has.
    #[tokio::test]
    async fn a_scan_lists_what_no_title_has_and_takes_in_what_one_has() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        let dune = "Dune (2021)/Dune (2021) [Bluray-1080p].mkv";
        let heat = "Heat (1995)/Heat (1995) [Bluray-1080p].mkv";
        let fargo = ["S01E01", "S01E02", "S02E01"]
            .map(|at| format!("Fargo/{}/Fargo.{at}.720p.mkv", &at[..3]));
        touch(&media_path, dune, 2000);
        touch(&media_path, &fargo[0], 900);
        let store = store_in(dir.path());
        let bus = EventBus::default();
        scan(&store, &bus, &media_path).await;
        fs::remove_file(media_path.join(dune)).unwrap();
        scan_only(&store, &bus, &media_path).await;
        touch(&media_path, dune, 2000);
        touch(&media_path, heat, 2000);
        touch(&media_path, &fargo[1], 900);
        for episode in ["S01E01", "S01E02", "S03E01"] {
            let path = format!("Severance (2022)/Season 01/Severance.{episode}.720p.mkv");
            touch(&media_path, &path, 900);
        }

        let (scanned, unmatched) = scan_only(&store, &bus, &media_path).await;
        let adopted: Vec<&str> = scanned.adopted.iter().map(|a| a.path.as_str()).collect();
        assert_eq!(adopted, [dune, &fargo[1]]);
        let listed: Vec<(&str, Unmatchable)> = unmatched
            .iter()
            .map(|u| (u.path.as_str(), u.reason))
            .collect();
        let not_imported = Unmatchable::NotImported;
        assert_eq!(
            listed,
            [(heat, not_imported), ("Severance (2022)", not_imported)]
        );
        let mut served = (store.call(|c| unmatched_page(c, &LibraryUnmatchedInput::default())))
            .await
            .unwrap();
        let show = served.page.items.pop().unwrap().found.unwrap();
        assert_eq!((show.name.as_str(), show.year), ("Severance", Some(2022)));
        assert_eq!((show.files, show.bytes), (3, 2700));
        let seasons: Vec<_> = (show.seasons.iter())
            .map(|(season, on_disk)| (*season, on_disk.numbers.clone(), on_disk.bytes))
            .collect();
        let first_two = BTreeSet::from([1, 2]);
        assert_eq!(
            seasons,
            [(1, first_two, 1800), (3, BTreeSet::from([1]), 900)]
        );
    }

    /// Removing is final for a scan: the gone file is not revived, a new file for the Title is
    /// listed, not adopted, and a kept file is listed too (BEHAVIORS.md 8.27).
    #[tokio::test]
    async fn a_removed_title_stays_removed() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        let dune = "Dune (2021)/Dune (2021) [Bluray-1080p].mkv";
        let other = "Dune.2021.2160p.WEB-DL.mkv";
        let episode = "Fargo/Season 01/Fargo.S01E01.720p.mkv";
        touch(&media_path, dune, 2000);
        touch(&media_path, episode, 900);
        let store = store_in(dir.path());
        let bus = EventBus::default();
        let (adoption, _) = scan(&store, &bus, &media_path).await;
        let titles: Vec<TitleId> = adoption
            .adopted
            .iter()
            .map(|a| a.title_id.clone())
            .collect();
        // As `title_delete` leaves it when settings permit deleting: the row marked gone.
        store
            .call(move |connection| {
                for title_id in &titles {
                    want::remove_title(connection, title_id, "local")?;
                }
                media_file::mark_gone(
                    connection,
                    &MediaPathId::new("films"),
                    &[LibraryPath::new(dune)],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        touch(&media_path, other, 3000);
        touch(&media_path, "Fargo/Season 01/Fargo.S01E02.720p.mkv", 900);

        let (again, unmatched) = scan(&store, &bus, &media_path).await;
        assert_eq!(again.adopted, Vec::new(), "nothing revived or adopted");
        assert_eq!(again.known, 0, "Fargo's first episode is listed");
        let listed: Vec<(&str, Unmatchable)> = unmatched
            .iter()
            .map(|u| (u.path.as_str(), u.reason))
            .collect();
        assert_eq!(
            listed,
            [
                (dune, Unmatchable::Removed),
                (other, Unmatchable::Removed),
                (episode, Unmatchable::Removed),
                (
                    "Fargo/Season 01/Fargo.S01E02.720p.mkv",
                    Unmatchable::Removed
                ),
            ]
        );
        assert!(
            open_warnings(&store).await.is_empty(),
            "a removed title raises none"
        );
    }

    /// A store holding one episode of each of two shows.
    async fn two_shows(dir: &tempfile::TempDir, media_path: &Path) -> Store {
        for show in ["Made Up Show", "Other Show"] {
            new_episode(media_path, show, 9);
        }
        let store = bowerbird_wants::testing::store(dir);
        let media_paths = [("shows", media_path.to_owned())];
        scanner(&store, &media_paths, Tagged(BTreeMap::new()))
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        store
    }

    fn new_episode(media_path: &Path, show: &str, episode: u32) {
        let file = format!("{show}/Season 01/{show}.S01E{episode:02}.720p.mkv");
        touch(media_path, &file, 900);
    }

    /// Ten new episodes of [`two_shows`]: four chunks of at most [`CHUNK`] (3).
    fn ten_new_episodes(media_path: &Path) {
        (1..=8).for_each(|n| new_episode(media_path, "Made Up Show", n));
        (1..=2).for_each(|n| new_episode(media_path, "Other Show", n));
    }

    /// A scanner of `media_path` as Media path `shows`, awaiting `gate` after each chunk.
    fn gated(store: &Store, media_path: &Path, gate: BetweenChunks) -> LibraryScan {
        let mut scan = scanner(
            store,
            &[("shows", media_path.to_owned())],
            Tagged(BTreeMap::new()),
        );
        scan.between_chunks = Some(gate);
        scan
    }

    async fn live_files(store: &Store) -> i64 {
        store
            .call(|connection| {
                Ok(connection.query_row(
                    "SELECT count(*) FROM media_file WHERE json_extract(body, '$.gone_at') IS NULL",
                    [],
                    |row| row.get(0),
                )?)
            })
            .await
            .unwrap()
    }

    /// Each Title's name and kind, and each file's path, Part and Part state.
    async fn adopted(
        store: &Store,
    ) -> (
        Vec<(String, String)>,
        Vec<(String, Option<u32>, Option<u32>, String)>,
    ) {
        store
            .call(|connection| {
                let titles = connection
                    .prepare(
                        "SELECT json_extract(body, '$.name'), json_extract(body, '$.kind')
                         FROM title ORDER BY 1",
                    )?
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect::<Result<_, _>>()?;
                let files = connection
                    .prepare(
                        "SELECT media_file.path, json_extract(part.body, '$.season'),
                             json_extract(part.body, '$.number'), json_extract(part.body, '$.state')
                         FROM media_file JOIN part ON part.id = media_file.part_id ORDER BY 1",
                    )?
                    .query_map([], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                    })?
                    .collect::<Result<_, _>>()?;
                Ok((titles, files))
            })
            .await
            .unwrap()
    }

    /// The last `media_path.scanned`'s `adopted`, `known` and `titles`.
    async fn last_logged(store: &Store) -> Option<(u32, u32, u32)> {
        store
            .call(|connection| {
                Ok(connection
                    .query_row(
                        "SELECT json_extract(payload, '$.adopted'), json_extract(payload, '$.known'),
                             json_extract(payload, '$.titles')
                         FROM event WHERE name = 'media_path.scanned' ORDER BY seq DESC LIMIT 1",
                        [],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    )
                    .optional()?)
            })
            .await
            .unwrap()
    }

    /// A scan adopting thousands of files held the store for minutes, every read
    /// waiting. A read from another task, made after each chunk, sees the files adopted so far.
    #[tokio::test]
    async fn each_chunk_is_committed_before_the_next() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("shows");
        let store = two_shows(&dir, &media_path).await;
        ten_new_episodes(&media_path);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (reader, seen_by_gate) = (store.clone(), seen.clone());
        let gate: BetweenChunks = Arc::new(move || {
            let (reader, seen) = (reader.clone(), seen_by_gate.clone());
            Box::pin(async move {
                let read = tokio::spawn(async move { live_files(&reader).await });
                let files = read.await.unwrap();
                seen.lock().unwrap().push(files);
            })
        });
        gated(&store, &media_path, gate)
            .scan(LibraryScanInput::default())
            .await
            .unwrap();
        assert_eq!(*seen.lock().unwrap(), [5, 8, 10, 12]);
        assert_eq!(last_logged(&store).await, Some((10, 2, 2)));
    }

    /// The Title an import makes, holding a file elsewhere for episode 1 or the film.
    async fn imported(store: &Store, kind: Kind, name: &'static str) {
        let make = move |connection: &mut Connection| {
            let title =
                want::title_for(connection, kind, name, Some(2021), &ExternalIds::default())?;
            let (title_id, _) = title.unwrap();
            let part_id = if kind.is_show() {
                let first = FileNumbering::Numbered(PartNumber {
                    season: 1,
                    number: 1,
                });
                want::show_part(connection, &title_id, &first)?
            } else {
                want::film_part(connection, &title_id)?
            };
            let path = LibraryPath::new(format!("{name}/held.mkv"));
            let file = crate::media_file::NewMediaFile::new(
                part_id,
                MediaPathId::new("other"),
                path,
                2000,
            );
            media_file::record(connection, &file)?;
            Ok(())
        };
        store.call(make).await.unwrap();
    }

    /// An import makes the Titles of what a scan listed: once it ends a second copy is listed as
    /// one, a new episode joins its show, and what still has no Title stays. A folder that names
    /// an id is not the Title that only shares its name.
    #[tokio::test]
    async fn what_a_scan_listed_is_judged_again_once_an_import_made_its_title() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        for path in [
            "Dune (2021)/Dune (2021).mkv",
            "Fargo (2021)/Season 01/Fargo.S01E01.720p.mkv",
            "Fargo (2021)/Season 01/Fargo.S01E02.720p.mkv",
            "Heat (1995)/Heat (1995).mkv",
            "Pig (2021) [tmdbid-7]/Pig (2021).mkv",
        ] {
            touch(&media_path, path, 2000);
        }
        let joins = media_path.join("Fargo (2021)/Season 01/Fargo.S01E02.720p.mkv");
        let joins = fs::File::options().write(true).open(joins).unwrap();
        let at = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        joins.set_modified(at).unwrap();
        let store = store_in(dir.path());
        let scanner = scanner(&store, &[("media", media_path)], Tagged(BTreeMap::new()));
        scanner.scan(LibraryScanInput::default()).await.unwrap();
        imported(&store, Kind::Film, "Dune").await;
        imported(&store, Kind::Show, "Fargo").await;
        imported(&store, Kind::Film, "Pig").await;

        unmatched::judge_again(&store, &EventBus::default(), &scanner.library_config)
            .await
            .unwrap();
        let page = store
            .call(|c| unmatched_page(c, &LibraryUnmatchedInput::default()))
            .await
            .unwrap();
        let listed: BTreeSet<_> = (page.page.items.iter())
            .map(|row| (row.path.as_str(), row.reason.as_str()))
            .collect();
        assert_eq!(
            listed,
            BTreeSet::from([
                ("Dune (2021)/Dune (2021).mkv", "extra_video"),
                (
                    "Fargo (2021)/Season 01/Fargo.S01E01.720p.mkv",
                    "extra_video"
                ),
                ("Heat (1995)/Heat (1995).mkv", "not_imported"),
                ("Pig (2021) [tmdbid-7]/Pig (2021).mkv", "not_imported"),
            ])
        );
        let id = MediaPathId::new("media");
        let live = (store.call(move |c| {
            let paths = media_file::live_paths(c, &id)?;
            let rows = paths
                .iter()
                .map(|path| media_file::live_rows_at(c, &id, path));
            rows.collect::<Result<Vec<_>, _>>()
        }))
        .await
        .unwrap()
        .concat();
        let live: Vec<_> = (live.iter())
            .map(|file| (file.path.as_str(), file.arrived()))
            .collect();
        assert_eq!(
            live,
            [(
                "Fargo (2021)/Season 01/Fargo.S01E02.720p.mkv",
                "2001-09-09T01:46:40Z"
            )],
            "by its time on disk"
        );

        // A scan of the same files names what each lies beside too, to keep one of the two.
        scanner.scan(LibraryScanInput::default()).await.unwrap();
        let page = store
            .call(|c| unmatched_page(c, &LibraryUnmatchedInput::default()))
            .await
            .unwrap();
        let beside: Vec<_> = (page.page.items.iter())
            .filter(|row| row.reason == Unmatchable::ExtraVideo)
            .map(|row| row.held_parts.len())
            .collect();
        assert_eq!(beside, [1, 1]);
    }

    /// An import that makes a show's Title after the scan looked for it, and before the scan
    /// writes its list: the list has the second copy, and the show is not on it as new.
    #[tokio::test]
    async fn a_scan_lists_no_show_as_new_that_an_import_made_while_it_ran() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("shows");
        let first = "Fargo (2021)/Season 01/Fargo.S01E01.720p.mkv";
        touch(&media_path, first, 900);
        touch(
            &media_path,
            "Fargo (2021)/Season 01/Fargo.S01E02.720p.mkv",
            900,
        );
        let store = store_in(dir.path());
        let importing = store.clone();
        let gate: BetweenChunks = Arc::new(move || {
            let store = importing.clone();
            Box::pin(async move {
                imported(&store, Kind::Show, "Fargo").await;
            })
        });
        let scanned = gated(&store, &media_path, gate)
            .scan(LibraryScanInput::default())
            .await
            .unwrap();
        let shows = &scanned.media_paths[&MediaPathId::new("shows")];
        assert_eq!(shows.adopted, 1, "{shows:#?}");
        let listed: Vec<_> = (shows.unmatched_list.iter())
            .map(|u| (u.path.as_str(), u.reason))
            .collect();
        assert_eq!(listed, [(first, Unmatchable::ExtraVideo)]);
    }

    /// A scan stopped between chunks keeps what it adopted, and the next scan adopts the
    /// rest: the same Titles, files and Part states as one scan that ran through.
    #[tokio::test]
    async fn a_scan_stopped_between_chunks_leaves_the_rest_to_the_next() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("shows");
        let (through_dir, stopped_dir) =
            (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let through = two_shows(&through_dir, &media_path).await;
        let stopped = two_shows(&stopped_dir, &media_path).await;
        ten_new_episodes(&media_path);
        let media_paths = [("shows", media_path.clone())];
        scanner(&through, &media_paths, Tagged(BTreeMap::new()))
            .scan(LibraryScanInput::default())
            .await
            .unwrap();

        let before = last_logged(&stopped).await;
        let (stop, mut at_stop) = tokio::sync::mpsc::unbounded_channel();
        let chunks = Arc::new(Mutex::new(0));
        let gate: BetweenChunks = Arc::new(move || {
            let mut chunks = chunks.lock().unwrap();
            *chunks += 1;
            if *chunks < 2 {
                return Box::pin(async {});
            }
            stop.send(()).unwrap();
            Box::pin(std::future::pending())
        });
        let scan = gated(&stopped, &media_path, gate);
        tokio::select! {
            _ = scan.scan(LibraryScanInput::default()) => panic!("the scan ran through"),
            _ = at_stop.recv() => {}
        }
        assert_eq!(live_files(&stopped).await, 8);
        assert_eq!(last_logged(&stopped).await, before);

        scanner(&stopped, &media_paths, Tagged(BTreeMap::new()))
            .scan(LibraryScanInput::default())
            .await
            .unwrap();
        assert_eq!(adopted(&stopped).await, adopted(&through).await);
        assert_eq!(last_logged(&through).await, Some((10, 2, 2)));
        assert_eq!(last_logged(&stopped).await, Some((4, 8, 2)));
    }

    /// Says what a test's files carry inside them, by file name.
    struct Tagged(BTreeMap<&'static str, Container>);

    impl ContainerReader for Tagged {
        fn read<'a>(
            &'a self,
            path: &'a Path,
        ) -> std::pin::Pin<
            Box<dyn Future<Output = Result<Option<Container>, ReadFailure>> + Send + 'a>,
        > {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            let found = self.0.get(name).cloned();
            Box::pin(async move { Ok(found) })
        }
    }

    fn scanner(
        store: &Store,
        media_paths: &[(&str, PathBuf)],
        reader: impl ContainerReader + 'static,
    ) -> LibraryScan {
        let media_paths = media_paths
            .iter()
            .map(|(id, path)| (*id, path.clone(), Vec::new()))
            .collect::<Vec<_>>();
        scanner_placing(store, &media_paths, reader)
    }

    /// As [`scanner`], each Media path with the Kinds it takes.
    fn scanner_placing(
        store: &Store,
        media_paths: &[(&str, PathBuf, Vec<Kind>)],
        reader: impl ContainerReader + 'static,
    ) -> LibraryScan {
        let library = Library {
            media_paths: media_paths
                .iter()
                .map(|(id, path, kinds)| MediaPath {
                    id: MediaPathId::new(*id),
                    path: path.clone(),
                    download_folder: None,
                    films: kinds.contains(&Kind::Film),
                    shows: kinds.contains(&Kind::Show),
                    tags: Vec::new(),
                })
                .collect(),
        };
        scanner_of(store, library, reader)
    }

    fn scanner_of(
        store: &Store,
        library: Library,
        reader: impl ContainerReader + 'static,
    ) -> LibraryScan {
        let items = BTreeMap::from([(bowerbird_core::id::LibraryId::new(Library::ID), library)]);
        let (_, receiver) = tokio::sync::watch::channel(Arc::new(items));
        let library_config = LibraryConfig::new(receiver);
        LibraryScan::new(
            store.clone(),
            EventBus::default(),
            library_config,
            Arc::new(reader),
        )
    }

    /// A video no name places is a film without a year only where films may go.
    #[tokio::test]
    async fn a_loose_video_in_a_shows_media_path_is_outside_a_show_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut media_paths = Vec::new();
        for (id, kind) in [("shows", Kind::Show), ("films", Kind::Film)] {
            let path = dir.path().join(id);
            touch(&path, "misc/clip.mkv", 2000);
            touch(&path, "clip.mkv", 2000);
            media_paths.push((id, path, vec![kind]));
        }
        let store = store_in(dir.path());
        let scanned = scanner_placing(&store, &media_paths, Tagged(BTreeMap::new()))
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        let reasons = |id: &str| {
            let mut found: Vec<(String, Unmatchable)> = scanned.media_paths[&MediaPathId::new(id)]
                .unmatched_list
                .iter()
                .map(|u| (u.path.as_str().to_owned(), u.reason))
                .collect();
            found.sort();
            found
        };
        let each = |reason| {
            vec![
                ("clip.mkv".to_owned(), reason),
                ("misc/clip.mkv".to_owned(), reason),
            ]
        };
        assert_eq!(reasons("shows"), each(Unmatchable::NoShowFolder));
        assert_eq!(reasons("films"), each(Unmatchable::NoYear));
    }

    /// A film's name, tags or `.nfo` never put a film in a Media path that takes only shows.
    #[tokio::test]
    async fn a_named_or_tagged_film_in_a_shows_media_path_is_outside_a_show_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut media_paths = Vec::new();
        for (id, kind) in [("shows", Kind::Show), ("films", Kind::Film)] {
            let path = dir.path().join(id);
            touch(&path, "Made Up Film (2011)/Made Up Film (2011).mkv", 2000);
            touch(&path, "Loose Film 2012.mkv", 2000);
            touch(&path, "Tagged/tagged.mkv", 2000);
            touch(&path, "Beside/beside.mkv", 2000);
            fs::write(
                path.join("Beside/beside.nfo"),
                "<movie><title>Beside Film</title><year>2014</year></movie>",
            )
            .unwrap();
            let show = format!("Made Up {id}/Season 01/Made Up {id} S01E01.mkv");
            touch(&path, &show, 2000);
            media_paths.push((id, path, vec![kind]));
        }
        let reader = Tagged(BTreeMap::from([(
            "tagged.mkv",
            Container {
                title: Some("Tagged Film".into()),
                year: Some(2013),
                ..Default::default()
            },
        )]));
        let store = store_in(dir.path());
        let scanned = scanner_placing(&store, &media_paths, reader)
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        let media = |id: &str| &scanned.media_paths[&MediaPathId::new(id)];
        let mut unmatched: Vec<(&str, Unmatchable)> = media("shows")
            .unmatched_list
            .iter()
            .map(|u| (u.path.as_str(), u.reason))
            .collect();
        unmatched.sort();
        assert_eq!(
            unmatched,
            [
                ("Beside/beside.mkv", Unmatchable::NoShowFolder),
                ("Loose Film 2012.mkv", Unmatchable::NoShowFolder),
                (
                    "Made Up Film (2011)/Made Up Film (2011).mkv",
                    Unmatchable::NoShowFolder
                ),
                ("Tagged/tagged.mkv", Unmatchable::NoShowFolder),
            ]
        );
        let adopted = |id: &str| -> Vec<&str> {
            let mut paths: Vec<&str> = media(id)
                .adopted_list
                .iter()
                .map(|a| a.path.as_str())
                .collect();
            paths.sort();
            paths
        };
        assert_eq!(
            adopted("shows"),
            ["Made Up shows/Season 01/Made Up shows S01E01.mkv"]
        );
        let films = adopted("films");
        for (path, _) in unmatched {
            assert!(films.contains(&path), "{path} is adopted where films go");
        }
    }

    /// The default for films takes films, so a film there is adopted though its rules
    /// take only shows.
    #[tokio::test]
    async fn a_film_in_the_films_default_whose_rules_take_only_shows_is_adopted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("media");
        touch(&path, "Made Up Film (2011)/Made Up Film (2011).mkv", 2000);
        touch(
            &path,
            "Made Up Show/Season 01/Made Up Show S01E01.mkv",
            2000,
        );
        let id = MediaPathId::new("media");
        let library = Library {
            media_paths: vec![MediaPath {
                id: id.clone(),
                path,
                download_folder: None,
                films: true,
                shows: true,
                tags: Vec::new(),
            }],
        };
        let store = store_in(dir.path());
        let scanned = scanner_of(&store, library, Tagged(BTreeMap::new()))
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        let media = &scanned.media_paths[&id];
        let mut adopted: Vec<&str> = media.adopted_list.iter().map(|a| a.path.as_str()).collect();
        adopted.sort();
        assert_eq!(
            adopted,
            [
                "Made Up Film (2011)/Made Up Film (2011).mkv",
                "Made Up Show/Season 01/Made Up Show S01E01.mkv",
            ]
        );
        assert!(
            media.unmatched_list.is_empty(),
            "{:?}",
            media.unmatched_list
        );
    }

    /// What the name cannot place is looked at inside: the container's title, year and ids,
    /// then an `.nfo` beside it.
    #[tokio::test]
    async fn a_film_its_name_cannot_place_is_placed_by_what_it_carries() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        touch(&media_path, "Filme/stirb.langsam.mkv", 2000);
        touch(&media_path, "Heimvideos/geburtstag.mkv", 2000);
        touch(&media_path, "Arrival/arrival.mkv", 2000);
        fs::write(
            media_path.join("Arrival/arrival.nfo"),
            "<movie><title>Arrival</title><year>2016</year><tmdbid>329865</tmdbid></movie>",
        )
        .unwrap();
        touch(
            &media_path,
            "Dune (2021)/Dune (2021) [Bluray-1080p].mkv",
            2000,
        );
        let reader = Tagged(BTreeMap::from([
            (
                "stirb.langsam.mkv",
                Container {
                    title: Some("Die Hard".into()),
                    year: Some(1988),
                    ids: ExternalIds {
                        imdb_id: Some("tt0095016".into()),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            ),
            (
                "Dune (2021) [Bluray-1080p].mkv",
                Container {
                    ids: ExternalIds {
                        tmdb_id: Some(438631),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            ),
        ]));
        let store = store_in(dir.path());
        let scanned = scanner(&store, &[("media", media_path)], reader)
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        let media = &scanned.media_paths[&MediaPathId::new("media")];
        let unmatched: Vec<(&str, Unmatchable)> = media
            .unmatched_list
            .iter()
            .map(|u| (u.path.as_str(), u.reason))
            .collect();
        assert_eq!(
            unmatched,
            [("Heimvideos/geburtstag.mkv", Unmatchable::NoYear)],
            "nothing inside or beside it"
        );
        let titles: Vec<TitleId> = media
            .adopted_list
            .iter()
            .map(|a| a.title_id.clone())
            .collect();
        let adopted = store
            .call(move |connection| {
                titles
                    .iter()
                    .map(|id| want::title(connection, id))
                    .collect::<Result<Vec<_>, _>>()
            })
            .await
            .unwrap();
        let named: Vec<Named> = adopted
            .iter()
            .map(|t| {
                (
                    t.name.as_str(),
                    t.year,
                    t.ids.imdb_id.as_deref(),
                    t.ids.tmdb_id,
                )
            })
            .collect();
        assert_eq!(
            named,
            [
                ("Arrival", Some(2016), None, Some(329865)),
                ("Dune", Some(2021), None, Some(438631)),
                ("Die Hard", Some(1988), Some("tt0095016"), None),
            ]
        );
    }

    /// Pictures by file name, why others were not read (`cannot_open` when unlisted), and the
    /// name of every file opened.
    #[derive(Clone, Default)]
    pub(crate) struct Pictures {
        sizes: BTreeMap<&'static str, (u32, u32)>,
        failures: BTreeMap<&'static str, Unchecked>,
        minutes: BTreeMap<&'static str, u64>,
        opened: Arc<Mutex<Vec<String>>>,
    }

    impl ContainerReader for Pictures {
        fn read<'a>(
            &'a self,
            path: &'a Path,
        ) -> std::pin::Pin<
            Box<dyn Future<Output = Result<Option<Container>, ReadFailure>> + Send + 'a>,
        > {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            self.opened.lock().unwrap().push(name.to_owned());
            let found = self.sizes.get(name).map(|&(width, height)| Container {
                picture: Some(Picture { width, height }),
                duration: (self.minutes.get(name)).map(|m| Duration::from_secs(m * 60)),
                ..Default::default()
            });
            let why = self
                .failures
                .get(name)
                .copied()
                .unwrap_or(Unchecked::CannotOpen);
            Box::pin(async move {
                found.map(Some).ok_or(ReadFailure {
                    why,
                    message: "not read".to_owned(),
                    declared_bytes: (why == Unchecked::CutShort).then_some(6000),
                    color: None,
                })
            })
        }
    }

    async fn resolutions(store: &Store) -> Vec<(String, Option<String>)> {
        store
            .call(|connection| {
                let mut statement = connection.prepare(
                    "SELECT path, json_extract(body, '$.quality.resolution') FROM media_file
                     ORDER BY path",
                )?;
                let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
    }

    /// A file takes its picture's resolution, whatever its name says; one that cannot be read
    /// and whose name says none stays unknown. A known file is opened again only while its
    /// resolution is unknown.
    #[tokio::test]
    async fn a_files_resolution_is_its_pictures() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        touch(
            &media_path,
            "National Treasure (2004)/National Treasure (2004).mkv",
            2000,
        );
        touch(
            &media_path,
            "Dune (2021)/Dune (2021) [Bluray-720p].mkv",
            2000,
        );
        touch(&media_path, "Anima (2019)/Anima (2019).mkv", 2000);
        touch(
            &media_path,
            "Severance/Season 1/Severance - S01E01.mkv",
            2000,
        );
        let mut pictures = Pictures::default();
        pictures.sizes.extend([
            ("National Treasure (2004).mkv", (3840, 1608)),
            ("Dune (2021) [Bluray-720p].mkv", (1920, 800)),
            ("Severance - S01E01.mkv", (1920, 1080)),
        ]);
        let store = store_in(dir.path());
        scanner(&store, &[("media", media_path.clone())], pictures.clone())
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        let p2160 = Some("2160p".to_owned());
        let p1080 = Some("1080p".to_owned());
        let expected = |anima: Option<String>| {
            vec![
                ("Anima (2019)/Anima (2019).mkv".to_owned(), anima),
                (
                    "Dune (2021)/Dune (2021) [Bluray-720p].mkv".to_owned(),
                    p1080.clone(),
                ),
                (
                    "National Treasure (2004)/National Treasure (2004).mkv".to_owned(),
                    p2160.clone(),
                ),
                (
                    "Severance/Season 1/Severance - S01E01.mkv".to_owned(),
                    p1080.clone(),
                ),
            ]
        };
        assert_eq!(resolutions(&store).await, expected(None));

        let mut rescan = Pictures::default();
        rescan.sizes.insert("Anima (2019).mkv", (1920, 1080));
        scanner(&store, &[("media", media_path)], rescan.clone())
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        assert_eq!(resolutions(&store).await, expected(p1080.clone()));
        assert_eq!(*rescan.opened.lock().unwrap(), ["Anima (2019).mkv"]);
        let widths: Vec<Option<u32>> = store
            .call(|connection| {
                let mut statement = connection.prepare(
                    "SELECT json_extract(body, '$.width') FROM media_file ORDER BY path",
                )?;
                let rows = statement.query_map([], |row| row.get(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap();
        assert_eq!(
            widths,
            [Some(1920), Some(1920), Some(3840), Some(1920)],
            "every file read records its picture; Anima's on the scan that read it"
        );
    }

    /// Each file recorded: its name, resolution and why it has none.
    async fn why_no_resolution(store: &Store) -> Vec<(String, Option<String>, Option<String>)> {
        store
            .call(|connection| {
                let mut statement = connection.prepare(
                    "SELECT path, json_extract(body, '$.quality.resolution'),
                         json_extract(body, '$.no_resolution')
                     FROM media_file ORDER BY path",
                )?;
                let rows =
                    statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
    }

    /// However a file is recorded, it has its picture's resolution, or why it has none. The
    /// last one an import records while a scan reads it.
    #[tokio::test]
    async fn every_way_a_file_is_recorded_reads_its_resolution() {
        use crate::unmatched::{LibraryAdopt, LibraryAdoptInput, adopt_known};
        use bowerbird_core::{CallContext, Caller};

        /// Records `path` as an import does.
        async fn import(store: &Store, reader: &Pictures, media_path: &Path, name: &'static str) {
            let path = LibraryPath::new(format!("{name} (2021)/{name} (2021) 720p.mkv"));
            let read = recognize::FileRead::of(reader, media_path, &path).await;
            store
                .call(move |connection| {
                    let ids = ExternalIds::default();
                    let title =
                        want::title_for(connection, Kind::Film, name, Some(2021), &ids)?.unwrap();
                    let part_id = want::film_part(connection, &title.0)?;
                    let media = MediaPathId::new("media");
                    let read = Some(&read);
                    adopt_known(
                        connection,
                        &media,
                        &path,
                        2000,
                        Kind::Film,
                        &[part_id],
                        read,
                    )?;
                    Ok(())
                })
                .await
                .unwrap();
        }

        struct ImportOnRead {
            store: Store,
            media_path: PathBuf,
            pictures: Pictures,
        }
        impl ContainerReader for ImportOnRead {
            fn read<'a>(
                &'a self,
                path: &'a Path,
            ) -> std::pin::Pin<
                Box<dyn Future<Output = Result<Option<Container>, ReadFailure>> + Send + 'a>,
            > {
                Box::pin(async move {
                    if path.ends_with("Raced (2021) 720p.mkv") {
                        import(&self.store, &self.pictures, &self.media_path, "Raced").await;
                    }
                    self.pictures.read(path).await
                })
            }
        }

        const NAMES: [&str; 5] = ["Broken", "Hand", "Imported", "Raced", "Scanned"];
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        let mut pictures = Pictures::default();
        pictures.sizes.extend([
            ("Hand (2021) 720p.mkv", (3840, 1608)),
            ("Imported (2021) 720p.mkv", (3840, 1608)),
            ("Raced (2021) 720p.mkv", (3840, 1608)),
            ("Scanned (2021) 720p.mkv", (3840, 1608)),
        ]);
        (pictures.failures).insert("Broken (2021).mkv", Unchecked::Unreadable);
        for name in NAMES {
            let resolution = if name == "Broken" { "" } else { " 720p" };
            let path = format!("{name} (2021)/{name} (2021){resolution}.mkv");
            touch(&media_path, &path, 2000);
        }
        let store = store_in(dir.path());
        let reader = ImportOnRead {
            store: store.clone(),
            media_path: media_path.clone(),
            pictures: pictures.clone(),
        };
        let scanner = scanner(&store, &[("media", media_path.clone())], reader);
        import(&store, &pictures, &media_path, "Imported").await;
        let adopt = LibraryAdopt {
            store: store.clone(),
            bus: EventBus::default(),
            library_config: scanner.library_config.clone(),
            profiles: shipped(),
            reader: scanner.reader(),
        };
        let input = LibraryAdoptInput {
            media_path_id: MediaPathId::new("media"),
            profile_id: ProfileId::new("1080p-compressed"),
            path: LibraryPath::new("Hand (2021)/Hand (2021) 720p.mkv"),
            kind: Kind::Film,
            name: "Hand".into(),
            year: Some(2021),
            ids: ExternalIds::default(),
            episode: None,
            seasons: None,
            new_episodes: None,
        };
        let caller = Caller::User(bowerbird_core::id::UserId::generate());
        adopt.call(CallContext { caller }, input).await.unwrap();
        let read = |name: &str| {
            let path = format!("{name} (2021)/{name} (2021) 720p.mkv");
            (path, Some("2160p".to_owned()), None)
        };
        assert_eq!(
            why_no_resolution(&store).await,
            [read("Hand"), read("Imported")],
            "before any scan"
        );
        scanner
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        let broken = "Broken (2021)/Broken (2021).mkv".to_owned();
        let mut expected = vec![(broken, None, Some("unreadable".to_owned()))];
        expected.extend(["Hand", "Imported", "Raced", "Scanned"].map(read));
        assert_eq!(why_no_resolution(&store).await, expected);
    }

    /// A file that could not be opened or parsed is tried again, and says nothing once
    /// read; it says `unreadable` at its second failure in a row. An empty or
    /// cut-short file is adopted, says which (a cut-short one with its whole size) and is not
    /// opened again.
    #[tokio::test]
    async fn a_file_not_read_says_why_and_one_that_would_not_open_or_parse_is_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        for film in [
            "Anima (2019)",
            "Dune (2021)",
            "Paper Lantern (2011)",
            "Quiet Harbour (2003)",
        ] {
            touch(&media_path, &format!("{film}/{film}.mkv"), 2000);
        }
        let mut pictures = Pictures::default();
        pictures.failures.extend([
            ("Dune (2021).mkv", Unchecked::Unreadable),
            ("Paper Lantern (2011).mkv", Unchecked::CutShort),
            ("Quiet Harbour (2003).mkv", Unchecked::Empty),
        ]);
        let store = store_in(dir.path());
        let unchecked = || {
            store.call(|connection| {
                let mut statement = connection.prepare(
                    "SELECT json_extract(body, '$.unchecked'),
                         json_extract(body, '$.declared_bytes')
                     FROM media_file ORDER BY path",
                )?;
                let rows = statement.query_map([], |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, Option<i64>>(1)?,
                    ))
                })?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
        };
        let scan = |pictures: &Pictures| {
            scanner(&store, &[("media", media_path.clone())], pictures.clone())
        };
        scan(&pictures)
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        let said = |why: &str| Some(why.to_owned());
        let rest = [(said("cut_short"), Some(6000)), (said("empty"), None)];
        let mut expected = vec![(None, None), (None, None)];
        expected.extend(rest.clone());
        assert_eq!(unchecked().await.unwrap(), expected);

        pictures.sizes.insert("Anima (2019).mkv", (1920, 1080));
        pictures.opened.lock().unwrap().clear();
        scan(&pictures)
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        assert_eq!(
            *pictures.opened.lock().unwrap(),
            ["Anima (2019).mkv", "Dune (2021).mkv"]
        );
        let mut expected = vec![(None, None), (said("unreadable"), None)];
        expected.extend(rest);
        assert_eq!(unchecked().await.unwrap(), expected);
    }

    /// A cut-short and an empty file each raise one `file_incomplete`, at every scan
    /// still one, and with no Want nothing else; a gone one's closes, at a scan of its own Media path.
    #[tokio::test]
    async fn an_incomplete_file_raises_one_warning_until_it_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        let other = dir.path().join("other");
        for (folder, film) in [
            (&media_path, "Anima (2019)"),
            (&media_path, "Paper Lantern (2011)"),
            (&other, "Quiet Harbour (2003)"),
        ] {
            touch(folder, &format!("{film}/{film}.mkv"), 2000);
        }
        let mut pictures = Pictures::default();
        pictures.sizes.insert("Anima (2019).mkv", (1920, 1080));
        pictures.failures.extend([
            ("Paper Lantern (2011).mkv", Unchecked::CutShort),
            ("Quiet Harbour (2003).mkv", Unchecked::Empty),
        ]);
        let store = store_in(dir.path());
        let scanning = scanner(
            &store,
            &[("media", media_path.clone()), ("other", other)],
            pictures,
        );
        let scan = || scanning.scan_taking(LibraryScanInput::default());
        let incomplete = || async {
            let mut said: Vec<(String, Option<String>, Vec<String>)> = open_warnings(&store)
                .await
                .into_iter()
                .filter(|w| w.kind == WarningKind::FileIncomplete)
                .map(|w| (w.title.unwrap().name, w.reason, w.paths))
                .collect();
            said.sort();
            said
        };
        let both = [
            (
                "Paper Lantern".to_owned(),
                Some("6KB expected, 2KB found".to_owned()),
                vec!["Paper Lantern (2011)/Paper Lantern (2011).mkv".to_owned()],
            ),
            (
                "Quiet Harbour".to_owned(),
                Some("0 bytes".to_owned()),
                vec!["Quiet Harbour (2003)/Quiet Harbour (2003).mkv".to_owned()],
            ),
        ];
        scan().await.unwrap();
        assert_eq!(incomplete().await, both);
        scan().await.unwrap();
        assert_eq!(incomplete().await, both, "raised once");
        let states = store
            .call(|connection| {
                let mut statement = connection
                    .prepare("SELECT DISTINCT json_extract(body, '$.state') FROM part")?;
                let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap();
        assert_eq!(states, ["available"], "no want: the warning is all");

        fs::remove_file(media_path.join("Paper Lantern (2011)/Paper Lantern (2011).mkv")).unwrap();
        let confirmed = LibraryScanInput {
            media_path_id: Some(MediaPathId::new("media")),
            confirm_gone: true,
            ..LibraryScanInput::default()
        };
        scanning.scan_taking(confirmed).await.unwrap();
        assert_eq!(
            incomplete().await,
            both[1..],
            "a gone file's closes, and another media path's stays"
        );
    }

    /// A file stored as `unreadable`, or as a `container` Bowerbird now reads,
    /// is read again.
    #[tokio::test]
    async fn a_stored_unreadable_or_newly_read_container_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        let remux = "Night Ferry (2012).m2ts";
        let cut = "Dune (2021).mkv";
        touch(&media_path, &format!("Night Ferry (2012)/{remux}"), 2000);
        touch(&media_path, &format!("Dune (2021)/{cut}"), 2000);
        let mut pictures = Pictures::default();
        pictures
            .failures
            .extend([(remux, Unchecked::Unreadable), (cut, Unchecked::Unreadable)]);
        let store = store_in(dir.path());
        let scan = |pictures: &Pictures| {
            scanner(&store, &[("media", media_path.clone())], pictures.clone())
        };
        scan(&pictures)
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        store
            .call(|connection| {
                connection.execute(
                    "UPDATE media_file SET body = json_set(body, '$.unchecked', 'container')
                     WHERE path LIKE '%.m2ts'",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();

        pictures.failures = BTreeMap::from([(cut, Unchecked::Empty)]);
        pictures.sizes.insert(remux, (1920, 1080));
        scan(&pictures)
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        let unchecked = store
            .call(|connection| {
                let mut statement = connection.prepare(
                    "SELECT json_extract(body, '$.unchecked') FROM media_file ORDER BY path",
                )?;
                let rows = statement.query_map([], |row| row.get::<_, Option<String>>(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap();
        assert_eq!(unchecked, [Some("empty".to_owned()), None]);
        assert_eq!(
            resolutions(&store).await,
            [
                ("Dune (2021)/Dune (2021).mkv".to_owned(), None),
                (
                    "Night Ferry (2012)/Night Ferry (2012).m2ts".to_owned(),
                    Some("1080p".to_owned())
                )
            ]
        );
    }

    /// What every read by [`Counted`] comes back with.
    #[derive(Clone, Copy, Default)]
    enum Finds {
        #[default]
        Picture,
        Nothing,
        Unparsed,
        Sdr,
        Unopened,
    }

    /// Reads every file as `finds` says, counting the opens.
    #[derive(Clone, Default)]
    struct Counted {
        opens: Arc<Mutex<usize>>,
        finds: Arc<Mutex<Finds>>,
    }

    impl ContainerReader for Counted {
        fn read<'a>(
            &'a self,
            _: &'a Path,
        ) -> std::pin::Pin<
            Box<dyn Future<Output = Result<Option<Container>, ReadFailure>> + Send + 'a>,
        > {
            *self.opens.lock().unwrap() += 1;
            let finds = *self.finds.lock().unwrap();
            Box::pin(async move {
                match finds {
                    Finds::Picture => Ok(Some(Container {
                        picture: Some(Picture {
                            width: 1920,
                            height: 1080,
                        }),
                        ..Default::default()
                    })),
                    Finds::Nothing => Ok(None),
                    Finds::Unparsed => Err(ReadFailure::unreadable("made up")),
                    Finds::Sdr => Ok(Some(Container {
                        color: Some(bowerbird_core::plugin::Color {
                            dolby_vision: false,
                            hdr: None,
                            silent: false,
                        }),
                        ..Default::default()
                    })),
                    Finds::Unopened => Err(ReadFailure::cannot_open("made up")),
                }
            })
        }
    }

    /// Forgets that a scan read the headers of every recorded file.
    async fn forget_headers_read(store: &Store) {
        store
            .call(|connection| {
                connection.execute(
                    "UPDATE media_file SET body = json_remove(body, '$.headers_read')",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// Every file of `media_path` recorded and its headers read.
    async fn record(store: &Store, media_path: &Path) {
        let media_paths = [("media", media_path.to_path_buf())];
        scanner(store, &media_paths, Counted::default())
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
    }

    /// Opens of one scan of `media_path` by `reader`.
    async fn opens(store: &Store, media_path: &Path, reader: &Counted) -> usize {
        let scanner = scanner(
            store,
            &[("media", media_path.to_path_buf())],
            reader.clone(),
        );
        scanner.scan(LibraryScanInput::default()).await.unwrap();
        std::mem::take(&mut *reader.opens.lock().unwrap())
    }

    /// Files held before scans read HDR are opened once each. A file a Job
    /// placed is too.
    #[tokio::test]
    async fn held_files_are_read_for_their_hdr_once_each() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        let held = 3;
        for episode in 1..=held {
            touch(
                &media_path,
                &format!("Made Up Show/Season 01/Made Up Show S01E{episode:02}.mkv"),
                900,
            );
        }
        let store = store_in(dir.path());
        record(&store, &media_path).await;
        let reader = Counted::default();
        assert_eq!(
            opens(&store, &media_path, &reader).await,
            0,
            "a file read since is not opened again"
        );
        forget_headers_read(&store).await;
        // The first file as a Job placed it.
        store
            .call(|connection| {
                connection.execute(
                    "UPDATE media_file SET body = json_set(body, '$.release_name', 'R')
                     WHERE path = (SELECT MIN(path) FROM media_file)",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        assert_eq!(opens(&store, &media_path, &reader).await, held);
        assert_eq!(opens(&store, &media_path, &reader).await, 0);
    }

    /// `count` episodes recorded by a first scan, then left needing their headers read,
    /// as files held before scans recorded their reads are.
    async fn held_needing_headers(dir: &Path, count: usize) -> (Store, PathBuf) {
        let media_path = dir.join("media");
        let episodes = (1..=25).flat_map(|s| (1..=24).map(move |e| (s, e)));
        for (season, episode) in episodes.take(count) {
            touch(
                &media_path,
                &format!(
                    "Made Up Show/Season {season:02}/Made Up Show S{season:02}E{episode:02}.mkv"
                ),
                900,
            );
        }
        let store = store_in(dir);
        record(&store, &media_path).await;
        forget_headers_read(&store).await;
        (store, media_path)
    }

    const HELD: usize = 48;

    /// 600 files: above the per-scan cap of 500 there once was.
    #[tokio::test]
    async fn a_scan_reads_every_held_file_that_needs_its_headers() {
        let dir = tempfile::tempdir().unwrap();
        let (store, media_path) = held_needing_headers(dir.path(), 600).await;
        let reader = Counted::default();
        assert_eq!(opens(&store, &media_path, &reader).await, 600);
        assert_eq!(opens(&store, &media_path, &reader).await, 0);
    }

    /// A file read is read again once its size or its modified time
    /// changes, and only then.
    #[tokio::test]
    async fn a_held_file_is_read_again_only_when_its_size_or_modified_time_changed() {
        let dir = tempfile::tempdir().unwrap();
        let (store, media_path) = held_needing_headers(dir.path(), HELD).await;
        let reader = Counted::default();
        assert_eq!(opens(&store, &media_path, &reader).await, HELD);
        assert_eq!(opens(&store, &media_path, &reader).await, 0);
        let episode = |n: u32| {
            media_path.join(format!(
                "Made Up Show/Season 01/Made Up Show S01E{n:02}.mkv"
            ))
        };
        fs::write(episode(1), vec![0; 901]).unwrap();
        let file = fs::File::options().write(true).open(episode(2)).unwrap();
        let earlier = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        file.set_modified(earlier).unwrap();
        assert_eq!(opens(&store, &media_path, &reader).await, 2);
        assert_eq!(opens(&store, &media_path, &reader).await, 0);
    }

    /// A placed file read again keeps its Release's HDR (8.1); an adopted one takes
    /// its headers'.
    #[tokio::test]
    async fn a_placed_file_read_again_keeps_its_releases_hdr() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        for episode in 1..=2 {
            touch(
                &media_path,
                &format!("Made Up Show/Season 01/Made Up Show S01E{episode:02}.mkv"),
                900,
            );
        }
        let store = store_in(dir.path());
        record(&store, &media_path).await;
        let reader = Counted::default();
        // Both named HDR10 and unread; the first as a Job placed it.
        store
            .call(|connection| {
                connection.execute(
                    "UPDATE media_file SET body = json_set(json_remove(body, '$.headers_read'),
                         '$.quality.hdr', 'hdr10')",
                    [],
                )?;
                connection.execute(
                    "UPDATE media_file SET body = json_set(body, '$.release_name', 'R')
                     WHERE path = (SELECT MIN(path) FROM media_file)",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        *reader.finds.lock().unwrap() = Finds::Sdr;
        assert_eq!(opens(&store, &media_path, &reader).await, 2);
        let read = store
            .call(|connection| {
                let mut statement = connection.prepare(
                    "SELECT json_extract(body, '$.quality.hdr') FROM media_file ORDER BY path",
                )?;
                let rows = statement.query_map([], |row| row.get::<_, Option<String>>(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap();
        assert_eq!(read, [Some("hdr10".to_owned()), None]);
    }

    /// Records every read as made by `read_by`.
    async fn set_read_by(store: &Store, read_by: &str) {
        let read_by = read_by.to_owned();
        store
            .call(move |connection| {
                connection.execute(
                    "UPDATE media_file SET body = json_set(body, '$.headers_read.version', ?1)",
                    [read_by],
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// A file another header reader read is read again once.
    #[tokio::test]
    async fn the_first_scan_by_another_header_reader_reads_every_held_file_once() {
        let dir = tempfile::tempdir().unwrap();
        let (store, media_path) = held_needing_headers(dir.path(), HELD).await;
        let reader = Counted::default();
        assert_eq!(opens(&store, &media_path, &reader).await, HELD);
        set_read_by(&store, "0000000000000000").await;
        assert_eq!(opens(&store, &media_path, &reader).await, HELD);
        assert_eq!(opens(&store, &media_path, &reader).await, 0);
    }

    /// Every deploy read the whole Library again while the record named the build.
    #[tokio::test]
    async fn a_new_build_with_the_same_header_reader_reads_no_held_file() {
        let dir = tempfile::tempdir().unwrap();
        let (store, media_path) = held_needing_headers(dir.path(), HELD).await;
        opens(&store, &media_path, &Counted::default()).await;
        let versions = store
            .call(|connection| {
                let mut statement = connection.prepare(
                    "SELECT DISTINCT json_extract(body, '$.headers_read.version') FROM media_file",
                )?;
                let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap();
        assert_eq!(versions, [media_file::READER]);
        assert!(!versions[0].contains(bowerbird_core::build::version()));
        assert!(!versions[0].contains(bowerbird_core::build::commit()));
    }

    /// Never ends a read once `hangs_at` reads began, as when Bowerbird stops part way
    /// through a scan.
    #[derive(Clone)]
    struct Hangs {
        opens: Arc<Mutex<usize>>,
        hangs_at: usize,
        hung: Arc<tokio::sync::Notify>,
    }

    impl ContainerReader for Hangs {
        fn read<'a>(
            &'a self,
            _: &'a Path,
        ) -> std::pin::Pin<
            Box<dyn Future<Output = Result<Option<Container>, ReadFailure>> + Send + 'a>,
        > {
            let mut opens = self.opens.lock().unwrap();
            *opens += 1;
            if *opens == self.hangs_at {
                self.hung.notify_one();
                return Box::pin(std::future::pending());
            }
            Box::pin(async { Ok(None) })
        }
    }

    #[tokio::test]
    async fn a_scan_stopped_half_way_keeps_what_it_read_and_the_next_reads_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let (store, media_path) = held_needing_headers(dir.path(), HELD).await;
        let half = HELD / 2;
        let stops = Hangs {
            opens: Arc::default(),
            hangs_at: half + 1,
            hung: Arc::default(),
        };
        let scanner = scanner(&store, &[("media", media_path.clone())], stops.clone());
        let scan =
            tokio::spawn(async move { scanner.scan_taking(LibraryScanInput::default()).await });
        stops.hung.notified().await;
        scan.abort();
        assert!(scan.await.unwrap_err().is_cancelled());
        let reader = Counted::default();
        assert_eq!(opens(&store, &media_path, &reader).await, HELD - half);
        assert_eq!(opens(&store, &media_path, &reader).await, 0);
    }

    /// A held file whose read finds nothing is not opened again.
    #[tokio::test]
    async fn a_held_file_whose_read_finds_nothing_is_not_opened_again() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        touch(
            &media_path,
            "Made Up Show/Season 01/Made Up Show S01E01.mkv",
            900,
        );
        let store = store_in(dir.path());
        record(&store, &media_path).await;
        let reader = Counted::default();
        forget_headers_read(&store).await;
        *reader.finds.lock().unwrap() = Finds::Nothing;
        assert_eq!(opens(&store, &media_path, &reader).await, 1);
        assert_eq!(opens(&store, &media_path, &reader).await, 0);
    }

    /// A read that fails, whether the file would not open or not parse, is tried once
    /// at every scan. The Unreadable Warning opens at the second failure in a row and stays
    /// one; once dismissed, no failure opens another; a read that works closes it.
    #[tokio::test]
    async fn a_failed_read_is_tried_at_every_scan_and_warns_once_from_the_second() {
        for (failing, word, cause) in [
            (Finds::Unparsed, "unreadable", WarningCause::Unreadable),
            (Finds::Unopened, "cannot open", WarningCause::CannotOpen),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let media_path = dir.path().join("media");
            touch(
                &media_path,
                "Made Up Film (2020)/Made Up Film (2020).mkv",
                2000,
            );
            let store = store_in(dir.path());
            record(&store, &media_path).await;
            forget_headers_read(&store).await;
            let reader = Counted::default();
            *reader.finds.lock().unwrap() = failing;
            let unreadable = || async {
                let open = open_warnings(&store).await;
                let found: Vec<_> = (open.into_iter())
                    .filter(|w| w.kind == WarningKind::FileIncomplete)
                    .map(|w| (w.id, w.reason, w.dismissed.is_some(), w.cause))
                    .collect();
                found
            };
            assert_eq!(opens(&store, &media_path, &reader).await, 1);
            assert!(
                unreadable().await.is_empty(),
                "one failure warns of nothing"
            );
            assert_eq!(opens(&store, &media_path, &reader).await, 1);
            let warned = unreadable().await;
            assert_eq!(warned.len(), 1);
            assert_eq!(warned[0].1.as_deref(), Some(word));
            assert_eq!(warned[0].3, Some(cause));
            assert_eq!(opens(&store, &media_path, &reader).await, 1);
            for _ in 0..10 {
                assert_eq!(opens(&store, &media_path, &reader).await, 1);
            }
            assert_eq!(
                unreadable().await,
                warned,
                "one warning, however many scans"
            );

            let id = warned[0].0.clone();
            store
                .call(move |c| warning::dismiss(c, &EventBus::default(), Some(&id), false, "local"))
                .await
                .unwrap();
            for _ in 0..3 {
                assert_eq!(opens(&store, &media_path, &reader).await, 1);
            }
            let dismissed = unreadable().await;
            assert_eq!(dismissed.len(), 1, "no new warning after a dismiss");
            assert!(dismissed[0].2, "and the dismissed one stays dismissed");

            *reader.finds.lock().unwrap() = Finds::Picture;
            assert_eq!(opens(&store, &media_path, &reader).await, 1);
            assert!(unreadable().await.is_empty(), "a read that works closes it");
            assert_eq!(opens(&store, &media_path, &reader).await, 0);
        }
    }

    /// A Blu-ray remux in M2TS takes its picture's resolution.
    #[tokio::test]
    async fn a_transport_stream_takes_its_pictures_resolution() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        touch(
            &media_path,
            "Night Ferry (2012)/Night Ferry (2012).m2ts",
            2000,
        );
        let mut pictures = Pictures::default();
        pictures
            .sizes
            .insert("Night Ferry (2012).m2ts", (1920, 1080));
        let store = store_in(dir.path());
        scanner(&store, &[("media", media_path)], pictures)
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        assert_eq!(
            resolutions(&store).await,
            [(
                "Night Ferry (2012)/Night Ferry (2012).m2ts".to_owned(),
                Some("1080p".to_owned())
            )]
        );
    }

    /// Name, year, IMDb id, TMDB id.
    type Named<'a> = (&'a str, Option<u16>, Option<&'a str>, Option<u64>);

    /// Any share of the files deleted by hand is marked gone with nobody asked; with none left,
    /// each scan refuses under one Warning, until one is told the files are gone.
    #[tokio::test]
    async fn deleting_nine_of_ten_is_marked_gone_and_deleting_all_waits_for_a_person() {
        let dir = tempfile::tempdir().unwrap();
        let films = dir.path().join("films");
        let folders: Vec<String> = (1..=10).map(|n| format!("Film {n} (20{n:02})")).collect();
        for folder in &folders {
            touch(&films, &format!("{folder}/{folder}.mkv"), 2000);
        }
        let store = store_in(dir.path());
        let scan = scanner(&store, &[("films", films.clone())], Tagged(BTreeMap::new()));
        let scanned = scan.scan_taking(LibraryScanInput::default()).await.unwrap();
        assert_eq!(scanned.media_paths[&MediaPathId::new("films")].adopted, 10);
        let refused = || async {
            let open = open_warnings(&store).await;
            let refused: Vec<_> = open
                .into_iter()
                .filter(|w| w.kind == WarningKind::ScanRefused)
                .collect();
            assert!(
                refused.iter().all(
                    |w| w.media_path_id == Some(MediaPathId::new("films")) && w.title.is_none()
                ),
                "{refused:?}"
            );
            refused
        };

        let films_id = MediaPathId::new("films");
        for (deleted, gone) in [(0..1, 1), (1..9, 8)] {
            for folder in &folders[deleted] {
                fs::remove_dir_all(films.join(folder)).unwrap();
            }
            let scanned = scan.scan_taking(LibraryScanInput::default()).await.unwrap();
            assert_eq!(scanned.media_paths[&films_id].gone, gone);
            assert!(refused().await.is_empty());
        }

        fs::remove_dir_all(films.join(&folders[9])).unwrap();
        fs::write(films.join("stray.txt"), b"").unwrap();
        for _ in 0..2 {
            let error = scan
                .scan_taking(LibraryScanInput::default())
                .await
                .unwrap_err();
            assert_eq!(error.kind, ErrorKind::Unavailable, "{error}");
        }
        let open = refused().await;
        assert_eq!(open.len(), 1, "once, not once a scan");
        assert_eq!(open[0].cause, Some(WarningCause::NotLoaded));

        let confirmed = LibraryScanInput {
            confirm_gone: true,
            ..LibraryScanInput::default()
        };
        let scanned = scan.scan_taking(confirmed).await.unwrap();
        let media_path = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!((media_path.gone, media_path.gone_list.len()), (1, 1));
        assert!(refused().await.is_empty());
        let gone = open_warnings(&store).await;
        assert!(
            gone.iter().all(|w| w.kind == WarningKind::FileGone),
            "{gone:?}"
        );
    }

    /// A scan refused again after its Warning was dismissed still lists the refusal and
    /// the last good scan, and the Media path counts only the files found.
    #[tokio::test]
    async fn a_refusal_lists_past_its_dismissed_warning_and_counts_only_files_found() {
        use bowerbird_core::id::UserId;
        use bowerbird_core::{CallContext, Caller, NoInput};

        use crate::media_file::MediaPathHeld;
        use crate::media_path_storage::MediaPathList;

        let dir = tempfile::tempdir().unwrap();
        let films = dir.path().join("films");
        touch(&films, "Dune (2021)/Dune (2021).mkv", 2000);
        touch(&films, "Heat (1995)/Heat (1995).mkv", 700);
        let store = store_in(dir.path());
        let scan = scanner(&store, &[("films", films.clone())], Tagged(BTreeMap::new()));
        scan.scan_taking(LibraryScanInput::default()).await.unwrap();
        let list = || async {
            let listed = MediaPathList {
                store: store.clone(),
                library_config: scan.library_config.clone(),
                statting: Default::default(),
                remove_refused_of: bowerbird_wants::testing::no_remove_refused(),
                scanning: Default::default(),
                copy_checks: Default::default(),
            }
            .call(
                CallContext {
                    caller: Caller::User(UserId::generate()),
                },
                NoInput {},
            )
            .await
            .unwrap();
            let films = listed.status("films");
            let (refused, good) = (films.refused.clone(), films.last_scan.clone().unwrap().at);
            (
                (films.held.files, films.held.bytes),
                listed.held,
                refused,
                good,
            )
        };
        let (held, all, refused, good) = list().await;
        assert_eq!((held, all.files, refused), ((2, 2700), 2, None));

        fs::remove_dir_all(&films).unwrap();
        fs::create_dir(&films).unwrap();
        scan.scan_taking(LibraryScanInput::default())
            .await
            .unwrap_err();
        let open = open_warnings(&store).await;
        let id = open[0].id.clone();
        store
            .call(move |c| warning::dismiss(c, &EventBus::default(), Some(&id), false, "local"))
            .await
            .unwrap();
        scan.scan_taking(LibraryScanInput::default())
            .await
            .unwrap_err();
        let (held, all, refused, last) = list().await;
        assert!(
            refused.as_ref().is_some_and(|refusal| matches!(
                refusal.cause,
                ScanRefusalCause::NoneFound { recorded: 2 }
            )),
            "{refused:?}"
        );
        assert_eq!(last, good, "a refused scan is no good scan");
        let found = MediaPathHeld {
            titles: 2,
            films: 2,
            ..Default::default()
        };
        assert_eq!((held, all), ((0, 0), found));
    }

    /// A Media path with files recorded whose folder is gone, or which holds only hidden
    /// names and a symlink into what is not mounted, or which does not read, is refused with
    /// the Guard's reason and none of its files is gone. One empty with nothing recorded is
    /// scanned.
    #[tokio::test]
    async fn an_absent_media_path_is_refused_and_an_empty_one_with_nothing_recorded_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let (films, shows, anime, docs) = (
            dir.path().join("films"),
            dir.path().join("shows"),
            dir.path().join("anime"),
            dir.path().join("docs"),
        );
        touch(&films, "Dune (2021)/Dune (2021) [Bluray-1080p].mkv", 2000);
        touch(&shows, "Heat (1995)/Heat (1995) [Bluray-1080p].mkv", 2000);
        touch(&docs, "Ran (1985)/Ran (1985) [Bluray-1080p].mkv", 2000);
        fs::create_dir_all(&anime).unwrap();
        let store = store_in(dir.path());
        let media_paths = [
            ("films", films.clone()),
            ("shows", shows.clone()),
            ("anime", anime.clone()),
            ("docs", docs.clone()),
        ];
        let scan = scanner(&store, &media_paths, Tagged(BTreeMap::new()));
        scan.scan_taking(LibraryScanInput::default()).await.unwrap();

        fs::remove_dir_all(&films).unwrap();
        fs::remove_dir_all(&shows).unwrap();
        touch(&shows, ".zfs", 0);
        std::os::unix::fs::symlink(dir.path().join("unmounted"), shows.join("Heat (1995)"))
            .unwrap();
        // A file in the folder's place does not list, for root too.
        fs::remove_dir_all(&docs).unwrap();
        fs::write(&docs, b"").unwrap();
        let scanned = scan.scan_taking(LibraryScanInput::default()).await.unwrap();
        let refused = |id: &str| scanned.media_paths[&MediaPathId::new(id)].refused.clone();
        let missing = refused("films").unwrap();
        assert_eq!(missing.cause, ScanRefusalCause::Missing);
        assert_eq!(
            missing.reason,
            format!("{} does not exist", films.display())
        );
        let bare = refused("shows").unwrap();
        assert!(
            matches!(bare.cause, ScanRefusalCause::NoneFound { recorded: 1 }),
            "{bare:?}"
        );
        assert_eq!(
            bare.reason,
            format!(
                "{} holds none of the 1 media file recorded there",
                shows.display()
            )
        );
        let unread = refused("docs").unwrap();
        assert_eq!(unread.cause, ScanRefusalCause::Unreadable);
        assert_eq!(refused("anime"), None, "present: nothing recorded there");
        for id in ["films", "shows", "docs"] {
            let id = MediaPathId::new(id);
            let live = store
                .call(move |c| media_file::live_paths(c, &id))
                .await
                .unwrap();
            assert_eq!(live.len(), 1, "nothing marked gone");
        }
    }

    /// One Media path that refuses does not stop the next; only when all refuse is it an error.
    #[tokio::test]
    async fn a_refusing_media_path_does_not_stop_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let films = dir.path().join("films");
        touch(&films, "Dune (2021)/Dune (2021) [Bluray-1080p].mkv", 2000);
        let store = store_in(dir.path());
        let media_paths = [("absent", dir.path().join("absent")), ("films", films)];
        let scan = scanner(&store, &media_paths, Tagged(BTreeMap::new()));
        let scanned = scan.scan_taking(LibraryScanInput::default()).await.unwrap();
        let absent = &scanned.media_paths[&MediaPathId::new("absent")];
        assert!(
            absent
                .refused
                .as_ref()
                .is_some_and(|r| r.cause == ScanRefusalCause::Missing),
            "{absent:?}"
        );
        assert_eq!(scanned.media_paths[&MediaPathId::new("films")].adopted, 1);

        let error = scan
            .scan_taking(LibraryScanInput {
                media_path_id: Some(MediaPathId::new("absent")),
                ..LibraryScanInput::default()
            })
            .await
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
        assert!(error.message.starts_with("media path absent: "), "{error}");
    }

    /// A Media path whose symlink now leads into the cache folder is refused, adopting nothing there,
    /// and `media_path_list` says why. A placing file a crash left is never adopted or listed.
    #[tokio::test]
    async fn a_media_path_now_overlapping_an_own_folder_is_refused_and_placing_files_are_unseen() {
        use bowerbird_core::{CallContext, Caller, NoInput};

        use crate::media_path_storage::MediaPathList;
        use crate::own_folders::OwnFolders;

        let dir = tempfile::tempdir().unwrap();
        let films = dir.path().join("films");
        touch(&films, "Dune (2021)/Dune (2021) [Bluray-1080p].mkv", 2000);
        touch(
            &films,
            "Dune (2021)/.Dune (2021) [Bluray-1080p].mkv.bowerbird-job_0000000000000000a",
            2000,
        );
        touch(
            &films,
            ".Arrival (2016).mkv.bowerbird-job_0000000000000000a",
            2000,
        );
        let cache = dir.path().join("cache");
        touch(&cache, "job_1/Arrival (2016).mkv", 2000);
        let shows = dir.path().join("shows");
        touch(&shows, "Heat (1995).mkv", 2000);
        let link = dir.path().join("linked");
        std::os::unix::fs::symlink(&shows, &link).unwrap();
        let store = store_in(dir.path());
        let media_paths = [("films", films), ("linked", link.clone())];
        let scan = scanner(&store, &media_paths, Tagged(BTreeMap::new()));
        let own = OwnFolders::config(dir.path()).with("the cache folder", &cache);
        let scan = LibraryScan {
            library_config: scan.library_config.clone().with_own_folders(own),
            ..scan
        };
        let scanned = scan.scan_taking(LibraryScanInput::default()).await.unwrap();
        let films = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!(films.adopted, 1, "{films:?}");
        assert_eq!(films.unmatched, 0, "{films:?}");
        assert_eq!(scanned.media_paths[&MediaPathId::new("linked")].adopted, 1);

        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&cache, &link).unwrap();
        let scanned = scan.scan_taking(LibraryScanInput::default()).await.unwrap();
        let linked = &scanned.media_paths[&MediaPathId::new("linked")];
        assert!(
            linked
                .refused
                .as_ref()
                .is_some_and(|r| r.cause == ScanRefusalCause::Overlap
                    && r.reason.contains("the cache folder")),
            "{linked:?}"
        );
        assert_eq!(linked.adopted, 0);

        let listed = MediaPathList {
            store: store.clone(),
            library_config: scan.library_config.clone(),
            statting: Default::default(),
            remove_refused_of: bowerbird_wants::testing::no_remove_refused(),
            scanning: Default::default(),
            copy_checks: Default::default(),
        }
        .call(
            CallContext {
                caller: Caller::User(bowerbird_core::id::UserId::generate()),
            },
            NoInput {},
        )
        .await
        .unwrap();
        let refused = listed.status("linked").refused.as_ref();
        assert!(
            refused.is_some_and(|r| r.cause == ScanRefusalCause::Overlap
                && r.reason.contains("is the same folder as the cache folder")),
            "{refused:?}"
        );
        assert!(listed.status("films").refused.is_none());
    }

    /// A restart forgets nothing `media_path_list` and the scan gauges show: each Media path's last
    /// scan with its duration, and a refused Media path's refusal.
    #[tokio::test]
    async fn a_restart_keeps_the_last_scans_and_refusals() {
        use bowerbird_core::prometheus::PrometheusRecorder;
        use bowerbird_core::{CallContext, Caller, NoInput};

        use crate::media_path_storage::MediaPathList;

        let dir = tempfile::tempdir().unwrap();
        let films = dir.path().join("films");
        touch(&films, "Dune (2021)/Dune (2021).mkv", 2000);
        touch(&films, "holiday.mkv", 2000);
        let media_paths = [("films", films), ("unmounted", dir.path().join("nowhere"))];
        // Fixed, so the age gauge is the same on both sides, and not 0.
        let now = bowerbird_core::date::now_seconds() + 60;
        // What a process shows: media_path_list's answer and the scan gauges' lines.
        let shown = |store: Store| {
            let scan = scanner(&store, &media_paths, Tagged(BTreeMap::new()));
            async move {
                let list = MediaPathList {
                    store: store.clone(),
                    library_config: scan.library_config.clone(),
                    statting: Default::default(),
                    remove_refused_of: bowerbird_wants::testing::no_remove_refused(),
                    scanning: Default::default(),
                    copy_checks: Default::default(),
                };
                let caller = CallContext {
                    caller: Caller::User(bowerbird_core::id::UserId::generate()),
                };
                let listed = list.call(caller, NoInput {}).await.unwrap();
                let library = scan.library_config.library();
                let recorder = PrometheusRecorder::default();
                let handle = recorder.clone();
                store
                    .call(move |c| {
                        metrics::with_local_recorder(&recorder, || {
                            crate::gauges::set(c, now, library.as_ref())
                        })
                    })
                    .await
                    .unwrap();
                let rendered = handle.render();
                let gauges: BTreeSet<String> = rendered
                    .lines()
                    .filter(|line| line.starts_with("bowerbird_library_scan"))
                    .map(str::to_owned)
                    .collect();
                let mut shown = serde_json::to_value(&listed.media_paths).unwrap();
                // Read from the disk now, which other processes are writing to.
                for media_path in shown.as_array_mut().unwrap() {
                    let media_path = media_path.as_object_mut().unwrap();
                    media_path.remove("free");
                    media_path.remove("total");
                }
                (shown, gauges)
            }
        };

        let store = store_in(dir.path());
        let scanned = scanner(&store, &media_paths, Tagged(BTreeMap::new()))
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        assert!(
            scanned.media_paths[&MediaPathId::new("unmounted")]
                .refused
                .is_some()
        );
        let before = shown(store).await;
        assert_eq!(before.0[0]["media_path_id"], "films");
        assert_eq!(before.0[0]["last_scan"]["known"], 1, "{before:?}");
        assert_eq!(before.0[1]["refused"]["cause"], "missing");
        assert!(
            before
                .1
                .iter()
                .any(|line| line.starts_with("bowerbird_library_scan_duration_seconds")),
            "{before:?}"
        );

        assert_eq!(shown(store_in(dir.path())).await, before);
    }

    /// `media_path_list` gives a Media path's latest scan, quiet or not.
    #[tokio::test]
    async fn the_last_scan_is_the_latest() {
        use bowerbird_core::{CallContext, Caller, NoInput, date};

        use crate::media_path_storage::{LastScan, MediaPathList};

        let dir = tempfile::tempdir().unwrap();
        let films = dir.path().join("films");
        touch(&films, "Dune (2021)/Dune (2021).mkv", 2000);
        touch(&films, "Heat (1995).mkv", 2000);
        touch(&films, "holiday.mkv", 2000);
        let store = store_in(dir.path());
        let scan = scanner(&store, &[("restarted", films)], Tagged(BTreeMap::new()));
        let list = MediaPathList {
            store: store.clone(),
            library_config: scan.library_config.clone(),
            statting: Default::default(),
            remove_refused_of: bowerbird_wants::testing::no_remove_refused(),
            scanning: Default::default(),
            copy_checks: Default::default(),
        };
        let last = || async {
            let listed = list
                .call(
                    CallContext {
                        caller: Caller::User(bowerbird_core::id::UserId::generate()),
                    },
                    NoInput {},
                )
                .await
                .unwrap();
            let LastScan {
                at,
                adopted,
                known,
                unmatched,
                gone,
                files,
                ..
            } = listed.status("restarted").last_scan.clone().unwrap();
            assert_eq!(files, 3, "known or not");
            (
                date::seconds(&at).unwrap(),
                [adopted, known, unmatched, gone],
            )
        };

        scan.scan(LibraryScanInput::default()).await.unwrap();
        assert_eq!(last().await.1, [0, 0, 3, 0], "the first scan lists");
        scan.scan_taking(LibraryScanInput::default()).await.unwrap();
        assert_eq!(last().await.1, [0, 2, 1, 0], "the second scan only knows");
    }

    /// A scan a person starts names them in `media_path.scanned`; Bowerbird's own names no one.
    #[tokio::test]
    async fn a_scan_names_its_caller() {
        use bowerbird_core::Caller;

        let dir = tempfile::tempdir().unwrap();
        let films = dir.path().join("films");
        touch(&films, "Heat (1995).mkv", 2000);
        let store = store_in(dir.path());
        let scan = scanner(&store, &[("films", films.clone())], Tagged(BTreeMap::new()));
        let mut events = scan.bus.subscribe();
        let user = bowerbird_core::id::UserId::generate();
        let by = Caller::User(user.clone()).to_string();
        (scan.scan_by(LibraryScanInput::default(), Some(by)))
            .await
            .unwrap();
        let scanned = loop {
            let logged = events.try_recv().unwrap();
            if logged.event.name() == "media_path.scanned" {
                break logged.event;
            }
        };
        assert_eq!(scanned.by(), Some(user.to_string().as_str()));

        touch(&films, "Dune (2021).mkv", 2000);
        scan.scan_taking(LibraryScanInput::default()).await.unwrap();
        let own = loop {
            let logged = events.try_recv().unwrap();
            if logged.event.name() == "media_path.scanned" {
                break logged.event;
            }
        };
        assert_eq!(own.by(), None);
    }

    /// Each Media path says what the store holds in it: Held films and shows, and live files, a
    /// multi-episode file once, a gone file and a removed Title's kept file not at all. A
    /// Media path leaving the Library leaves its Titles and files as they were.
    #[tokio::test]
    async fn media_path_list_counts_what_each_media_path_holds() {
        use bowerbird_core::{CallContext, Caller, NoInput};

        use crate::media_file::MediaPathHeld;
        use crate::media_path_storage::MediaPathList;

        let dir = tempfile::tempdir().unwrap();
        let films = dir.path().join("films");
        touch(&films, "Dune (2021)/Dune (2021).mkv", 2000);
        touch(&films, "Heat (1995)/Heat (1995).mkv", 2000);
        touch(&films, "Arrival (2016)/Arrival (2016).mkv", 2000);
        let shows = dir.path().join("shows");
        touch(&shows, "Fargo/Season 01/Fargo.S01E01E02.720p.mkv", 900);
        touch(&shows, "Fargo/Season 01/Fargo.S01E03.720p.mkv", 900);
        let empty = dir.path().join("empty");
        fs::create_dir_all(&empty).unwrap();
        let store = store_in(dir.path());
        let media_paths = [("films", films), ("shows", shows), ("empty", empty)];
        let scan = scanner(&store, &media_paths, Tagged(BTreeMap::new()));
        let adopted = scan.scan_taking(LibraryScanInput::default()).await.unwrap();
        let title_of = |path: &str| {
            adopted.media_paths[&MediaPathId::new("films")]
                .adopted_list
                .iter()
                .find(|a| a.path.as_str() == path)
                .map(|a| a.title_id.clone())
                .unwrap()
        };
        let heat = title_of("Heat (1995)/Heat (1995).mkv");
        fs::remove_file(media_paths[0].1.join("Arrival (2016)/Arrival (2016).mkv")).unwrap();
        store
            .call(move |connection| {
                // Removed with its file kept, as when deleting is off.
                want::remove_title(connection, &heat, "local")?;
                media_file::mark_gone(
                    connection,
                    &MediaPathId::new("films"),
                    &[LibraryPath::new("Arrival (2016)/Arrival (2016).mkv")],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let list = |library_config: LibraryConfig| {
            let store = store.clone();
            async move {
                let listed = MediaPathList {
                    store,
                    library_config,
                    statting: Default::default(),
                    remove_refused_of: bowerbird_wants::testing::no_remove_refused(),
                    scanning: Default::default(),
                    copy_checks: Default::default(),
                }
                .call(
                    CallContext {
                        caller: Caller::User(bowerbird_core::id::UserId::generate()),
                    },
                    NoInput {},
                )
                .await
                .unwrap();
                let mut held = listed
                    .media_paths
                    .into_iter()
                    .map(|media_path| (media_path.media_path_id.to_string(), media_path.held))
                    .collect::<Vec<_>>();
                held.push(("all".to_owned(), listed.held));
                held
            }
        };
        let held = |films, shows, files, bytes| MediaPathHeld {
            titles: films + shows,
            films,
            shows,
            files,
            bytes,
        };
        assert_eq!(
            list(scan.library_config.clone()).await,
            [
                ("films".to_owned(), held(1, 0, 1, 2000)),
                ("shows".to_owned(), held(0, 1, 2, 1800)),
                ("empty".to_owned(), held(0, 0, 0, 0)),
                ("all".to_owned(), held(1, 1, 3, 3800)),
            ]
        );

        let mut library = scan.library_config.library().unwrap();
        library
            .media_paths
            .retain(|media_path| media_path.id.as_str() != "shows");
        let items = BTreeMap::from([(bowerbird_core::id::LibraryId::new(Library::ID), library)]);
        let (_, receiver) = tokio::sync::watch::channel(Arc::new(items));
        let without = LibraryConfig::new(receiver);
        LibraryScan::new(
            store.clone(),
            EventBus::default(),
            without.clone(),
            Arc::new(Tagged(BTreeMap::new())),
        )
        .scan_taking(LibraryScanInput::default())
        .await
        .unwrap();
        assert_eq!(
            list(without.clone()).await,
            [
                ("films".to_owned(), held(1, 0, 1, 2000)),
                ("empty".to_owned(), held(0, 0, 0, 0)),
                ("all".to_owned(), held(1, 0, 1, 2000)),
            ]
        );
        let kept = store
            .call(|connection| media_file::held_by_media_path(connection, &[]))
            .await
            .unwrap()
            .by_media_path
            .remove(&MediaPathId::new("shows"));
        assert_eq!(
            kept,
            Some(held(0, 1, 2, 1800)),
            "the store still holds them"
        );

        // Free space is read on each call: a folder that is gone has none.
        fs::remove_dir(&media_paths[2].1).unwrap();
        let listed = MediaPathList {
            store: store.clone(),
            library_config: without,
            statting: Default::default(),
            remove_refused_of: bowerbird_wants::testing::no_remove_refused(),
            scanning: Default::default(),
            copy_checks: Default::default(),
        }
        .call(
            CallContext {
                caller: Caller::User(bowerbird_core::id::UserId::generate()),
            },
            NoInput {},
        )
        .await
        .unwrap();
        let films = &listed.status("films");
        assert!(
            films
                .free
                .zip(films.total)
                .is_some_and(|(free, total)| free <= total && total.bytes() > 0),
            "{films:?}"
        );
        let empty = &listed.status("empty");
        assert_eq!((empty.free, empty.total), (None, None));
    }

    /// Before setup there is no Library: `media_path_list` answers no Media path, not an error.
    #[tokio::test]
    async fn media_path_list_without_a_library_is_empty() {
        use bowerbird_core::{CallContext, Caller, NoInput};

        use crate::media_path_storage::MediaPathList;

        let dir = tempfile::tempdir().unwrap();
        let (_, receiver) = tokio::sync::watch::channel(Arc::new(BTreeMap::new()));
        let listed = MediaPathList {
            store: store_in(dir.path()),
            library_config: LibraryConfig::new(receiver),
            statting: Default::default(),
            remove_refused_of: bowerbird_wants::testing::no_remove_refused(),
            scanning: Default::default(),
            copy_checks: Default::default(),
        }
        .call(
            CallContext {
                caller: Caller::User(bowerbird_core::id::UserId::generate()),
            },
            NoInput {},
        )
        .await
        .unwrap();
        assert!(listed.media_paths.is_empty());
    }

    /// A default whose rules an earlier Media path takes first still takes what no rule
    /// takes.
    #[tokio::test]
    async fn a_default_behind_earlier_rules_takes_what_no_rule_takes() {
        use crate::media_path_choice::MediaPathReason;
        use crate::operations::{TitleExplainPlacement, TitleExplainPlacementInput};
        use bowerbird_core::{CallContext, Caller};

        let dir = tempfile::tempdir().unwrap();
        let mut media_paths = Vec::new();
        for id in ["anime", "media"] {
            let path = dir.path().join(id);
            fs::create_dir_all(&path).unwrap();
            media_paths.push(MediaPath {
                id: MediaPathId::new(id),
                path,
                download_folder: None,
                films: id == "media",
                shows: true,
                tags: vec![vec![Tag::new("anime").unwrap()]],
            });
        }
        let media = MediaPathId::new("media");
        let library = Library { media_paths };
        let store = store_in(dir.path());
        let library_config = scanner_of(&store, library, Tagged(BTreeMap::new())).library_config;
        let wanted = store
            .call(|connection| {
                let input = NewWant {
                    kind: Kind::Film,
                    name: "Cedar Hollow".into(),
                    year: Some(2011),
                    ids: ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                };
                let (placeable, adopts) = (want::all_placeable(), want::adopts_nothing());
                want::add_picked(
                    connection,
                    &EventBus::default(),
                    input,
                    &want::Picked::default(),
                    &placeable,
                    &adopts,
                    "local",
                )
            })
            .await
            .unwrap();
        let choice = TitleExplainPlacement {
            store,
            library_config,
        }
        .call(
            CallContext {
                caller: Caller::User(bowerbird_core::id::UserId::generate()),
            },
            TitleExplainPlacementInput {
                title_id: wanted.title.id,
            },
        )
        .await
        .unwrap()
        .choice
        .unwrap();
        assert_eq!(
            (choice.media_path_id, choice.reason),
            (media, MediaPathReason::Default)
        );
    }

    fn numbered(season: u32, number: u32) -> FileNumbering {
        FileNumbering::Numbered(PartNumber { season, number })
    }

    /// A file in any folder of a show counts when it says which episode it is; any other is
    /// listed, and only extras are passed in silence.
    #[test]
    fn reads_every_folder_of_a_show() {
        use Unmatchable::{DiscFolder, NoEpisode, TitlesBelow};
        type Read = Option<Result<(&'static str, u32, u32), (&'static str, Unmatchable)>>;
        let cases: &[(&str, Read)] = &[
            ("Andor/Season 1/Andor.S01E01.mkv", Some(Ok(("Andor", 1, 1)))),
            (
                "Andor/Season 2 (2025)/S02E01.mkv",
                Some(Ok(("Andor", 2, 1))),
            ),
            (
                "Andor/Andor.S03.1080p.WEB.h264-GLHF/and.s03e01-glhf.mkv",
                Some(Ok(("Andor", 3, 1))),
            ),
            (
                "Andor/Season 1/Andor.S01E02.1080p.WEB-GLHF/Andor.S01E02.mkv",
                Some(Ok(("Andor", 1, 2))),
            ),
            (
                "Andor/Complete/Season 4/Andor - 4x01.mkv",
                Some(Ok(("Andor", 4, 1))),
            ),
            (
                "Andor/Staffel 5/Andor - 01.mkv",
                Some(Err(("Andor/Staffel 5/Andor - 01.mkv", NoEpisode))),
            ),
            (
                "Andor/Season 6 Disc 1/BDMV/STREAM/00001.m2ts",
                Some(Err(("Andor/Season 6 Disc 1", DiscFolder))),
            ),
            (
                "Andor/Star Wars Rebels/Star.Wars.Rebels.S01E07.mkv",
                Some(Err(("Andor/Star Wars Rebels", TitlesBelow))),
            ),
            ("Andor/Extras/Andor - S00E01 - Making of.mkv", None),
            ("Andor/Season 1/Sample/Andor.S01E01.mkv", None),
            ("Andor/Behind the Scenes of Andor/Andor.S01E03.mkv", None),
            (
                "Andor/Andor.S02.EXTRAS.1080p.WEB-GRP/Andor.S02E09.mkv",
                None,
            ),
            // With no season folder Bowerbird writes, the files name the show.
            (
                "Dark (2017)/Staffel 1/Dark.S01E01.German.1080p.WEB-GRP.mkv",
                Some(Ok(("Dark", 1, 1))),
            ),
            (
                "Borgen/Borgen Season 2/Borgen.S02E01.mkv",
                Some(Ok(("Borgen", 2, 1))),
            ),
            (
                "series/Lupin/Lupin.S01E01.mkv",
                Some(Err(("series", TitlesBelow))),
            ),
            (
                "Alien (1979)/Behind the Scenes/Alien.S01E01.mkv",
                Some(Err(("Alien (1979)", TitlesBelow))),
            ),
        ];
        let dir = tempfile::tempdir().unwrap();
        for (path, _) in cases {
            touch(dir.path(), path, 100);
        }
        // Leads back up: read once.
        std::os::unix::fs::symlink(
            dir.path().join("Andor"),
            dir.path().join("Andor/Season 1/again"),
        )
        .unwrap();
        let walked = walk_all(dir.path());
        let mut read: Vec<(&str, u32, u32)> = Vec::new();
        for show in &walked.shows {
            for episode in &show.episodes {
                let [FileNumbering::Numbered(at)] = episode.parts.as_slice() else {
                    panic!("{episode:?}");
                };
                read.push((&show.name, at.season, at.number));
            }
        }
        let mut listed: Vec<(&str, Unmatchable)> = (walked.unmatched.iter())
            .map(|row| (row.path.as_str(), row.reason))
            .collect();
        let expected = cases.iter().filter_map(|(_, read)| *read);
        let (held, rest): (Vec<_>, Vec<_>) = expected.partition(Result::is_ok);
        let mut held: Vec<_> = held.into_iter().flatten().collect();
        let mut rest: Vec<_> = rest.into_iter().filter_map(Result::err).collect();
        read.sort_unstable();
        held.sort_unstable();
        listed.sort_unstable();
        rest.sort_unstable();
        assert_eq!((read, listed), (held, rest));
        assert!((walked.shows.iter()).all(|show| show.numbering == Numbering::Seasons));
    }

    /// Paths as a Sonarr Library holds them, in a Library of every Kind.
    #[test]
    fn reads_show_folders() {
        type Show = (&'static str, Option<u16>, Vec<FileNumbering>);
        let cases: Vec<(&str, Result<Show, Unmatchable>)> = vec![
            (
                "Severance (2022)/Season 01/Severance (2022) - S01E01 - Good News About Hell [WEBDL-2160p].mkv",
                Ok(("Severance", Some(2022), vec![numbered(1, 1)])),
            ),
            (
                "Severance (2022)/Season 1/Severance - S01E02 - Half Loop.mkv",
                Ok(("Severance", Some(2022), vec![numbered(1, 2)])),
            ),
            (
                "Severance (2022)/Specials/Severance - S00E01 - Main Title.mkv",
                Ok(("Severance", Some(2022), vec![numbered(0, 1)])),
            ),
            (
                "Severance (2022)/Season 1/Severance.S01E02.720p.avi",
                Err(Unmatchable::ExtraVideo),
            ),
            (
                "The Office (US)/Season 02/The.Office.US.S02E03E04.720p.mkv",
                Ok((
                    "The Office (US)",
                    None,
                    vec![numbered(2, 3), numbered(2, 4)],
                )),
            ),
            // The name Bowerbird writes for a multi-episode file.
            (
                "Moss Lane (2021)/Season 02/Moss Lane - S02E05-E06 [WEBDL-1080p].mkv",
                Ok((
                    "Moss Lane",
                    Some(2021),
                    vec![numbered(2, 5), numbered(2, 6)],
                )),
            ),
            (
                "The Office (US)/Season 00/The Office (US) - S00E05.mkv",
                Ok(("The Office (US)", None, vec![numbered(0, 5)])),
            ),
            // No season folders: the names say it is a show.
            (
                "Fargo/Fargo.S01E02.1080p.BluRay.x264-GROUP.mkv",
                Ok(("Fargo", None, vec![numbered(1, 2)])),
            ),
            (
                "Fargo/Fargo - 2x05 - Fear and Trembling.mkv",
                Ok(("Fargo", None, vec![numbered(2, 5)])),
            ),
            (
                "The Daily Show (1996)/Season 2024/The Daily Show - 2024-03-05 - Guest [WEBDL-720p].mkv",
                Ok((
                    "The Daily Show",
                    Some(1996),
                    vec![FileNumbering::Aired("2024-03-05".into())],
                )),
            ),
            (
                "Frieren (2023)/Season 01/[SubsPlease] Sousou no Frieren - 05 (1080p) [ABCD1234].mkv",
                Ok(("Frieren", Some(2023), vec![FileNumbering::Absolute(5)])),
            ),
            (
                "Frieren (2023)/Season 01/Frieren - S01E06 - 006 - Title [HDTV-1080p].mkv",
                Ok(("Frieren", Some(2023), vec![numbered(1, 6)])),
            ),
            // An OVA's number does not make the show an anime.
            (
                "Severance (2022)/Season 01/[Grp] Severance - 11 - OVA [1080p].mkv",
                Err(Unmatchable::NoEpisode),
            ),
            // Beside season 0, a number counts the specials.
            (
                "Frieren (2023)/Season 01/[Grp] Frieren - 11 - OVA [1080p].mkv",
                Err(Unmatchable::NoEpisode),
            ),
            (
                "Frieren (2023)/Specials/[Grp] Frieren - 12 [1080p].mkv",
                Err(Unmatchable::NoEpisode),
            ),
            (
                "Lost (2004)/Season 01/Lost Behind the Scenes.mkv",
                Err(Unmatchable::NoEpisode),
            ),
            ("Loose.Show.S01E01.720p.mkv", Err(Unmatchable::NoShowFolder)),
            // A folder without a year takes the one its files agree on.
            (
                "Copper Street/Season 01/Copper.Street.2005.S01E01.720p.HDTV.x264-GRP.mkv",
                Ok(("Copper Street", Some(2005), vec![numbered(1, 1)])),
            ),
            (
                "Copper Street/Season 01/Copper.Street.2005.S01E02.720p.HDTV.x264-GRP.mkv",
                Ok(("Copper Street", Some(2005), vec![numbered(1, 2)])),
            ),
            (
                "Harbour Lights ()/Harbour.Lights.S01E01.mkv",
                Ok(("Harbour Lights", None, vec![numbered(1, 1)])),
            ),
            // Two shows in one folder: neither's year.
            (
                "Mixed/Harbour.Lights.2011.S01E01.mkv",
                Ok(("Mixed", None, vec![numbered(1, 1)])),
            ),
            (
                "Mixed/Copper.Street.2005.S01E02.mkv",
                Ok(("Mixed", None, vec![numbered(1, 2)])),
            ),
        ];
        let dir = tempfile::tempdir().unwrap();
        for (i, (path, _)) in cases.iter().enumerate() {
            let bytes = if path.ends_with(".avi") {
                10
            } else {
                100 + i as u64
            };
            touch(dir.path(), path, bytes);
        }
        touch(
            dir.path(),
            "Lost (2004)/Season 01/lost.s01e01-sample.mkv",
            1,
        );
        touch(dir.path(), "Empty (2020)/Season 01/notes.nfo", 1);
        touch(dir.path(), "Dune (2021)/Dune (2021).mkv", 100);

        let walked = walk_all(dir.path());
        for (path, expected) in &cases {
            let found = walked.shows.iter().find_map(|show| {
                let episode = show.episodes.iter().find(|e| e.path.as_str() == *path)?;
                Some((show.name.as_str(), show.year, episode.parts.clone()))
            });
            let unmatched = walked.unmatched.iter().find(|u| u.path.as_str() == *path);
            match expected {
                Ok(show) => assert_eq!(found.as_ref(), Some(show), "{path}"),
                Err(reason) => assert_eq!(unmatched.map(|u| u.reason), Some(*reason), "{path}"),
            }
        }
        let numbering: Vec<(&str, Numbering)> = walked
            .shows
            .iter()
            .map(|show| (show.name.as_str(), show.numbering))
            .collect();
        assert_eq!(
            numbering,
            [
                ("Copper Street", Numbering::Seasons),
                ("Fargo", Numbering::Seasons),
                ("Frieren", Numbering::Absolute),
                ("Harbour Lights", Numbering::Seasons),
                ("Mixed", Numbering::Seasons),
                ("Moss Lane", Numbering::Seasons),
                ("Severance", Numbering::Seasons),
                ("The Daily Show", Numbering::AirDate),
                ("The Office (US)", Numbering::Seasons),
            ]
        );
        let lost = walked
            .unmatched
            .iter()
            .filter(|u| u.path.as_str().starts_with("Lost"));
        assert_eq!(lost.count(), 1, "the sample is skipped");
        assert!(
            walked.unmatched.contains(&Unmatched {
                path: LibraryPath::new("Empty (2020)"),
                reason: Unmatchable::NoVideo,
            }),
            "{:?}",
            walked.unmatched
        );
        assert_eq!(walked.films.len(), 1, "Dune stays a film");
    }

    fn episode(season: u32, number: u32, air: &str) -> PartMetadata {
        PartMetadata {
            absolute: None,
            running_minutes: None,
            season: Some(season),
            number: Some(number),
            name: None,
            release_dates: ReleaseDates {
                air: Some(air.into()),
                ..ReleaseDates::default()
            },
            tvdb_id: None,
        }
    }

    fn show_want(name: &str, year: u16) -> NewWant {
        NewWant {
            kind: Kind::Show,
            name: name.into(),
            year: Some(year),
            ids: bowerbird_core::ExternalIds::default(),
            scope: Scope::default(),
            profile_id: ProfileId::new("hd"),
        }
    }

    /// The match adds what the scan did not find and keeps every adopted Part, with its
    /// media file, instead of adding a second one.
    #[tokio::test]
    async fn a_match_merges_with_the_episodes_a_scan_adopted() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("shows");
        touch(
            &media_path,
            "Severance (2022)/Season 01/Severance - S01E01.mkv",
            100,
        );
        touch(
            &media_path,
            "Severance (2022)/Season 01/Severance - S01E02E03.mkv",
            200,
        );
        touch(
            &media_path,
            "Frieren (2023)/Season 01/[SubsPlease] Sousou no Frieren - 04 (1080p).mkv",
            100,
        );
        touch(
            &media_path,
            "The Daily Show/Season 2024/The Daily Show - 2024-03-05.mkv",
            100,
        );
        let store = bowerbird_wants::testing::store(&dir);
        let bus = EventBus::default();
        let (adoption, unmatched) = scan(&store, &bus, &media_path).await;
        assert_eq!(unmatched, []);
        assert_eq!(
            adoption.adopted.len(),
            5,
            "S01E02E03 is one file for two parts"
        );

        let day = "2026-12-11";
        let metadata = |kind, name: &str, year, parts| TitleMetadata {
            kind,
            name: name.into(),
            year: Some(year),
            // A match sets the TMDB id: Absolute numbers count only on a matched Title.
            ids: bowerbird_core::ExternalIds {
                tmdb_id: Some(u64::from(year)),
                ..Default::default()
            },
            parts,
            poster: None,
            aliases: Vec::new(),
            original_name: None,
            overview: None,
            status: None,
            facts: Default::default(),
            orders: Vec::new(),
            tmdb_parts: Vec::new(),
            language_names: Vec::new(),
        };
        let severance = metadata(
            Kind::Show,
            "Severance",
            2022,
            (1..=4).map(|n| episode(1, n, "2022-02-18")).collect(),
        );
        // Season 1 has three: absolute 4 is S02E01.
        let frieren = metadata(
            Kind::Show,
            "Frieren: Beyond Journey's End",
            2023,
            vec![
                episode(0, 1, "2023-09-01"),
                episode(1, 1, "2023-09-29"),
                episode(1, 2, "2023-09-29"),
                episode(1, 3, "2023-10-06"),
                episode(2, 1, "2023-10-13"),
                episode(2, 2, "2023-10-20"),
            ],
        );
        let daily = metadata(
            Kind::Show,
            "The Daily Show",
            1996,
            vec![
                episode(2024, 40, "2024-03-04"),
                episode(2024, 41, "2024-03-05"),
            ],
        );
        let adopted: Vec<TitleId> = adoption
            .adopted
            .iter()
            .map(|a| a.title_id.clone())
            .collect();
        let parts = store
            .call(move |connection| {
                let mut found = Vec::new();
                for (want, metadata, guessed) in [
                    (show_want("Severance", 2022), severance, None),
                    (show_want("Frieren", 2023), frieren, Some("anime")),
                    (show_want("The Daily Show", 1996), daily, Some("daily")),
                ] {
                    let want = want::add(connection, &EventBus::default(), want, "local")?;
                    assert!(
                        adopted.contains(&want.title.id),
                        "{} reuses",
                        want.title.name
                    );
                    let bus = EventBus::default();
                    let want = want::match_title(
                        connection,
                        &bus,
                        &want.id,
                        &metadata,
                        None,
                        day,
                        bowerbird_core::date::now_seconds(),
                        &want::adopts_nothing(),
                        None,
                    )?;
                    assert_eq!(want.title.kind, Kind::Show);
                    // The scan's guess is added, so an Automation at the match keeps it.
                    let numbering = want.title.numbering().tag();
                    assert_eq!(numbering.as_ref().map(Tag::as_str), guessed);
                    for part in want::parts(connection, &want.title.id)? {
                        let files = media_file::live(connection, &part.id)?;
                        let paths: Vec<String> =
                            files.into_iter().map(|f| f.path.to_string()).collect();
                        found.push((
                            want.title.name.clone(),
                            part.season,
                            part.number,
                            part.state,
                            paths,
                        ));
                    }
                }
                Ok(found)
            })
            .await
            .unwrap();
        let s = |text: &str| text.to_owned();
        let on_disk = |path: &str| vec![path.to_owned()];
        use PartState::{Available, Missing, Skipped};
        assert_eq!(
            parts,
            vec![
                (
                    s("Severance"),
                    Some(1),
                    Some(1),
                    Available,
                    on_disk("Severance (2022)/Season 01/Severance - S01E01.mkv")
                ),
                (
                    s("Severance"),
                    Some(1),
                    Some(2),
                    Available,
                    on_disk("Severance (2022)/Season 01/Severance - S01E02E03.mkv")
                ),
                (
                    s("Severance"),
                    Some(1),
                    Some(3),
                    Available,
                    on_disk("Severance (2022)/Season 01/Severance - S01E02E03.mkv")
                ),
                (s("Severance"), Some(1), Some(4), Missing, vec![]),
                // A whole show's Want leaves specials out.
                (
                    s("Frieren: Beyond Journey's End"),
                    Some(0),
                    Some(1),
                    Skipped,
                    vec![]
                ),
                (
                    s("Frieren: Beyond Journey's End"),
                    Some(1),
                    Some(1),
                    Missing,
                    vec![]
                ),
                (
                    s("Frieren: Beyond Journey's End"),
                    Some(1),
                    Some(2),
                    Missing,
                    vec![]
                ),
                (
                    s("Frieren: Beyond Journey's End"),
                    Some(1),
                    Some(3),
                    Missing,
                    vec![]
                ),
                (
                    s("Frieren: Beyond Journey's End"),
                    Some(2),
                    Some(1),
                    Available,
                    on_disk(
                        "Frieren (2023)/Season 01/[SubsPlease] Sousou no Frieren - 04 (1080p).mkv"
                    )
                ),
                (
                    s("Frieren: Beyond Journey's End"),
                    Some(2),
                    Some(2),
                    Missing,
                    vec![]
                ),
                (s("The Daily Show"), Some(2024), Some(40), Missing, vec![]),
                (
                    s("The Daily Show"),
                    Some(2024),
                    Some(41),
                    Available,
                    on_disk("The Daily Show/Season 2024/The Daily Show - 2024-03-05.mkv")
                ),
            ]
        );

        // A rescan finds every file known and adds no Part.
        let (again, _) = scan(&store, &bus, &media_path).await;
        assert_eq!((again.adopted.len(), again.known), (0, 4));
        let count = store
            .call(|connection| {
                Ok(connection
                    .query_row("SELECT count(*) FROM part", [], |row| row.get::<_, i64>(0))?)
            })
            .await
            .unwrap();
        assert_eq!(count, 12);

        // A new episode in a matched show's folder joins its Title, though the match
        // renamed it away from the folder's name.
        touch(
            &media_path,
            "Frieren (2023)/Season 01/[SubsPlease] Sousou no Frieren - 05 (1080p).mkv",
            100,
        );
        let (late, _) = scan(&store, &bus, &media_path).await;
        let [new] = late.adopted.as_slice() else {
            panic!("{:?}", late.adopted);
        };
        assert!(!new.title_created);
        let (name, season, number, state, titles) = store
            .call({
                let (title_id, part_id) = (new.title_id.clone(), new.part_id.clone());
                move |connection| {
                    let part = want::part(connection, &part_id)?;
                    let titles = connection
                        .query_row("SELECT count(*) FROM title", [], |row| row.get::<_, i64>(0))?;
                    Ok((
                        want::title(connection, &title_id)?.name,
                        part.season,
                        part.number,
                        part.state,
                        titles,
                    ))
                }
            })
            .await
            .unwrap();
        assert_eq!(
            (name.as_str(), season, number, state, titles),
            (
                "Frieren: Beyond Journey's End",
                Some(2),
                Some(2),
                Available,
                3
            )
        );
    }

    /// What a symlink brings in from outside the Media path is listed and never read or taken
    /// in, by a scan or by hand; a link that stays inside is followed, as is a Media path that
    /// is a link itself.
    #[tokio::test]
    async fn a_symlink_out_of_the_media_path_is_listed_and_not_followed() {
        use crate::unmatched::{LibraryAdopt, LibraryAdoptInput};
        use bowerbird_core::{CallContext, Caller};
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let (real, media_path) = (dir.path().join("real"), dir.path().join("media"));
        let outside = dir.path().join("outside");
        touch(&real, "Heat (1995)/Heat (1995).mkv", 2000);
        touch(&real, "Show (2010)/Season 01/Show - S01E01.mkv", 2000);
        touch(&real, "store/Up (2009)/Up (2009).mkv", 2000);
        touch(&outside, "Alien (1979)/Alien (1979).mkv", 2000);
        touch(&outside, "Season 02/Show - S02E01.mkv", 2000);
        fs::create_dir_all(real.join("Dune (2021)")).unwrap();
        symlink(&real, &media_path).unwrap();
        symlink(outside.join("Alien (1979)"), real.join("Alien (1979)")).unwrap();
        let alien = outside.join("Alien (1979)/Alien (1979).mkv");
        symlink(&alien, real.join("Dune (2021)/Dune (2021).mkv")).unwrap();
        symlink(
            outside.join("Season 02"),
            real.join("Show (2010)/Season 02"),
        )
        .unwrap();
        symlink("../store/Up (2009)", real.join("Show (2010)/extras")).unwrap();
        symlink("store/Up (2009)", real.join("Up (2009)")).unwrap();

        let store = store_in(dir.path());
        let scanner = scanner(&store, &[("media", media_path)], Tagged(BTreeMap::new()));
        scanner
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        let media = MediaPathId::new("media");
        let id = media.clone();
        let mut recorded = (store.call(move |c| media_file::live_paths(c, &id)).await).unwrap();
        recorded.sort();
        assert_eq!(
            recorded,
            [
                "Heat (1995)/Heat (1995).mkv",
                "Show (2010)/Season 01/Show - S01E01.mkv",
                "Up (2009)/Up (2009).mkv",
            ]
            .map(LibraryPath::new)
        );
        let context = || CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let listed = LibraryUnmatched::bare(&store)
            .call(context(), LibraryUnmatchedInput::default())
            .await
            .unwrap();
        let mut outside: Vec<String> = (listed.page.items.iter())
            .filter(|item| item.reason == Unmatchable::LeadsOutside)
            .map(|item| item.path.to_string())
            .collect();
        outside.sort();
        let film = "Dune (2021)/Dune (2021).mkv";
        assert_eq!(outside, ["Alien (1979)", film, "Show (2010)/Season 02"]);

        let adopt = LibraryAdopt {
            store: store.clone(),
            bus: EventBus::default(),
            library_config: scanner.library_config.clone(),
            profiles: shipped(),
            reader: scanner.reader(),
        };
        let input = LibraryAdoptInput {
            media_path_id: media,
            profile_id: ProfileId::new("1080p-compressed"),
            path: LibraryPath::new(film),
            kind: Kind::Film,
            name: "Dune".into(),
            year: Some(2021),
            ids: ExternalIds::default(),
            episode: None,
            seasons: None,
            new_episodes: None,
        };
        let refused = adopt.call(context(), input).await.unwrap_err();
        assert!(refused.message.contains("leads out"), "{refused:?}");

        // A recorded file now reached only through such a link is there, not gone.
        let heat = real.join("Heat (1995)/Heat (1995).mkv");
        let moved = dir.path().join("outside/heat.mkv");
        fs::rename(&heat, &moved).unwrap();
        symlink(&moved, &heat).unwrap();
        scanner
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        let id = MediaPathId::new("media");
        let mut still = (store.call(move |c| media_file::live_paths(c, &id)).await).unwrap();
        still.sort();
        assert_eq!(still, recorded);
    }

    /// One Warning names what scans found and nobody imported: a new one asks again though
    /// dismissed, one ignored leaves it, the last ignored closes it.
    #[tokio::test]
    async fn one_warning_names_what_is_not_imported() {
        use crate::unmatched::{LibraryIgnore, LibraryIgnoreInput};
        use bowerbird_core::{CallContext, Caller};

        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        let films = ["Alien (1979)", "Dune (2021)", "Heat (1995)"];
        let file = |film: &str| format!("{film}/{film}.mkv");
        let store = store_in(dir.path());
        let scanner = scanner(
            &store,
            &[("media", media_path.clone())],
            Tagged(BTreeMap::new()),
        );
        let scan = || async { scanner.scan(LibraryScanInput::default()).await.unwrap() };
        let ignore = |path: &str| {
            let input = LibraryIgnoreInput {
                media_path_id: MediaPathId::new("media"),
                path: LibraryPath::new(path),
                undo: false,
            };
            let operation = LibraryIgnore {
                store: store.clone(),
                bus: EventBus::default(),
                library_config: scanner.library_config.clone(),
            };
            let caller = Caller::User(bowerbird_core::id::UserId::generate());
            async move { operation.call(CallContext { caller }, input).await.unwrap() }
        };
        let warned = || async {
            let open = open_warnings(&store).await.into_iter();
            open.map(|warning| (warning.paths, warning.dismissed.is_some()))
                .collect::<Vec<_>>()
        };

        films[..2]
            .iter()
            .for_each(|film| touch(&media_path, &file(film), 2000));
        scan().await;
        assert_eq!(
            warned().await,
            [(vec![file(films[0]), file(films[1])], false)]
        );
        let id = open_warnings(&store).await.remove(0).id;
        (store.call(move |c| warning::dismiss(c, &EventBus::default(), Some(&id), false, "local")))
            .await
            .unwrap();
        ignore(films[0]).await;
        scan().await;
        assert_eq!(warned().await, [(vec![file(films[1])], true)]);
        touch(&media_path, &file(films[2]), 2000);
        scan().await;
        assert_eq!(
            warned().await,
            [(vec![file(films[1]), file(films[2])], false)]
        );
        ignore(films[1]).await;
        ignore(films[2]).await;
        assert_eq!(warned().await, []);
    }

    /// A Profile Bowerbird has not is refused, changing nothing. An episode adopted by itself
    /// leaves the row of the show listed over it, and a second folder's copy of it goes back on
    /// the list.
    #[tokio::test]
    async fn an_import_takes_its_files_off_the_list() {
        use crate::unmatched::{LibraryAdopt, LibraryAdoptInput};
        use bowerbird_core::{CallContext, Caller};

        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        let file = |name: &str| format!("Copper Street (2009)/Season 01/{name}.mkv");
        let first = file("Copper Street - S01E01 1080p");
        let other = "Copper Street US (2009)";
        let copy = format!("{other}/Season 01/Copper Street US - S01E01 720p.mkv");
        for name in [&first, &file("Copper Street - S01E02 1080p"), &copy] {
            touch(&media_path, name, 900);
        }
        let store = store_in(dir.path());
        let scanner = scanner(&store, &[("media", media_path)], Tagged(BTreeMap::new()));
        scanner.scan(LibraryScanInput::default()).await.unwrap();
        let adopt = |path: &str, profile: &str| {
            let input = LibraryAdoptInput {
                media_path_id: MediaPathId::new("media"),
                path: LibraryPath::new(path),
                profile_id: ProfileId::new(profile),
                kind: Kind::Show,
                name: "Copper Street".into(),
                year: Some(2009),
                ids: ExternalIds::default(),
                episode: None,
                seasons: None,
                new_episodes: None,
            };
            let operation = LibraryAdopt {
                store: store.clone(),
                bus: EventBus::default(),
                library_config: scanner.library_config.clone(),
                profiles: shipped(),
                reader: scanner.reader(),
            };
            let caller = Caller::User(bowerbird_core::id::UserId::generate());
            async move { operation.call(CallContext { caller }, input).await }
        };
        let listed = || async {
            let page = |c: &mut Connection| unmatched_page(c, &LibraryUnmatchedInput::default());
            let rows = store.call(page).await.unwrap().page.items;
            rows.into_iter()
                .map(|row| (row.path.to_string(), row.reason, row.found.map(|f| f.files)))
                .collect::<Vec<_>>()
        };
        let show = "Copper Street (2009)";
        let found = |show: &str, files| {
            let reason = Unmatchable::NotImported;
            (show.to_owned(), reason, Some(files))
        };

        adopt(show, "no-such-profile").await.unwrap_err();
        assert_eq!(listed().await, [found(show, 2), found(other, 1)]);
        let read = move |c: &mut Connection| {
            let read = "SELECT body FROM library_unmatched WHERE path = ?1";
            Ok(c.query_row(read, [show], |row| row.get::<_, String>(0))?)
        };
        let read_before = store.call(read).await.unwrap();
        adopt(&first, "1080p-compressed").await.unwrap();
        assert_eq!(listed().await, [found(show, 1), found(other, 1)]);
        // As a scan that read the folder before that adoption writes it after.
        store
            .call(move |c| {
                let write = "UPDATE library_unmatched SET body = ?2 WHERE path = ?1";
                c.execute(write, [show, &read_before])?;
                Ok(())
            })
            .await
            .unwrap();
        assert_eq!(listed().await[0], found(show, 2));
        let settle = |c: &mut Connection| unmatched::settle_held(c, &MediaPathId::new("media"));
        store.call(settle).await.unwrap();
        assert_eq!(listed().await, [found(show, 1), found(other, 1)]);
        let imported = adopt(show, "1080p-compressed").await.unwrap();
        assert_eq!(imported.adopted.len(), 1);
        adopt(other, "1080p-compressed").await.unwrap();
        assert_eq!(listed().await, [(copy, Unmatchable::ExtraVideo, None)]);
        // The folder holds what joined: importing it again is no error.
        let again = adopt(show, "1080p-compressed").await.unwrap();
        assert_eq!(again.adopted.len(), 2);
    }

    /// A file a person adopted and a folder they ignored are settled: neither is listed by
    /// the next scan, and the adopted file counts as known.
    #[tokio::test]
    async fn what_a_person_settles_stays_settled() {
        use crate::unmatched::{
            LibraryAdopt, LibraryAdoptInput, LibraryIgnore, LibraryIgnoreInput,
        };
        use bowerbird_core::{CallContext, Caller};

        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        touch(&media_path, "Filme/stirb.langsam.mkv", 2000);
        touch(&media_path, "Heimvideos/2019/strand.mkv", 2000);
        let store = store_in(dir.path());
        let scanner = scanner(&store, &[("media", media_path)], Tagged(BTreeMap::new()));
        let media = MediaPathId::new("media");
        let first = scanner
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        assert_eq!(first.media_paths[&media].unmatched, 2);

        let context = || CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let adopt = LibraryAdopt {
            store: store.clone(),
            bus: EventBus::default(),
            library_config: scanner.library_config.clone(),
            profiles: shipped(),
            reader: scanner.reader(),
        };
        let adopted = adopt
            .call(
                context(),
                LibraryAdoptInput {
                    media_path_id: media.clone(),
                    profile_id: ProfileId::new("1080p-compressed"),
                    path: LibraryPath::new("Filme/stirb.langsam.mkv"),
                    kind: Kind::Film,
                    name: "Die Hard".into(),
                    year: Some(1988),
                    ids: ExternalIds {
                        tmdb_id: Some(562),
                        ..Default::default()
                    },
                    episode: None,
                    seasons: None,
                    new_episodes: None,
                },
            )
            .await
            .unwrap();
        assert_eq!(adopted.title.ids.tmdb_id, Some(562));
        assert_eq!(adopted.adopted.len(), 1);
        let ignore = LibraryIgnore {
            store: store.clone(),
            bus: EventBus::default(),
            library_config: scanner.library_config.clone(),
        };
        ignore
            .call(
                context(),
                LibraryIgnoreInput {
                    media_path_id: media.clone(),
                    path: LibraryPath::new("Heimvideos"),
                    undo: false,
                },
            )
            .await
            .unwrap();
        let listed = LibraryUnmatched::bare(&store)
            .call(context(), LibraryUnmatchedInput::default())
            .await
            .unwrap();
        assert_eq!(listed.media_paths.get(&media), None);

        let again = scanner
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        let again = &again.media_paths[&media];
        assert_eq!(again.unmatched, 0, "{again:?}");
        assert_eq!(again.known, 1, "the adopted file");
    }

    /// A show adopted without its episode keeps the name's guess, which an Import
    /// may correct; only an episode the person named is theirs.
    #[tokio::test]
    async fn only_an_episode_a_person_names_is_by_hand() {
        use crate::unmatched::{LibraryAdopt, LibraryAdoptInput};
        use bowerbird_core::{CallContext, Caller};

        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        touch(&media_path, "Serien/copper.street.s01e01.mkv", 2000);
        touch(&media_path, "Serien/copper.street.folge.zwei.mkv", 2000);
        let store = store_in(dir.path());
        let scanner = scanner(&store, &[("media", media_path)], Tagged(BTreeMap::new()));
        let media = MediaPathId::new("media");
        let adopt = LibraryAdopt {
            store: store.clone(),
            bus: EventBus::default(),
            library_config: scanner.library_config.clone(),
            profiles: shipped(),
            reader: scanner.reader(),
        };
        for (path, episode) in [
            ("Serien/copper.street.s01e01.mkv", None),
            (
                "Serien/copper.street.folge.zwei.mkv",
                Some(PartNumber {
                    season: 1,
                    number: 2,
                }),
            ),
        ] {
            adopt
                .call(
                    CallContext {
                        caller: Caller::User(bowerbird_core::id::UserId::generate()),
                    },
                    LibraryAdoptInput {
                        media_path_id: media.clone(),
                        profile_id: ProfileId::new("1080p-compressed"),
                        path: LibraryPath::new(path),
                        kind: Kind::Show,
                        name: "Copper Street".into(),
                        year: Some(2009),
                        ids: ExternalIds::default(),
                        episode,
                        seasons: None,
                        new_episodes: None,
                    },
                )
                .await
                .unwrap();
        }
        let by_hand = |path: &str| {
            let path = LibraryPath::new(path);
            let media = media.clone();
            store.call(move |connection| media_file::by_hand(connection, &media, &path))
        };
        assert!(
            !by_hand("Serien/copper.street.s01e01.mkv").await.unwrap(),
            "the episode came from the name"
        );
        assert!(
            by_hand("Serien/copper.street.folge.zwei.mkv")
                .await
                .unwrap()
        );
    }

    /// BEHAVIORS.md 8.3: a file a scan could not place is picked as a show's episode. It is
    /// that episode's file from then on, and no scan lists it again.
    #[tokio::test]
    async fn a_person_picks_the_show_and_episode_a_file_holds() {
        use crate::unmatched::{LibraryAdopt, LibraryAdoptInput};
        use bowerbird_core::{CallContext, Caller};

        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        touch(&media_path, "Kantine/folge eins.mkv", 2000);
        let store = store_in(dir.path());
        let scanner = scanner(&store, &[("media", media_path)], Tagged(BTreeMap::new()));
        let media = MediaPathId::new("media");
        let first = scanner
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        assert_eq!(first.media_paths[&media].unmatched, 1);

        let adopt = LibraryAdopt {
            store: store.clone(),
            bus: EventBus::default(),
            library_config: scanner.library_config.clone(),
            profiles: shipped(),
            reader: scanner.reader(),
        };
        let input = |episode| LibraryAdoptInput {
            media_path_id: media.clone(),
            profile_id: ProfileId::new("1080p-compressed"),
            path: LibraryPath::new("Kantine/folge eins.mkv"),
            kind: Kind::Show,
            name: "The Canteen".into(),
            year: Some(2019),
            ids: ExternalIds {
                tvdb_id: Some(900_031),
                ..Default::default()
            },
            episode,
            seasons: None,
            new_episodes: None,
        };
        let context = || CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let unnamed = adopt.call(context(), input(None)).await.unwrap_err();
        assert!(unnamed.message.contains("names no episode"), "{unnamed:?}");
        let episode = PartNumber {
            season: 1,
            number: 1,
        };
        let adopted = adopt.call(context(), input(Some(episode))).await.unwrap();
        assert_eq!(
            (adopted.title.kind, adopted.title.ids.tvdb_id),
            (Kind::Show, Some(900_031))
        );
        let [one] = adopted.adopted.as_slice() else {
            panic!("{:?}", adopted.adopted);
        };
        let part_id = one.part_id.clone();
        let part = store.call(move |c| want::part(c, &part_id)).await.unwrap();
        assert_eq!(
            (part.season, part.number, part.state),
            (Some(1), Some(1), PartState::Available)
        );

        let again = scanner
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        let again = &again.media_paths[&media];
        assert_eq!((again.unmatched, again.known), (0, 1), "{again:?}");
    }

    /// Ignoring again changes and logs nothing; what is ignored is listed and taken
    /// back, and is listed again at once.
    #[tokio::test]
    async fn an_ignore_is_listed_repeated_without_a_change_and_taken_back() {
        use crate::unmatched::{LibraryIgnore, LibraryIgnoreInput};
        use bowerbird_core::{CallContext, Caller};

        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        touch(&media_path, "Heimvideos/2019/strand.mkv", 2000);
        let store = store_in(dir.path());
        let scanner = scanner(&store, &[("media", media_path)], Tagged(BTreeMap::new()));
        let media = MediaPathId::new("media");
        scanner
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        let ignore = LibraryIgnore {
            store: store.clone(),
            bus: EventBus::default(),
            library_config: scanner.library_config.clone(),
        };
        let call = |path: &str, undo: bool| {
            let input = LibraryIgnoreInput {
                media_path_id: media.clone(),
                path: LibraryPath::new(path),
                undo,
            };
            let context = CallContext {
                caller: Caller::User(bowerbird_core::id::UserId::generate()),
            };
            ignore.call(context, input)
        };
        let events = || {
            store.call(|c| {
                Ok(c.query_row("SELECT COUNT(*) FROM event", [], |row| row.get::<_, i64>(0))?)
            })
        };
        let listed = || async {
            LibraryUnmatched::bare(&store)
                .call(
                    CallContext {
                        caller: Caller::User(bowerbird_core::id::UserId::generate()),
                    },
                    LibraryUnmatchedInput::default(),
                )
                .await
                .unwrap()
        };

        let first = call("Heimvideos", false).await.unwrap();
        assert!(first.ignored && first.change.as_deref() == Some("ignored"));
        assert_eq!(
            listed().await.ignored.get(&media),
            Some(&vec![LibraryPath::new("Heimvideos")])
        );
        let logged = events().await.unwrap();
        for (path, why) in [
            ("Heimvideos", "the same path"),
            ("Heimvideos/2019", "a path inside"),
        ] {
            let again = call(path, false).await.unwrap();
            assert!(again.ignored && again.change.is_none(), "{why}");
        }
        let inside = call("Heimvideos/2019", true).await.unwrap();
        assert!(
            inside.ignored && inside.change.is_none(),
            "comes back with its folder"
        );
        assert_eq!(events().await.unwrap(), logged, "no event");

        let undone = call("Heimvideos", true).await.unwrap();
        assert!(!undone.ignored && undone.change.as_deref() == Some("ignore taken back"));
        assert_eq!(events().await.unwrap(), logged + 1);
        let back = listed().await;
        assert_eq!(back.ignored.get(&media), None);
        assert_eq!(back.page.total, 1, "listed again before any scan");
        let undone_again = call("Heimvideos", true).await.unwrap();
        assert!(!undone_again.ignored && undone_again.change.is_none());
        assert_eq!(events().await.unwrap(), logged + 1, "no event");
        let scanned = scanner
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        assert_eq!(scanned.media_paths[&media].unmatched, 1, "listed again");
    }

    #[test]
    fn a_disc_mark_is_cd_disc_or_dvd_with_a_number() {
        let cases = [
            ("heat.cd1.avi", true),
            ("CD2", true),
            ("Heat [Disc 1].mkv", true),
            ("Heat.1995.DVD1.avi", true),
            ("Heat.1995.DVD9.x264.cd2.avi", true),
            ("Heat.1995.DVD9.x264", false),
            ("Heat.1995.DVD5.iso", false),
            ("disk2", false),
            ("Heat.1995.Part.1.mkv", false),
            ("Heat.1995.DVDRip.avi", false),
            ("Abcd1.avi", false),
        ];
        for (name, marked) in cases {
            assert_eq!(disc_mark(name), marked, "{name}");
        }
    }

    #[test]
    fn a_numbered_set_is_one_film_only_when_certain() {
        /// A film folder's videos, largest first, with the minutes their containers give.
        type Videos<'a> = [(&'a str, Option<u64>)];
        fn joined<'a>(videos: &Videos<'a>) -> Option<(Joined, Vec<&'a str>)> {
            let names: Vec<&str> = videos.iter().map(|(name, _)| *name).collect();
            let (joined, set) = numbered_set(&names)?;
            let lengths: Vec<Option<Duration>> = set
                .iter()
                .map(|&i| videos[i].1.map(|minutes| Duration::from_secs(minutes * 60)))
                .collect();
            let pieces: Vec<&str> = set.iter().map(|&i| names[i]).collect();
            certain(joined, &lengths).then_some((joined, pieces))
        }
        use Joined::{Disc, Length};
        type Expected<'a> = Option<(Joined, &'a [&'a str])>;
        let cases: &[(&Videos, Expected, &str)] = &[
            (
                &[("Heat cd2.avi", None), ("Heat cd1.avi", None)],
                Some((Disc, &["Heat cd1.avi", "Heat cd2.avi"])),
                "a disc number needs no length",
            ),
            (
                &[
                    ("Heat [DISC1].mkv", Some(50)),
                    ("Heat [disc2].mkv", Some(48)),
                ],
                Some((Disc, &["Heat [DISC1].mkv", "Heat [disc2].mkv"])),
                "cut for two discs",
            ),
            (
                &[("Heat CD1.mkv", Some(95)), ("Heat CD2.mkv", Some(92))],
                None,
                "two discs each feature length are two films",
            ),
            (
                &[
                    ("Heat.1995.Part.1.mkv", Some(30)),
                    ("trailer.mkv", Some(2)),
                    ("Heat.1995.Part.2.mkv", Some(28)),
                ],
                Some((Length, &["Heat.1995.Part.1.mkv", "Heat.1995.Part.2.mkv"])),
                "part1/part2 of one film, short",
            ),
            (
                &[("Heat part1.mkv", None), ("Heat part2.mkv", Some(28))],
                None,
                "a length not read proves nothing",
            ),
            (
                &[
                    ("Harry Potter and the Deathly Hallows Part 1.mkv", Some(146)),
                    ("Harry Potter and the Deathly Hallows Part 2.mkv", Some(130)),
                ],
                None,
                "two films of one story",
            ),
            (
                &[
                    (
                        "Harry Potter and the Deathly Hallows Part 1 (2010).mkv",
                        None,
                    ),
                    (
                        "Harry Potter and the Deathly Hallows Part 2 (2011).mkv",
                        None,
                    ),
                ],
                None,
                "years differ",
            ),
            (
                &[
                    ("Kill Bill Vol. 1 (2003).mkv", Some(111)),
                    ("Kill Bill Vol. 2 (2004).mkv", Some(137)),
                ],
                None,
                "no piece mark",
            ),
            (&[("Heat cd1.avi", None)], None, "one piece is no set"),
            (
                &[("Heat cd1.avi", None), ("Heat cd3.avi", None)],
                None,
                "cd2 missing",
            ),
            (
                &[
                    ("Heat cd1.avi", None),
                    ("Heat cd2.avi", None),
                    ("Heat cd4.avi", None),
                ],
                None,
                "three pieces, one missing",
            ),
            (
                &[("Heat cd1.avi", None), ("Heat part2.avi", None)],
                None,
                "words differ",
            ),
            (
                &[("Heat cd1.avi", None), ("Ronin cd2.avi", None)],
                None,
                "names differ",
            ),
            (
                &[("Heat cd1.avi", None), ("Heat cd2.mkv", None)],
                None,
                "mixed extensions",
            ),
            (
                &[
                    ("Heat Part 2 (1995) cd2.avi", None),
                    ("Heat Part 2 (1995) cd1.avi", None),
                ],
                Some((
                    Disc,
                    &["Heat Part 2 (1995) cd1.avi", "Heat Part 2 (1995) cd2.avi"],
                )),
                "a title's part number is not the piece mark",
            ),
            (
                &[
                    ("Heat Part 2 part1.mkv", Some(30)),
                    ("Heat Part 2 part2.mkv", Some(28)),
                ],
                Some((Length, &["Heat Part 2 part1.mkv", "Heat Part 2 part2.mkv"])),
                "the part number that differs",
            ),
            (
                &[
                    ("Heat disc1 cd1.avi", None),
                    ("Heat disc1 cd2.avi", None),
                    ("Heat disc2 cd1.avi", None),
                ],
                None,
                "two marks each number a set",
            ),
            (
                &[("Dune Part Two.mkv", None), ("Dune.mkv", None)],
                None,
                "a word, not a number",
            ),
            (
                &[
                    ("Heat.mkv", None),
                    ("Heat cd1.avi", None),
                    ("Heat cd2.avi", None),
                ],
                None,
                "not the film",
            ),
        ];
        for (videos, expected, why) in cases {
            let expected = expected.map(|(joined, pieces)| (joined, pieces.to_vec()));
            assert_eq!(joined(videos), expected, "{why}");
        }
    }

    #[tokio::test]
    async fn a_film_in_pieces_is_one_part_holding_every_piece() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("films");
        touch(&media_path, "Heat (1995)/Heat (1995) cd1.avi", 700);
        touch(&media_path, "Heat (1995)/Heat (1995) cd2.avi", 690);
        touch(&media_path, "Heat (1995)/Heat (1995)-trailer.avi", 50);
        let store = bowerbird_wants::testing::store(&dir);
        let bus = EventBus::default();

        let (adoption, _) = scan(&store, &bus, &media_path).await;

        let paths: Vec<&str> = adoption.adopted.iter().map(|a| a.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "Heat (1995)/Heat (1995) cd1.avi",
                "Heat (1995)/Heat (1995) cd2.avi"
            ]
        );
        assert_eq!(adoption.adopted[0].part_id, adoption.adopted[1].part_id);
        let part_id = adoption.adopted[0].part_id.clone();
        let file = store
            .call(move |c| media_file::on_disk(c, &part_id))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(file.bytes, 1390, "the set's size");

        let (again, _) = scan(&store, &bus, &media_path).await;
        assert!(again.adopted.is_empty(), "{:?}", again.adopted);
    }

    /// A film whose title carries `Part 2`, in two discs, is one film of two pieces.
    #[tokio::test]
    async fn a_part_2_film_on_two_discs_is_joined() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("films");
        let pieces = [
            "Tin Lantern Part 2 (1995)/Tin Lantern Part 2 (1995) - cd1.avi",
            "Tin Lantern Part 2 (1995)/Tin Lantern Part 2 (1995) - cd2.avi",
        ];
        touch(&media_path, pieces[0], 700);
        touch(&media_path, pieces[1], 690);
        let store = bowerbird_wants::testing::store(&dir);
        let bus = EventBus::default();
        let (taken, unmatched) = scan(&store, &bus, &media_path).await;
        let paths: Vec<&str> = taken.adopted.iter().map(|a| a.path.as_str()).collect();
        assert_eq!(paths, pieces, "{unmatched:?}");
    }

    /// The neighboring case: a gone file comes back only to a Part that holds no other, but the
    /// pieces of a film are one file and come back together.
    #[tokio::test]
    async fn a_film_in_pieces_that_went_comes_back_whole() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("films");
        let pieces = [
            "Heat (1995)/Heat (1995) cd1.avi",
            "Heat (1995)/Heat (1995) cd2.avi",
        ];
        touch(&media_path, pieces[0], 700);
        touch(&media_path, pieces[1], 690);
        let store = bowerbird_wants::testing::store(&dir);
        let bus = EventBus::default();
        scan(&store, &bus, &media_path).await;
        let aside = dir.path().join("aside");
        std::fs::rename(media_path.join("Heat (1995)"), &aside).unwrap();
        touch(&media_path, "Arrival (2016)/Arrival (2016).mkv", 10);
        scan(&store, &bus, &media_path).await;

        std::fs::rename(&aside, media_path.join("Heat (1995)")).unwrap();
        let (back, unmatched) = scan(&store, &bus, &media_path).await;

        let paths: Vec<&str> = back.adopted.iter().map(|a| a.path.as_str()).collect();
        assert_eq!(paths, pieces, "{unmatched:?}");
        let live = store
            .call(|c| media_file::live_paths(c, &MediaPathId::new("films")))
            .await
            .unwrap();
        assert_eq!(live.len(), 3, "{live:?}");
    }

    /// The neighboring case: cd2 went while cd1 stayed. Put back, it is the film's again.
    #[tokio::test]
    async fn a_piece_that_went_alone_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("films");
        let pieces = [
            "Heat (1995)/Heat (1995) cd1.avi",
            "Heat (1995)/Heat (1995) cd2.avi",
        ];
        touch(&media_path, pieces[0], 700);
        touch(&media_path, pieces[1], 690);
        let store = bowerbird_wants::testing::store(&dir);
        let bus = EventBus::default();
        scan(&store, &bus, &media_path).await;
        let aside = dir.path().join("aside.avi");
        std::fs::rename(media_path.join(pieces[1]), &aside).unwrap();
        scan(&store, &bus, &media_path).await;
        let live = || store.call(|c| media_file::live_paths(c, &MediaPathId::new("films")));
        assert_eq!(live().await.unwrap().len(), 1);

        std::fs::rename(&aside, media_path.join(pieces[1])).unwrap();
        let (back, unmatched) = scan(&store, &bus, &media_path).await;

        let paths: Vec<&str> = back.adopted.iter().map(|a| a.path.as_str()).collect();
        assert_eq!(paths, [pieces[1]], "{unmatched:?}");
        assert_eq!(live().await.unwrap().len(), 2);
    }

    /// The neighboring case: the film's other piece, or a file in another Media path, does not
    /// stand in for a gone piece. A new file of the same piece does.
    #[tokio::test]
    async fn only_the_same_piece_in_the_same_media_path_stands_in_for_a_gone_piece() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("films");
        touch(&media_path, "Heat (1995)/Heat (1995) cd1.avi", 700);
        touch(&media_path, "Heat (1995)/Heat (1995) cd2.avi", 690);
        let store = bowerbird_wants::testing::store(&dir);
        let (adoption, _) = scan(&store, &EventBus::default(), &media_path).await;
        let part_id = adoption.adopted[0].part_id.clone();

        let stood_in = store
            .call(move |c| {
                let films = MediaPathId::new("films");
                let gone = [LibraryPath::new("Heat (1995)/Heat (1995) cd2.avi")];
                let lost = media_file::mark_gone(c, &films, &gone)?;
                let mut stood_in = vec![one_stood_in(c, &films, &lost)?];
                let new = |media_path_id: &str, path: &str, piece| media_file::NewMediaFile {
                    part_id: part_id.clone(),
                    media_path_id: MediaPathId::new(media_path_id),
                    path: LibraryPath::new(path),
                    bytes: 690,
                    quality: Default::default(),
                    revision: Default::default(),
                    resolution: Err(Unchecked::Unreadable),
                    unchecked: None,
                    judged_bytes: None,
                    header: Default::default(),
                    tracks: None,
                    piece,
                };
                media_file::record(c, &new("other", "Heat (1995)/Heat (1995).avi", None))?;
                stood_in.push(one_stood_in(c, &films, &lost)?);
                media_file::record(c, &new("films", "Heat (1995)/Heat.1995.CD2.avi", Some(2)))?;
                stood_in.push(one_stood_in(c, &films, &lost)?);
                Ok(stood_in)
            })
            .await
            .unwrap();

        assert_eq!(stood_in, [false, false, true]);
    }

    /// Two films numbered `Part 1`, `Part 2` with no lengths read are not one; two
    /// pieces of one film that a scan finds no longer certain are split, and the Title keeps its Profile.
    #[tokio::test]
    async fn films_numbered_by_part_are_not_joined_and_a_join_is_split() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("films");
        let one = "Deathly Hallows (2010)/Deathly Hallows (2010) Part 1.mkv";
        let two = "Deathly Hallows (2010)/Deathly Hallows (2010) Part 2.mkv";
        touch(&media_path, one, 700);
        touch(&media_path, two, 690);
        let store = bowerbird_wants::testing::store(&dir);
        let bus = EventBus::default();
        let extra = |unmatched: &[Unmatched]| {
            unmatched
                .iter()
                .filter(|u| u.reason == Unmatchable::ExtraVideo)
                .map(|u| u.path.to_string())
                .collect::<Vec<_>>()
        };

        let (adoption, unmatched) = scan(&store, &bus, &media_path).await;
        let paths: Vec<&str> = adoption.adopted.iter().map(|a| a.path.as_str()).collect();
        assert_eq!(paths, [one], "the largest is the film");
        assert_eq!(extra(&unmatched), [two]);

        // Joined: both pieces of one Part.
        let part_id = adoption.adopted[0].part_id.clone();
        let title_id = adoption.adopted[0].title_id.clone();
        store
            .call(move |c| {
                c.execute(
                    "UPDATE media_file SET body = json_set(body, '$.piece', 1)",
                    [],
                )?;
                c.execute(
                    "INSERT INTO media_file (id, part_id, media_path_id, path, body)
                     SELECT ?1, part_id, media_path_id, ?2,
                         json_set(body, '$.id', ?1, '$.path', ?2, '$.bytes', 690, '$.piece', 2)
                     FROM media_file",
                    (bowerbird_core::id::MediaFileId::generate(), two),
                )?;
                c.execute(
                    "UPDATE title SET body = json_set(body, '$.profile_id', 'hd') WHERE id = ?1",
                    [&title_id],
                )?;
                Ok(())
            })
            .await
            .unwrap();

        let (again, unmatched) = scan(&store, &bus, &media_path).await;
        assert!(again.adopted.is_empty(), "{:?}", again.adopted);
        assert_eq!(extra(&unmatched), [two], "split off");
        let title_id = adoption.adopted[0].title_id.clone();
        let (live, title) = store
            .call(move |c| {
                Ok((
                    media_file::on_disk(c, &part_id)?,
                    want::title(c, &title_id)?,
                ))
            })
            .await
            .unwrap();
        let live = live.unwrap();
        assert_eq!((live.path.as_str(), live.bytes), (one, 700));
        assert_eq!(title.profile_id, Some(ProfileId::new("hd")));
    }

    #[tokio::test]
    async fn a_scan_after_a_restart_finds_the_same_files_known() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        touch(
            &media_path,
            "Dune (2021)/Dune (2021) [Bluray-1080p].mkv",
            2000,
        );
        touch(&media_path, "Fargo/Season 01/Fargo.S01E01E02.720p.mkv", 900);
        touch(&media_path, "Fargo/Season 01/Fargo.S01E03.720p.mkv", 450);
        touch(&media_path, "Home Videos/birthday.mp4", 100);
        let bus = EventBus::default();
        let files = |store: Store, adopted: Vec<Adopted>| async move {
            store
                .call(move |connection| {
                    let mut files = Vec::new();
                    for adopted in adopted {
                        files.extend(media_file::live(connection, &adopted.part_id)?);
                    }
                    Ok(files)
                })
                .await
                .unwrap()
        };

        let store = store_in(dir.path());
        let (first, unmatched) = scan(&store, &bus, &media_path).await;
        assert_eq!(first.adopted.len(), 4, "a film and three episodes");
        let before = files(store.clone(), first.adopted.clone()).await;
        drop(store);

        let store = store_in(dir.path());
        let (again, unmatched_again) = scan(&store, &bus, &media_path).await;
        assert!(again.adopted.is_empty(), "{:?}", again.adopted);
        assert_eq!(again.known, 3, "one per file");
        assert_eq!(unmatched_again, unmatched);
        assert_eq!(files(store, first.adopted).await, before);
    }

    /// Holds each read until the test lets one go.
    #[derive(Clone)]
    struct Gated {
        reading: Arc<tokio::sync::Notify>,
        gate: Arc<tokio::sync::Semaphore>,
    }

    impl ContainerReader for Gated {
        fn read<'a>(
            &'a self,
            _: &'a Path,
        ) -> std::pin::Pin<
            Box<dyn Future<Output = Result<Option<Container>, ReadFailure>> + Send + 'a>,
        > {
            Box::pin(async move {
                self.reading.notify_one();
                self.gate.acquire().await.unwrap().forget();
                Ok(None)
            })
        }
    }

    /// A page opened mid-scan reads that the scan runs, whichever clone of the one
    /// scan (the Schedule's, a call's) started it.
    #[tokio::test(start_paused = true)]
    async fn media_path_list_says_a_media_path_is_scanning_until_its_scan_ends() {
        use bowerbird_core::{CallContext, Caller, NoInput};

        use crate::media_path_storage::MediaPathList;

        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        touch(
            &media_path,
            "Paper Lanterns (2019)/Paper Lanterns (2019).mkv",
            2000,
        );
        let store = store_in(dir.path());
        let gated = Gated {
            reading: Arc::default(),
            gate: Arc::new(tokio::sync::Semaphore::new(0)),
        };
        let scan = scanner(&store, &[("media", media_path)], gated.clone());
        let list = MediaPathList {
            store: store.clone(),
            library_config: scan.library_config.clone(),
            statting: Default::default(),
            remove_refused_of: bowerbird_wants::testing::no_remove_refused(),
            scanning: scan.scanning(),
            copy_checks: scan.copy_checks().clone(),
        };
        let listed = || async {
            let context = CallContext {
                caller: Caller::User(bowerbird_core::id::UserId::generate()),
            };
            list.call(context, NoInput {}).await.unwrap()
        };
        assert!(!listed().await.status("media").scanning, "no scan yet");

        let schedules = scan.clone();
        let running =
            tokio::spawn(async move { schedules.scan(LibraryScanInput::default()).await });
        gated.reading.notified().await;
        let during = listed().await;
        assert!(during.status("media").scanning, "{during:?}");
        assert!(during.status("media").last_scan.is_none());

        gated.gate.add_permits(1);
        running.await.unwrap().unwrap();
        let after = listed().await;
        assert!(!after.status("media").scanning, "{after:?}");
        assert!(after.status("media").last_scan.is_some());
    }

    /// The total comes once every folder is listed, then each file the scan is done with counts.
    #[tokio::test(start_paused = true)]
    async fn a_scan_counts_the_files_it_is_done_with_against_all_it_found() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        for name in ["Paper Lanterns", "Salt Meridian", "Tin Harbor"] {
            touch(
                &media_path,
                &format!("{name} (2019)/{name} (2019).mkv"),
                2000,
            );
        }
        let store = store_in(dir.path());
        let gated = Gated {
            reading: Arc::default(),
            gate: Arc::new(tokio::sync::Semaphore::new(0)),
        };
        let scan = scanner(&store, &[("media", media_path)], gated.clone());
        let mut nudges = scan.bus.subscribe_nudges();
        let (progress, id) = (scan.scanning(), MediaPathId::new("media"));
        assert_eq!(progress.progress(&id), None, "no scan yet");

        let scans = scan.clone();
        let running = tokio::spawn(async move { scans.scan(LibraryScanInput::default()).await });
        for done in 0..3 {
            gated.reading.notified().await;
            let now = progress.progress(&id);
            let expected = ScanProgress {
                files: 3,
                done: Some(done),
            };
            assert_eq!(now, Some(expected));
            gated.gate.add_permits(1);
        }
        running.await.unwrap().unwrap();
        assert_eq!(progress.progress(&id), None, "the scan ended");

        let mut sent = Vec::new();
        while let Ok(nudge) = nudges.try_recv() {
            if let Nudge::ScanProgress { files, done, .. } = nudge {
                sent.push((files, done));
            }
        }
        assert_eq!(sent.first(), Some(&(0, None)), "no total while it lists");
        let total = sent.iter().find(|(_, done)| done.is_some());
        assert_eq!(
            total,
            Some(&(3, Some(0))),
            "the total as soon as it is known"
        );
        assert_eq!(
            sent.last(),
            Some(&(3, Some(3))),
            "the last count, however quick"
        );
    }

    /// A path a scan passed while it was ignored is listed again, with that scan's
    /// reason and counted, as soon as the ignore is taken back: no scan runs in between.
    #[tokio::test]
    async fn an_ignore_taken_back_lists_what_the_last_scan_found_at_once() {
        use crate::unmatched::{LibraryIgnore, LibraryIgnoreInput};
        use bowerbird_core::{CallContext, Caller};

        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        touch(&media_path, "Heimvideos/2019/strand.mkv", 2000);
        touch(&media_path, "notizen.mkv", 2000);
        let store = store_in(dir.path());
        let scanner = scanner(&store, &[("media", media_path)], Tagged(BTreeMap::new()));
        let media = MediaPathId::new("media");
        let context = || CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let ignore = LibraryIgnore {
            store: store.clone(),
            bus: EventBus::default(),
            library_config: scanner.library_config.clone(),
        };
        let call = |undo: bool| {
            let input = LibraryIgnoreInput {
                media_path_id: media.clone(),
                path: LibraryPath::new("Heimvideos"),
                undo,
            };
            ignore.call(context(), input)
        };
        let listed = || async {
            let listed = LibraryUnmatched::bare(&store)
                .call(context(), LibraryUnmatchedInput::default())
                .await
                .unwrap();
            let paths: Vec<_> = listed
                .page
                .items
                .iter()
                .map(|u| (u.path.to_string(), u.reason))
                .collect();
            (
                paths,
                listed.waiting,
                listed.media_paths.get(&media).copied(),
            )
        };
        let first = scanner
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        let found = listed().await;
        assert_eq!(first.media_paths[&media].unmatched, 2, "{found:?}");

        call(false).await.unwrap();
        let scanned = scanner
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        let scanned = &scanned.media_paths[&media];
        assert_eq!(scanned.unmatched, 1, "the ignored folder is not counted");
        let (paths, waiting, counted) = listed().await;
        assert_eq!(paths.len(), 1, "{paths:?}");
        assert_eq!((waiting, counted), (1, Some(1)));

        call(true).await.unwrap();
        assert_eq!(
            listed().await,
            found,
            "as the scan before the ignore listed them"
        );
    }

    /// A film and a show a scan passed only because they were ignored are listed for
    /// import as soon as the ignore is taken back, with no scan.
    #[tokio::test]
    async fn an_ignore_taken_back_lists_what_a_scan_would_adopt_at_once() {
        use crate::unmatched::{LibraryIgnore, LibraryIgnoreInput};
        use bowerbird_core::{CallContext, Caller};

        let film = "Strandtag (2019)/Strandtag (2019) [WEBDL-1080p].mkv";
        let episode = "Gartenzeit/Season 01/Gartenzeit.S01E01.720p.mkv";
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("media");
        touch(&media_path, film, 2000);
        touch(&media_path, episode, 900);
        let store = store_in(dir.path());
        let scanner = scanner(&store, &[("media", media_path)], Tagged(BTreeMap::new()));
        let media = MediaPathId::new("media");
        let context = || CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let ignore = LibraryIgnore {
            store: store.clone(),
            bus: EventBus::default(),
            library_config: scanner.library_config.clone(),
        };
        let call = |path: &str, undo: bool| {
            let input = LibraryIgnoreInput {
                media_path_id: media.clone(),
                path: LibraryPath::new(path),
                undo,
            };
            ignore.call(context(), input)
        };
        let listed = || async {
            let listed = LibraryUnmatched::bare(&store)
                .call(context(), LibraryUnmatchedInput::default())
                .await
                .unwrap();
            let paths: Vec<_> = listed
                .page
                .items
                .iter()
                .map(|u| (u.path.to_string(), u.reason))
                .collect();
            (paths, listed.waiting)
        };
        let scan = || scanner.scan_taking(LibraryScanInput::default());
        let show = "Gartenzeit".to_owned();

        call("Strandtag (2019)", false).await.unwrap();
        call(&show, false).await.unwrap();
        let passed = scan().await.unwrap();
        assert_eq!(passed.media_paths[&media].adopted, 0);
        assert_eq!(listed().await, (vec![], 0));

        call("Strandtag (2019)", true).await.unwrap();
        call(&show, true).await.unwrap();
        let found = |path: &str| (path.to_owned(), Unmatchable::NotImported);
        assert_eq!(listed().await, (vec![found(&show), found(film)], 2));

        let adopted = scan().await.unwrap();
        assert_eq!(adopted.media_paths[&media].adopted, 2);
        assert_eq!(listed().await, (vec![], 0));

        // A second copy keeps the reason its last scan gave, not `not_imported`.
        let copy = "Strandtag (2019) Kopie/Strandtag (2019) [HDTV-720p].mkv";
        touch(dir.path().join("media").as_path(), copy, 1500);
        scan().await.unwrap();
        let second = vec![(copy.to_owned(), Unmatchable::ExtraVideo)];
        assert_eq!(listed().await.0, second);
        call("Strandtag (2019) Kopie", false).await.unwrap();
        scan().await.unwrap();
        call("Strandtag (2019) Kopie", true).await.unwrap();
        assert_eq!(listed().await.0, second);
    }

    /// A folder removed as a Media path and added again under a new id keeps its films
    /// and its ignores, and lists none of its films' own files as a second video.
    #[tokio::test]
    async fn a_folder_added_again_under_a_new_id_keeps_its_files_and_ignores() {
        use crate::unmatched::{LibraryIgnore, LibraryIgnoreInput};
        use bowerbird_core::{CallContext, Caller};

        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("movies");
        let films = [
            "Amber Ridge (2019)/Amber Ridge (2019) [WEBDL-1080p].mkv",
            "Copper Lane (2004)/Copper Lane (2004) [Bluray-1080p].mkv",
        ];
        for film in films {
            touch(&folder, film, 2000);
        }
        touch(&folder, "Home videos/beach.mkv", 2000);
        let store = store_in(dir.path());
        let before = scanner(
            &store,
            &[("library", folder.clone())],
            Tagged(BTreeMap::new()),
        );
        let library = MediaPathId::new("library");
        let first = before
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        assert_eq!(first.media_paths[&library].adopted, 2);
        let context = || CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        LibraryIgnore {
            store: store.clone(),
            bus: EventBus::default(),
            library_config: before.library_config.clone(),
        }
        .call(
            context(),
            LibraryIgnoreInput {
                media_path_id: library.clone(),
                path: LibraryPath::new("Home videos"),
                undo: false,
            },
        )
        .await
        .unwrap();

        let after = scanner(&store, &[("films", folder)], Tagged(BTreeMap::new()));
        let films_id = MediaPathId::new("films");
        let again = after
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        let again = &again.media_paths[&films_id];
        assert_eq!((again.adopted, again.known), (0, 2), "{again:?}");
        assert_eq!(again.unmatched, 0, "{again:?}");

        let listed = LibraryUnmatched::bare(&store)
            .call(context(), LibraryUnmatchedInput::default())
            .await
            .unwrap();
        assert_eq!(listed.page.total, 0, "{listed:?}");
        assert_eq!(
            listed.ignored,
            BTreeMap::from([(films_id.clone(), vec![LibraryPath::new("Home videos")])])
        );
        let (held, live) = store
            .call(move |connection| {
                Ok((
                    media_file::live_files_by_media_path(connection)?,
                    media_file::live_paths(connection, &films_id)?,
                ))
            })
            .await
            .unwrap();
        assert_eq!(held.len(), 1, "every file under the new id: {held:?}");
        let mut live: Vec<_> = live.iter().map(LibraryPath::as_str).collect();
        live.sort_unstable();
        assert_eq!(live, films);
    }

    /// A Title a person placed on a folder stays placed there when the folder is added
    /// again as a Media path under a new id, though the new id goes last.
    #[tokio::test]
    async fn a_folder_added_again_under_a_new_id_keeps_its_titles_picks() {
        use crate::media_path_choice::MediaPathReason;
        use crate::operations::{TitleExplainPlacement, TitleExplainPlacementInput};
        use bowerbird_core::{CallContext, Caller};

        let dir = tempfile::tempdir().unwrap();
        let (main, vault) = (dir.path().join("main"), dir.path().join("vault"));
        touch(
            &main,
            "Amber Ridge (2019)/Amber Ridge (2019) [WEBDL-1080p].mkv",
            2000,
        );
        touch(
            &vault,
            "Copper Lane (2004)/Copper Lane (2004) [Bluray-1080p].mkv",
            2000,
        );
        let store = store_in(dir.path());
        let placing = |second: &str| {
            scanner_placing(
                &store,
                &[
                    ("main", main.clone(), vec![Kind::Film]),
                    (second, vault.clone(), vec![Kind::Film]),
                ],
                Tagged(BTreeMap::new()),
            )
        };
        let wanted = store
            .call(|connection| {
                let input = NewWant {
                    kind: Kind::Film,
                    name: "Cedar Hollow".into(),
                    year: Some(2011),
                    ids: ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                };
                let picked = want::Picked {
                    media_path_id: Some(MediaPathId::new("vault")),
                    ..want::Picked::default()
                };
                let (placeable, adopts) = (want::all_placeable(), want::adopts_nothing());
                want::add_picked(
                    connection,
                    &EventBus::default(),
                    input,
                    &picked,
                    &placeable,
                    &adopts,
                    "local",
                )
            })
            .await
            .unwrap();
        let explain = |scan: &LibraryScan| {
            let explain = TitleExplainPlacement {
                store: store.clone(),
                library_config: scan.library_config.clone(),
            };
            let title_id = wanted.title.id.clone();
            async move {
                let context = CallContext {
                    caller: Caller::User(bowerbird_core::id::UserId::generate()),
                };
                let choice = explain
                    .call(context, TitleExplainPlacementInput { title_id })
                    .await
                    .unwrap()
                    .choice
                    .unwrap();
                (choice.media_path_id, choice.reason)
            }
        };

        let before = placing("vault");
        before
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        assert_eq!(
            explain(&before).await,
            (MediaPathId::new("vault"), MediaPathReason::Picked)
        );

        let after = placing("archive");
        after
            .scan_taking(LibraryScanInput::default())
            .await
            .unwrap();
        assert_eq!(
            explain(&after).await,
            (MediaPathId::new("archive"), MediaPathReason::Picked)
        );
    }

    /// A scan that changes nothing runs as many statements reading Warnings, Titles
    /// and Parts with 9 open `file_incomplete` as with 3; reading each one held the store for
    /// seconds with 10,000 open.
    #[tokio::test]
    async fn a_scan_reads_no_warning_title_or_part_per_open_warning() {
        let mut counts = Vec::new();
        for episodes in [3, 9] {
            let dir = tempfile::tempdir().unwrap();
            let media_path = dir.path().join("media");
            for episode in 1..=episodes {
                let file = format!("Made Up Show/Season 01/Made Up Show S01E{episode:02}.mkv");
                touch(&media_path, &file, 900);
            }
            let store = store_in(dir.path());
            record(&store, &media_path).await;
            forget_headers_read(&store).await;
            let reader = Counted::default();
            *reader.finds.lock().unwrap() = Finds::Unparsed;
            opens(&store, &media_path, &reader).await;
            opens(&store, &media_path, &reader).await;
            let warned = open_warnings(&store).await;
            assert_eq!(warned.len(), episodes);

            let reads = Arc::new(Mutex::new(0));
            let counted = reads.clone();
            store
                .call(move |connection| {
                    connection.trace_v2(
                        rusqlite::trace::TraceEventCodes::SQLITE_TRACE_STMT,
                        Some(move |event: rusqlite::trace::TraceEvent<'_>| {
                            if let rusqlite::trace::TraceEvent::Stmt(statement, _) = event {
                                let sql = statement.sql();
                                let read = ["FROM warning", "FROM title", "FROM part"]
                                    .iter()
                                    .any(|table| sql.contains(table));
                                *counted.lock().unwrap() += usize::from(read);
                            }
                        }),
                    )?;
                    Ok(())
                })
                .await
                .unwrap();
            opens(&store, &media_path, &reader).await;
            counts.push(*reads.lock().unwrap());
            assert_eq!(
                open_warnings(&store).await,
                warned,
                "the scan changed nothing"
            );
        }
        assert_eq!(counts[0], counts[1], "{counts:?}");
    }

    async fn unmatched_now(scanner: &LibraryScan) -> LibraryUnmatchedOutput {
        let facts_of: FactsOf = Arc::new(|_, _, _| Ok(None));
        let caller = bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate());
        (scanner.unmatched(&facts_of))
            .call(CallContext { caller }, LibraryUnmatchedInput::default())
            .await
            .unwrap()
    }

    /// What the Import tab lists: Media path, path and reason.
    async fn import_tab(scanner: &LibraryScan) -> Vec<(String, String, &'static str)> {
        (unmatched_now(scanner).await.page.items.into_iter())
            .map(|row| {
                let id = row.media_path_id.to_string();
                (id, row.path.to_string(), row.reason.as_str())
            })
            .collect()
    }

    fn link(from: &Path, to: &Path) {
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::hard_link(from, to).unwrap();
    }

    const SEVERANCE: &str = "Severance (2022)/Season 01/Severance S01E01.mkv";
    const RELEASE: &str = "Severance S01 2160p WEB-DL x265-GRP";

    /// A download folder added as a Media path beside the shows: a hard link of a held file is on no
    /// list, whatever its folder or name says, a copy of its own is a second copy, and an episode
    /// nobody holds still waits under its folder.
    #[tokio::test]
    async fn a_hard_link_of_a_held_file_is_not_listed_and_a_copy_is_a_second_copy() {
        let dir = tempfile::tempdir().unwrap();
        let [shows, downloads] = ["shows", "downloads"].map(|name| dir.path().join(name));
        touch(&shows, SEVERANCE, 2000);
        let store = store_in(dir.path());
        let nothing = || Tagged(BTreeMap::new());
        let alone = scanner(&store, &[("shows", shows.clone())], nothing());
        (alone.scan_taking(LibraryScanInput::default()).await).unwrap();

        let held = shows.join(SEVERANCE);
        for path in [
            &format!("{RELEASE}/Severance.S01E01.2160p.WEB-DL.x265-GRP.mkv"),
            "Severance.S01E01.2160p.WEB-DL.x265-GRP.mkv",
            "clips/one.mkv",
        ] {
            link(&held, &downloads.join(path));
        }
        let copy = "Severance S01 1080p WEB-DL x264-TWO/Severance.S01E01.1080p.mkv";
        touch(&downloads, copy, 2000);
        let two = [
            "Severance S02 1080p WEB-DL x264-TWO/Severance.S02E01.1080p.mkv",
            // Another show's file in a folder that names this one.
            "Severance S01 720p WEB-DL x264-TWO/Fargo.S01E01.720p.mkv",
        ];
        for path in two {
            touch(&downloads, path, 2000);
        }
        let both = [("shows", shows), ("downloads", downloads)];
        let both = scanner(&store, &both, nothing());
        both.scan(LibraryScanInput::default()).await.unwrap();
        let row = |path: &str, reason| ("downloads".to_owned(), path.to_owned(), reason);
        let folder = |path: &str| path.split('/').next().unwrap_or_default().to_owned();
        assert_eq!(
            import_tab(&both).await,
            [
                row(copy, "extra_video"),
                row(&folder(two[1]), "not_imported"),
                row(&folder(two[0]), "not_imported"),
            ]
        );
    }

    /// The download folder is scanned before the show's own file is taken in, by a scan or by a
    /// person: its hard link leaves the list then.
    #[tokio::test]
    async fn a_listed_hard_link_leaves_the_list_once_its_file_is_held() {
        use crate::unmatched::{LibraryAdopt, LibraryAdoptInput};
        let dir = tempfile::tempdir().unwrap();
        let [shows, downloads] = ["shows", "downloads"].map(|name| dir.path().join(name));
        touch(&shows, SEVERANCE, 2000);
        let film = "Heat (1995)/Heat (1995).mkv";
        touch(&shows, film, 3000);
        let release = downloads.join(RELEASE).join("Severance.S01E01.2160p.mkv");
        link(&shows.join(SEVERANCE), &release);
        link(
            &shows.join(film),
            &downloads.join("Heat 1995 1080p-GRP/Heat.1995.mkv"),
        );
        let store = store_in(dir.path());
        let paths = [("downloads", downloads), ("shows", shows)];
        let scanner = scanner(&store, &paths, Tagged(BTreeMap::new()));
        scanner.scan(LibraryScanInput::default()).await.unwrap();
        assert_eq!(import_tab(&scanner).await.len(), 4, "nothing is held");

        let make = |c: &mut Connection| {
            want::title_for(
                c,
                Kind::Show,
                "Severance",
                Some(2022),
                &ExternalIds::default(),
            )?;
            Ok(())
        };
        store.call(make).await.unwrap();
        let of_shows = LibraryScanInput {
            media_path_id: Some(MediaPathId::new("shows")),
            ..LibraryScanInput::default()
        };
        scanner.scan(of_shows).await.unwrap();
        let left = |rows: Vec<(String, String, &'static str)>| -> Vec<String> {
            rows.into_iter().map(|(_, path, _)| path).collect()
        };
        let linked = "Heat 1995 1080p-GRP/Heat.1995.mkv";
        assert_eq!(left(import_tab(&scanner).await), [linked, film], "a scan");

        for (id, path) in [("shows", film), ("downloads", linked)] {
            let adopt = LibraryAdopt {
                store: store.clone(),
                bus: EventBus::default(),
                library_config: scanner.library_config.clone(),
                profiles: shipped(),
                reader: scanner.reader(),
            };
            let input = LibraryAdoptInput {
                media_path_id: MediaPathId::new(id),
                path: LibraryPath::new(path),
                profile_id: ProfileId::new("any"),
                kind: Kind::Film,
                name: "Heat".into(),
                year: Some(1995),
                ids: ExternalIds::default(),
                episode: None,
                seasons: None,
                new_episodes: None,
            };
            let context = CallContext {
                caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
            };
            adopt.call(context, input).await.unwrap();
            assert_eq!(
                left(import_tab(&scanner).await),
                Vec::<String>::new(),
                "a person: {id}"
            );
        }
    }

    /// The download folder's file was taken in first and that Media path removed: the next scan
    /// of the shows holds the same file where it lies there.
    #[tokio::test]
    async fn a_file_held_in_a_removed_media_path_is_held_at_its_hard_link() {
        let dir = tempfile::tempdir().unwrap();
        let [shows, downloads] = ["shows", "downloads"].map(|name| dir.path().join(name));
        touch(&downloads, SEVERANCE, 2000);
        link(&downloads.join(SEVERANCE), &shows.join(SEVERANCE));
        let store = store_in(dir.path());
        let first = scanner(&store, &[("downloads", downloads)], Tagged(BTreeMap::new()));
        (first.scan_taking(LibraryScanInput::default()).await).unwrap();
        let after = scanner(&store, &[("shows", shows)], Tagged(BTreeMap::new()));
        after.scan(LibraryScanInput::default()).await.unwrap();
        assert_eq!(import_tab(&after).await, []);
        let held = (store
            .call(|c| media_file::live_files_by_media_path(c))
            .await)
            .unwrap();
        let held: Vec<_> = held.keys().map(MediaPathId::as_str).collect();
        assert_eq!(held, ["shows"]);
    }

    /// A Media path moved while its old folder is refused: the open Warning names the new one.
    #[tokio::test]
    async fn a_refusal_at_a_new_folder_replaces_the_warning_of_the_old_one() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path());
        for name in ["old", "new"] {
            let folder = dir.path().join(name);
            let scan = scanner(
                &store,
                &[("films", folder.clone())],
                Tagged(BTreeMap::new()),
            );
            for _ in 0..2 {
                (scan.scan(LibraryScanInput::default()).await).unwrap_err();
            }
            let open = open_warnings(&store).await;
            assert_eq!(open.len(), 1, "{name}");
            let says = &open[0].message;
            assert!(says.contains(&folder.display().to_string()), "{says}");
        }
    }

    /// A scan of a Media path removed meanwhile, that then finds no folder or fails, warns of
    /// nothing.
    #[tokio::test]
    async fn a_removed_media_paths_scan_keeps_no_refusal() {
        let dir = tempfile::tempdir().unwrap();
        let films = dir.path().join("films");
        fs::create_dir_all(&films).unwrap();
        let store = store_in(dir.path());
        let scan = scanner(&store, &[("films", films)], Tagged(BTreeMap::new()));
        let gone: Library = serde_json::from_value(serde_json::json!({
            "media_paths": [{"id": "gone", "path": dir.path().join("gone"), "films": true}],
        }))
        .unwrap();
        let gone = &gone.media_paths[0];
        let absent = (scan
            .scan_media_path(
                gone,
                ScanOptions::default(),
                HashSet::new(),
                Progress::default(),
            )
            .await)
            .unwrap_err();
        assert!(matches!(absent, Stopped::Recorded(_)), "{absent:?}");
        let failed = ScanRefusal::overlap("inside another".into());
        (scan.record_refusal(&gone.id, gone.path.clone(), &failed)).await;
        assert_eq!(open_warnings(&store).await.len(), 0);
    }

    /// Takes a Media path out of the Library while the scan reads its first file.
    struct RemoveOnRead(tokio::sync::watch::Sender<Libraries>, Libraries);

    type Libraries = Arc<BTreeMap<bowerbird_core::id::LibraryId, Library>>;

    impl ContainerReader for RemoveOnRead {
        fn read<'a>(
            &'a self,
            _: &'a Path,
        ) -> std::pin::Pin<
            Box<dyn Future<Output = Result<Option<Container>, ReadFailure>> + Send + 'a>,
        > {
            self.0.send_replace(self.1.clone());
            Box::pin(async { Ok(None) })
        }
    }

    /// Nothing of a removed Media path waits on anyone: not what its scan listed, not what a person
    /// ignored there, no Warning, and not what a scan still running then would list.
    #[tokio::test]
    async fn a_removed_media_path_leaves_nothing_on_the_import_tab() {
        let dir = tempfile::tempdir().unwrap();
        let [films, more] = ["films", "more"].map(|name| dir.path().join(name));
        touch(&films, "Dune (2021)/Dune (2021).mkv", 2000);
        touch(&more, "Heat (1995)/Heat (1995).mkv", 3000);
        let store = store_in(dir.path());
        let both = [("films", films.clone()), ("more", more)];
        let nothing = || Tagged(BTreeMap::new());
        let before = scanner(&store, &both, nothing());
        before.scan(LibraryScanInput::default()).await.unwrap();
        let ignore = "INSERT INTO library_ignored (media_path_id, path) VALUES ('more', 'x')";
        store.call(|c| Ok(c.execute(ignore, [])?)).await.unwrap();
        assert_eq!(import_tab(&before).await.len(), 2);

        let after = scanner(&store, &[("films", films)], nothing());
        after.close_gone_media_paths().await;
        let dune = "Dune (2021)/Dune (2021).mkv".to_owned();
        let left = [("films".to_owned(), dune, "not_imported")];
        assert_eq!(import_tab(&after).await, left);
        let named = "SELECT group_concat(body) FROM warning WHERE json_extract(body, '$.kind')
             = 'not_imported' AND json_extract(body, '$.closed_at') IS NULL";
        let named: String = (store
            .call(|c| Ok(c.query_row(named, [], |row| row.get(0))?))
            .await)
            .unwrap();
        assert!(named.contains("Dune") && !named.contains("Heat"), "{named}");
        assert_eq!(unmatched_now(&after).await.ignored, BTreeMap::new());

        let (config, receiver) = tokio::sync::watch::channel(Arc::default());
        config.send_replace(before.library_config.config().borrow().clone());
        let without = after.library_config.config().borrow().clone();
        let running = LibraryScan::new(
            store.clone(),
            EventBus::default(),
            LibraryConfig::new(receiver),
            Arc::new(RemoveOnRead(config, without)),
        );
        let of_more = LibraryScanInput {
            media_path_id: Some(MediaPathId::new("more")),
            ..LibraryScanInput::default()
        };
        running.scan(of_more).await.unwrap_err();
        assert_eq!(
            import_tab(&running).await,
            left,
            "removed while it is scanned"
        );
        assert_eq!(open_warnings(&store).await.len(), 1, "no refusal is raised");
    }
}

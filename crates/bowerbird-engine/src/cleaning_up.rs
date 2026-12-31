//! Deleting what is approved for cleanup when room is needed (BEHAVIORS.md 5.56): the look that
//! picks one film or season, and the Task that deletes it. What a mark is:
//! `bowerbird_wants::cleanup`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::id::{MediaPathId, TitleId};
use bowerbird_core::plugin::Placer;
use bowerbird_core::store::{StoreError, event_log};
use bowerbird_core::{CleanupReason, Event, LibraryPath, LoggedEvent, Nudge, SizePer, Word, date};
use bowerbird_library::guard;
use bowerbird_library::media_file;
use bowerbird_wants::cleaned_up::{self, Deletion};
use bowerbird_wants::cleanup::{self, Approved, NotDeleted, Pending, Unit};
use bowerbird_wants::want;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Map;

use crate::engine::{ClearedFiles, Engine, PartsToClear, Room, let_go, parts_to_clear};
use crate::job;
use crate::task::{self, OWN, TaskChange, TaskRecord};

pub(crate) const TITLE_CLEAN_UP: &str = "title.clean_up";
pub(crate) const SEASON_CLEAN_UP: &str = "season.clean_up";

/// Why a Media path needs room.
struct Need {
    path: PathBuf,
    reason: CleanupReason,
    /// The bytes free at which it no longer does.
    enough: u64,
}

/// The Media paths that need room.
type Short = BTreeMap<MediaPathId, Need>;

/// What is approved and stays while room is needed or its Media path is not loaded, and the limit it was held against, as the
/// last look found them. Not stored: the next look finds them again.
#[derive(Default, PartialEq)]
pub(crate) struct LastLook {
    passed: BTreeMap<Unit, NotDeleted>,
    limit: Option<LimitUsed>,
}

/// How much of `cleanup.delete_at_most` is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
pub struct LimitUsed {
    /// Deleted in the last day or week, whichever `at_most` counts.
    pub bytes: u64,
    /// `cleanup.delete_at_most`.
    pub at_most: SizePer,
}

/// What a look or a Task judges by, read just before its transaction.
struct Now {
    short: Short,
    /// The Media paths whose free space could be read.
    read: BTreeSet<MediaPathId>,
    limit: SizePer,
    at: i64,
    placer: Arc<dyn Placer>,
}

impl Engine {
    /// One look: while a Media path needs room, queues one Task that deletes what was added first
    /// of what is approved. None while one is queued or running, so free space is read again
    /// before the next. A delete that frees nothing, as of a file that still seeds, does not stop
    /// it: `cleanup.delete_at_most` does.
    pub async fn clean_up(&self) -> Result<(), StoreError> {
        let idle = (self.inner.store)
            .call(|c| Ok(cleanup::approved(c)?.is_empty() && cleaned_up::all(c)?.is_empty()))
            .await?;
        if idle {
            // No disk is read for nothing.
            self.set_last_look(LastLook::default());
            return Ok(());
        }
        let now = self.cleanup_now().await?;
        // Shadow deletes no files: the look writes nothing, and only notes that it holds them.
        if self.inner.mode.is_shadow() {
            let held = (self.inner.store)
                .read(move |c| {
                    let mut approved = cleanup::approved(c)?;
                    approved.retain(|one| now.reason(one).is_some());
                    Ok(approved)
                })
                .await?;
            self.set_last_look(LastLook {
                passed: (held.into_iter())
                    .map(|one| (one.unit, NotDeleted::Shadow))
                    .collect(),
                limit: None,
            });
            return Ok(());
        }
        let (engine, kinds) = (self.clone(), self.kinds());
        let looked = (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                if task::has_open(&transaction, &[TITLE_CLEAN_UP, SEASON_CLEAN_UP])? {
                    return Ok(None);
                }
                let logged = engine.end_cut_short(&transaction)?;
                cleaned_up::prune(&transaction, now.at)?;
                let mut passed = BTreeMap::new();
                let mut queued = false;
                let limit = now.limit_used(&cleaned_up::all(&transaction)?);
                let approved = cleanup::approved(&transaction)?;
                let next =
                    engine.next_to_delete(&transaction, &approved, &now, limit, &mut passed)?;
                if let Some((one, _)) = next {
                    let task = TaskRecord::new(change_of(&one.unit), OWN);
                    queued = !task::queue_in(&transaction, &kinds, &[task])?.is_empty();
                }
                transaction.commit()?;
                for one in approved
                    .iter()
                    .filter(|one| !one.files.iter().all(|(id, _)| now.read.contains(id)))
                {
                    (passed.entry(one.unit.clone())).or_insert(NotDeleted::NotLoaded);
                }
                let limit = Some(limit);
                Ok(Some((logged, queued, LastLook { passed, limit })))
            })
            .await?;
        let Some((logged, queued, look)) = looked else {
            return Ok(());
        };
        self.set_last_look(look);
        for event in logged {
            self.inner.bus.publish(event);
        }
        if queued {
            self.tasks_changed();
        }
        Ok(())
    }

    /// The Task: judges the unit again, as the look did, and deletes its files. `Ok` with
    /// "Nothing to do" where it is kept, there is room, or the limit is used up by now; an error
    /// names the files that did not go.
    pub(crate) async fn clean_up_unit(&self, unit: Unit) -> Result<Option<String>, String> {
        let nothing = Ok(Some("Nothing to do".to_owned()));
        // Queued in Active, and Shadow is on since.
        if self.inner.mode.is_shadow() {
            return Err("Shadow deletes no files".to_owned());
        }
        (self.find_moved(&unit.title_id, true).await).map_err(|error| error.message)?;
        let folders = (self.folders_of(&unit).await).map_err(|error| error.to_string())?;
        // Something else may have deleted there, or a restart came before the second one.
        self.settle(folders.clone()).await;
        let now = (self.cleanup_now().await).map_err(|error| error.to_string())?;
        let engine = self.clone();
        let done = (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let mut logged = engine.end_cut_short(&transaction)?;
                transaction.commit()?;
                let transaction = c.transaction()?;
                let limit = now.limit_used(&cleaned_up::all(&transaction)?);
                let mut approved = cleanup::approved(&transaction)?;
                approved.retain(|one| one.unit == unit);
                let passed = &mut BTreeMap::new();
                let next = engine.next_to_delete(&transaction, &approved, &now, limit, passed)?;
                let Some((one, reason)) = next else {
                    return Ok((logged, false, Vec::new()));
                };
                let of = parts_to_clear(
                    &transaction,
                    &engine.inner.library_config,
                    &one.unit.title_id,
                    |part| part.season == one.unit.season,
                )?;
                let Ok(of) = of else {
                    // `next_to_delete` passes over what is not loaded.
                    return Ok((logged, false, Vec::new()));
                };
                let unselected = cleanup::unselect(&transaction, one, OWN)?;
                let ClearedFiles {
                    cleared,
                    bytes,
                    deleted,
                    kept,
                    ..
                } = let_go(&transaction, &one.unit.title_id, of)?;
                let files: Vec<(PathBuf, u64)> = deleted.into_iter().zip(bytes).collect();
                let mut deletion = Deletion {
                    title_id: one.unit.title_id.clone(),
                    season: one.unit.season,
                    at: now.at,
                    bytes: files.iter().map(|(_, bytes)| bytes).sum(),
                    reason,
                    files,
                    kept,
                    ended: false,
                };
                let id = cleaned_up::add(&transaction, &deletion)?;
                transaction.commit()?;
                logged.extend(unselected);
                let mut stayed = Vec::new();
                let files = std::mem::take(&mut deletion.files);
                for (cleared, (path, bytes)) in cleared.iter().zip(files) {
                    match guard::delete(cleared) {
                        Ok(true) => {
                            tracing::info!(path = %path.display(), "cleaned up a media file");
                            deletion.files.push((path, bytes));
                        }
                        // Something else took it since it was checked.
                        Ok(false) => {}
                        Err(error) => stayed.push(format!("{}: {error}", path.display())),
                    }
                }
                deletion.bytes = deletion.files.iter().map(|(_, bytes)| bytes).sum();
                deletion.kept.extend(stayed.iter().cloned());
                let transaction = c.transaction()?;
                logged.extend(engine.end_deletion(&transaction, id, deletion)?);
                transaction.commit()?;
                Ok((logged, true, stayed))
            })
            .await;
        let (logged, deleted, stayed) = done.map_err(|error| error.to_string())?;
        if deleted {
            self.settle(folders).await;
        }
        for event in logged {
            self.inner.bus.publish(event);
        }
        if !stayed.is_empty() {
            return Err(format!("not deleted: {}", stayed.join(", ")));
        }
        if deleted { Ok(None) } else { nothing }
    }

    /// The Media paths of the unit's files and the folders they are in: each can be a disk.
    async fn folders_of(&self, unit: &Unit) -> Result<BTreeSet<PathBuf>, StoreError> {
        let mut folders = BTreeSet::new();
        let Some(library) = self.inner.library_config.library() else {
            return Ok(folders);
        };
        let approved = self.inner.store.read(|c| cleanup::approved(c)).await?;
        let files = approved.iter().filter(|one| one.unit == *unit);
        for (id, path) in files.flat_map(|one| &one.files) {
            if let Some(at) = library.media_path(id) {
                folders.insert(folder_of(&at.path, path));
                folders.insert(at.path.clone());
            }
        }
        Ok(folders)
    }

    /// Has the disks of `folders` give back the room of what was deleted there, so the next read
    /// of their free space counts it and no film goes for room that is on its way.
    async fn settle(&self, folders: BTreeSet<PathBuf>) {
        let placer = self.inner.plugins.placer.clone();
        let settled = tokio::task::spawn_blocking(move || {
            folders.iter().for_each(|folder| placer.settle(folder));
        });
        if let Err(error) = settled.await {
            tracing::error!(%error, "settling the disks of what is cleaned up");
        }
    }

    /// The first of `approved` that may go now, and why room is needed for it.
    fn next_to_delete<'a>(
        &self,
        transaction: &Connection,
        approved: &'a [Approved],
        now: &Now,
        limit: LimitUsed,
        passed: &mut BTreeMap<Unit, NotDeleted>,
    ) -> Result<Option<(&'a Approved, CleanupReason)>, StoreError> {
        let on_short = approved.iter().filter(|one| now.reason(one).is_some());
        let stops = |one: &Approved| self.stops_cleanup(transaction, one);
        let limits = (limit.bytes, limit.at_most.size.bytes());
        let next = cleanup::next(on_short, limits, stops, passed)?;
        Ok(next.and_then(|one| Some((one, now.reason(one)?))))
    }

    /// Why the unit's files may not go now. Reads the disk.
    fn stops_cleanup(
        &self,
        transaction: &Connection,
        one: &Approved,
    ) -> Result<Option<NotDeleted>, StoreError> {
        let title_id = &one.unit.title_id;
        if cleanup::is_moving(transaction, &self.unplaceable_of(), &one.unit)? {
            return Ok(Some(NotDeleted::Moving));
        }
        let of = parts_to_clear(transaction, &self.inner.library_config, title_id, |part| {
            part.season == one.unit.season
        })?;
        let Ok(PartsToClear { files, shared, .. }) = of else {
            return Ok(Some(NotDeleted::NotLoaded));
        };
        let cleared = &files.cleared;
        Ok(if cleared.is_empty() {
            Some(match (files.kept.is_empty(), shared.is_empty()) {
                (false, _) => NotDeleted::Refused,
                (true, false) => NotDeleted::Shared,
                (true, true) => NotDeleted::NotFound,
            })
        } else if !(cleared.iter().zip(&files.bytes)).all(|(file, bytes)| file.has_size(*bytes)) {
            Some(NotDeleted::Changed)
        } else if !cleared.iter().all(guard::Cleared::is_deletable) {
            Some(NotDeleted::ReadOnly)
        } else {
            None
        })
    }

    async fn cleanup_now(&self) -> Result<Now, StoreError> {
        let settings = self.inner.cleanup.get();
        let (short, read) = (self.short_of_room(settings.free_space_below.bytes())).await?;
        Ok(Now {
            short,
            read,
            limit: settings.delete_at_most,
            at: date::now_seconds(),
            placer: self.inner.plugins.placer.clone(),
        })
    }

    /// The Media paths that need room: with less than `below` free, or too little for a Download
    /// that waits to be placed there or for a downloaded file that did not fit. By the free space
    /// of the Media path alone: a delete there gives no other folder room for certain. One whose
    /// free space cannot be read needs none, and is not in the second answer.
    async fn short_of_room(
        &self,
        below: u64,
    ) -> Result<(Short, BTreeSet<MediaPathId>), StoreError> {
        let mut short = Short::new();
        let Some(library) = self.inner.library_config.library() else {
            return Ok((short, BTreeSet::new()));
        };
        let placer = self.inner.plugins.placer.clone();
        let read = move |path: &Path| placer.free_bytes(path);
        let free = self.inner.statting.each(&library, read).await;
        let mut needs = |id: &MediaPathId, reason, enough| {
            if let (Some(at), Some(free)) = (library.media_path(id), free.get(id))
                && *free < enough
            {
                short.entry(id.clone()).or_insert_with(|| Need {
                    path: at.path.clone(),
                    reason,
                    enough,
                });
            }
        };
        for id in free.keys() {
            needs(id, CleanupReason::LowSpace, below);
        }
        let (waiting, kept) = (self.inner.store)
            .call(|c| Ok((job::waiting_for_room(c)?, job::kept_for_room(c)?)))
            .await?;
        if !waiting.is_empty() {
            let claims = Arc::new(self.claims(None).await);
            for waits in waiting {
                let room = self.room_for(&waits.title, (waits.bytes, 0), claims.clone());
                if let Room::Short(no_room) = room.await {
                    let reason = CleanupReason::NoRoomForDownload;
                    needs(&no_room.media_path_id, reason, no_room.needs);
                }
            }
        }
        for kept in kept {
            if let Ok((_, choice)) = self.choose_media_path(&kept.title).await {
                // It is tried again above `no_room`.
                let enough = kept.no_room.saturating_add(1);
                needs(&choice.media_path_id, CleanupReason::NoRoomToPlace, enough);
            }
        }
        Ok((short, free.into_keys().collect()))
    }

    /// Ends what a restart cut short between the commit that let files go and their delete: what
    /// is still on disk stays, for the next scan to take in, and the limit counts what went.
    fn end_cut_short(&self, transaction: &Connection) -> Result<Vec<LoggedEvent>, StoreError> {
        let mut logged = Vec::new();
        for (id, mut deletion) in cleaned_up::all(transaction)? {
            if deletion.ended {
                continue;
            }
            let files = std::mem::take(&mut deletion.files);
            for (path, bytes) in files {
                if is_gone(&path) {
                    deletion.files.push((path, bytes));
                } else {
                    let why = "Bowerbird stopped before it was deleted";
                    deletion.kept.push(format!("{}: {why}", path.display()));
                }
            }
            deletion.bytes = deletion.files.iter().map(|(_, bytes)| bytes).sum();
            logged.extend(self.end_deletion(transaction, id, deletion)?);
        }
        Ok(logged)
    }

    /// Logs what `deletion` took off the disk and what stays, and removes a Title it left with no file and
    /// nothing wanted.
    fn end_deletion(
        &self,
        transaction: &Connection,
        id: i64,
        deletion: Deletion,
    ) -> Result<Vec<LoggedEvent>, StoreError> {
        let ended = Deletion {
            files: Vec::new(),
            kept: Vec::new(),
            ended: true,
            ..deletion.clone()
        };
        cleaned_up::write(transaction, id, &ended)?;
        let mut logged = Vec::new();
        let whole = deletion.kept.is_empty() && !deletion.files.is_empty();
        let title_id = deletion.title_id.clone();
        if !deletion.files.is_empty() || !deletion.kept.is_empty() {
            let title = want::title(transaction, &title_id)?;
            let reason = Word::from(deletion.reason);
            let bytes = deletion.files.iter().map(|(_, bytes)| bytes).sum();
            let files = deletion.files.into_iter().map(|(path, _)| path).collect();
            let kept = deletion.kept;
            let event = match deletion.season {
                None => Event::TitleCleanedUp {
                    title,
                    files,
                    bytes,
                    kept,
                    reason,
                },
                Some(season) => Event::SeasonCleanedUp {
                    title,
                    season,
                    files,
                    bytes,
                    kept,
                    reason,
                },
            };
            logged.push(event_log::append(transaction, &event)?);
        }
        if whole {
            logged.extend(self.remove_emptied(transaction, &title_id)?);
        }
        Ok(logged)
    }

    /// Removes a film or show whose last file Cleanup has just deleted, when nothing more of it
    /// is wanted, as a person's Remove does: no List or scan brings it back.
    ///
    /// The one place Bowerbird removes a Title no person or agent asked it to: an exception to
    /// behavior principle B1. What is left is only metadata: no file, nothing wanted, and it
    /// would wait for a person to remove it. Never where a person deleted the files or unticked
    /// the seasons.
    fn remove_emptied(
        &self,
        transaction: &Connection,
        title_id: &TitleId,
    ) -> Result<Vec<LoggedEvent>, StoreError> {
        if want::title(transaction, title_id)?.removed
            || !media_file::live_of_title(transaction, title_id)?.is_empty()
            || !cleanup::wants_nothing(transaction, title_id)?
            || !want::moving(transaction, &self.unplaceable_of(), title_id)?.is_empty()
        {
            return Ok(Vec::new());
        }
        let (title, mut logged) = want::remove_title(transaction, title_id, OWN)?;
        // Its files are in the Event before.
        let event = Event::TitleRemoved {
            by: OWN.to_owned(),
            title,
            files_deleted: false,
            files: Vec::new(),
            kept: Vec::new(),
        };
        logged.push(event_log::append(transaction, &event)?);
        Ok(logged)
    }

    fn last_look(&self) -> std::sync::MutexGuard<'_, LastLook> {
        (self.inner.cleanup_look.lock()).unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn set_last_look(&self, look: LastLook) {
        if *self.last_look() == look {
            return;
        }
        *self.last_look() = look;
        self.inner.bus.nudge(Nudge::Cleanup);
    }

    /// Notes on each row why the last look left it, and answers how much of the limit was used.
    pub(crate) fn note_not_deleted(&self, pending: &mut [Pending]) -> Option<LimitUsed> {
        let LastLook { passed, limit } = &*self.last_look();
        for one in pending.iter_mut().filter(|one| one.approved_at.is_some()) {
            // A whole show's is that of the first of its seasons.
            let whole_show = one.season.is_none() && one.title.kind.is_show();
            one.not_deleted = (passed.iter())
                .find(|(unit, _)| {
                    unit.title_id == one.title.id && (whole_show || unit.season == one.season)
                })
                .map(|(_, why)| *why);
        }
        *limit
    }
}

impl Now {
    fn limit_used(&self, deletions: &[(i64, Deletion)]) -> LimitUsed {
        LimitUsed {
            bytes: cleaned_up::spent(deletions, self.limit.per, self.at),
            at_most: self.limit,
        }
    }

    /// Why room is needed where the unit is: each of its files is on a Media path that needs it,
    /// and the folder the file is in has too little as well. A disk mounted inside a Media path
    /// has room of its own, so a delete there gives the Media path none. Reads the disk.
    fn reason(&self, one: &Approved) -> Option<CleanupReason> {
        let mut reason = None;
        for (id, path) in &one.files {
            let need = self.short.get(id)?;
            if self.placer.free_bytes(&folder_of(&need.path, path))? >= need.enough {
                return None;
            }
            reason.get_or_insert(need.reason);
        }
        reason
    }
}

/// The folder of the file at `path` under the Media path at `top`, or the nearest above it that is
/// there.
fn folder_of(top: &Path, path: &LibraryPath) -> PathBuf {
    let file = top.join(path.as_str());
    (file.ancestors().skip(1))
        .take_while(|at| at.starts_with(top))
        .find(|at| !is_gone(at))
        .unwrap_or(top)
        .to_path_buf()
}

/// Whether nothing is at `path`. One that cannot be read may be there.
fn is_gone(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
}

fn change_of(unit: &Unit) -> TaskChange {
    let mut fields = Map::new();
    let kind = match unit.season {
        None => TITLE_CLEAN_UP,
        Some(season) => {
            fields.insert("season".into(), season.into());
            SEASON_CLEAN_UP
        }
    };
    TaskChange {
        kind: kind.to_owned(),
        title_id: Some(unit.title_id.clone()),
        fields,
    }
}

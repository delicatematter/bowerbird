//! Deleting what is approved for cleanup when room is needed (BEHAVIORS.md 5.56): the look that
//! picks one film or season, and the Task that deletes it. What a mark is:
//! `bowerbird_wants::cleanup`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::id::{MediaPathId, TitleId};
use bowerbird_core::store::{StoreError, event_log};
use bowerbird_core::{CleanupReason, Event, LoggedEvent, Nudge, SizePer, Word, date};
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

/// The Media paths that need room, each with why.
type Short = BTreeMap<MediaPathId, CleanupReason>;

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
            let approved = self.inner.store.read(|c| cleanup::approved(c)).await?;
            let held = approved.into_iter().filter(|one| now.reason(one).is_some());
            self.set_last_look(LastLook {
                passed: held.map(|one| (one.unit, NotDeleted::Shadow)).collect(),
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
                    .filter(|one| !one.media_paths.is_subset(&now.read))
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
        for event in logged {
            self.inner.bus.publish(event);
        }
        if !stayed.is_empty() {
            return Err(format!("not deleted: {}", stayed.join(", ")));
        }
        if deleted { Ok(None) } else { nothing }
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
        })
    }

    /// The Media paths with less than `below` free, those a Download that has no room would be
    /// saved or placed on, and those a downloaded file did not fit on. One whose free space
    /// cannot be read needs none, and is not in the second answer.
    async fn short_of_room(
        &self,
        below: u64,
    ) -> Result<(Short, BTreeSet<MediaPathId>), StoreError> {
        let mut short = Short::new();
        let Some(library) = self.inner.library_config.library() else {
            return Ok((short, BTreeSet::new()));
        };
        let placer = self.inner.plugins.placer.clone();
        let read = move |path: &std::path::Path| placer.free_bytes(path);
        let free = self.inner.statting.each(&library, read).await;
        let readable = free.keys().cloned().collect();
        for (id, free) in &free {
            if *free < below {
                short.insert(id.clone(), CleanupReason::LowSpace);
            }
        }
        let (waiting, kept) = (self.inner.store)
            .call(|c| Ok((job::waiting_for_room(c)?, job::kept_for_room(c)?)))
            .await?;
        let mut full: Vec<(PathBuf, CleanupReason)> = Vec::new();
        if !waiting.is_empty() {
            let claims = Arc::new(self.claims(None).await);
            for waits in waiting {
                let room = self.room_for(&waits.title, (waits.bytes, 0), claims.clone());
                if let Room::Short(no_room) = room.await {
                    let folders = no_room.folders.into_iter();
                    full.extend(folders.map(|at| (at, CleanupReason::NoRoomForDownload)));
                }
            }
        }
        for kept in kept {
            let Ok((library, choice)) = self.choose_media_path(&kept.title).await else {
                continue;
            };
            if let Some(at) = library.media_path(&choice.media_path_id)
                && (free.get(&at.id)).is_some_and(|free| *free <= kept.no_room)
            {
                full.push((at.path.clone(), CleanupReason::NoRoomToPlace));
            }
        }
        if full.is_empty() {
            return Ok((short, readable));
        }
        let (full, placer) = (Arc::new(full), self.inner.plugins.placer.clone());
        let read = move |path: &std::path::Path| {
            (full.iter())
                .find(|(at, _)| at == path || placer.shares_room(at, path))
                .map(|(_, reason)| *reason)
        };
        for (id, reason) in self.inner.statting.each(&library, read).await {
            if free.contains_key(&id) {
                short.entry(id).or_insert(reason);
            }
        }
        Ok((short, readable))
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

    fn reason(&self, one: &Approved) -> Option<CleanupReason> {
        (one.media_paths.iter()).find_map(|id| self.short.get(id).copied())
    }
}

/// Whether nothing is at `path`. One that cannot be read may be there.
fn is_gone(path: &std::path::Path) -> bool {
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

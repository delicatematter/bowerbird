//! Move to: a Title's files to another Media path, only when a person asks, as one Task
//! per file. Each path it writes or deletes is in docs/architecture/file-safety.md.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bowerbird_core::id::{IdError, JobId, MediaPathId, TaskId, TitleId};
use bowerbird_core::plugin::SourcePath;
use bowerbird_core::store::StoreError;
use bowerbird_core::{
    ErrorKind, Event, FileFault, LibraryPath, LoggedEvent, OperationError, Title, blocking,
    confined, date,
};
use bowerbird_library::guard::{self, Clearance, Guard, JudgedFiles};
use bowerbird_library::{
    Confirmed, FileAt, Source, To, Version, Why, in_flight, is_main_video, media_file,
    media_path_choice, media_path_storage,
};
use bowerbird_titles::want::{self, Commit, TitleMediaPaths};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use crate::engine::{Engine, LISTED_BESIDE, commit_and_delete};
use crate::job::{self, Stage};
use crate::task::{self, TaskChange, TaskFile, TaskRecord, TaskState, handled};
use crate::task_handlers::FILE_MOVE;

bowerbird_core::text_enum! {
    /// How a file gets to the other media path.
    pub enum MoveMethod ("move method") {
        /// Same filesystem and mount: hard links kept.
        Rename = "rename",
        /// Another filesystem or mount: copied, then the old file is deleted.
        Copy = "copy",
    }
}

bowerbird_core::text_enum! {
    /// Why Move to refuses.
    pub enum MoveRefused ("move refusal") {
        /// Shadow writes nothing into a Media path.
        Shadow = "shadow",
        /// A Job of the Title is placing, or a move of it is queued.
        Busy = "busy",
        /// Either Media path's folder is missing or empty, maybe a drive not mounted.
        Absent = "absent",
        ReadOnly = "read_only",
        /// Either Media path overlaps another or one of Bowerbird's own folders, or the
        /// Title's folder leads out of its Media path.
        Overlap = "overlap",
        /// The destination takes only the other Kind (`MediaPath::takes_only`).
        OtherKind = "other_kind",
        /// The Title's folder, at either end, holds another Title's file.
        SharedFolder = "shared_folder",
        /// A file of the Title sits at the Media path's root, in no folder of its own.
        Loose = "loose",
        /// The Title's files are in two folders or two Media paths, besides the ones its
        /// move put in their new place.
        Split = "split",
        /// The files differ from the plan's.
        Changed = "changed",
    }
}

/// As the plan gave it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MoveFile {
    /// The same in both media paths.
    pub path: LibraryPath,
    pub bytes: u64,
    pub method: MoveMethod,
    /// Its download seeds and it is hard-linked: a copy costs its size until the
    /// download leaves.
    pub seeding: bool,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct MoveRefusal {
    pub cause: MoveRefused,
    /// The values behind it, e.g. the files in the way; empty when the cause says all.
    pub reason: String,
}

/// What Move to does, or queued.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TitleMoveOutput {
    pub title: Title,
    /// Where its files are, or with none, where its next would go.
    pub from: MediaPathId,
    pub to: MediaPathId,
    /// The media paths it may move to, in config's order; `from` and those only for the other
    /// kind are left out.
    pub offered: Vec<MediaPathId>,
    /// The media path its kind and tags pick for it now; null when none takes it.
    pub by_rules: Option<MediaPathId>,
    /// The title's folder, the same name in both. Null when it has no file: nothing moves, and
    /// its next file goes to `to`.
    pub folder: Option<LibraryPath>,
    /// Another filesystem or mount: each file is copied, then deleted from `from`.
    pub copies: bool,
    /// Every file still in the folder at `from` with a UTF-8 name.
    pub files: Vec<MoveFile>,
    /// What a copy needs at `to`; 0 for a rename.
    pub needs_bytes: u64,
    /// `to`'s free space; null when it could not be read.
    pub free_bytes: Option<u64>,
    /// The old folder, absolute, removed once its last file left; null when it has no file.
    pub deletes_folder: Option<PathBuf>,
    /// Empty when it may move.
    pub refused: Vec<MoveRefusal>,
    /// False for a plan; true once its tasks are queued, or with no file, once `to` is picked.
    pub applied: bool,
    /// One task per file; empty for a plan.
    pub task_ids: Vec<TaskId>,
}

/// A plan's refusals as one line; none when it may move.
pub(crate) fn refusal_words(refused: &[MoveRefusal]) -> Option<String> {
    let reasons: Vec<String> = refused
        .iter()
        .map(|r| {
            if r.reason.is_empty() {
                r.cause.to_string()
            } else {
                format!("{}: {}", r.cause, r.reason)
            }
        })
        .collect();
    (!reasons.is_empty()).then(|| reasons.join("; "))
}

pub(crate) struct Planned {
    pub(crate) output: TitleMoveOutput,
    /// Each of `output.files` as the walk found it, in its order.
    versions: Vec<Version>,
    /// The files of `output.files` the store holds a row of.
    recorded: HashSet<LibraryPath>,
}

/// What the store says of the Title and both Media paths.
struct ReadForMove {
    title: Title,
    from: MediaPathId,
    to: MediaPathId,
    offered: Vec<MediaPathId>,
    folder: LibraryPath,
    refused: Vec<MoveRefusal>,
    /// The Title's live files whose Part a seeding Download holds.
    seeding: HashSet<LibraryPath>,
    guard: Guard,
    by_rules: Option<MediaPathId>,
    /// The Title's live files at `from`.
    recorded: HashSet<LibraryPath>,
}

/// A Title's files to move, or with none, the plan itself: only its Media path changes.
enum Reading {
    Files(Box<ReadForMove>),
    NoFiles(Box<TitleMoveOutput>),
}

/// Where a file's Task finds its file.
enum Found {
    /// At the destination, this Task's own, and gone from `from`: a restart cut it short.
    Placed,
    /// At `from`, as queued, and where it goes: over what a run of this Task that a crash cut
    /// short left there.
    Ready(PathBuf, Version, To),
}

/// What came of a rename to the other Media path.
enum Renamed {
    Done(Box<Option<LoggedEvent>>),
    /// The disk refused it as to another disk. Nothing changed.
    OtherDisk,
}

impl Engine {
    /// Plans Move to, and with `Commit::Apply` queues it as one Task per file, or picks `to` for
    /// a Title with no file. An apply refuses, queuing nothing, when the plan's `files` differ
    /// now.
    pub async fn move_title(
        &self,
        title_id: TitleId,
        to: Option<MediaPathId>,
        commit: Commit,
        shown: Option<Vec<MoveFile>>,
        by: String,
    ) -> Result<TitleMoveOutput, OperationError> {
        if commit == Commit::Plan {
            return Ok(self.plan_move(&title_id, to).await?.output);
        }
        let (Some(to), Some(shown)) = (to, shown) else {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "to apply, name the media path and carry the plan's files: media_path_id, files",
            ));
        };
        let _queuing = self.queuing([title_id.clone()]).await;
        let planned = self.plan_move(&title_id, Some(to)).await?;
        self.apply_move(planned, Some(shown), &by).await
    }

    /// Queues `planned`, or picks its Media path for a Title with no file. The caller holds
    /// [`Engine::queuing`].
    pub(crate) async fn apply_move(
        &self,
        planned: Planned,
        shown: Option<Vec<MoveFile>>,
        by: &str,
    ) -> Result<TitleMoveOutput, OperationError> {
        let (mut output, tasks) = move_tasks(planned, shown, by)?;
        if output.folder.is_some() {
            output.task_ids = self.queue_tasks(tasks).await?;
        } else {
            self.pick_media_path(&output, by).await?;
        }
        output.applied = true;
        Ok(output)
    }

    async fn pick_media_path(
        &self,
        output: &TitleMoveOutput,
        by: &str,
    ) -> Result<(), OperationError> {
        let (id, to) = (output.title.id.clone(), output.to.clone());
        let folder = |id| self.media_path_dir(id).unwrap_or_default();
        let moved = (output.from != output.to).then(|| Event::TitleMoved {
            by: by.to_owned(),
            title: output.title.clone(),
            from: output.from.clone(),
            to: output.to.clone(),
            from_folder: folder(&output.from),
            to_folder: folder(&output.to),
            files: 0,
            copied: false,
        });
        let logged = (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                want::pick_media_path(&transaction, &id, &to)?;
                let logged = moved
                    .map(|event| bowerbird_core::store::event_log::append(&transaction, &event))
                    .transpose()?;
                transaction.commit()?;
                Ok(logged)
            })
            .await?;
        if let Some(logged) = logged {
            self.inner.bus.publish(logged);
        }
        Ok(())
    }

    /// A move's file Task: that one file to `to`. Safe to run again after a restart: what is
    /// at the destination says how far it got. Done with what the Guard kept of the old file,
    /// or why it failed; a failure leaves the file whole where it was.
    pub(crate) async fn move_file(
        &self,
        task_id: &TaskId,
        title_id: &TitleId,
        to: &MediaPathId,
        file: &TaskFile,
        by: &str,
    ) -> Result<Option<String>, String> {
        if self.inner.mode.is_shadow() {
            return Err(MoveRefused::Shadow.to_string());
        }
        let (from_dir, to_dir) = self.move_dirs(&file.media_path_id, to)?;
        let found = {
            let (id, title_id, to) = (task_id.clone(), title_id.clone(), to.clone());
            let (from_dir, file) = (from_dir.clone(), file.clone());
            self.with_guard(move |c, guard| find(c, guard, &id, &title_id, &from_dir, &to, &file))
                .await??
        };
        let mut moved = Moved {
            task_id: task_id.clone(),
            title_id: title_id.clone(),
            from: file.media_path_id.clone(),
            to: to.clone(),
            path: file.path.clone(),
            by: by.to_owned(),
            copied: file.method == MoveMethod::Copy,
            folders: (from_dir, to_dir),
        };
        let mut old = file.version();
        let mut logged = match found {
            Found::Placed if moved.copied => None,
            Found::Placed => {
                let moved = moved.clone();
                self.in_store(move |c| record(c, &moved)).await?
            }
            Found::Ready(source, version, at) => {
                old = version;
                let renamed = if moved.copied {
                    Renamed::OtherDisk
                } else {
                    let at = moved.at(&moved.from);
                    self.rename_into_place(&moved, at, version).await?
                };
                match renamed {
                    Renamed::Done(logged) => *logged,
                    Renamed::OtherDisk => {
                        moved.copied = true;
                        self.copy_into_place(&moved, &source, at).await?;
                        None
                    }
                }
            }
        };
        let mut kept = None;
        if moved.copied {
            // Before the record: a power cut until here leaves the file recorded where it is.
            let confirmed = self.confirm_copy(&moved).await;
            let recorded = moved.clone();
            logged = self.in_store(move |c| record(c, &recorded)).await?;
            kept = match confirmed {
                Ok(new) => self.delete_old(&moved, old, new).await?,
                Err(why) => Some(why),
            };
        }
        self.remove_emptied_folders(&moved).await;
        if let Some(logged) = logged {
            self.inner.bus.publish(logged);
        }
        Ok(kept)
    }

    /// Runs `work` in a store call with a Guard of the Library now.
    async fn with_guard<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Connection, &Guard) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, String> {
        let library = self
            .inner
            .live_library
            .library()
            .ok_or_else(|| "no library in config".to_owned())?;
        let live_library = self.inner.live_library.clone();
        self.in_store(move |c| {
            let guard = Guard::new(c, library, &live_library)?;
            work(c, &guard)
        })
        .await
    }

    async fn in_store<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Connection) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, String> {
        let done = self.inner.store.call(work).await;
        done.map_err(|error| error.to_string())
    }

    /// Copies the file to the destination, as a Download's file is placed ([`Files::place`]). A
    /// failure leaves nothing there.
    async fn copy_into_place(&self, moved: &Moved, source: &Path, over: To) -> Result<(), String> {
        let (files, to) = (self.inner.files.clone(), moved.at(&moved.to));
        let job = placing_as(&moved.task_id)?;
        let writing = (files.placing_path(&job, &to)).ok_or_else(|| not_in_config(&moved.to))?;
        // A scan leaves the copy to the Task until it ends.
        let task_id = moved.task_id.clone();
        self.in_store(move |c| in_flight::record(c, task_id.as_str(), &to))
            .await?;
        let from = Source::Moved(SourcePath::in_folder(&moved.folders.0, source));
        match unless_stalled(files.place(&job, from, over), writing).await {
            Some(Ok(_)) => Ok(()),
            Some(Err(error)) => {
                let line = match error.file_fault {
                    Some(fault @ FileFault::SourceUnreadable) => Some(format!(
                        "{fault} · the file on media path {} could not be read",
                        moved.from
                    )),
                    _ => self.fault_line(&moved.to, source, &error).await,
                };
                tracing::warn!(path = %moved.path, media_path = %moved.to, %error, "copying a file");
                Err(line.unwrap_or_else(|| format!("{}: {}", moved.path, error.message)))
            }
            // Nothing is asked of a disk that does not answer.
            None => Err(COPY_STALLED.to_owned()),
        }
    }

    /// Names the destination, renames the file to it and records the file there, in one store
    /// call: no scan commits between the rename and its record. A file on another disk after all
    /// is left as it is, and its Task copies it, after a restart too.
    async fn rename_into_place(
        &self,
        moved: &Moved,
        from: FileAt,
        was: Version,
    ) -> Result<Renamed, String> {
        let (moved, files) = (moved.clone(), self.inner.files.clone());
        let renamed = (self.inner.store).call(move |c| {
            // A start after a crash between the rename and its record finds the file by this, and
            // a scan leaves it to the Task.
            in_flight::record(c, moved.task_id.as_str(), &moved.at(&moved.to))?;
            if let Err(error) = files.rename_to(&from, &was, &moved.at(&moved.to)) {
                return Ok(match error.file_fault {
                    Some(FileFault::OtherDisk) => {
                        task::copy_instead(c, &moved.task_id)?;
                        Ok(Renamed::OtherDisk)
                    }
                    _ => Err(error.message),
                });
            }
            record(c, &moved).map(|logged| Ok(Renamed::Done(Box::new(logged))))
        });
        renamed.await.map_err(|error| error.to_string())?
    }

    /// The copy in its place, once the disk confirmed it, or why its old file may not go yet.
    async fn confirm_copy(&self, moved: &Moved) -> Result<Confirmed, String> {
        let at = moved.at(&moved.to);
        self.inner
            .files
            .confirm(&at)
            .await
            .map_err(|error| format!("{}; {}", error.message, left_beside(moved)))
    }

    /// After the copy is confirmed and recorded: deletes the old file if the Guard clears it.
    /// What stays is said, never an error.
    async fn delete_old(
        &self,
        moved: &Moved,
        copied: Version,
        new: Confirmed,
    ) -> Result<Option<String>, String> {
        let (old, next) = (moved.at(&moved.from), left_beside(moved));
        let files = self.inner.files.clone();
        self.with_guard(move |c, guard| {
            let transaction = c.transaction()?;
            let cleared = match guard::clear_unheld(&transaction, guard, &old, Some(copied))? {
                Clearance::Delete(cleared) => cleared,
                Clearance::Gone => return Ok(None),
                // Another Title's file now.
                Clearance::Shared(error) => return Ok(Some(error.message)),
                Clearance::Refused(error) => {
                    return Ok(Some(format!("{}; {next}", error.message)));
                }
            };
            let going = vec![(cleared, Why::Replaced(vec![new]), ())];
            let (_, stayed) = commit_and_delete(&files, transaction, going, &next)?;
            Ok(stayed.into_iter().next())
        })
        .await
    }

    /// Those of `left` still in their old place. One on a Media path that is not loaded, or whose
    /// disk does not answer, counts as there.
    pub(crate) async fn still_left(&self, left: Vec<Left>) -> Result<Vec<Left>, StoreError> {
        let Some(library) = self.inner.live_library.library() else {
            return Ok(left);
        };
        if left.is_empty() {
            return Ok(left);
        }
        let not_loaded = self.not_loaded(&library).await?;
        let mut still = Vec::new();
        for file in left {
            let media_path = (library.media_path(&file.media_path_id))
                .filter(|media_path| !not_loaded.contains(&media_path.id));
            if let Some(media_path) = media_path {
                let at = media_path.path.join(file.path.as_str());
                let look = async move { tokio::fs::symlink_metadata(at).await };
                let found = self.on_disk(&media_path.path, look).await;
                if matches!(found, Some(Err(error)) if error.kind() == std::io::ErrorKind::NotFound)
                {
                    continue;
                }
            }
            still.push(file);
        }
        Ok(still)
    }

    /// Removes each folder above the moved file's old place that is now empty.
    async fn remove_emptied_folders(&self, moved: &Moved) {
        let (root, file) = (moved.folders.0.clone(), moved.path.clone());
        let Some((folder, _)) = file.as_str().rsplit_once('/') else {
            return;
        };
        let folder = root.join(folder);
        let removed = blocking(move || confined::remove_empty_dirs(&root, &folder)).await;
        if let Err(error) = removed {
            tracing::error!(%error, "removing a moved file's folders");
        }
    }

    /// Whether a Job of the Title is placing or waits to place, or a move of it is queued or
    /// running. Asked before the walk, so no placement ends unseen during it; none starts
    /// after it while the Title is [`Engine::queuing`].
    async fn move_busy(&self, title_id: &TitleId) -> Result<Option<&'static str>, OperationError> {
        let slot = self.inner.file_work.lock().await;
        let working = slot.as_ref().map(|work| work.job_id.clone());
        let id = title_id.clone();
        let (placing, queued) = self
            .inner
            .store
            .call(move |c| {
                let placing = job::running(c)?.into_iter().any(|row| {
                    row.job.title_id == id
                        && (matches!(row.job.stage, Stage::Process | Stage::Place)
                            || Some(&row.job.id) == working.as_ref())
                });
                Ok((placing, moving(c, &id)?))
            })
            .await?;
        Ok(if placing {
            Some("placing a download")
        } else {
            queued.then_some("a move of it is queued")
        })
    }

    /// The folders of a move's two Media paths, or which of them config does not have.
    fn move_dirs(
        &self,
        from: &MediaPathId,
        to: &MediaPathId,
    ) -> Result<(PathBuf, PathBuf), String> {
        let dir = |id| self.media_path_dir(id).ok_or_else(|| not_in_config(id));
        Ok((dir(from)?, dir(to)?))
    }

    pub(crate) fn media_path_dir(&self, id: &MediaPathId) -> Option<PathBuf> {
        let library = self.inner.live_library.library()?;
        library
            .media_path(id)
            .map(|media_path| media_path.path.clone())
    }

    /// To `to`, or by default the Media path the rules pick, else the first offered.
    pub(crate) async fn plan_move(
        &self,
        title_id: &TitleId,
        to: Option<MediaPathId>,
    ) -> Result<Planned, OperationError> {
        let library =
            self.inner.live_library.library().ok_or_else(|| {
                OperationError::new(ErrorKind::Unavailable, "no library in config")
            })?;
        if let Some(to) = to.as_ref().filter(|to| library.media_path(to).is_none()) {
            return Err(OperationError::new(
                ErrorKind::NotFound,
                format!("no media path {to}"),
            ));
        }
        let busy = self.move_busy(title_id).await?;
        let busy = busy.map(|why| MoveRefusal {
            cause: MoveRefused::Busy,
            reason: why.into(),
        });
        let live_library = self.inner.live_library.clone();
        let unplaceable_of = self.unplaceable_of();
        let id = title_id.clone();
        let read = self
            .inner
            .store
            .call(move |c| read_for_move(c, &id, to, library, &live_library, &unplaceable_of))
            .await??;
        let read = match read {
            Reading::Files(read) => *read,
            Reading::NoFiles(mut output) => {
                output.refused.splice(0..0, busy);
                return Ok(Planned {
                    output: *output,
                    versions: Vec::new(),
                    recorded: HashSet::new(),
                });
            }
        };
        let ReadForMove {
            title,
            from,
            to,
            offered,
            folder,
            mut refused,
            seeding,
            guard,
            by_rules,
            recorded,
        } = read;
        let (from_dir, to_dir) = (self.move_dirs(&from, &to))
            .map_err(|error| OperationError::new(ErrorKind::Unavailable, error))?;
        let to = &to;
        let placer = self.inner.plugins.placer.clone();
        let walking = (guard, from.clone(), folder.clone(), to_dir.clone(), seeding);
        let walked = tokio::task::spawn_blocking(move || {
            let (guard, from, folder, to_dir, seeding) = walking;
            let dir = guard::path_of(&guard, &from, &folder)?;
            // The folder's own path, not what a link leads to, is what the move empties.
            if std::fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err(format!("{folder} is a symlink"));
            }
            let free = placer.free_bytes(&to_dir);
            let walked = walk(&dir, &folder, &seeding);
            let same = placer.renames_between(&dir, &to_dir);
            Ok::<_, String>((walked, same, free))
        })
        .await
        .map_err(|_| OperationError::new(ErrorKind::Internal, "reading the folder panicked"))?;
        let mut files = Vec::new();
        let mut versions = Vec::new();
        let mut copies = false;
        let mut free_bytes = None;
        let folder = &folder;
        match walked {
            // The Media path itself, already refused for it.
            Err(_)
                if (refused.iter())
                    .any(|r| matches!(r.cause, MoveRefused::Absent | MoveRefused::Overlap)) => {}
            Err(reason) => refused.push(MoveRefusal {
                cause: MoveRefused::Overlap,
                reason,
            }),
            Ok((walked, same, free)) => {
                let walked = walked.map_err(|error| {
                    OperationError::new(
                        ErrorKind::Unavailable,
                        format!("reading {folder}: {error}"),
                    )
                })?;
                match same {
                    Ok(same) => copies = !same,
                    // A missing folder at `to`, already refused as absent.
                    Err(_) if refused.iter().any(|r| r.cause == MoveRefused::Absent) => {}
                    Err(error) => refused.push(MoveRefusal {
                        cause: MoveRefused::Absent,
                        reason: format!("Media path {to}: {error}"),
                    }),
                }
                free_bytes = free;
                for (file, version) in walked {
                    versions.push(version);
                    files.push(MoveFile {
                        method: if copies {
                            MoveMethod::Copy
                        } else {
                            MoveMethod::Rename
                        },
                        ..file
                    });
                }
            }
        }
        let needs_bytes = if copies {
            files
                .iter()
                .fold(0u64, |sum, f| sum.saturating_add(f.bytes))
        } else {
            0
        };
        refused.splice(0..0, busy);
        if self.inner.mode.is_shadow() {
            refused.insert(
                0,
                MoveRefusal {
                    cause: MoveRefused::Shadow,
                    reason: String::new(),
                },
            );
        }
        Ok(Planned {
            output: TitleMoveOutput {
                title,
                from,
                to: to.clone(),
                offered,
                by_rules,
                folder: Some(folder.clone()),
                copies,
                files,
                needs_bytes,
                free_bytes,
                deletes_folder: Some(from_dir.join(folder.as_str())),
                refused,
                applied: false,
                task_ids: Vec::new(),
            },
            versions,
            recorded,
        })
    }
}

/// The move's Tasks, one per file of its plan, unless the plan refuses; with `shown`,
/// also when the files differ from it now.
pub(crate) fn move_tasks(
    planned: Planned,
    shown: Option<Vec<MoveFile>>,
    by: &str,
) -> Result<(TitleMoveOutput, Vec<TaskRecord>), OperationError> {
    let Planned {
        mut output,
        versions,
        recorded,
    } = planned;
    if shown.is_some_and(|shown| shown != output.files) {
        output.refused.push(MoveRefusal {
            cause: MoveRefused::Changed,
            reason: "changed since the plan".into(),
        });
    }
    if let Some(reasons) = refusal_words(&output.refused) {
        return Err(OperationError::new(ErrorKind::Conflict, reasons)
            .with_hint("plan again for the move as it stands"));
    }
    let change = TaskChange {
        kind: FILE_MOVE.into(),
        title_id: Some(output.title.id.clone()),
        fields: serde_json::Map::from_iter([("media_path_id".into(), output.to.as_str().into())]),
    };
    let mut order: Vec<(&MoveFile, Version)> = output.files.iter().zip(versions).collect();
    // The Title is listed where its recorded files are: those go last, so it is listed
    // under `to` once the rest have moved. A stable sort keeps path order within each.
    order.sort_by_key(|(file, _)| recorded.contains(&file.path));
    let tasks = order
        .into_iter()
        .map(|(file, version)| {
            let mut task = TaskRecord::new(change.clone(), by);
            task.file = Some(TaskFile {
                path: file.path.clone(),
                media_path_id: output.from.clone(),
                bytes: version.bytes,
                identity: version.identity,
                modified: version.modified,
                method: file.method,
            });
            task
        })
        .collect();
    Ok((output, tasks))
}

/// One file's move, as its Task's steps need it.
#[derive(Debug, Clone)]
struct Moved {
    task_id: TaskId,
    title_id: TitleId,
    from: MediaPathId,
    to: MediaPathId,
    path: LibraryPath,
    by: String,
    copied: bool,
    /// The two Media paths' folders.
    folders: (PathBuf, PathBuf),
}

impl Moved {
    fn at(&self, media_path_id: &MediaPathId) -> FileAt {
        FileAt {
            media_path_id: media_path_id.clone(),
            path: self.path.clone(),
        }
    }
}

/// The id in the name of the Task's placing file. The same in every run, so one after a crash
/// writes over what the last left.
fn placing_as(task_id: &TaskId) -> Result<JobId, String> {
    let id = (task_id.as_str()).replacen(TaskId::PREFIX, JobId::PREFIX, 1);
    id.parse().map_err(|error: IdError| error.to_string())
}

/// Where the Task's file is: as queued, or only at the destination. A file at the destination
/// that the Task did not name refuses: a move replaces only its own.
fn find(
    connection: &Connection,
    guard: &Guard,
    task_id: &TaskId,
    title_id: &TitleId,
    from_dir: &Path,
    to: &MediaPathId,
    file: &TaskFile,
) -> Result<Result<Found, String>, StoreError> {
    let path = &file.path;
    let at = FileAt {
        media_path_id: to.clone(),
        path: path.clone(),
    };
    // A run cut short after its record is this Title's file there.
    let parts = media_file::live_at(connection, to, path)?;
    let (judged, owner) = (JudgedFiles::default(), task_id.as_str());
    let to = match guard::may_place(connection, guard, &at, title_id, &parts, &judged, owner)? {
        Ok(to) => to,
        Err(error) => return Ok(Err(error.message)),
    };
    // Before its old Media path is asked: with its last file gone it reads not loaded.
    let gone = |path: &Path| {
        std::fs::symlink_metadata(path).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
    };
    if file.method == MoveMethod::Rename
        && matches!(to, To::Over(_))
        && gone(&from_dir.join(path.as_str()))
    {
        return Ok(Ok(Found::Placed));
    }
    let source = match guard::path_of(guard, &file.media_path_id, path) {
        Ok(source) => source,
        Err(why) => return Ok(Err(why)),
    };
    Ok(match std::fs::symlink_metadata(&source) {
        Ok(metadata) => {
            let version = Version::from(&metadata);
            if metadata.is_file() && file.is(&version) {
                Ok(Found::Ready(source, version, to))
            } else {
                let from = &file.media_path_id;
                Err(OperationError::file(FileFault::Changed, path, from, None).message)
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound && matches!(to, To::Over(_)) => {
            Ok(Found::Placed)
        }
        Err(error) => Err(format!("{path}: {error}")),
    })
}

/// Records the file at the destination, and the destination as the Title's pick. The Task
/// that moves the Title's last file out of `from` logs the move.
fn record(connection: &mut Connection, moved: &Moved) -> Result<Option<LoggedEvent>, StoreError> {
    let transaction = connection.transaction()?;
    let rows = media_file::move_file(
        &transaction,
        &moved.title_id,
        &moved.from,
        &moved.path,
        &moved.to,
    )?;
    want::pick_media_path(&transaction, &moved.title_id, &moved.to)?;
    let mut logged = None;
    if rows > 0 && !media_file::title_has_file_in(&transaction, &moved.title_id, &moved.from)? {
        let folder = moved
            .path
            .as_str()
            .split_once('/')
            .map_or(moved.path.as_str(), |(folder, _)| folder);
        let files = media_file::live_of_title(&transaction, &moved.title_id)?
            .iter()
            .filter(|file| file.media_path_id == moved.to)
            .count();
        let (from_dir, to_dir) = &moved.folders;
        let event = Event::TitleMoved {
            by: moved.by.clone(),
            title: want::title(&transaction, &moved.title_id)?,
            from: moved.from.clone(),
            to: moved.to.clone(),
            from_folder: from_dir.join(folder),
            to_folder: to_dir.join(folder),
            files: u32::try_from(files).unwrap_or(u32::MAX),
            copied: moved.copied,
        };
        logged = Some(bowerbird_core::store::event_log::append(
            &transaction,
            &event,
        )?);
    }
    transaction.commit()?;
    Ok(logged)
}

fn read_for_move(
    connection: &mut Connection,
    title_id: &TitleId,
    to: Option<MediaPathId>,
    library: bowerbird_core::Library,
    live_library: &bowerbird_library::LiveLibrary,
    unplaceable_of: &want::UnplaceableOf,
) -> Result<Result<Reading, OperationError>, StoreError> {
    let title = want::title(connection, title_id)?;
    if title.removed {
        return Ok(Err(OperationError::new(
            ErrorKind::Conflict,
            format!("{} was removed from the library", title.name),
        )));
    }
    let live = media_file::live_of_title(connection, title_id)?;
    let placed = want::media_paths_of_title(connection, title_id)?;
    let Some(from) = (placed.current.clone())
        .or_else(|| live.first().map(|f| f.media_path_id.clone()))
        .or_else(|| {
            media_path_choice::choose(&library, &title, &placed).map(|choice| choice.media_path_id)
        })
    else {
        return Ok(Err(OperationError::new(
            ErrorKind::Conflict,
            media_path_choice::none_takes(&title),
        )));
    };
    let by_rules = media_path_choice::choose(&library, &title, &TitleMediaPaths::default())
        .map(|choice| choice.media_path_id);
    let offered: Vec<MediaPathId> = media_path_choice::offered(&library, &title, None)
        .into_iter()
        .filter(|id| *id != from)
        .collect();
    let to = match to {
        // With no file this makes the rules' choice the person's.
        Some(to) if to == from && !live.is_empty() => {
            return Ok(Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("{} is in media path {to} already", title.name),
            )));
        }
        Some(to) => to,
        None => match by_rules
            .clone()
            .filter(|id| offered.contains(id))
            .or_else(|| offered.first().cloned())
        {
            Some(to) => to,
            None => {
                return Ok(Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    format!("no other media path takes {}", title.name),
                )));
            }
        },
    };
    let mut refused = Vec::new();
    // `plan_move` already refused an unknown `to`.
    if let Some(media_path) = library.media_path(&to)
        && media_path.takes_only(!title.kind.is_show())
    {
        refused.push(MoveRefusal {
            cause: MoveRefused::OtherKind,
            reason: format!("Media path {to} takes no {}s", title.kind),
        });
    }
    if live.is_empty() {
        // Nothing on disk is touched, so only what title_create refuses of a pick is refused.
        let picked = TitleMediaPaths {
            current: None,
            picked: Some(to.clone()),
        };
        let picked = HashMap::from([(title.id.clone(), picked)]);
        if let Some(why) = unplaceable_of(connection, &[&title], Some(&picked))?.remove(&title.id) {
            refused.push(MoveRefusal {
                cause: MoveRefused::ReadOnly,
                reason: why.refusal(),
            });
        }
        return Ok(Ok(Reading::NoFiles(Box::new(TitleMoveOutput {
            title,
            from,
            to,
            offered,
            by_rules,
            folder: None,
            copies: false,
            files: Vec::new(),
            needs_bytes: 0,
            free_bytes: None,
            deletes_folder: None,
            refused,
            applied: false,
            task_ids: Vec::new(),
        }))));
    }
    let folders: HashSet<Option<&str>> = live
        .iter()
        .filter(|f| f.media_path_id == from)
        .map(|f| f.path.as_str().split_once('/').map(|(folder, _)| folder))
        .collect();
    // The first folder by path; any other is refused below as Loose or Split.
    let Some(folder) = folders.iter().flatten().min().map(|f| LibraryPath::new(*f)) else {
        let loose: Vec<&str> = live
            .iter()
            .filter(|f| f.media_path_id == from)
            .map(|f| f.path.as_str())
            .collect();
        if loose.is_empty() {
            return Ok(Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("{} has no files on disk", title.name),
            )));
        }
        return Ok(Err(OperationError::new(
            ErrorKind::Conflict,
            format!(
                "{} sits in no folder of its own: {}",
                title.name,
                loose.join(", ")
            ),
        )));
    };
    if folders.contains(&None) {
        let loose: Vec<&str> = live
            .iter()
            .filter(|f| f.media_path_id == from && !f.path.as_str().contains('/'))
            .map(|f| f.path.as_str())
            .collect();
        refused.push(MoveRefusal {
            cause: MoveRefused::Loose,
            reason: loose.join(", "),
        });
    }
    // A file this move put in its new place already is no split.
    let moved_already = |f: &&bowerbird_library::MediaFile| {
        f.media_path_id == to
            && f.path
                .as_str()
                .strip_prefix(folder.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    };
    let media_paths: HashSet<&MediaPathId> = (live.iter())
        .filter(|f| !moved_already(f))
        .map(|f| &f.media_path_id)
        .collect();
    if media_paths.len() > 1 {
        let mut ids: Vec<&str> = media_paths.iter().map(|id| id.as_str()).collect();
        ids.sort_unstable();
        refused.push(MoveRefusal {
            cause: MoveRefused::Split,
            reason: format!(
                "Media paths {} each hold some of its files. Move it to one of them first",
                listed(&ids)
            ),
        });
    } else if folders.iter().flatten().count() > 1 {
        let mut names: Vec<&str> = folders.iter().flatten().copied().collect();
        names.sort_unstable();
        refused.push(MoveRefusal {
            cause: MoveRefused::Split,
            reason: format!("Folders {} each hold some of its files", listed(&names)),
        });
    }
    for at in [&from, &to] {
        let others = media_file::other_titles_in(connection, at, &folder, title_id)?;
        if let Some(other) = others.first() {
            let other = want::title(connection, other)?;
            refused.push(MoveRefusal {
                cause: MoveRefused::SharedFolder,
                reason: format!("{folder} in media path {at} holds a file of {}", other.name),
            });
        }
    }
    let guard = Guard::new(connection, library.clone(), live_library)?;
    for id in [&from, &to] {
        if let Some(why) = guard.absent(id) {
            refused.push(MoveRefusal {
                cause: MoveRefused::Absent,
                reason: why.to_owned(),
            });
        } else if let Some(why) = guard.refused(id) {
            refused.push(MoveRefusal {
                cause: MoveRefused::Overlap,
                reason: why.to_owned(),
            });
        } else if let (Some(media_path), Some(probe)) = (
            library.media_path(id),
            media_path_storage::get(connection, id)?,
        ) && probe.read_only_at(&media_path.path)
        {
            refused.push(MoveRefusal {
                cause: MoveRefused::ReadOnly,
                reason: format!("Media path {id} is read-only"),
            });
        }
    }
    let mut seeding_parts = HashSet::new();
    for seeding in job::seeding(connection, date::now_seconds())? {
        if seeding.title_id == *title_id {
            seeding_parts.extend(job::get(connection, &seeding.job_id)?.job.part_ids);
        }
    }
    let seeding = live
        .iter()
        .filter(|f| f.media_path_id == from && seeding_parts.contains(&f.part_id))
        .map(|f| f.path.clone())
        .collect();
    let recorded = (live.iter())
        .filter(|f| f.media_path_id == from)
        .map(|f| f.path.clone())
        .collect();
    Ok(Ok(Reading::Files(Box::new(ReadForMove {
        title,
        from,
        to,
        offered,
        folder,
        refused,
        seeding,
        guard,
        by_rules,
        recorded,
    }))))
}

/// "a, b and c".
fn listed(names: &[&str]) -> String {
    match names {
        [before @ .., last] if !before.is_empty() => format!("{} and {last}", before.join(", ")),
        _ => names.join(", "),
    }
}

fn not_in_config(id: &MediaPathId) -> String {
    format!("media path {id} is not in config")
}

/// Every regular file with a UTF-8 name under `dir`, the folder `folder` of its Media path, by
/// path, each as it is now. Anything else stays at `from`, and so does its folder.
fn walk(
    dir: &Path,
    folder: &LibraryPath,
    seeding: &HashSet<LibraryPath>,
) -> io::Result<Vec<(MoveFile, Version)>> {
    let mut found = Vec::new();
    let mut folders = vec![(dir.to_path_buf(), folder.as_str().to_owned())];
    while let Some((at, relative)) = folders.pop() {
        for entry in std::fs::read_dir(&at)? {
            let entry = entry?;
            let metadata = entry.metadata()?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let path = format!("{relative}/{name}");
            if metadata.is_dir() {
                folders.push((entry.path(), path));
            } else if metadata.is_file() {
                let path = LibraryPath::new(path);
                found.push((
                    MoveFile {
                        seeding: metadata.nlink() > 1 && seeding.contains(&path),
                        path,
                        bytes: metadata.len(),
                        method: MoveMethod::Rename,
                    },
                    Version::from(&metadata),
                ));
            }
        }
    }
    found.sort_by(|a, b| a.0.path.as_str().cmp(b.0.path.as_str()));
    Ok(found)
}

/// How long a copy may write no byte before its move quits.
const COPY_STALLED_AFTER: Duration = Duration::from_secs(10 * 60);

/// How often a copy's bytes are read.
const COPY_CHECK_EVERY: Duration = Duration::from_secs(60);

/// Why a move quit its copy.
const COPY_STALLED: &str = "the copy moved no bytes for 10 mins";

/// `placing`, unless `writing` grows by no byte for [`COPY_STALLED_AFTER`]: then None, and
/// `placing` is dropped. A copy stuck in the kernel cannot be stopped: its blocking thread removes
/// what it wrote once the disk answers.
async fn unless_stalled<T>(placing: impl Future<Output = T>, writing: PathBuf) -> Option<T> {
    let mut check = tokio::time::interval_at(Instant::now() + COPY_CHECK_EVERY, COPY_CHECK_EVERY);
    let (mut bytes, mut moved_at) = (0, Instant::now());
    tokio::pin!(placing);
    loop {
        tokio::select! {
            placed = &mut placing => return Some(placed),
            _ = check.tick() => {
                let reading = writing.clone();
                let read = tokio::task::spawn_blocking(move || std::fs::metadata(reading));
                // A read that hangs, as on a stuck mount, counts as no byte moved.
                if let Ok(Ok(Ok(metadata))) = tokio::time::timeout(COPY_CHECK_EVERY, read).await
                    && metadata.len() != bytes
                {
                    (bytes, moved_at) = (metadata.len(), Instant::now());
                } else if moved_at.elapsed() >= COPY_STALLED_AFTER {
                    return None;
                }
            }
        }
    }
}

/// Whether a move of the Title is queued or running; `start_file_work` waits while it is.
pub(crate) fn moving(connection: &Connection, title_id: &TitleId) -> Result<bool, StoreError> {
    Ok(connection
        .query_row(
            &format!(
                "SELECT 1 FROM task WHERE json_extract(body, '$.change.title_id') = ?1
                     AND json_extract(body, '$.state') IN ('queued', 'running') AND {}
                 LIMIT 1",
                handled(2)
            ),
            params![title_id.as_str(), file_move()],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// What becomes of a copied file's old one. A scan lists only a film's or an episode's own video.
fn left_beside(moved: &Moved) -> String {
    if is_main_video(Path::new(moved.path.as_str())) {
        LISTED_BESIDE.to_owned()
    } else {
        format!("delete the old file in {} yourself", moved.from)
    }
}

/// A file a move left in its old place.
#[derive(Debug, Clone)]
pub(crate) struct Left {
    media_path_id: MediaPathId,
    path: LibraryPath,
    /// Names the file.
    pub why: String,
    /// Its copy is in the new place; else it did not move.
    pub moved: bool,
}

/// Each file the Title's moves left in its old place. Whether it is still there is for
/// [`Engine::still_left`].
pub(crate) fn left_behind(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Vec<Left>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "SELECT id, body FROM task WHERE json_extract(body, '$.change.title_id') = ?1 AND {}
         ORDER BY id",
        handled(2)
    ))?;
    let rows = statement.query_map(params![title_id.as_str(), file_move()], task::pair)?;
    let mut last = BTreeMap::new();
    for task in task::decoded(rows)? {
        let Some(file) = task.file else { continue };
        let moved = match task.state {
            TaskState::Failed => Some(false),
            TaskState::Done => Some(true),
            _ => None,
        };
        last.insert((file.media_path_id, file.path), moved.zip(task.reason));
    }
    let mut left = Vec::new();
    for ((media_path_id, path), why) in last {
        let Some((moved, why)) = why else { continue };
        // Moved back since: the Title's own file.
        if moved && media_file::titles_at(connection, &media_path_id, &path)?.contains(title_id) {
            continue;
        }
        // `OperationError::file` names the file first.
        let why = if why.starts_with(&format!("{path}: ")) {
            why
        } else {
            format!("{path}: {why}")
        };
        left.push(Left {
            media_path_id,
            path,
            why,
            moved,
        });
    }
    Ok(left)
}

fn file_move() -> String {
    serde_json::Value::from([FILE_MOVE]).to_string()
}

#[cfg(test)]
pub(crate) mod testing {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use bowerbird_config::Live;
    use bowerbird_core::fake::{FakeContainerReader, FakeDownloadClient, FakeMetadataSource};
    use bowerbird_core::id::{LibraryId, ProfileId};
    use bowerbird_core::plugin::DownloadClient;
    use bowerbird_core::store::Store;
    use bowerbird_core::{
        EventBus, ExternalIds, Kind, Library, MediaPath, Mode, PartState, Revision, Scope,
    };
    use bowerbird_library::placer::FilePlacer;
    use bowerbird_library::{LiveLibrary, NewMediaFile};
    use bowerbird_profiles::Profiles;
    use bowerbird_titles::want::NewWant;

    use super::*;
    use crate::{DownloadSettings, EngineSettings, Plugins, ScheduleSettings};

    pub(crate) const FILM: &str = "Salt Meridian (2015)/Salt Meridian (2015).mkv";
    pub(crate) const FOLDER: &str = "Salt Meridian (2015)";

    /// An engine with a held film in `films`, and an empty `archive`.
    pub(crate) struct Held {
        pub dir: tempfile::TempDir,
        pub store: Store,
        pub engine: Engine,
        pub title_id: TitleId,
    }

    pub(crate) async fn held() -> Held {
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_titles::testing::store(dir.path());
        let paths = [
            ("films", dir.path().join("films")),
            ("archive", dir.path().join("archive")),
        ];
        for (_, path) in &paths {
            std::fs::create_dir_all(path).unwrap();
        }
        std::fs::create_dir_all(dir.path().join("films").join(FOLDER)).unwrap();
        std::fs::write(dir.path().join("films").join(FILM), b"the film").unwrap();
        let library = Library {
            media_paths: paths
                .iter()
                .map(|(id, path)| MediaPath {
                    id: MediaPathId::new(*id),
                    path: path.clone(),
                    download_folder: None,
                    films: false,
                    shows: false,
                    tags: Vec::new(),
                })
                .collect(),
        };
        let libraries = Arc::new(BTreeMap::from([(LibraryId::new(Library::ID), library)]));
        let live_library = LiveLibrary::new(tokio::sync::watch::channel(libraries).1);
        let client: Arc<dyn DownloadClient> = Arc::new(FakeDownloadClient::default());
        let plugins = Plugins {
            metadata_source: Arc::new(FakeMetadataSource::default()),
            indexers: Arc::new(BTreeMap::new),
            profiles: Profiles::new(tokio::sync::watch::channel(Arc::new(BTreeMap::new())).1),
            download_client: Arc::new(move || Some(client.clone())),
            former_client: Arc::new(|_, _| None),
            processor: None,
            container_reader: Arc::new(FakeContainerReader),
            placer: Arc::new(FilePlacer),
            seeding_rules: Arc::new(|_| bowerbird_core::SeedingRule::UNMANAGED),
            cross_seeding: Arc::new(|_| None),
            hit_and_run_threshold: Arc::new(|_| None),
        };
        let bus = EventBus::default();
        let engine = Engine::new(
            Live::fixed(EngineSettings::default()),
            Live::fixed(Default::default()),
            Live::fixed(Default::default()),
            Live::fixed(Default::default()),
            Live::fixed(Default::default()),
            Live::fixed(DownloadSettings::default()),
            Live::fixed(ScheduleSettings::default()),
            Live::fixed(Default::default()),
            store.clone(),
            bus.clone(),
            plugins,
            live_library,
            Default::default(),
            Mode::default(),
        );
        let title_id = store
            .call(move |c| {
                let new = NewWant {
                    kind: Kind::Film,
                    name: "Salt Meridian".into(),
                    year: Some(2015),
                    ids: ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                };
                let title_id = want::add(c, &bus, new, "local")?.title.id;
                let part_id = want::film_part(c, &title_id)?;
                want::set_part_state(c, &part_id, PartState::Available)?;
                media_file::record(
                    c,
                    &NewMediaFile {
                        part_id,
                        media_path_id: MediaPathId::new("films"),
                        path: LibraryPath::new(FILM),
                        bytes: 8,
                        quality: serde_json::from_str(
                            r#"{"resolution":"720p","three_d":false,"interlaced":false}"#,
                        )?,
                        revision: Revision::default(),
                        resolution: Err(bowerbird_core::plugin::Unchecked::Unreadable),
                        unchecked: None,
                        judged_bytes: None,
                        header: Default::default(),
                        tracks: None,
                        piece: None,
                    },
                )?;
                Ok(title_id)
            })
            .await
            .unwrap();
        Held {
            dir,
            store,
            engine,
            title_id,
        }
    }
}

/// What a start finds after a file Task's crash past its rename, set up as the crash left it:
/// nothing outside can stop a move between its rename and its record.
#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "a test renames and copies as the move did before the crash"
)]
mod tests {
    use bowerbird_core::store::Store;

    use super::testing::{FILM, FOLDER, Held, held};
    use super::*;

    struct Crashed {
        dir: tempfile::TempDir,
        store: Store,
        engine: Engine,
        title_id: TitleId,
        task: TaskRecord,
    }

    /// A held film in `films` and its move's one Task to `archive`, queued as its plan left it.
    async fn crashed(method: MoveMethod) -> Crashed {
        let Held {
            dir,
            store,
            engine,
            title_id,
        } = held().await;
        let planned = (engine.plan_move(&title_id, Some(MediaPathId::new("archive"))))
            .await
            .unwrap();
        let (_, mut tasks) = move_tasks(planned, None, "ada").unwrap();
        let mut task = tasks.remove(0);
        task.file.as_mut().unwrap().method = method;
        let (queued, kinds) = (task.clone(), engine.kinds());
        store
            .call(move |c| task::queue(c, &kinds, &[queued]))
            .await
            .unwrap();
        Crashed {
            dir,
            store,
            engine,
            title_id,
            task,
        }
    }

    fn archived() -> FileAt {
        FileAt {
            media_path_id: MediaPathId::new("archive"),
            path: LibraryPath::new(FILM),
        }
    }

    impl Crashed {
        fn path(&self, relative: &str) -> PathBuf {
            self.dir.path().join(relative)
        }

        /// The destination, named as the Task does before it writes there.
        async fn named(&self) {
            let (id, at) = (self.task.id.clone(), archived());
            (self
                .store
                .call(move |c| in_flight::record(c, id.as_str(), &at)))
            .await
            .unwrap();
        }

        /// A start's answer: the Task's state, and where the Title's live files are recorded.
        async fn started(&self) -> (String, Vec<String>) {
            // A start has no earlier look at the disk.
            let looks = self.engine.inner.live_library.looks();
            looks.age(bowerbird_library::STANDS * 2);
            self.engine.requeue_cut_short_tasks().await;
            self.engine.run_tasks().await;
            let listed = (self.engine)
                .list_tasks(crate::TaskListInput::default())
                .await
                .unwrap();
            let title = self.title_id.clone();
            let files = self
                .store
                .call(move |c| {
                    Ok(media_file::live_of_title(c, &title)?
                        .into_iter()
                        .map(|f| format!("{}:{}", f.media_path_id, f.path))
                        .collect())
                })
                .await
                .unwrap();
            (listed.page.items[0].state.to_string(), files)
        }
    }

    #[tokio::test(start_paused = true)]
    async fn only_a_copy_that_grows_by_no_byte_stalls() {
        for grows in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let copy = dir.path().join("copy");
            std::fs::write(&copy, b"film").unwrap();
            let writing = copy.clone();
            let placing = async move {
                for minutes in 1..=30 {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    if grows && minutes % 9 == 0 {
                        std::fs::write(&writing, vec![0; minutes]).unwrap();
                    }
                }
            };
            let placed = unless_stalled(placing, copy).await;
            assert_eq!(placed.is_some(), grows);
        }
    }

    #[tokio::test]
    async fn a_start_after_the_rename_records_the_move_and_finishes_it() {
        let crashed = crashed(MoveMethod::Rename).await;
        crashed.named().await;
        std::fs::create_dir_all(crashed.path(&format!("archive/{FOLDER}"))).unwrap();
        std::fs::rename(
            crashed.path(&format!("films/{FILM}")),
            crashed.path(&format!("archive/{FILM}")),
        )
        .unwrap();

        let (state, files) = crashed.started().await;
        assert_eq!(state, "done");
        assert_eq!(files, [format!("archive:{FILM}")]);
        assert_eq!(
            std::fs::read(crashed.path(&format!("archive/{FILM}"))).unwrap(),
            b"the film"
        );
        assert!(!crashed.path(&format!("films/{FOLDER}")).exists());
    }

    #[tokio::test]
    async fn a_start_that_finds_a_strangers_file_ends_the_move_failed() {
        let crashed = crashed(MoveMethod::Rename).await;
        crashed.named().await;
        std::fs::create_dir_all(crashed.path(&format!("archive/{FOLDER}"))).unwrap();
        std::fs::write(crashed.path(&format!("archive/{FILM}")), b"a stranger").unwrap();

        let (state, files) = crashed.started().await;
        assert_eq!(state, "failed");
        assert_eq!(files, [format!("films:{FILM}")]);
        assert_eq!(
            std::fs::read(crashed.path(&format!("films/{FILM}"))).unwrap(),
            b"the film"
        );
        assert_eq!(
            std::fs::read(crashed.path(&format!("archive/{FILM}"))).unwrap(),
            b"a stranger"
        );
    }

    /// The file is copied again over what the last run left, before its record or after. An old file
    /// rewritten since it was queued was never copied: both files stay.
    #[tokio::test]
    async fn a_start_after_a_copy_got_its_name_copies_again_and_deletes_only_the_file_copied() {
        for (recorded, rewritten) in [(false, false), (true, false), (false, true), (true, true)] {
            let case = format!("recorded {recorded}, rewritten {rewritten}");
            let crashed = crashed(MoveMethod::Copy).await;
            let old = crashed.path(&format!("films/{FILM}"));
            let copy = crashed.path(&format!("archive/{FILM}"));
            std::fs::create_dir_all(crashed.path(&format!("archive/{FOLDER}"))).unwrap();
            // As a power cut can leave it.
            std::fs::write(&copy, [0; 8]).unwrap();
            crashed.named().await;
            if recorded {
                let (title, to) = (crashed.title_id.clone(), archived());
                let from = MediaPathId::new("films");
                (crashed.store.call(move |c| {
                    media_file::move_file(c, &title, &from, &to.path, &to.media_path_id)
                }))
                .await
                .unwrap();
            }
            if rewritten {
                std::fs::write(&old, b"new film").unwrap();
                let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
                (std::fs::File::options().write(true).open(&old).unwrap())
                    .set_modified(later)
                    .unwrap();
            }

            let (state, files) = crashed.started().await;
            let held = if recorded || !rewritten {
                "archive"
            } else {
                "films"
            };
            assert_eq!(files, [format!("{held}:{FILM}")], "{case}");
            if rewritten {
                assert_eq!(state, "failed", "{case}");
                assert_eq!(std::fs::read(&old).unwrap(), b"new film", "{case}");
            } else {
                assert_eq!(state, "done", "{case}");
                assert_eq!(std::fs::read(&copy).unwrap(), b"the film", "{case}");
                let folder = crashed.path(&format!("films/{FOLDER}"));
                assert!(!folder.exists(), "{case}");
            }
        }
    }
}

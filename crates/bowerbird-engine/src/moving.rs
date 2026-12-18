//! Move to: one Title's folder to another Media path, only when a person asks (#2128). Each
//! path it writes or deletes is in docs/architecture/file-safety.md.

use std::collections::{BTreeSet, HashSet};
use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use bowerbird_core::id::{JobId, MediaPathId, TitleId};
use bowerbird_core::plugin::{DestinationPath, PlacementMethod, SourcePath};
use bowerbird_core::{ErrorKind, Event, LibraryPath, OperationError, Size, Title, confined, date};
use bowerbird_library::guard::{self, Clearance, Guard, Identity};
use bowerbird_library::{in_flight, media_file, media_path_choice, media_path_storage};
use bowerbird_store::StoreError;
use bowerbird_wants::want::{self, Commit, TitleMediaPaths};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::engine::{Engine, FileWork};
use crate::job::{self, Job, JobState, NewStepResult, Stage, StepOutcome};

bowerbird_core::text_enum! {
    /// How a file gets to the other Media path.
    pub enum MoveMethod ("move method") {
        /// Its folder renamed on the same filesystem: the same file, hard links kept.
        Rename = "rename",
        /// Copied to another filesystem and checked byte for byte; then the old file is deleted.
        Copy = "copy",
    }
}

bowerbird_core::text_enum! {
    /// Why Move to refuses.
    pub enum MoveRefused ("move refusal") {
        /// Shadow writes nothing into a Media path.
        Shadow = "shadow",
        /// A Job of the Title is placing, or it is moving already.
        Busy = "busy",
        /// Either Media path's folder is missing or empty, maybe a drive not mounted.
        Absent = "absent",
        ReadOnly = "read_only",
        /// Either Media path overlaps another or one of Bowerbird's own folders, or the
        /// Title's folder leads out of its Media path.
        Overlap = "overlap",
        /// The destination already holds something under the Title folder's name.
        Taken = "taken",
        /// Too little free space at the destination for the copy.
        NoRoom = "no_room",
        /// The destination takes only the other Kind (`Library::takes_only`).
        OtherKind = "other_kind",
        /// The Title's folder holds another Title's file.
        SharedFolder = "shared_folder",
        /// A file of the Title sits at the Media path's root, in no folder of its own.
        Loose = "loose",
        /// The Title's files are in two folders or two Media paths.
        Split = "split",
        /// The files differ from the plan's.
        Changed = "changed",
    }
}

/// A file Move to takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MoveFile {
    /// The same in both Media paths.
    pub path: LibraryPath,
    pub bytes: u64,
    pub method: MoveMethod,
    /// Its Part's Download seeds and it is hard-linked: a copy costs its size until the
    /// Download leaves.
    pub seeding: bool,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct MoveRefusal {
    pub cause: MoveRefused,
    /// The values behind it, e.g. the space needed and free; empty when the cause says all.
    pub reason: String,
}

/// What Move to does, or did.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TitleMoveOutput {
    pub title: Title,
    /// Where its files are.
    pub from: MediaPathId,
    pub to: MediaPathId,
    /// The Media paths it may move to, in Config's order; `from` and those only for the other
    /// Kind are left out.
    pub offered: Vec<MediaPathId>,
    /// The Media path the placement rules pick for it now; null when none does.
    pub by_rules: Option<MediaPathId>,
    /// The Title's folder, the same name in both.
    pub folder: LibraryPath,
    /// Another filesystem: each file is copied, checked, then deleted from `from`.
    pub copies: bool,
    /// Every file in the folder with a UTF-8 name.
    pub files: Vec<MoveFile>,
    /// What a copy needs at `to`; 0 for a rename.
    pub needs_bytes: u64,
    /// `to`'s free space; null when it could not be read.
    pub free_bytes: Option<u64>,
    /// The old folder, absolute, removed once its files are deleted; null for a rename.
    pub deletes_folder: Option<PathBuf>,
    /// Empty when it may move.
    pub refused: Vec<MoveRefusal>,
    /// False for a plan.
    pub applied: bool,
    /// The Move to Job; null for a plan.
    pub job_id: Option<JobId>,
    /// What stayed at `from`, each with why: a file the Guard kept, a folder not empty.
    pub kept: Vec<String>,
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

/// A Move to Job's move, stored on the Job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Moving {
    /// The Caller who asked, as `Caller` displays.
    pub by: String,
    pub from: MediaPathId,
    pub to: MediaPathId,
    pub folder: LibraryPath,
    pub copies: bool,
    pub files: Vec<MovedFile>,
    /// The folder renamed into place, read before the rename: a folder at the destination
    /// with this identity is the move's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renamed: Option<Identity>,
    /// Its files are recorded at `to`: what is left is deleting the old ones.
    #[serde(default)]
    pub recorded: bool,
}

/// An old file as the plan read it: the delete after the copy deletes only that file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct MovedFile {
    pub path: LibraryPath,
    pub identity: Identity,
}

/// A copy's own folder at the destination's root; hidden, so a scan never adopts from it.
const MOVE_MARK: &str = ".bowerbird-move-";

pub(crate) fn move_folder_name(job: &JobId) -> String {
    format!("{MOVE_MARK}{job}")
}

pub(crate) fn is_move_folder_name(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .and_then(|name| name.strip_prefix(MOVE_MARK))
        .is_some_and(|job| job.parse::<JobId>().is_ok())
}

/// Holds a Title out of placing while it moves; dropped when the move ends.
struct MoveClaim {
    engine: Engine,
    title_id: TitleId,
}

impl Drop for MoveClaim {
    fn drop(&mut self) {
        self.engine
            .inner
            .moving
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.title_id);
    }
}

struct Planned {
    output: TitleMoveOutput,
    files: Vec<MovedFile>,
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
}

impl Engine {
    /// Plans Move to, and with `Commit::Apply` does it. An apply refuses, changing nothing,
    /// when the plan's `files` differ now. The move runs as a Job of its own task: a caller
    /// that leaves does not stop it.
    pub async fn move_title(
        &self,
        title_id: TitleId,
        to: Option<MediaPathId>,
        commit: Commit,
        shown: Option<Vec<MoveFile>>,
        by: String,
    ) -> Result<TitleMoveOutput, OperationError> {
        let named = to.is_some();
        let Planned { mut output, files } = self.plan_move(&title_id, to).await?;
        if commit == Commit::Plan {
            return Ok(output);
        }
        let (true, Some(shown)) = (named, shown) else {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "to apply, name the Media path and carry the plan's files: media_path_id, files",
            ));
        };
        let to = output.to.clone();
        if shown != output.files {
            output.refused.push(MoveRefusal {
                cause: MoveRefused::Changed,
                reason: "changed since the plan".into(),
            });
        }
        if let Some(reasons) = refusal_words(&output.refused) {
            return Err(OperationError::new(ErrorKind::Conflict, reasons)
                .with_hint("plan again for the move as it stands"));
        }
        let folder = output.folder.clone();
        let claim = self.claim_move(&title_id).await?;
        let moving = Moving {
            by,
            from: output.from.clone(),
            to: to.clone(),
            folder,
            copies: output.copies,
            files,
            renamed: None,
            recorded: false,
        };
        let step = NewStepResult::new(Stage::Move, "move", StepOutcome::Ok, start_words(&output));
        let (starting, id) = (moving.clone(), title_id.clone());
        let paths: Vec<LibraryPath> = output.files.iter().map(|f| f.path.clone()).collect();
        let job = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                let job = job::start_move(&transaction, &id, starting.clone(), &step)?;
                // A scan of the destination meanwhile leaves these to the move.
                for path in &paths {
                    in_flight::record(&transaction, &job.id, &starting.to, path)?;
                }
                transaction.commit()?;
                Ok(job)
            })
            .await?;
        let engine = self.clone();
        let task = tokio::spawn(async move {
            let _claim = claim;
            engine.run_move(job.id, title_id, moving).await
        });
        let (job, kept) = task
            .await
            .map_err(|_| OperationError::new(ErrorKind::Internal, "the move panicked"))??;
        output.applied = true;
        output.job_id = Some(job.id);
        output.kept = kept;
        Ok(output)
    }

    /// Ends what a restart cut short: a move whose files are recorded at the destination, or
    /// whose folder is there under its recorded identity, finishes; any other ends failed and
    /// leaves the Title where it was. Only at startup, before the start's sweep removes a copy's
    /// own folder.
    pub async fn end_interrupted_moves(&self) {
        let moves = match self.inner.store.call(|c| job::moves(c)).await {
            Ok(moves) => moves,
            Err(error) => {
                tracing::error!(%error, "reading moves a restart cut short");
                return;
            }
        };
        for (job_id, title_id, moving) in moves {
            if let Err(error) = self.end_interrupted(job_id, title_id, moving).await {
                tracing::error!(%error, "ending a move a restart cut short");
            }
        }
    }

    async fn end_interrupted(
        &self,
        job_id: JobId,
        title_id: TitleId,
        mut moving: Moving,
    ) -> Result<(), OperationError> {
        if !moving.recorded {
            let there = match (self.media_path_dir(&moving.to), moving.renamed) {
                (Some(to), Some(renamed)) => {
                    let at = to.join(moving.folder.as_str());
                    tokio::task::spawn_blocking(move || Identity::of(&at).ok() == Some(renamed))
                        .await
                        .unwrap_or(false)
                }
                _ => false,
            };
            if !there {
                let reason = "a restart cut the move short; nothing moved";
                return self.fail_move(&job_id, &moving, reason).await.map(drop);
            }
            let (id, title, recording) = (job_id.clone(), title_id.clone(), moving.clone());
            self.inner
                .store
                .call(move |c| record(c, &id, &title, &recording))
                .await?;
            moving.recorded = true;
        }
        let kept = self.delete_old(&moving).await?;
        self.finish_move(&job_id, &title_id, &moving, kept).await?;
        Ok(())
    }

    /// Whether a Job of the Title is placing, or it is moving already. Asked under the file
    /// work's lock, which a placement starts under.
    async fn move_busy(
        &self,
        slot: &Option<FileWork>,
        title_id: &TitleId,
    ) -> Result<Option<&'static str>, OperationError> {
        if (self.inner.moving.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .contains(title_id)
        {
            return Ok(Some("moving already"));
        }
        let working = slot.as_ref().map(|work| work.job_id.clone());
        let id = title_id.clone();
        let placing = self
            .inner
            .store
            .call(move |c| {
                Ok(job::running(c)?.into_iter().any(|row| {
                    row.job.title_id == id
                        && (matches!(row.job.stage, Stage::Process | Stage::Place)
                            || Some(&row.job.id) == working.as_ref())
                }))
            })
            .await?;
        Ok(placing.then_some("placing a Download"))
    }

    async fn claim_move(&self, title_id: &TitleId) -> Result<MoveClaim, OperationError> {
        let slot = self.inner.file_work.lock().await;
        if let Some(why) = self.move_busy(&slot, title_id).await? {
            return Err(
                OperationError::new(ErrorKind::Conflict, format!("not moved: {why}"))
                    .with_hint("move again once it ends"),
            );
        }
        (self.inner.moving.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .insert(title_id.clone());
        Ok(MoveClaim {
            engine: self.clone(),
            title_id: title_id.clone(),
        })
    }

    /// Whether the Title is moving: its Jobs place nothing until the move ends.
    pub(crate) fn is_moving(&self, title_id: &TitleId) -> bool {
        (self.inner.moving.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .contains(title_id)
    }

    fn media_path_dir(&self, id: &MediaPathId) -> Option<PathBuf> {
        let library = self.inner.library_config.library()?;
        library
            .media_path(id)
            .map(|media_path| media_path.path.clone())
    }

    /// To `to`, or by default the Media path the rules pick, else the first offered.
    async fn plan_move(
        &self,
        title_id: &TitleId,
        to: Option<MediaPathId>,
    ) -> Result<Planned, OperationError> {
        let library =
            self.inner.library_config.library().ok_or_else(|| {
                OperationError::new(ErrorKind::Unavailable, "no Library in config")
            })?;
        if let Some(to) = to.as_ref().filter(|to| library.media_path(to).is_none()) {
            return Err(OperationError::new(
                ErrorKind::NotFound,
                format!("no Media path {to}"),
            ));
        }
        let own_folders = self.inner.library_config.own_folders().clone();
        let id = title_id.clone();
        let read = self
            .inner
            .store
            .call(move |c| read_for_move(c, &id, to, library, &own_folders))
            .await??;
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
        } = read;
        let (Some(to_dir), Some(from_dir)) = (self.media_path_dir(&to), self.media_path_dir(&from))
        else {
            return Err(OperationError::new(
                ErrorKind::Unavailable,
                "a Media path of the move left the config",
            ));
        };
        let to = &to;
        let placer = self.inner.plugins.placer.clone();
        let walking = (guard, from.clone(), folder.clone(), to_dir.clone(), seeding);
        let walked = tokio::task::spawn_blocking(move || {
            let (guard, from, folder, to_dir, seeding) = walking;
            let dir = guard::folder(&guard, &from, &folder)?;
            // A rename would move only the link; its files stay wherever it leads.
            if std::fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err(format!("{folder} is a symlink"));
            }
            let same = placer.same_filesystem(&dir, &to_dir);
            let taken = std::fs::symlink_metadata(to_dir.join(folder.as_str())).is_ok();
            let free = bowerbird_library::gauges::space(&to_dir)
                .ok()
                .map(|space| space.free);
            Ok::<_, String>((walk(&dir, &folder, &seeding), same, taken, free))
        })
        .await
        .map_err(|_| OperationError::new(ErrorKind::Internal, "reading the folder panicked"))?;
        let mut files = Vec::new();
        let mut moved = Vec::new();
        let mut copies = false;
        let mut free_bytes = None;
        let folder = &folder;
        match walked {
            Err(reason) => refused.push(MoveRefusal {
                cause: MoveRefused::Overlap,
                reason,
            }),
            Ok((walked, same, taken, free)) => {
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
                if taken {
                    refused.push(MoveRefusal {
                        cause: MoveRefused::Taken,
                        reason: format!("Media path {to} already holds {folder}"),
                    });
                }
                for (file, identity) in walked {
                    moved.push(MovedFile {
                        path: file.path.clone(),
                        identity,
                    });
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
        if let Some(free) = free_bytes.filter(|free| needs_bytes > *free) {
            refused.push(MoveRefusal {
                cause: MoveRefused::NoRoom,
                reason: format!(
                    "the copy needs {}, Media path {to} has {} free",
                    Size::from_bytes(needs_bytes),
                    Size::from_bytes(free)
                ),
            });
        }
        if let Some(why) = {
            let slot = self.inner.file_work.lock().await;
            self.move_busy(&slot, title_id).await?
        } {
            refused.insert(
                0,
                MoveRefusal {
                    cause: MoveRefused::Busy,
                    reason: why.into(),
                },
            );
        }
        if self.inner.mode.is_shadow() {
            refused.insert(
                0,
                MoveRefusal {
                    cause: MoveRefused::Shadow,
                    reason: String::new(),
                },
            );
        }
        let deletes_folder = copies.then(|| from_dir.join(folder.as_str()));
        Ok(Planned {
            output: TitleMoveOutput {
                title,
                from,
                to: to.clone(),
                offered,
                by_rules,
                folder: folder.clone(),
                copies,
                files,
                needs_bytes,
                free_bytes,
                deletes_folder,
                refused,
                applied: false,
                job_id: None,
                kept: Vec::new(),
            },
            files: moved,
        })
    }

    /// The move itself, its Job running. The Job ends either way; an error says why it failed.
    async fn run_move(
        &self,
        job_id: JobId,
        title_id: TitleId,
        mut moving: Moving,
    ) -> Result<(Job, Vec<String>), OperationError> {
        if moving.copies
            && let Err(reason) = self.copy(&job_id, &moving).await
        {
            return Err(self.fail_move(&job_id, &moving, &reason).await?);
        }
        let library = self.inner.library_config.library();
        let own_folders = self.inner.library_config.own_folders().clone();
        let (id, title, renaming) = (job_id.clone(), title_id.clone(), moving.clone());
        let staging = self
            .media_path_dir(&moving.to)
            .map(|to| to.join(move_folder_name(&job_id)));
        let staged = staging.clone();
        let renamed = self
            .inner
            .store
            .call(move |c| {
                let Some(library) = library else {
                    return Ok(Err("no Library in config".to_owned()));
                };
                let guard = Guard::new(c, library, &own_folders)?;
                let from = match (&staged, renaming.copies) {
                    (Some(staged), true) => staged.join(renaming.folder.as_str()),
                    _ => match guard::folder(&guard, &renaming.from, &renaming.folder) {
                        Ok(from) => from,
                        Err(reason) => return Ok(Err(reason)),
                    },
                };
                let mut renaming = renaming;
                match Identity::of(&from) {
                    Ok(identity) => renaming.renamed = Some(identity),
                    Err(error) => return Ok(Err(format!("{}: {error}", from.display()))),
                }
                job::set_moving(c, &id, renaming.clone())?;
                if let Err(error) =
                    guard::move_folder(&guard, &from, &renaming.to, &renaming.folder)
                {
                    return Ok(Err(format!("renaming {}: {error}", renaming.folder)));
                }
                // In the same call as the rename: no scan commits between the two.
                if let Err(error) = record(c, &id, &title, &renaming) {
                    tracing::warn!(%error, "recording a renamed move; the next start records it");
                    return Err(error);
                }
                renaming.recorded = true;
                Ok(Ok(renaming))
            })
            .await?;
        moving = match renamed {
            Ok(moving) => moving,
            Err(reason) => return Err(self.fail_move(&job_id, &moving, &reason).await?),
        };
        if let (Some(staging), Some(to)) = (staging, self.media_path_dir(&moving.to))
            && moving.copies
        {
            let removed =
                tokio::task::spawn_blocking(move || confined::remove_dir_all(&to, &staging)).await;
            if !matches!(removed, Ok(Ok(()))) {
                tracing::warn!("removing a move's emptied copy folder; the next start removes it");
            }
        }
        let kept = self.delete_old(&moving).await?;
        let job = self
            .finish_move(&job_id, &title_id, &moving, kept.clone())
            .await?;
        Ok((job, kept))
    }

    /// Copies every file into the move's own folder at the destination, then reads both copies
    /// through: any difference fails it, and the copy is removed.
    async fn copy(&self, job_id: &JobId, moving: &Moving) -> Result<(), String> {
        let library = self
            .inner
            .library_config
            .library()
            .ok_or_else(|| "no Library in config".to_owned())?;
        let (Some(from), Some(to)) = (
            library.media_path(&moving.from),
            library.media_path(&moving.to),
        ) else {
            return Err("a Media path of the move left the config".into());
        };
        let (from_dir, to_dir) = (from.path.clone(), to.path.clone());
        let staging = to_dir.join(move_folder_name(job_id));
        let id = to.id.clone();
        let probe = (self.inner.store)
            .call(move |c| media_path_storage::get(c, &id))
            .await
            .ok()
            .flatten();
        // Never a hard link: the old file is deleted once the copy is checked.
        let mut methods: Vec<PlacementMethod> = to
            .storage
            .methods_with(probe.as_ref().and_then(|p| p.methods_at(&to_dir)))
            .iter()
            .copied()
            .filter(|m| {
                matches!(
                    m,
                    PlacementMethod::BlockShare | PlacementMethod::Reflink | PlacementMethod::Copy
                )
            })
            .collect();
        if methods.is_empty() {
            methods.push(PlacementMethod::Copy);
        }
        let mut pairs = Vec::new();
        for file in &moving.files {
            let source = from_dir.join(file.path.as_str());
            let copy = staging.join(file.path.as_str());
            let placed = self
                .inner
                .plugins
                .placer
                .place(
                    SourcePath::new(source.clone()),
                    DestinationPath::new(copy.clone()),
                    job_id,
                    &methods,
                    None,
                )
                .await;
            if let Err(error) = placed {
                self.remove_copy(&to_dir, &staging).await;
                return Err(format!("copying {}: {}", file.path, error.message));
            }
            pairs.push((file.path.clone(), source, copy));
        }
        let checked = tokio::task::spawn_blocking(move || {
            for (path, source, copy) in pairs {
                match same_bytes(&source, &copy) {
                    Ok(true) => {}
                    Ok(false) => return Err(format!("the copy of {path} differs from it")),
                    Err(error) => return Err(format!("checking the copy of {path}: {error}")),
                }
            }
            Ok(())
        })
        .await
        .unwrap_or_else(|_| Err("checking the copies panicked".into()));
        if checked.is_err() {
            self.remove_copy(&to_dir, &staging).await;
        }
        checked
    }

    async fn remove_copy(&self, to_dir: &Path, staging: &Path) {
        let (to_dir, staging) = (to_dir.to_path_buf(), staging.to_path_buf());
        let removed =
            tokio::task::spawn_blocking(move || confined::remove_dir_all(&to_dir, &staging)).await;
        if !matches!(removed, Ok(Ok(()))) {
            tracing::warn!("removing a failed move's copy; the next start removes it");
        }
    }

    /// After a copy is recorded: deletes each old file the Guard clears, then each emptied
    /// folder, deepest first. What stays is said, never an error.
    async fn delete_old(&self, moving: &Moving) -> Result<Vec<String>, OperationError> {
        if !moving.copies {
            return Ok(Vec::new());
        }
        let Some(library) = self.inner.library_config.library() else {
            return Ok(vec!["no Library in config; the old files stay".into()]);
        };
        let own_folders = self.inner.library_config.own_folders().clone();
        let moving = moving.clone();
        let left = self
            .inner
            .store
            .call(move |c| {
                let guard = Guard::new(c, library, &own_folders)?;
                let mut left = Vec::new();
                let mut cleared = Vec::new();
                for file in &moving.files {
                    match guard::clear_copied(c, &guard, &moving.from, &file.path, file.identity)? {
                        Clearance::Delete(file) => cleared.push(file),
                        Clearance::Keep => {}
                        Clearance::Refused(reason) => left.push(reason),
                    }
                }
                for file in &cleared {
                    if let Err(error) = guard::delete(file) {
                        left.push(format!("{}: {error}", file.path().display()));
                    }
                }
                let mut folders: BTreeSet<(usize, LibraryPath)> = BTreeSet::new();
                for file in &moving.files {
                    let mut at = file.path.as_str();
                    while let Some((parent, _)) = at.rsplit_once('/') {
                        folders.insert((parent.matches('/').count(), LibraryPath::new(parent)));
                        at = parent;
                    }
                }
                for (_, folder) in folders.iter().rev() {
                    match guard::remove_emptied_folder(&guard, &moving.from, folder) {
                        Ok(()) => {}
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                        Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => {
                            left.push(format!("{folder} is not empty"));
                        }
                        Err(error) => left.push(format!("{folder}: {error}")),
                    }
                }
                Ok(left)
            })
            .await?;
        Ok(left)
    }

    async fn finish_move(
        &self,
        job_id: &JobId,
        title_id: &TitleId,
        moving: &Moving,
        kept: Vec<String>,
    ) -> Result<Job, OperationError> {
        let (from_dir, to_dir) = (
            self.media_path_dir(&moving.from).unwrap_or_default(),
            self.media_path_dir(&moving.to).unwrap_or_default(),
        );
        let (id, title_id, moving) = (job_id.clone(), title_id.clone(), moving.clone());
        let (job, logged) = self
            .inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                let mut reason = format!("moved to Media path {}", moving.to);
                if !kept.is_empty() {
                    reason.push_str(&format!("; kept: {}", kept.join("; ")));
                }
                let step = NewStepResult::new(Stage::Move, "move", StepOutcome::Ok, reason);
                let job = job::end_move(&transaction, &id, JobState::Succeeded, &step)?;
                let event = Event::TitleMoved {
                    by: moving.by.clone(),
                    title: want::title(&transaction, &title_id)?,
                    from: moving.from.clone(),
                    to: moving.to.clone(),
                    from_folder: from_dir.join(moving.folder.as_str()),
                    to_folder: to_dir.join(moving.folder.as_str()),
                    files: u32::try_from(moving.files.len()).unwrap_or(u32::MAX),
                    copied: moving.copies,
                    kept,
                };
                let logged = bowerbird_store::event_log::append(&transaction, &event)?;
                transaction.commit()?;
                Ok((job, logged))
            })
            .await?;
        self.inner.bus.publish(logged);
        Ok(job)
    }

    /// Ends the Job failed with `reason`; the Title stays where it was. The error to answer.
    async fn fail_move(
        &self,
        job_id: &JobId,
        moving: &Moving,
        reason: &str,
    ) -> Result<OperationError, OperationError> {
        if moving.copies
            && let Some(to) = self.media_path_dir(&moving.to)
        {
            self.remove_copy(&to, &to.join(move_folder_name(job_id)))
                .await;
        }
        let (id, step) = (
            job_id.clone(),
            NewStepResult::new(Stage::Move, "move", StepOutcome::Failed, reason),
        );
        self.inner
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                in_flight::forget(&transaction, &id)?;
                job::end_move(&transaction, &id, JobState::Failed, &step)?;
                transaction.commit()?;
                Ok(())
            })
            .await?;
        Ok(OperationError::new(
            ErrorKind::Conflict,
            format!("not moved: {reason}"),
        ))
    }
}

/// Records the Title's files at the destination, and the destination as its Media path.
fn record(
    connection: &mut Connection,
    job_id: &JobId,
    title_id: &TitleId,
    moving: &Moving,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    media_file::move_folder(
        &transaction,
        title_id,
        &moving.from,
        &moving.folder,
        &moving.to,
    )?;
    want::pick_media_path(&transaction, title_id, &moving.to)?;
    in_flight::forget(&transaction, job_id)?;
    job::set_moving(
        &transaction,
        job_id,
        Moving {
            recorded: true,
            ..moving.clone()
        },
    )?;
    transaction.commit()?;
    Ok(())
}

fn read_for_move(
    connection: &mut Connection,
    title_id: &TitleId,
    to: Option<MediaPathId>,
    library: bowerbird_core::Library,
    own_folders: &bowerbird_library::OwnFolders,
) -> Result<Result<ReadForMove, OperationError>, StoreError> {
    let title = want::title(connection, title_id)?;
    if title.removed {
        return Ok(Err(OperationError::new(
            ErrorKind::Conflict,
            format!("{} was removed from the Library", title.name),
        )));
    }
    let live = media_file::live_of_title(connection, title_id)?;
    let placed = want::media_paths_of_title(connection, title_id)?;
    let Some(from) = placed
        .current
        .clone()
        .or_else(|| live.first().map(|f| f.media_path_id.clone()))
    else {
        return Ok(Err(OperationError::new(
            ErrorKind::InvalidInput,
            format!("{} has no files on disk", title.name),
        )));
    };
    let by_rules = media_path_choice::choose(&library, &title, &TitleMediaPaths::default())
        .map(|choice| choice.media_path_id);
    let offered: Vec<MediaPathId> = media_path_choice::offered(&library, &title, None)
        .into_iter()
        .filter(|id| *id != from)
        .collect();
    let to = match to {
        Some(to) if to == from => {
            return Ok(Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("{} is in Media path {to} already", title.name),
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
                    format!("no other Media path takes {}", title.name),
                )));
            }
        },
    };
    let mut refused = Vec::new();
    // `plan_move` already refused an unknown `to`.
    if let Some(media_path) = library.media_path(&to)
        && library.takes_only(media_path, !title.kind.is_show())
    {
        refused.push(MoveRefusal {
            cause: MoveRefused::OtherKind,
            reason: format!("Media path {to} takes no {}s", title.kind),
        });
    }
    let media_paths: HashSet<&MediaPathId> = live.iter().map(|f| &f.media_path_id).collect();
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
    if media_paths.len() > 1 {
        let mut ids: Vec<&str> = media_paths.iter().map(|id| id.as_str()).collect();
        ids.sort_unstable();
        refused.push(MoveRefusal {
            cause: MoveRefused::Split,
            reason: ids.join(", "),
        });
    } else if folders.iter().flatten().count() > 1 {
        let mut names: Vec<&str> = folders.iter().flatten().copied().collect();
        names.sort_unstable();
        refused.push(MoveRefusal {
            cause: MoveRefused::Split,
            reason: names.join(", "),
        });
    }
    let others = media_file::other_titles_in(connection, &from, &folder, title_id)?;
    if let Some(other) = others.first() {
        let other = want::title(connection, other)?;
        refused.push(MoveRefusal {
            cause: MoveRefused::SharedFolder,
            reason: format!("{folder} also holds a file of {}", other.name),
        });
    }
    let guard = Guard::new(connection, library.clone(), own_folders)?;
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
    Ok(Ok(ReadForMove {
        title,
        from,
        to,
        offered,
        folder,
        refused,
        seeding,
        guard,
        by_rules,
    }))
}

/// Every regular file with a UTF-8 name under `dir`, the folder `folder` of its Media path, by
/// path, each with its identity. A rename takes the rest along; a copy leaves it at `from`.
fn walk(
    dir: &Path,
    folder: &LibraryPath,
    seeding: &HashSet<LibraryPath>,
) -> io::Result<Vec<(MoveFile, Identity)>> {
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
                    Identity::of(&entry.path())?,
                ));
            }
        }
    }
    found.sort_by(|a, b| a.0.path.as_str().cmp(b.0.path.as_str()));
    Ok(found)
}

/// Whether the two files hold the same bytes, read through.
fn same_bytes(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut left, mut right) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    loop {
        let read = read_full(&mut a, &mut left)?;
        if read != read_full(&mut b, &mut right)? || left[..read] != right[..read] {
            return Ok(false);
        }
        if read == 0 {
            return Ok(true);
        }
    }
}

fn read_full(file: &mut File, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match file.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}

fn start_words(output: &TitleMoveOutput) -> String {
    let files = output.files.len();
    let noun = if files == 1 { "file" } else { "files" };
    if output.copies {
        format!(
            "copying {files} {noun}, {}, from Media path {} to {}",
            Size::from_bytes(output.needs_bytes),
            output.from,
            output.to
        )
    } else {
        format!(
            "renaming {} from Media path {} to {}",
            output.folder, output.from, output.to
        )
    }
}

/// What a start finds after a crash past the rename, set up as the crash left it: nothing
/// outside can stop a move between its rename and its record.
#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "a test renames and copies as the move did before the crash"
)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use bowerbird_core::fake::{
        FakeContainerReader, FakeDownloadClient, FakeMetadataSource, FakePlacer,
    };
    use bowerbird_core::id::{LibraryId, ProfileId};
    use bowerbird_core::plugin::DownloadClient;
    use bowerbird_core::{
        EventBus, ExternalIds, Kind, Library, MediaPath, Mode, PartState, Revision, Scope, Storage,
    };
    use bowerbird_library::{LibraryConfig, NewMediaFile};
    use bowerbird_rules::Profiles;
    use bowerbird_settings::Live;
    use bowerbird_store::Store;
    use bowerbird_wants::want::NewWant;

    use super::*;
    use crate::{DownloadSettings, EngineSettings, Plugins, TrackerSettings};

    const FOLDER: &str = "Salt Meridian (2015)";
    const FILM: &str = "Salt Meridian (2015)/Salt Meridian (2015).mkv";

    struct Crashed {
        dir: tempfile::TempDir,
        store: Store,
        engine: Engine,
        title_id: TitleId,
        job_id: JobId,
    }

    /// A held film in `films` and a running Move to Job to `archive`, as its plan left it.
    async fn crashed(copies: bool) -> Crashed {
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_wants::testing::store(dir.path());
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
                    storage: Storage::default(),
                    placement: Vec::new(),
                })
                .collect(),
            max_gone: bowerbird_core::Percent::whole(10),
            auto_adopt: true,
            adopted_profile: None,
            adopted_follow: false,
            default_for_films: Some(MediaPathId::new("films")),
            default_for_shows: Some(MediaPathId::new("films")),
        };
        let libraries = Arc::new(BTreeMap::from([(LibraryId::new(Library::ID), library)]));
        let library_config = LibraryConfig::new(tokio::sync::watch::channel(libraries).1);
        let client: Arc<dyn DownloadClient> = Arc::new(FakeDownloadClient::default());
        let plugins = Plugins {
            metadata_source: Arc::new(FakeMetadataSource::default()),
            indexers: Arc::new(BTreeMap::new),
            profiles: Profiles::new(tokio::sync::watch::channel(Arc::new(BTreeMap::new())).1),
            download_client: Arc::new(move || Some(client.clone())),
            processor: None,
            container_reader: Arc::new(FakeContainerReader),
            placer: Arc::new(FakePlacer::default()),
            seeding_rules: Arc::new(|_| bowerbird_core::SeedingRule::UNMANAGED),
        };
        let bus = EventBus::default();
        let engine = Engine::new(
            Live::fixed(EngineSettings::default()),
            Live::fixed(DownloadSettings::default()),
            Live::fixed(bowerbird_wants::WantSettings::default()),
            Live::fixed(TrackerSettings::default()),
            store.clone(),
            bus.clone(),
            plugins,
            library_config,
            Default::default(),
            Mode::default(),
        );
        let old = Identity::of(&dir.path().join("films").join(FILM)).unwrap();
        let (title_id, job_id) = store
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
                        quality: serde_json::from_str(r#"{"resolution":"720p"}"#)?,
                        revision: Revision::default(),
                        unchecked: None,
                        judged_bytes: None,
                        header: Default::default(),
                        tracks: None,
                        piece: None,
                    },
                )?;
                let moving = Moving {
                    by: "ada".into(),
                    from: MediaPathId::new("films"),
                    to: MediaPathId::new("archive"),
                    folder: LibraryPath::new(FOLDER),
                    copies,
                    files: vec![MovedFile {
                        path: LibraryPath::new(FILM),
                        identity: old,
                    }],
                    renamed: None,
                    recorded: false,
                };
                let step = NewStepResult::new(Stage::Move, "move", StepOutcome::Ok, "moving");
                let job = job::start_move(c, &title_id, moving, &step)?;
                Ok((title_id, job.id))
            })
            .await
            .unwrap();
        Crashed {
            dir,
            store,
            engine,
            title_id,
            job_id,
        }
    }

    impl Crashed {
        fn path(&self, relative: &str) -> PathBuf {
            self.dir.path().join(relative)
        }

        async fn moving(&self) -> Moving {
            let id = self.job_id.clone();
            let job = self.store.call(move |c| job::read(c, &id)).await.unwrap();
            job.moving.unwrap()
        }

        /// The folder about to be renamed, recorded as the move does before the rename.
        async fn renaming(&self, folder: &str) {
            let mut moving = self.moving().await;
            moving.renamed = Some(Identity::of(&self.path(folder)).unwrap());
            let id = self.job_id.clone();
            (self.store.call(move |c| job::set_moving(c, &id, moving)))
                .await
                .unwrap();
        }

        /// A start's answer: the Job's state, and where the Title's live files are recorded.
        async fn started(&self) -> (JobState, Vec<String>) {
            self.engine.end_interrupted_moves().await;
            let (job, title) = (self.job_id.clone(), self.title_id.clone());
            self.store
                .call(move |c| {
                    let state = job::get(c, &job)?.job.state;
                    let files = media_file::live_of_title(c, &title)?
                        .into_iter()
                        .map(|f| format!("{}:{}", f.media_path_id, f.path))
                        .collect();
                    Ok((state, files))
                })
                .await
                .unwrap()
        }
    }

    // Mutation: `end_interrupted` failing every unrecorded move: the Job fails, the record
    // stays at `films`.
    #[tokio::test]
    async fn a_start_after_the_rename_records_the_move_and_finishes_it() {
        let crashed = crashed(false).await;
        crashed.renaming(&format!("films/{FOLDER}")).await;
        std::fs::rename(
            crashed.path(&format!("films/{FOLDER}")),
            crashed.path(&format!("archive/{FOLDER}")),
        )
        .unwrap();

        let (state, files) = crashed.started().await;
        assert_eq!(state, JobState::Succeeded);
        assert_eq!(files, [format!("archive:{FILM}")]);
        assert!(crashed.path(&format!("archive/{FILM}")).exists());
    }

    // Mutation: the identity check dropped: the stranger's folder is recorded as the move's.
    #[tokio::test]
    async fn a_start_that_finds_a_strangers_folder_ends_the_move_failed() {
        let crashed = crashed(false).await;
        crashed.renaming(&format!("films/{FOLDER}")).await;
        std::fs::create_dir_all(crashed.path(&format!("archive/{FOLDER}"))).unwrap();

        let (state, files) = crashed.started().await;
        assert_eq!(state, JobState::Failed);
        assert_eq!(files, [format!("films:{FILM}")]);
        assert!(crashed.path(&format!("films/{FILM}")).exists());
    }

    // Mutation: `delete_old` skipped at a start: the old file stays.
    #[tokio::test]
    async fn a_start_after_a_copy_was_recorded_deletes_the_old_files() {
        let crashed = crashed(true).await;
        std::fs::create_dir_all(crashed.path(&format!("archive/{FOLDER}"))).unwrap();
        std::fs::copy(
            crashed.path(&format!("films/{FILM}")),
            crashed.path(&format!("archive/{FILM}")),
        )
        .unwrap();
        let (id, title, moving) = (
            crashed.job_id.clone(),
            crashed.title_id.clone(),
            crashed.moving().await,
        );
        (crashed.store.call(move |c| record(c, &id, &title, &moving)))
            .await
            .unwrap();

        let (state, files) = crashed.started().await;
        assert_eq!(state, JobState::Succeeded);
        assert_eq!(files, [format!("archive:{FILM}")]);
        assert!(!crashed.path(&format!("films/{FOLDER}")).exists());
        assert_eq!(
            std::fs::read(crashed.path(&format!("archive/{FILM}"))).unwrap(),
            b"the film"
        );
    }
}

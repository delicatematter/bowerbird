//! `file_incomplete` and `file_longer`: one Warning per held file its rule finds something in,
//! while the file stays. Both are raised where headers are read, at a scan and, for
//! `file_longer`, at placement. A scan judges stored running times, without a second read.

use std::collections::{BTreeSet, HashMap, HashSet, hash_map};

use bowerbird_core::id::{MediaPathId, PartId, TitleId, WantId};
use bowerbird_core::store::StoreError;
use bowerbird_core::{
    Announced, LoggedEvent, PartState, Want, WantState, WarningCause, WarningKind,
};
use bowerbird_titles::want;
use bowerbird_titles::warning::{self, HeldFileWarning, NewWarning, Subject};
use rusqlite::Connection;

use crate::media_file::{self, JudgedFile, LongerFile};

/// One `file_incomplete` per incomplete file of the Media path while it stays. A Part a Want covers
/// counts as missing when its file [`bowerbird_core::Incomplete::holds_nothing`], so a Done Want reopens and
/// the Part is searched; its file goes only when a new one replaces it.
pub(crate) fn warn_incomplete(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let kind = WarningKind::FileIncomplete;
    let found = media_file::incomplete(connection, media_path_id)?;
    let settled = close_settled(connection, media_path_id, kind, &found)?;
    let mut logged = settled.logged;
    let mut changed = BTreeSet::new();
    // The file stays and is whole: the Part its Warning made missing is held again.
    for warning in settled.closed {
        for part_id in &warning.part_ids {
            let missing = want::part(connection, part_id)?.state == PartState::Missing;
            if missing && media_file::holds_whole(connection, part_id)? {
                want::set_part_state(connection, part_id, PartState::Available)?;
                changed.insert(warning.title_id.clone());
            }
        }
    }
    // One read per Title, not per file: one show may hold thousands.
    let mut wants: HashMap<TitleId, Option<Want>> = HashMap::new();
    let mut new = Vec::new();
    for file in found {
        let want = match wants.entry(file.title_id.clone()) {
            hash_map::Entry::Occupied(entry) => entry.into_mut(),
            hash_map::Entry::Vacant(entry) => {
                let want = want::of_title(connection, &file.title_id)?.filter(|want| {
                    want.matched && want.state != WantState::Canceled && !want.title.removed
                });
                entry.insert(want)
            }
        };
        if let Some(want) = want.as_ref().filter(|_| file.why.holds_nothing()) {
            for part_id in &file.part_ids {
                let part = want::part(connection, part_id)?;
                let covered = want.scope.includes(&part, Announced::Before)
                    || want.scope.includes(&part, Announced::Later);
                if part.state == PartState::Available && covered {
                    want::set_part_state(connection, part_id, PartState::Missing)?;
                    want::found_missing(connection, [part_id])?;
                    changed.insert(file.title_id.clone());
                }
            }
        }
        if !settled.open.contains(&key(&file)) {
            new.push((file, want.as_ref().map(|want| want.id.clone())));
        }
    }
    logged.extend(raise(connection, kind, new, |why| {
        (why.words(), Some(why.cause()))
    })?);
    for title_id in changed {
        logged.extend(want::fulfill(connection, &title_id)?);
    }
    Ok(logged)
}

/// One `file_longer` per [`media_file::longer`] file of the Media path while it stays that long.
pub(crate) fn warn_longer(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let found = media_file::longer(connection, media_path_id)?;
    let settled = close_settled(connection, media_path_id, WarningKind::FileLonger, &found)?;
    let mut logged = settled.logged;
    let new = (found.into_iter()).filter(|file| !settled.open.contains(&key(file)));
    logged.extend(raise_longer(connection, new)?);
    Ok(logged)
}

/// After a placement: the Title's `file_longer` about the `placed` Parts' old files close,
/// and the new files are judged.
pub fn warn_placed(
    connection: &Connection,
    title_id: &TitleId,
    placed: &[PartId],
) -> Result<Vec<LoggedEvent>, StoreError> {
    let subject = Subject::Title(title_id.clone());
    let mut logged = Vec::new();
    for open in warning::open_about(connection, &subject, WarningKind::FileLonger)? {
        if open.parts.iter().all(|part| placed.contains(&part.id)) {
            logged.push(warning::close(connection, &open.id)?);
        }
    }
    logged.extend(raise_longer(
        connection,
        media_file::longer_at(connection, placed)?,
    )?);
    Ok(logged)
}

fn raise_longer(
    connection: &Connection,
    files: impl IntoIterator<Item = LongerFile>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let files = files.into_iter().map(|file| (file, None));
    raise(connection, WarningKind::FileLonger, files, |why| {
        (why.words(), None)
    })
}

type Key = (TitleId, String);

fn key<T>(file: &JudgedFile<T>) -> Key {
    (file.title_id.clone(), file.path.as_str().to_owned())
}

struct Settled {
    closed: Vec<HeldFileWarning>,
    /// The files a Warning left open names.
    open: HashSet<Key>,
    logged: Vec<LoggedEvent>,
}

/// Closes each Warning of `kind` whose file is not among `found`, all the Media path has now. An
/// open one that stays, dismissed or not, is left as it is. A refused Release's closes on placement
/// instead.
fn close_settled<T>(
    connection: &Connection,
    media_path_id: &MediaPathId,
    kind: WarningKind,
    found: &[JudgedFile<T>],
) -> Result<Settled, StoreError> {
    // Sets: one show's first scan may find thousands of files.
    let found: HashSet<Key> = found.iter().map(key).collect();
    let ever_held = media_file::ever_held(connection, media_path_id)?;
    let mut settled = Settled {
        closed: Vec::new(),
        open: HashSet::new(),
        logged: Vec::new(),
    };
    for warning in warning::open_about_held_files(connection, kind)? {
        // Another Media path's file: its own scan judges it.
        let here = (warning.paths.iter()).any(|path| {
            (warning.part_ids.iter())
                .any(|part_id| ever_held.contains(&(path.clone(), part_id.clone())))
        });
        let keys = (warning.paths.iter()).map(|path| (warning.title_id.clone(), path.clone()));
        if here && !keys.clone().any(|key| found.contains(&key)) {
            settled
                .logged
                .push(warning::close(connection, &warning.id)?);
            settled.closed.push(warning);
        } else {
            settled.open.extend(keys);
        }
    }
    Ok(settled)
}

/// One Warning of `kind` per file, with the Want it is about; none for a removed Title.
fn raise<T>(
    connection: &Connection,
    kind: WarningKind,
    files: impl IntoIterator<Item = (JudgedFile<T>, Option<WantId>)>,
    says: impl Fn(&T) -> (String, Option<WarningCause>),
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut logged = Vec::new();
    // One read per Title, not per file: one show may hold thousands.
    let mut titles = HashMap::new();
    for (file, want_id) in files {
        // `raise` shows the Title's dismissed ones again: only the first of this pass does.
        let (title, raise): (_, fn(&_, &_) -> _) = match titles.entry(file.title_id.clone()) {
            hash_map::Entry::Occupied(entry) => (entry.into_mut(), warning::raise_another),
            hash_map::Entry::Vacant(entry) => (
                entry.insert(want::title(connection, &file.title_id)?),
                warning::raise,
            ),
        };
        if title.removed {
            continue;
        }
        let path = file.path.as_str().to_owned();
        let (found, cause) = says(&file.why);
        logged.push(raise(
            connection,
            &NewWarning {
                kind,
                subject: Subject::Title(title.id.clone()),
                want_id,
                part_ids: file.part_ids,
                paths: vec![path.clone()],
                reason: Some(found.clone()),
                cause,
                written_by: None,
                client: None,
                release_id: None,
                item: None,
                release_name: None,
                message: format!("{}: {path} · {found}", title.name),
            },
        )?);
    }
    Ok(logged)
}

//! `file_longer` Warnings: raised wherever a film's headers are read, at a scan and at
//! placement. A scan judges stored running times, so a file read by an older build is
//! judged at its next scan without a second read.

use std::collections::HashSet;

use bowerbird_core::id::{MediaPathId, PartId, TitleId};
use bowerbird_core::store::StoreError;
use bowerbird_core::{LoggedEvent, WarningKind};
use bowerbird_wants::want;
use bowerbird_wants::warning::{self, NewWarning, Subject};
use rusqlite::Connection;

use crate::media_file::{self, LongerFile};

/// One `file_longer` per [`media_file::longer`] file of the Media path while it stays, and
/// one closed once its file is no longer here or no longer that long. An open one, dismissed
/// or not, is left as it is.
pub fn warn_scanned(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let found = media_file::longer(connection, media_path_id)?;
    let found_at: HashSet<(TitleId, String)> = (found.iter())
        .map(|file| (file.title_id.clone(), file.path.as_str().to_owned()))
        .collect();
    let ever_held = media_file::ever_held(connection, media_path_id)?;
    let mut logged = Vec::new();
    let mut open = HashSet::new();
    for warning in warning::open_about_held_files(connection, WarningKind::FileLonger)? {
        // Another Media path's file: its own scan judges it.
        let here = (warning.paths.iter()).any(|path| {
            (warning.part_ids.iter())
                .any(|part_id| ever_held.contains(&(path.clone(), part_id.clone())))
        });
        let still = (warning.paths.iter())
            .any(|path| found_at.contains(&(warning.title_id.clone(), path.clone())));
        if here && !still {
            logged.push(warning::close(connection, &warning.id)?);
        } else {
            open.extend((warning.paths.into_iter()).map(|path| (warning.title_id.clone(), path)));
        }
    }
    let new = found
        .into_iter()
        .filter(|file| !open.contains(&(file.title_id.clone(), file.path.as_str().to_owned())));
    logged.extend(raise(connection, new)?);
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
    logged.extend(raise(
        connection,
        media_file::longer_at(connection, placed)?,
    )?);
    Ok(logged)
}

fn raise(
    connection: &Connection,
    files: impl IntoIterator<Item = LongerFile>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut logged = Vec::new();
    let mut raised = HashSet::new();
    for file in files {
        let title = want::title(connection, &file.title_id)?;
        if title.removed {
            continue;
        }
        let path = file.path.as_str().to_owned();
        let found = file.why.words();
        // `raise` shows the Title's dismissed ones again: only the first of this pass does.
        let raise = if raised.insert(title.id.clone()) {
            warning::raise
        } else {
            warning::raise_another
        };
        logged.push(raise(
            connection,
            &NewWarning {
                kind: WarningKind::FileLonger,
                subject: Subject::Title(title.id.clone()),
                want_id: None,
                part_ids: file.part_ids,
                paths: vec![path.clone()],
                reason: Some(found.clone()),
                client: None,
                release_id: None,
                release_name: None,
                message: format!("{}: {path} · {found}", title.name),
            },
        )?);
    }
    Ok(logged)
}

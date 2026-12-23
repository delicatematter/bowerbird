//! A person settling what a scan left alone: `library_adopt` says which film or show a
//! file is, `library_ignore` says a path is not media.

use std::collections::HashSet;
use std::path::{Component, Path};

use bowerbird_core::confined;
use bowerbird_core::id::{MediaFileId, MediaPathId, PartId};
use bowerbird_core::store::{Store, StoreError, event_log};
use bowerbird_core::{
    CallContext, ErrorKind, Event, EventBus, ExternalIds, FileNumbering, Kind, LibraryPath,
    Operation, OperationError, PartNumber, PartState, Title,
};
use bowerbird_wants::want;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::episode_matcher;
use crate::film_matcher::is_main_video;
use crate::library_config::LibraryConfig;
use crate::library_scan::{no_library, no_media_path};
use crate::media_file::{self, Adopted, NewMediaFile};

/// The Media path's ignored paths; a folder covers everything under it.
pub(crate) struct Ignored(HashSet<String>);

impl Ignored {
    pub(crate) fn covers(&self, path: &LibraryPath) -> bool {
        let mut at = path.as_str();
        loop {
            if self.0.contains(at) {
                return true;
            }
            match at.rsplit_once('/') {
                Some((parent, _)) => at = parent,
                None => return false,
            }
        }
    }
}

/// `Ignored::covers` for a `library_unmatched` row, in SQL. A scan keeps an ignored path's row,
/// so taking the ignore back lists it again at once (#1979).
pub(crate) const NOT_IGNORED: &str = "NOT EXISTS (SELECT 1 FROM library_ignored AS i
    WHERE i.media_path_id = library_unmatched.media_path_id
    AND (library_unmatched.path = i.path
        OR substr(library_unmatched.path, 1, length(i.path) + 1) = i.path || '/'))";

pub(crate) fn ignored(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<Ignored, StoreError> {
    let mut statement =
        connection.prepare("SELECT path FROM library_ignored WHERE media_path_id = ?1")?;
    let rows = statement.query_map([media_path_id.as_str()], |row| row.get::<_, String>(0))?;
    Ok(Ignored(rows.collect::<Result<_, _>>()?))
}

/// A path inside the Media path, as a scan records it: relative, `/`-separated, no `..`.
pub(crate) fn check_path(path: &LibraryPath) -> Result<(), OperationError> {
    let inside = !path.as_str().is_empty()
        && Path::new(path.as_str())
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
    if inside {
        Ok(())
    } else {
        Err(OperationError::new(
            ErrorKind::InvalidInput,
            format!("{path:?} is not a path inside the Media path"),
        )
        .with_hint("pass a path as library_unmatched lists it"))
    }
}

fn media_path_dir(
    library_config: &LibraryConfig,
    media_path_id: &MediaPathId,
) -> Result<std::path::PathBuf, OperationError> {
    let library = library_config.library().ok_or_else(no_library)?;
    let media_path = library
        .media_path(media_path_id)
        .ok_or_else(|| no_media_path(&library, media_path_id))?;
    Ok(media_path.path.clone())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LibraryAdoptInput {
    pub media_path_id: MediaPathId,
    /// Relative to the Media path, as library_unmatched lists it.
    pub path: LibraryPath,
    pub kind: Kind,
    /// The film's or show's name.
    pub name: String,
    /// Required for a film.
    #[serde(default)]
    pub year: Option<u16>,
    /// The Title with these ids is the one, whatever its name.
    #[serde(default)]
    pub ids: ExternalIds,
    /// The episode the file holds. Default: what its name says.
    #[serde(default)]
    pub episode: Option<PartNumber>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct LibraryAdoptOutput {
    pub title: Title,
    /// One per Part the file holds.
    pub adopted: Vec<Adopted>,
}

pub struct LibraryAdopt {
    pub(crate) store: Store,
    pub(crate) bus: EventBus,
    pub(crate) library_config: LibraryConfig,
}

impl Operation for LibraryAdopt {
    const NAME: &'static str = "library_adopt";
    const DESCRIPTION: &'static str = "Say which film or show a video file the scan could not \
        match is: it becomes that Title's media file, creating the Title if the Library has none \
        with these ids (or name and year). Pass the kind, name, year and ids of a title_search \
        result. Never moves or renames the file. title_refresh then fetches its poster and Tags.";
    type Input = LibraryAdoptInput;
    type Output = LibraryAdoptOutput;

    async fn call(
        &self,
        context: CallContext,
        input: LibraryAdoptInput,
    ) -> Result<LibraryAdoptOutput, OperationError> {
        check_path(&input.path)?;
        if input.name.trim().is_empty() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "name is empty",
            ));
        }
        if input.kind == Kind::Film && input.year.is_none() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "a film needs its year: remakes share names",
            ));
        }
        let media_path = media_path_dir(&self.library_config, &input.media_path_id)?;
        let file = media_path.join(input.path.as_str());
        let (found, outside) = tokio::task::spawn_blocking(move || {
            let outside = confined::leads_outside(&media_path, &file);
            (std::fs::metadata(&file), outside)
        })
        .await
        .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?;
        if outside {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("{} leads out of its Media path", input.path),
            )
            .with_hint(
                "a symlink out of a Media path is not followed; put the file itself there",
            ));
        }
        let bytes = found.map_err(|e| {
            OperationError::new(ErrorKind::NotFound, format!("{}: {e}", input.path))
                .with_hint("scan the Media path again; the file may have moved")
        })?;
        if !bytes.is_file() || !is_main_video(Path::new(input.path.as_str())) {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("{} is not a video file", input.path),
            )
            .with_hint("only a video file can be adopted; library_ignore the rest"));
        }
        let bytes = bytes.len();
        let file_name = input
            .path
            .as_str()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_owned();
        let parsed = bowerbird_profiles::parser::for_kind(input.kind).parse_file(&file_name);
        let by = context.caller.to_string();
        let bus = self.bus.clone();
        self.store
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let media_path_id = &input.media_path_id;
                if !media_file::live_at(&transaction, media_path_id, &input.path)?.is_empty() {
                    return Err(StoreError::Conflict(format!(
                        "{} is already a media file",
                        input.path
                    )));
                }
                let Some((title_id, mut title_created)) = want::picked_title(
                    &transaction,
                    input.kind,
                    input.name.trim(),
                    input.year,
                    &input.ids,
                )?
                else {
                    return Err(StoreError::Conflict(format!(
                        "{} was removed from the Library; want_add brings it back",
                        input.name
                    )));
                };
                let title = want::title(&transaction, &title_id)?;
                // The Title's Tags say whether a bare number is its Absolute number, so the
                // name is read once the Title is known; a refusal drops the transaction.
                let file_numbering = match (input.kind.is_show(), input.episode) {
                    (false, _) => Vec::new(),
                    (true, Some(at)) => vec![FileNumbering::Numbered(at)],
                    (true, None) => {
                        match episode_matcher::identify(title.numbering(), None, &parsed) {
                            Ok(file_numbering) => file_numbering,
                            Err(_) => {
                                return Ok(Err(OperationError::new(
                                    ErrorKind::InvalidInput,
                                    format!("{file_name} names no episode"),
                                )
                                .with_hint("pass episode: {season, number}")));
                            }
                        }
                    }
                };
                let part_ids = if input.kind.is_show() {
                    file_numbering
                        .iter()
                        .map(|n| want::show_part(&transaction, &title_id, n))
                        .collect::<Result<Vec<_>, _>>()?
                } else {
                    vec![want::film_part(&transaction, &title_id)?]
                };
                // A show's episode read from the file name is a guess, as a scan's is.
                let record = if !input.kind.is_show() || input.episode.is_some() {
                    media_file::record_by_hand
                } else {
                    media_file::record
                };
                let mut adopted = Vec::new();
                for part_id in part_ids {
                    want::set_part_state(&transaction, &part_id, PartState::Available)?;
                    let media_file_id = record(
                        &transaction,
                        &NewMediaFile {
                            part_id: part_id.clone(),
                            media_path_id: media_path_id.clone(),
                            path: input.path.clone(),
                            bytes,
                            quality: parsed.quality,
                            revision: parsed.revision,
                            unchecked: media_file::unchecked_on_disk(&input.path),
                            judged_bytes: None,
                            header: Default::default(),
                            tracks: None,
                            piece: None,
                        },
                    )?;
                    adopted.push(Adopted {
                        path: input.path.clone(),
                        media_file_id,
                        title_id: title_id.clone(),
                        title_name: title.name.clone(),
                        part_id,
                        title_created: std::mem::take(&mut title_created),
                    });
                }
                settle(&transaction, media_path_id, &input.path)?;
                let logged = event_log::append(
                    &transaction,
                    &Event::LibraryAdopted {
                        by,
                        media_path_id: media_path_id.clone(),
                        path: input.path.to_string(),
                        title: title.clone(),
                    },
                )?;
                transaction.commit()?;
                bus.publish(logged);
                Ok(Ok(LibraryAdoptOutput { title, adopted }))
            })
            .await
            .map_err(OperationError::from)?
    }
}

/// Records a file whose Title and Parts are already known, as Radarr or Sonarr recorded
/// them: each Part goes `available` and the path leaves the unmatched list. `None`,
/// changing nothing, when the Media path has a row at the path that is not replaced, gone
/// ones too, so what a person or a scan decided about it stands.
pub fn adopt_known(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
    bytes: u64,
    kind: Kind,
    part_ids: &[PartId],
) -> Result<Option<Vec<MediaFileId>>, StoreError> {
    if media_file::is_known(connection, media_path_id, path)? {
        return Ok(None);
    }
    let file_name = path.as_str().rsplit('/').next().unwrap_or_default();
    let parsed = bowerbird_profiles::parser::for_kind(kind).parse_file(file_name);
    let mut recorded = Vec::new();
    for part_id in part_ids {
        want::set_part_state(connection, part_id, PartState::Available)?;
        recorded.push(media_file::record(
            connection,
            &NewMediaFile {
                part_id: part_id.clone(),
                media_path_id: media_path_id.clone(),
                path: path.clone(),
                bytes,
                quality: parsed.quality,
                revision: parsed.revision,
                unchecked: media_file::unchecked_on_disk(path),
                judged_bytes: None,
                header: Default::default(),
                tracks: None,
                piece: None,
            },
        )?);
    }
    settle(connection, media_path_id, path)?;
    Ok(Some(recorded))
}

pub(crate) fn settle(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM library_unmatched WHERE media_path_id = ?1
         AND (path = ?2 OR substr(path, 1, length(?2) + 1) = ?2 || '/')",
        (media_path_id.as_str(), path.as_str()),
    )?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LibraryIgnoreInput {
    pub media_path_id: MediaPathId,
    /// Relative to the Media path; a folder covers everything in it.
    pub path: LibraryPath,
    /// Take back a path ignored before, as library_unmatched's `ignored` lists it.
    #[serde(default)]
    pub undo: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct LibraryIgnoreOutput {
    pub media_path_id: MediaPathId,
    pub path: LibraryPath,
    /// Whether scans pass the path by now, itself or under an ignored folder.
    pub ignored: bool,
    /// `ignored` or `ignore taken back`; null when it already was as asked: nothing is
    /// written or logged.
    pub change: Option<String>,
}

pub struct LibraryIgnore {
    pub(crate) store: Store,
    pub(crate) bus: EventBus,
    pub(crate) library_config: LibraryConfig,
}

impl Operation for LibraryIgnore {
    const NAME: &'static str = "library_ignore";
    const DESCRIPTION: &'static str = "Say a file or folder in a Media path is not media: no \
        library_scan lists or adopts it, or anything under it, again. Changes nothing on disk. \
        Refused for a path that is a media file. A path under an ignored folder comes back only \
        with that folder. `change` is null when it already was as asked.";
    type Input = LibraryIgnoreInput;
    type Output = LibraryIgnoreOutput;

    async fn call(
        &self,
        context: CallContext,
        input: LibraryIgnoreInput,
    ) -> Result<LibraryIgnoreOutput, OperationError> {
        check_path(&input.path)?;
        media_path_dir(&self.library_config, &input.media_path_id)?;
        let by = context.caller.to_string();
        let bus = self.bus.clone();
        self.store
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let media_path_id = &input.media_path_id;
                let changed = if input.undo {
                    transaction.execute(
                        "DELETE FROM library_ignored WHERE media_path_id = ?1 AND path = ?2",
                        (media_path_id.as_str(), input.path.as_str()),
                    )? > 0
                } else if ignored(&transaction, media_path_id)?.covers(&input.path) {
                    false
                } else {
                    if !media_file::titles_at(&transaction, media_path_id, &input.path)?.is_empty()
                    {
                        return Err(StoreError::Conflict(format!(
                            "{} is a media file; title_remove takes it out of the Library",
                            input.path
                        )));
                    }
                    transaction.execute(
                        "INSERT INTO library_ignored (media_path_id, path) VALUES (?1, ?2)",
                        (media_path_id.as_str(), input.path.as_str()),
                    )?;
                    true
                };
                let output = LibraryIgnoreOutput {
                    ignored: ignored(&transaction, media_path_id)?.covers(&input.path),
                    media_path_id: input.media_path_id.clone(),
                    path: input.path.clone(),
                    change: changed.then(|| {
                        if input.undo {
                            "ignore taken back"
                        } else {
                            "ignored"
                        }
                        .into()
                    }),
                };
                if !changed {
                    return Ok(output);
                }
                let (media_path_id, path) = (media_path_id.clone(), input.path.to_string());
                let event = if input.undo {
                    Event::LibraryUnignored {
                        by,
                        media_path_id,
                        path,
                    }
                } else {
                    Event::LibraryIgnored {
                        by,
                        media_path_id,
                        path,
                    }
                };
                let logged = event_log::append(&transaction, &event)?;
                transaction.commit()?;
                bus.publish(logged);
                Ok(output)
            })
            .await
            .map_err(OperationError::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ignored_folder_covers_what_is_in_it() {
        let ignored = Ignored(HashSet::from(["Home Videos".to_owned()]));
        assert!(ignored.covers(&LibraryPath::new("Home Videos")));
        assert!(ignored.covers(&LibraryPath::new("Home Videos/2019/beach.mp4")));
        assert!(!ignored.covers(&LibraryPath::new("Home Videos 2/a.mp4")));
        assert!(!ignored.covers(&LibraryPath::new("Heat (1995)/Heat.mkv")));
    }

    #[test]
    fn only_paths_inside_the_media_path() {
        assert!(check_path(&LibraryPath::new("Heat (1995)/Heat.mkv")).is_ok());
        assert!(check_path(&LibraryPath::new("../etc/passwd")).is_err());
        assert!(check_path(&LibraryPath::new("/etc/passwd")).is_err());
        assert!(check_path(&LibraryPath::new("")).is_err());
    }
}

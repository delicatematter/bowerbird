//! A person settling what a scan left alone: `library_adopt` says which film or show a
//! file is, `library_ignore` says a path is not media.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::confined;
use bowerbird_core::id::{MediaFileId, MediaPathId, PartId, ProfileId, TitleId};
use bowerbird_core::plugin::ContainerReader;
use bowerbird_core::store::{Store, StoreError, event_log};
use bowerbird_core::{
    Announced, CallContext, ErrorKind, Event, EventBus, ExternalIds, FileNumbering, Kind, Library,
    LibraryPath, LoggedEvent, MatchedFile, Operation, OperationError, PartNumber, PartState, Scope,
    TagOrigin, Title, ToolClass,
};
use bowerbird_profiles::Profiles;
use bowerbird_wants::want::{self, NewWant};
use bowerbird_wants::{cleanup, tag, warning};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::episode_matcher;
use crate::film_matcher::{Unmatchable, is_main_video};
use crate::found::StoredFound;
use crate::library_config::LibraryConfig;
use crate::library_scan::{MediaPathUnmatched, Unmatched, read_unmatched, write_unmatched};
use crate::media_file::{self, Adopted, Joins, MediaFile, NewMediaFile};
use crate::recognize::FileRead;
use crate::same_file;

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
/// so taking the ignore back lists it again at once.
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
            format!("{path:?} is not a path inside the media path"),
        )
        .with_hint("pass a path as library_unmatched lists it"))
    }
}

fn media_path_dir(
    library_config: &LibraryConfig,
    media_path_id: &MediaPathId,
) -> Result<std::path::PathBuf, OperationError> {
    Ok(library_config.media_path(media_path_id)?.path)
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LibraryAdoptInput {
    pub media_path_id: MediaPathId,
    /// A video file, or the folder of a `not_imported` show, relative to the media path as
    /// library_unmatched lists it.
    pub path: LibraryPath,
    /// What it is looked for and upgraded with. A title already asked for keeps its own.
    pub profile_id: ProfileId,
    pub kind: Kind,
    /// The film's or show's name.
    pub name: String,
    /// Required for a film.
    #[serde(default)]
    pub year: Option<u16>,
    /// The title with these ids is the one, whatever its name.
    #[serde(default, deserialize_with = "ExternalIds::asked")]
    pub ids: ExternalIds,
    /// The episode a file holds. Default: what its name says.
    #[serde(default)]
    pub episode: Option<PartNumber>,
    /// Seasons of a show to want whole, 0 the specials. Default: each one with a file here. They
    /// join those of the show's other folders imported before; a want a person set keeps its own.
    #[serde(default)]
    pub seasons: Option<BTreeSet<u32>>,
    /// Whether seasons announced later are wanted. Default: true for a show.
    #[serde(default)]
    pub new_episodes: Option<bool>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct LibraryAdoptOutput {
    pub title: Title,
    /// One per part a file holds. A file whose film or episode has another file already is
    /// not in it: library_unmatched lists it `extra_video`.
    pub adopted: Vec<Adopted>,
}

pub struct LibraryAdopt {
    pub(crate) store: Store,
    pub(crate) bus: EventBus,
    pub(crate) library_config: LibraryConfig,
    pub(crate) profiles: Profiles,
    pub(crate) reader: Arc<dyn ContainerReader>,
}

impl Operation for LibraryAdopt {
    const NAME: &'static str = "library_adopt";
    const DESCRIPTION: &'static str = "Import a film or show a scan found, or say which one a \
        video file it could not match is: the files become that title's, creating the title if \
        the library has none with these ids (or name and year). Pass the kind, name, year and ids \
        of a metadata_search result. The title is then wanted: a film, or a show's \
        `seasons` and `new_episodes`. Never moves or renames a file, and searches for nothing.";
    const CLASS: ToolClass = ToolClass::Download;
    type Input = LibraryAdoptInput;
    type Output = LibraryAdoptOutput;

    async fn call(
        &self,
        context: CallContext,
        input: LibraryAdoptInput,
    ) -> Result<LibraryAdoptOutput, OperationError> {
        check_path(&input.path)?;
        if bowerbird_core::title::title_name(&input.name).is_empty() {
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
        self.profiles.get(&input.profile_id)?;
        let media_path = media_path_dir(&self.library_config, &input.media_path_id)?;
        let (id, path) = (input.media_path_id.clone(), input.path.clone());
        let stored = self
            .store
            .call(move |connection| stored_at(connection, &id, &path))
            .await?;
        // A film's file said to be an episode is read again, for the number its name gives.
        let stored = stored.filter(|stored| stored.kind() == input.kind);
        let output = match stored {
            Some(stored) => self.import(context, input, media_path, stored).await?,
            None => match self.import_joined(&context, &input).await? {
                Some(output) => output,
                None => self.adopt_file(context, input, media_path).await?,
            },
        };
        // A listed file that is one held now is no second copy, nor is its hard link elsewhere.
        if let Some(library) = self.library_config.library() {
            settle_same_files(&self.store, &self.bus, &library).await?;
        }
        Ok(output)
    }
}

impl LibraryAdopt {
    /// Imports the folder of a show whose files joined it since it was listed: a scan that ran
    /// meanwhile knew the show from another folder of it. None when it holds none of them.
    async fn import_joined(
        &self,
        context: &CallContext,
        input: &LibraryAdoptInput,
    ) -> Result<Option<LibraryAdoptOutput>, OperationError> {
        if !input.kind.is_show() {
            return Ok(None);
        }
        let (by, input) = (context.caller.to_string(), input.clone());
        let bus = self.bus.clone();
        let profiles = self.profiles.clone();
        self.store
            .call(move |connection| {
                let transaction = connection.transaction()?;
                bowerbird_wants::recheck_profile(&profiles, &input.profile_id)?;
                let (title_id, _) = picked(&transaction, &input)?;
                let held = held_below(&transaction, &input, &title_id)?;
                if held.iter().all(|file| file.path == input.path) {
                    return Ok(None);
                }
                let (title, logged) = ask_for(&transaction, &input, &title_id, by)?;
                transaction.commit()?;
                for event in logged {
                    bus.publish(event);
                }
                let adopted = (held.into_iter())
                    .map(|file| Adopted {
                        path: file.path,
                        media_file_id: file.id,
                        title_id: title_id.clone(),
                        title_name: title.name.clone(),
                        part_id: file.part_id,
                        title_created: false,
                    })
                    .collect();
                Ok(Some(LibraryAdoptOutput { title, adopted }))
            })
            .await
            .map_err(OperationError::from)
    }

    async fn adopt_file(
        &self,
        context: CallContext,
        input: LibraryAdoptInput,
        media_path: PathBuf,
    ) -> Result<LibraryAdoptOutput, OperationError> {
        let file = media_path.join(input.path.as_str());
        let folder = media_path.clone();
        let (found, outside) = bowerbird_core::blocking(move || {
            let outside = confined::leads_outside(&folder, &file);
            (std::fs::metadata(&file), outside)
        })
        .await?;
        if outside {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("{} leads out of its media path", input.path),
            )
            .with_hint(
                "a symlink out of a media path is not followed; put the file itself there",
            ));
        }
        let bytes = found.map_err(|e| {
            OperationError::new(ErrorKind::NotFound, format!("{}: {e}", input.path))
                .with_hint("scan the media path again")
        })?;
        if !bytes.is_file() || !is_main_video(Path::new(input.path.as_str())) {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("{} is not a video file", input.path),
            )
            .with_hint(
                "only a video file, or the folder of a not_imported show as a show, can be \
                    adopted; library_ignore the rest",
            ));
        }
        let read = FileRead::of(self.reader.as_ref(), &media_path, &input.path).await;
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
        let profiles = self.profiles.clone();
        self.store
            .call(move |connection| {
                let transaction = connection.transaction()?;
                bowerbird_wants::recheck_profile(&profiles, &input.profile_id)?;
                let media_path_id = &input.media_path_id;
                if !media_file::live_at(&transaction, media_path_id, &input.path)?.is_empty() {
                    return Err(StoreError::Conflict(format!(
                        "{} is already a media file",
                        input.path
                    )));
                }
                let (title_id, mut title_created) = picked(&transaction, &input)?;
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
                let mut held = Vec::new();
                for part_id in part_ids {
                    // A second copy is listed beside the held file, as a scan lists it (8.5).
                    if media_file::holds(&transaction, media_path_id, &part_id, &[])? {
                        held.push(part_id);
                        continue;
                    }
                    want::hold_part(&transaction, &part_id, Announced::Before)?;
                    let media_file_id = record(
                        &transaction,
                        &NewMediaFile::on_disk(
                            part_id.clone(),
                            media_path_id.clone(),
                            input.path.clone(),
                            bytes,
                            &parsed,
                            &read.found,
                        ),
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
                media_file::fill_read(
                    &transaction,
                    media_path_id,
                    &input.path,
                    &read.found,
                    read.modified,
                )?;
                settle(&transaction, media_path_id, &input.path)?;
                if adopted.is_empty() {
                    list_beside(&transaction, media_path_id, &input.path, held)?;
                }
                let (title, mut logged) = ask_for(&transaction, &input, &title_id, by)?;
                logged.extend(warn_not_imported(&transaction)?);
                transaction.commit()?;
                for event in logged {
                    bus.publish(event);
                }
                Ok(Ok(LibraryAdoptOutput { title, adopted }))
            })
            .await
            .map_err(OperationError::from)?
    }

    /// Imports the film or show a scan listed at `input.path`, with the files of it still
    /// there.
    async fn import(
        &self,
        context: CallContext,
        input: LibraryAdoptInput,
        media_path: PathBuf,
        mut stored: StoredFound,
    ) -> Result<LibraryAdoptOutput, OperationError> {
        let paths: Vec<LibraryPath> = stored.paths().cloned().collect();
        let folder = media_path.clone();
        let sizes: HashMap<LibraryPath, u64> = bowerbird_core::blocking(move || {
            (paths.into_iter())
                .filter_map(|path| {
                    let bytes = bytes_there(&media_path, &path)?;
                    Some((path, bytes))
                })
                .collect()
        })
        .await?;
        stored.still_there(|path| sizes.get(path).copied());
        if stored.paths().next().is_none() {
            return Err(OperationError::new(
                ErrorKind::NotFound,
                format!("the files of {} are not there any more", input.path),
            )
            .with_hint("scan the media path again"));
        }
        let by = context.caller.to_string();
        let bus = self.bus.clone();
        let profiles = self.profiles.clone();
        self.store
            .call(move |connection| {
                let transaction = connection.transaction()?;
                bowerbird_wants::recheck_profile(&profiles, &input.profile_id)?;
                let media_path_id = &input.media_path_id;
                let (title_id, created) = picked(&transaction, &input)?;
                if let Some(numbering) = stored.numbering().tag().filter(|_| created) {
                    tag::set(&transaction, &title_id, &numbering, TagOrigin::Added)?;
                }
                let (films, shows) = stored.into_found(&input.path);
                let mut adoption = media_file::adopt(
                    &transaction,
                    media_path_id,
                    films,
                    shows,
                    Joins::Picked(&title_id),
                    &[],
                )?;
                date_adopted(&transaction, media_path_id, &folder, &adoption.adopted)?;
                if let Some(first) = adoption.adopted.first_mut() {
                    first.title_created = created;
                }
                settle(&transaction, media_path_id, &input.path)?;
                for left in adoption.unmatched {
                    let mut row = MediaPathUnmatched::new(media_path_id, &left);
                    row.held_parts = adoption.held_parts.remove(&left.path).unwrap_or_default();
                    write_unmatched(&transaction, &row)?;
                }
                let (title, mut logged) = ask_for(&transaction, &input, &title_id, by)?;
                logged.extend(warn_not_imported(&transaction)?);
                transaction.commit()?;
                for event in logged {
                    bus.publish(event);
                }
                Ok(LibraryAdoptOutput {
                    title,
                    adopted: adoption.adopted,
                })
            })
            .await
            .map_err(OperationError::from)
    }
}

/// The Title a person picked for a path, and whether it is new.
fn picked(
    connection: &Connection,
    input: &LibraryAdoptInput,
) -> Result<(TitleId, bool), StoreError> {
    let name = input.name.trim();
    want::picked_title(connection, input.kind, name, input.year, &input.ids)?.ok_or_else(|| {
        StoreError::Conflict(format!(
            "{name} was removed from the library; title_create brings it back"
        ))
    })
}

/// The Title's files at the path imported, or in it.
fn held_below(
    connection: &Connection,
    input: &LibraryAdoptInput,
    title_id: &TitleId,
) -> Result<Vec<MediaFile>, StoreError> {
    let at = Path::new(input.path.as_str());
    let mut held = media_file::live_of_title(connection, title_id)?;
    held.retain(|file| {
        file.media_path_id == input.media_path_id && Path::new(file.path.as_str()).starts_with(at)
    });
    Ok(held)
}

/// Gives an imported Title nobody decided on yet its Want under the picked Profile, and logs the
/// import. A show is wanted by season, those `input` names or else each one it has a file of,
/// whole; a show found in several folders by those of each. What is missing waits for a Feed or a person, as after any import.
fn ask_for(
    connection: &Connection,
    input: &LibraryAdoptInput,
    title_id: &TitleId,
    by: String,
) -> Result<(Title, Vec<LoggedEvent>), StoreError> {
    let title = want::title(connection, title_id)?;
    let mut logged = vec![event_log::append(
        connection,
        &Event::TitleFileMatched {
            by: Some(by.clone()),
            title: title.clone(),
            file: Some(MatchedFile {
                media_path_id: input.media_path_id.clone(),
                path: input.path.to_string(),
            }),
            change: None,
        },
    )?];
    let decided = title.profile_id.is_some();
    if title.locked || (decided && !title.kind.is_show()) {
        return Ok((title, logged));
    }
    let new_episodes = input.new_episodes.unwrap_or(true);
    let scope = match &input.seasons {
        Some(seasons) if title.kind.is_show() => Scope::seasons(seasons.clone(), new_episodes),
        // Another folder of the show answered for its own seasons.
        _ if decided => {
            let here: Result<Vec<_>, _> = (held_below(connection, input, title_id)?.iter())
                .map(|file| want::part(connection, &file.part_id))
                .collect();
            want::imported_scope(&title, &here?, new_episodes)
        }
        _ => {
            let mut held = want::parts(connection, title_id)?;
            held.retain(|part| part.state == PartState::Available);
            want::imported_scope(&title, &held, new_episodes)
        }
    };
    let scope = cleanup::without_marked(connection, title_id, &scope)?;
    if want::of_title(connection, title_id)?.is_some() {
        let today = bowerbird_core::date::today();
        logged.extend(want::widen_from_disk(
            connection, title_id, &scope, &today, &by,
        )?);
        return Ok((want::title(connection, title_id)?, logged));
    }
    if scope.is_empty() {
        if !decided {
            want::set_profile_in(connection, title_id, &input.profile_id)?;
        }
        return Ok((want::title(connection, title_id)?, logged));
    }
    let new = NewWant {
        kind: title.kind,
        name: title.name,
        year: title.year,
        ids: title.ids,
        scope,
        profile_id: title.profile_id.unwrap_or_else(|| input.profile_id.clone()),
    };
    let id = Some(title_id.clone());
    // `picked` refused a removed Title: nothing kept to adopt.
    let adopts = want::adopts_nothing();
    let (want_id, added) = want::add_in(
        connection,
        new,
        id,
        &want::Picked::default(),
        &adopts,
        Some(&by),
    )?;
    want::set_from_disk(connection, &want_id)?;
    logged.extend(added);
    Ok((want::title(connection, title_id)?, logged))
}

/// Makes the one `not_imported` Warning name every film and show listed for import. Setup asks
/// about them itself, so none opens until it ends.
pub fn warn_not_imported(connection: &Connection) -> Result<Vec<LoggedEvent>, StoreError> {
    if crate::onboarding::asking(connection)? {
        return Ok(Vec::new());
    }
    let mut statement = connection.prepare(&format!(
        "SELECT path FROM library_unmatched
         WHERE json_extract(body, '$.reason') = 'not_imported' AND {NOT_IGNORED}
         ORDER BY media_path_id, path"
    ))?;
    let paths = statement.query_map([], |row| row.get(0))?;
    warning::not_imported(connection, paths.collect::<Result<_, _>>()?)
}

/// The row at exactly `path`, not one over or under it.
pub(crate) fn listed_at(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<Option<MediaPathUnmatched>, StoreError> {
    let listed = read_unmatched(
        connection,
        "SELECT path, body FROM library_unmatched WHERE media_path_id = ?1 AND path = ?2",
        (media_path_id.as_str(), path.as_str()),
    )?;
    Ok(listed.into_iter().next())
}

/// Takes the row at exactly `path` off the list; [`settle`] takes those under it too.
pub(crate) fn unlist(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM library_unmatched WHERE media_path_id = ?1 AND path = ?2",
        (media_path_id.as_str(), path.as_str()),
    )?;
    Ok(())
}

/// What a scan stored of the film or show it listed at `path`.
fn stored_at(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
) -> Result<Option<StoredFound>, StoreError> {
    Ok(listed_at(connection, media_path_id, path)?.and_then(|row| row.stored))
}

/// Records a file whose Title and Parts are already known, as Radarr or Sonarr recorded
/// them: each Part goes `available` and the path leaves the unmatched list. `None`,
/// changing nothing, when the Media path has a row at the path that is not replaced, gone
/// ones too, so what a person or a scan decided about it stands. `read` is `None` for a file that
/// had such a row before the import read it; without the row now, the next import takes it.
pub fn adopt_known(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
    bytes: u64,
    kind: Kind,
    part_ids: &[PartId],
    read: Option<&FileRead>,
) -> Result<Option<Vec<MediaFileId>>, StoreError> {
    if media_file::is_known(connection, media_path_id, path)? {
        return Ok(None);
    }
    let Some(read) = read else {
        return Ok(None);
    };
    let file_name = path.as_str().rsplit('/').next().unwrap_or_default();
    let parsed = bowerbird_profiles::parser::for_kind(kind).parse_file(file_name);
    let mut recorded = Vec::new();
    for part_id in part_ids {
        want::hold_part(connection, part_id, Announced::Before)?;
        recorded.push(media_file::record(
            connection,
            &NewMediaFile::on_disk(
                part_id.clone(),
                media_path_id.clone(),
                path.clone(),
                bytes,
                &parsed,
                &read.found,
            ),
        )?);
    }
    media_file::fill_read(connection, media_path_id, path, &read.found, read.modified)?;
    settle(connection, media_path_id, path)?;
    Ok(Some(recorded))
}

/// Takes what a Title already holds off the list: an Import or a person took it in while the
/// scan that lists it ran.
pub(crate) fn settle_held(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<(), StoreError> {
    let mut listed = connection.prepare(
        "SELECT path FROM library_unmatched
         WHERE media_path_id = ?1 AND json_extract(body, '$.reason') = 'not_imported'",
    )?;
    let listed: HashSet<String> = listed
        .query_map([media_path_id.as_str()], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    if listed.is_empty() {
        return Ok(());
    }
    for path in media_file::live_paths(connection, media_path_id)? {
        let folders = std::iter::successors(Some(path.as_str()), |at| {
            at.rsplit_once('/').map(|(folder, _)| folder)
        });
        if folders.into_iter().any(|at| listed.contains(at)) {
            settle(connection, media_path_id, &path)?;
        }
    }
    Ok(())
}

/// Lists the video at `path` as `extra_video` beside the files of `held_parts`, and of the Parts
/// it was listed beside already.
pub(crate) fn list_beside(
    connection: &Connection,
    media_path_id: &MediaPathId,
    path: &LibraryPath,
    mut held_parts: Vec<PartId>,
) -> Result<(), StoreError> {
    let listed = listed_at(connection, media_path_id, path)?;
    for part_id in listed.into_iter().flat_map(|row| row.held_parts) {
        if !held_parts.contains(&part_id) {
            held_parts.push(part_id);
        }
    }
    unlist(connection, media_path_id, path)?;
    let extra = Unmatched {
        path: path.clone(),
        reason: Unmatchable::ExtraVideo,
    };
    let mut row = MediaPathUnmatched::new(media_path_id, &extra);
    row.held_parts = held_parts;
    write_unmatched(connection, &row)
}

/// Each listed `extra_video` with those of its Parts that still hold a file. A scan leaves it
/// one, though its name alone may say less than the person who picked its film did.
pub(crate) fn still_beside(
    connection: &Connection,
    media_path_id: &MediaPathId,
) -> Result<Vec<(LibraryPath, Vec<PartId>)>, StoreError> {
    let listed = read_unmatched(
        connection,
        "SELECT path, body FROM library_unmatched WHERE media_path_id = ?1
         AND json_extract(body, '$.reason') = 'extra_video'",
        [media_path_id.as_str()],
    )?;
    let mut still = Vec::new();
    for row in listed {
        let mut held = Vec::new();
        for part_id in row.held_parts {
            if !media_file::live(connection, &part_id)?.is_empty() {
                held.push(part_id);
            }
        }
        if !held.is_empty() {
            still.push((row.path, held));
        }
    }
    Ok(still)
}

/// Takes the rows of every Media path but `configured` off the list; those Media paths.
pub(crate) fn unlist_all_but(
    connection: &Connection,
    configured: &BTreeSet<MediaPathId>,
) -> Result<BTreeSet<MediaPathId>, StoreError> {
    let configured: Vec<&str> = configured.iter().map(MediaPathId::as_str).collect();
    let mut statement = connection.prepare(
        "DELETE FROM library_unmatched
         WHERE media_path_id NOT IN (SELECT value FROM json_each(?1)) RETURNING media_path_id",
    )?;
    let unlisted = statement.query_map([serde_json::to_string(&configured)?], |row| {
        Ok(MediaPathId::new(row.get::<_, String>(0)?))
    })?;
    Ok(unlisted.collect::<Result<_, _>>()?)
}

/// Takes each listed file that is one a Title holds elsewhere off the list. A removed Title's
/// kept file stays.
pub(crate) async fn settle_same_files(
    store: &Store,
    bus: &EventBus,
    library: &Library,
) -> Result<(), OperationError> {
    let rows = store
        .call(|connection| {
            let sql = "SELECT path, body FROM library_unmatched
                 WHERE json_extract(body, '$.reason') != 'removed'";
            read_unmatched(connection, sql, [])
        })
        .await?;
    let files = (rows.iter())
        .flat_map(|row| {
            let stored: Vec<LibraryPath> =
                (row.stored.iter().flat_map(|stored| stored.paths().cloned())).collect();
            let paths = if stored.is_empty() {
                vec![row.path.clone()]
            } else {
                stored
            };
            paths
                .into_iter()
                .map(|path| (row.media_path_id.clone(), path))
        })
        .collect();
    settle_held_elsewhere(store, bus, library, files).await
}

/// [`settle`] for those of `files` a Title holds elsewhere.
async fn settle_held_elsewhere(
    store: &Store,
    bus: &EventBus,
    library: &Library,
    files: Vec<same_file::At>,
) -> Result<(), OperationError> {
    let mut same = same_file::held_elsewhere(store, library, files).await?;
    // The next scan moves a record left in a removed Media path to the file here.
    same.retain(|_, held| library.media_path(&held.0).is_some());
    if same.is_empty() {
        return Ok(());
    }
    let logged = store
        .call(move |connection| {
            let transaction = connection.transaction()?;
            for (media_path_id, path) in same.keys() {
                settle(&transaction, media_path_id, path)?;
            }
            let logged = warn_not_imported(&transaction)?;
            transaction.commit()?;
            Ok(logged)
        })
        .await?;
    for event in logged {
        bus.publish(event);
    }
    Ok(())
}

/// How many listed films and shows [`judge_again`] takes in one transaction.
const JUDGED_AT_ONCE: usize = 300;

/// Looks once more for the Title of each film and show the last scans listed as in none: an
/// import may have made it since. Each file then joins it or is listed as a second copy, as at a
/// scan.
pub async fn judge_again(
    store: &Store,
    bus: &EventBus,
    library_config: &LibraryConfig,
) -> Result<(), OperationError> {
    let Some(library) = library_config.library() else {
        return Ok(());
    };
    let configured = library.clone();
    let rows = store
        .call(|connection| {
            read_unmatched(
                connection,
                &format!(
                    "SELECT path, body FROM library_unmatched
                     WHERE json_extract(body, '$.reason') = 'not_imported' AND {NOT_IGNORED}
                     ORDER BY media_path_id, path"
                ),
                [],
            )
        })
        .await?;
    let rows = bowerbird_core::blocking(move || {
        (rows.into_iter())
            .filter_map(|row| {
                let folder = &library.media_path(&row.media_path_id)?.path;
                // A scan takes out what is gone; until then the row stands.
                let there = |path: &LibraryPath| folder.join(path.as_str()).is_file();
                row.stored?
                    .paths()
                    .all(there)
                    .then(|| (row.media_path_id, folder.clone(), row.path))
            })
            .collect::<Vec<_>>()
    })
    .await?;
    for some in rows.chunks(JUDGED_AT_ONCE) {
        let some = some.to_vec();
        store
            .call(move |connection| {
                let transaction = connection.transaction()?;
                for (media_path_id, media_path, path) in &some {
                    judge(&transaction, media_path_id, media_path, path)?;
                }
                Ok(transaction.commit()?)
            })
            .await?;
    }
    settle_same_files(store, bus, &configured).await?;
    let logged = store
        .call(|connection| {
            let transaction = connection.transaction()?;
            let logged = warn_not_imported(&transaction)?;
            transaction.commit()?;
            Ok(logged)
        })
        .await?;
    for event in logged {
        bus.publish(event);
    }
    Ok(())
}

/// The size of the file at `path`, if it is there and inside the Media path.
fn bytes_there(media_path: &Path, path: &LibraryPath) -> Option<u64> {
    let file = media_path.join(path.as_str());
    let found = std::fs::metadata(&file).ok()?;
    (found.is_file() && !confined::leads_outside(media_path, &file)).then_some(found.len())
}

/// Gives the Title, just asked for, the films and shows the last scans listed as in none that are
/// it, with the files of them still there. Each then joins it as at a scan.
pub(crate) fn take_waiting(
    connection: &Connection,
    library: &Library,
    title_id: &TitleId,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let is_it = want::told_by_name(connection, title_id)?;
    let mut statement = connection.prepare(&format!(
        "SELECT media_path_id, path, body -> '$.stored' FROM library_unmatched
         WHERE json_extract(body, '$.reason') = 'not_imported' AND {NOT_IGNORED}
         ORDER BY media_path_id, path"
    ))?;
    let mut rows = statement.query([])?;
    let mut waiting = Vec::new();
    while let Some(row) = rows.next()? {
        let Some(stored) = row.get::<_, Option<String>>(2)? else {
            continue;
        };
        let stored: StoredFound = serde_json::from_str(&stored)?;
        if stored.named(&is_it) {
            let media_path_id = MediaPathId::new(row.get::<_, String>(0)?);
            let path = LibraryPath::new(row.get::<_, String>(1)?);
            waiting.push((media_path_id, path, stored));
        }
    }
    let mut taken = false;
    for (media_path_id, path, mut stored) in waiting {
        let Some(media_path) = library.media_path(&media_path_id) else {
            continue;
        };
        let folder = &media_path.path;
        stored.still_there(|path| bytes_there(folder, path));
        if stored.paths().next().is_some() {
            join(connection, &media_path_id, folder, &path, stored)?;
            taken = true;
        }
    }
    if taken {
        warn_not_imported(connection)
    } else {
        Ok(Vec::new())
    }
}

/// Dates listed files by their time on disk as they are adopted: nothing read them, so no
/// [`media_file::fill_read`] does.
fn date_adopted(
    connection: &Connection,
    media_path_id: &MediaPathId,
    media_path: &Path,
    adopted: &[Adopted],
) -> Result<(), StoreError> {
    let modified = |file: &Adopted| {
        let metadata = std::fs::metadata(media_path.join(file.path.as_str())).ok()?;
        Some((file.path.clone(), media_file::modified(&metadata)?))
    };
    let times: Vec<_> = adopted.iter().filter_map(modified).collect();
    media_file::date_all(connection, media_path_id, &times)
}

fn judge(
    connection: &Connection,
    media_path_id: &MediaPathId,
    media_path: &Path,
    path: &LibraryPath,
) -> Result<(), StoreError> {
    // Read again: a scan or a person may have settled it since.
    let Some(stored) = stored_at(connection, media_path_id, path)? else {
        return Ok(());
    };
    join(connection, media_path_id, media_path, path, stored)
}

/// Gives the files listed at `path` to the Title their names say, if there is one, as a scan does.
fn join(
    connection: &Connection,
    media_path_id: &MediaPathId,
    media_path: &Path,
    path: &LibraryPath,
    stored: StoredFound,
) -> Result<(), StoreError> {
    let (films, shows) = stored.into_found(path);
    let mut adoption =
        media_file::adopt(connection, media_path_id, films, shows, Joins::Named, &[])?;
    if !adoption.found.is_empty() {
        return Ok(());
    }
    date_adopted(connection, media_path_id, media_path, &adoption.adopted)?;
    settle(connection, media_path_id, path)?;
    for left in adoption.unmatched {
        let mut row = MediaPathUnmatched::new(media_path_id, &left);
        row.held_parts = adoption.held_parts.remove(&left.path).unwrap_or_default();
        write_unmatched(connection, &row)?;
    }
    Ok(())
}

/// Takes `path` and all under it off the list, and out of the show listed over it.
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
    let over = read_unmatched(
        connection,
        "SELECT path, body FROM library_unmatched WHERE media_path_id = ?1
         AND substr(?2, 1, length(path) + 1) = path || '/'
         AND json_extract(body, '$.reason') = 'not_imported'",
        (media_path_id.as_str(), path.as_str()),
    )?;
    for mut row in over {
        let Some(stored) = &mut row.stored else {
            continue;
        };
        let empty = stored.take_out(path);
        unlist(connection, media_path_id, &row.path)?;
        if !empty {
            write_unmatched(connection, &row)?;
        }
    }
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LibraryIgnoreInput {
    pub media_path_id: MediaPathId,
    /// Relative to the media path; a folder covers everything in it.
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
    const DESCRIPTION: &'static str = "Say a file or folder in a media path is not media: no \
        library_scan lists or adopts it, or anything under it, again. Changes nothing on disk. \
        Refused for a path that is a media file. A path under an ignored folder comes back only \
        with that folder.";
    const CLASS: ToolClass = ToolClass::Settings;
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
                            "{} is a media file; title_delete takes it out of the library",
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
                let mut logged = vec![event_log::append(&transaction, &event)?];
                logged.extend(warn_not_imported(&transaction)?);
                transaction.commit()?;
                for event in logged {
                    bus.publish(event);
                }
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

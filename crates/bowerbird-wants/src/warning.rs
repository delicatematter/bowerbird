//! Warning rows: open ones only. Answering deletes the row, the event log keeping it, except
//! `want` on a `file_incomplete`: its file stays until the new one is placed.
//!
//! Raised again: a new Warning of the same kind about the same Title or Media path while one is
//! open (more files of a Title gone), or a raiser that finds its own Warning still open
//! and the condition back (`again`). Either clears a dismissal. A raiser that keeps the
//! open one as it is (`still_wanted`, `scan_refused` with the same cause) does not.
//! An open `indexer_failing` or `client_unavailable` whose cause changed, or a `no_media_path`
//! whose Titles changed, is reworded in place, clearing a dismissal; `scan_refused` instead closes the old Warning and raises
//! a new one. An open Warning reworded with the same cause takes the new words in place and
//! keeps its dismissal.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bowerbird_core::config::HeldBack;
use bowerbird_core::id::{
    AutomationId, IndexerId, MediaPathId, PartId, ProfileId, ReleaseId, TitleId, WantId, WarningId,
};
use bowerbird_core::part;
use bowerbird_core::plugin::{ClientState, MetadataSourceName, ReleaseDates};
use bowerbird_core::words;
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{
    DiskFault, Dismissal, Event, EventBus, KeptApart, LoggedEvent, Part, PartState, Title, Warning,
    WarningAnswer, WarningItem, WarningKind, WebhookSave, Word, date,
};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::automation::By;
use crate::want;
use crate::want::{matched_want, open_want};
use bowerbird_core::store::StoreError;
use bowerbird_core::store::event_log;
use bowerbird_core::store::record;

/// What a Warning is about: one of these, by kind.
#[derive(Debug, Clone)]
pub enum Subject {
    Title(TitleId),
    /// A `scan_refused`'s or `read_only`'s.
    MediaPath(MediaPathId),
    /// A `metadata_unavailable`'s.
    MetadataSource(MetadataSourceName),
    /// An `indexer_failing`'s or `tracker_unavailable`'s.
    Indexer(IndexerId),
    /// A `client_unavailable`'s: there is one download client.
    DownloadClient,
    /// A `no_media_path`'s: what the Library's Media paths take; its `reason` is `films` or `shows`.
    /// A `not_imported`'s: the Library's, no `reason`.
    Library,
    /// A `history_unreadable`'s: its `reason` is `sonarr` or `radarr`.
    History,
    /// An `unknown_key`'s: its `reason` is where the key is set, and the key. A
    /// `setting_needed`'s: its `reason` is the key. An `update_conflict`'s and an `item_off`'s, which
    /// name their `item`, and a `newer_file`'s: its `reason` is the file.
    Settings,
    /// An `automation_failed`'s and a `webhook_failed`'s: its `reason` is the Automation's id.
    Automation,
}

/// A Warning to raise.
#[derive(Debug, Clone)]
pub struct NewWarning {
    pub kind: WarningKind,
    pub subject: Subject,
    pub item: Option<WarningItem>,
    pub want_id: Option<WantId>,
    pub part_ids: Vec<PartId>,
    /// Relative to their Media path.
    pub paths: Vec<String>,
    pub reason: Option<String>,
    /// A `client_unavailable`'s.
    pub client: Option<ClientState>,
    /// A `file_incomplete`'s refused Release.
    pub release_id: Option<ReleaseId>,
    pub release_name: Option<String>,
    pub message: String,
}

impl NewWarning {
    /// One that names nothing but its subject.
    pub fn new(kind: WarningKind, subject: Subject, message: String) -> Self {
        Self {
            kind,
            subject,
            item: None,
            want_id: None,
            part_ids: Vec::new(),
            paths: Vec::new(),
            reason: None,
            client: None,
            release_id: None,
            release_name: None,
            message,
        }
    }
}

/// A Warning as stored. [`Warning`] adds its Title, Parts and answers. One of `title_id`,
/// `media_path_id`, `metadata_source` and `indexer_id` is set: its Subject; none for the
/// download client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WarningRecord {
    pub id: WarningId,
    pub kind: WarningKind,
    pub title_id: Option<TitleId>,
    pub media_path_id: Option<MediaPathId>,
    pub metadata_source: Option<Word<MetadataSourceName>>,
    pub indexer_id: Option<IndexerId>,
    pub client: Option<ClientState>,
    pub want_id: Option<WantId>,
    pub part_ids: Vec<PartId>,
    pub paths: Vec<String>,
    pub reason: Option<String>,
    pub message: String,
    pub raised_at: String,
    pub dismissed: Option<Dismissal>,
    /// A `no_media_path`'s Titles; a `not_merged`'s other Title.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub title_ids: Vec<TitleId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_id: Option<ReleaseId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_name: Option<String>,
    /// A `not_merged`'s reason constant; rows from before it have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_apart: Option<KeptApart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<WarningItem>,
    /// A `media_path_full`'s: the largest file that did not fit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// A `media_path_full`'s: raised for a Download that waits for room, not for a file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting: bool,
}

/// The one write of a Warning.
fn write(connection: &Connection, warning: &WarningRecord) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO warning (id, title_id, want_id, body) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (id) DO UPDATE SET title_id = excluded.title_id,
             want_id = excluded.want_id, body = excluded.body",
        params![
            warning.id.as_str(),
            warning.title_id.as_ref().map(TitleId::as_str),
            warning.want_id.as_ref().map(WantId::as_str),
            record::encode(warning)?
        ],
    )?;
    Ok(())
}

fn read(connection: &Connection, id: &WarningId) -> Result<WarningRecord, StoreError> {
    record::get(connection, "warning", "id", id.as_str())?
        .ok_or_else(|| StoreError::NotFound(format!("warning {id}")))
}

/// Logs `warning.raised` in the caller's transaction; publish the Event after commit.
/// Open Warnings of the same kind about the same subject are raised again with it.
pub fn raise(connection: &Connection, new: &NewWarning) -> Result<LoggedEvent, StoreError> {
    for id in open_ids(connection, &new.subject, new.kind)? {
        let mut open = read(connection, &id)?;
        if open.dismissed.take().is_some() {
            write(connection, &open)?;
        }
    }
    insert(connection, new, Vec::new())
}

/// [`raise`] when this transaction already raised one of the same kind and subject; the
/// caller tracks that.
pub fn raise_another(connection: &Connection, new: &NewWarning) -> Result<LoggedEvent, StoreError> {
    insert(connection, new, Vec::new())
}

/// [`raise`] without raising the open ones again.
fn insert(
    connection: &Connection,
    new: &NewWarning,
    title_ids: Vec<TitleId>,
) -> Result<LoggedEvent, StoreError> {
    insert_kept_apart(connection, new, title_ids, None)
}

/// [`insert`], with a `not_merged`'s reason constant.
fn insert_kept_apart(
    connection: &Connection,
    new: &NewWarning,
    title_ids: Vec<TitleId>,
    kept_apart: Option<KeptApart>,
) -> Result<LoggedEvent, StoreError> {
    let mut warning = WarningRecord {
        id: WarningId::generate(),
        kind: new.kind,
        title_id: None,
        media_path_id: None,
        metadata_source: None,
        indexer_id: None,
        client: new.client,
        want_id: new.want_id.clone(),
        part_ids: new.part_ids.clone(),
        paths: new.paths.clone(),
        reason: new.reason.clone(),
        message: new.message.clone(),
        raised_at: date::timestamp(date::now_seconds()),
        dismissed: None,
        title_ids,
        release_id: new.release_id.clone(),
        release_name: new.release_name.clone(),
        kept_apart,
        item: new.item.clone(),
        bytes: None,
        waiting: false,
    };
    match &new.subject {
        Subject::Title(id) => warning.title_id = Some(id.clone()),
        Subject::MediaPath(id) => warning.media_path_id = Some(id.clone()),
        Subject::MetadataSource(source) => warning.metadata_source = Some((*source).into()),
        Subject::Indexer(id) => warning.indexer_id = Some(id.clone()),
        Subject::DownloadClient
        | Subject::Library
        | Subject::History
        | Subject::Settings
        | Subject::Automation => {}
    }
    write(connection, &warning)?;
    let warning = get(connection, &warning.id)?;
    event_log::append(connection, &Event::WarningRaised { warning })
}

/// Oldest first.
pub fn list(connection: &Connection) -> Result<Vec<Warning>, StoreError> {
    let mut statement = connection.prepare("SELECT id FROM warning ORDER BY id")?;
    let ids = statement
        .query_map([], |row| row.get::<_, WarningId>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    ids.iter().map(|id| get(connection, id)).collect()
}

/// Open Warnings of any of `kinds`, oldest first: [`list`] reads every one in full.
pub fn open_of_kinds(
    connection: &Connection,
    kinds: &[WarningKind],
) -> Result<Vec<Warning>, StoreError> {
    let kinds: Vec<&str> = kinds.iter().map(|kind| kind.as_str()).collect();
    let mut statement = connection.prepare(
        "SELECT id FROM warning
         WHERE json_extract(body, '$.kind') IN (SELECT value FROM json_each(?1)) ORDER BY id",
    )?;
    let ids = statement
        .query_map([serde_json::to_string(&kinds)?], |row| {
            row.get::<_, WarningId>(0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    ids.iter().map(|id| get(connection, id)).collect()
}

/// An open Warning [`about_held_file`] as stored, without the Title and Parts
/// [`get`] reads: a scan's commit reads every one.
#[derive(Debug, Clone)]
pub struct HeldFileWarning {
    pub id: WarningId,
    pub title_id: TitleId,
    pub part_ids: Vec<PartId>,
    pub paths: Vec<String>,
}

/// Every open [`HeldFileWarning`] of `kind`, oldest first.
pub fn open_about_held_files(
    connection: &Connection,
    kind: WarningKind,
) -> Result<Vec<HeldFileWarning>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, body FROM warning
         WHERE json_extract(body, '$.kind') = ?1 AND title_id IS NOT NULL ORDER BY id",
    )?;
    let rows = statement
        .query_map([kind.as_str()], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut held = Vec::new();
    for (id, body) in rows {
        let record: WarningRecord = record::decode("warning", &id, &body)?;
        if !about_held_file(record.kind, record.release_id.as_ref()) {
            continue;
        }
        let Some(title_id) = record.title_id else {
            continue;
        };
        held.push(HeldFileWarning {
            id: record.id,
            title_id,
            part_ids: record.part_ids,
            paths: record.paths,
        });
    }
    Ok(held)
}

/// About Want `?1`'s Title.
const ABOUT_TITLE: &str =
    "EXISTS (SELECT 1 FROM want WHERE want.id = ?1 AND want.title_id = warning.title_id)";

/// True for a dismissed Warning; the badge and counts leave these out.
pub const IS_DISMISSED: &str = "(json_extract(body, '$.dismissed') IS NOT NULL)";

/// Which open Warnings `list_page` reads.
#[derive(Debug, Clone, Copy, Default)]
pub struct WarningFilter<'a> {
    /// The Want's own Warnings and every one about its Title: a `file_gone` names no Want.
    pub want_id: Option<&'a WantId>,
    /// Only dismissed ones, or only those not dismissed; `None` for both.
    pub dismissed: Option<bool>,
    pub newest_first: bool,
}

/// Oldest first unless `newest_first`, and how many match across every page.
pub fn list_page(
    connection: &Connection,
    filter: WarningFilter<'_>,
    offset: u32,
    limit: u32,
) -> Result<(Vec<Warning>, u32), StoreError> {
    let filter_where = format!(
        "WHERE (?1 IS NULL OR want_id = ?1 OR {ABOUT_TITLE}) AND (?2 IS NULL OR {IS_DISMISSED} = ?2)"
    );
    let matches = (filter.want_id, filter.dismissed);
    let total = connection.query_row(
        &format!("SELECT count(*) FROM warning {filter_where}"),
        matches,
        |row| row.get(0),
    )?;
    // Ids are generated in time order: by when it was first raised.
    let order = if filter.newest_first { "DESC" } else { "ASC" };
    let mut statement = connection.prepare(&format!(
        "SELECT id FROM warning {filter_where} ORDER BY id {order} LIMIT ?3 OFFSET ?4"
    ))?;
    let ids = statement
        .query_map((matches.0, matches.1, limit, offset), |row| {
            row.get::<_, WarningId>(0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let warnings = ids
        .iter()
        .map(|id| get(connection, id))
        .collect::<Result<_, _>>()?;
    Ok((warnings, total))
}

pub fn get(connection: &Connection, id: &WarningId) -> Result<Warning, StoreError> {
    let warning = read(connection, id)?;
    let mut parts = Vec::new();
    for part_id in &warning.part_ids {
        parts.push(want::part(connection, part_id)?);
    }
    let mut paths = warning.paths;
    if warning.kind == WarningKind::PartsUnlisted {
        for part in &parts {
            for (_, path) in want::live_files(connection, &part.id)? {
                // One file can hold several episodes.
                if !paths.contains(&path) {
                    paths.push(path);
                }
            }
        }
    }
    // A Title deleted since the last pass is left out until the next one rewrites the list.
    let mut titles = Vec::new();
    for title_id in &warning.title_ids {
        match want::title(connection, title_id) {
            Ok(title) => titles.push(title),
            Err(StoreError::NotFound(_)) => {}
            Err(error) => return Err(error),
        }
    }
    let title = warning
        .title_id
        .map(|title_id| want::title(connection, &title_id))
        .transpose()?;
    let mut answers = offered(warning.kind, warning.release_id.as_ref(), &parts);
    if matches!(
        warning.kind,
        WarningKind::FileIncomplete | WarningKind::FileGone
    ) && let Some(title) = &title
        && want::unmatched(connection, &title.id)?
    {
        answers.retain(|answer| *answer != WarningAnswer::Want);
    }
    Ok(Warning {
        id: warning.id,
        kind: warning.kind,
        title,
        media_path_id: warning.media_path_id,
        metadata_source: warning.metadata_source,
        indexer_id: warning.indexer_id,
        item: warning.item,
        client: warning.client,
        want_id: warning.want_id,
        parts,
        paths,
        reason: warning.reason,
        release_id: warning.release_id,
        release_name: warning.release_name,
        message: warning.message,
        answers,
        raised_at: warning.raised_at,
        dismissed: warning.dismissed,
        titles,
        kept_apart: warning
            .kept_apart
            .or((warning.kind == WarningKind::NotMerged).then_some(KeptApart::KeptApart)),
    })
}

/// A `file_incomplete` takes `want` only for a file a scan found, while one of its Parts is
/// held unwanted: a refused Release's Parts are wanted already.
fn offered(
    kind: WarningKind,
    release_id: Option<&ReleaseId>,
    parts: &[Part],
) -> Vec<WarningAnswer> {
    let held_unwanted = || parts.iter().any(|part| part.state == PartState::Available);
    if kind == WarningKind::FileIncomplete
        && !(about_held_file(kind, release_id) && held_unwanted())
    {
        return Vec::new();
    }
    kind.answers().to_vec()
}

/// Sets a Warning aside, or every open one when `id` is `None`, recording who and when; they
/// stay open. An `update_conflict` is answered with `yours` instead, and closes. With `undo`,
/// restores dismissed ones. Logs each that changed, and answers those; one already as asked
/// changes nothing.
pub fn dismiss(
    connection: &mut Connection,
    bus: &EventBus,
    id: Option<&WarningId>,
    undo: bool,
    by: &str,
) -> Result<Vec<Warning>, StoreError> {
    let transaction = connection.transaction()?;
    let ids = match id {
        Some(id) => vec![id.clone()],
        None => transaction
            .prepare(&format!(
                "SELECT id FROM warning WHERE {IS_DISMISSED} = ?1 ORDER BY id"
            ))?
            .query_map([undo], |row| row.get::<_, WarningId>(0))?
            .collect::<Result<Vec<_>, _>>()?,
    };
    let mut changed = Vec::new();
    let mut logged = Vec::new();
    for id in &ids {
        let mut record = read(&transaction, id)?;
        if record.dismissed.is_some() != undo {
            continue;
        }
        let keeps_yours = record.kind == WarningKind::UpdateConflict && !undo;
        if !keeps_yours {
            record.dismissed = (!undo).then(|| Dismissal {
                by: by.to_owned(),
                at: date::timestamp(date::now_seconds()),
            });
            write(&transaction, &record)?;
        }
        let warning = get(&transaction, id)?;
        let (by, shown) = (by.to_owned(), warning.clone());
        let event = if keeps_yours {
            record::delete(&transaction, "warning", "id", id.as_str())?;
            Event::WarningAnswered {
                by,
                warning: shown,
                answer: WarningAnswer::Yours,
            }
        } else if undo {
            Event::WarningRestored { by, warning: shown }
        } else {
            Event::WarningDismissed { by, warning: shown }
        };
        logged.push(event_log::append(&transaction, &event)?);
        changed.push(warning);
    }
    transaction.commit()?;
    for event in logged {
        bus.publish(event);
    }
    Ok(changed)
}

/// Stores a changed open Warning and logs `warning.raised` in the caller's transaction.
fn write_raised(
    connection: &Connection,
    warning: &WarningRecord,
) -> Result<LoggedEvent, StoreError> {
    write(connection, warning)?;
    let warning = get(connection, &warning.id)?;
    event_log::append(connection, &Event::WarningRaised { warning })
}

/// The condition an open Warning is about came back: a dismissed one shows again, logging
/// `warning.raised` in the caller's transaction. `None` when it was not dismissed.
pub fn again(connection: &Connection, id: &WarningId) -> Result<Option<LoggedEvent>, StoreError> {
    let mut record = read(connection, id)?;
    if record.dismissed.take().is_none() {
        return Ok(None);
    }
    write_raised(connection, &record).map(Some)
}

/// Takes settled Parts off an open Warning in place: no Event, and the dismissal stays.
pub(crate) fn narrow(
    connection: &Connection,
    id: &WarningId,
    part_ids: Vec<PartId>,
    message: String,
) -> Result<(), StoreError> {
    let mut record = read(connection, id)?;
    record.part_ids = part_ids;
    record.message = message;
    write(connection, &record)
}

/// Closes a Warning nobody answered because what it asked about settled itself; logs
/// `warning.closed` in the caller's transaction.
pub fn close(connection: &Connection, id: &WarningId) -> Result<LoggedEvent, StoreError> {
    close_by(connection, id, None)
}

fn close_by(
    connection: &Connection,
    id: &WarningId,
    saved: Option<WebhookSave>,
) -> Result<LoggedEvent, StoreError> {
    let warning = get(connection, id)?;
    record::delete(connection, "warning", "id", id.as_str())?;
    event_log::append(connection, &Event::WarningClosed { warning, saved })
}

/// Closes every open Warning of `kind` about `subject`, as [`close`] does.
pub fn close_all(
    connection: &Connection,
    subject: &Subject,
    kind: WarningKind,
) -> Result<Vec<LoggedEvent>, StoreError> {
    open_ids(connection, subject, kind)?
        .iter()
        .map(|id| close(connection, id))
        .collect()
}

/// A scan's `file_incomplete`, and every `file_longer`, is about a held file, not a Want: it
/// closes only when the file is replaced, gone or no longer so, or its Title leaves the
/// Library. A scan reads these as [`HeldFileWarning`]s.
pub fn about_held_file(kind: WarningKind, release_id: Option<&ReleaseId>) -> bool {
    kind == WarningKind::FileLonger || (kind == WarningKind::FileIncomplete && release_id.is_none())
}

/// Closes every open Warning about the Want, which is going. One about a held file stays
/// open and no longer names the Want.
pub fn close_of_want(
    connection: &Connection,
    want_id: &WantId,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut statement = connection.prepare("SELECT id FROM warning WHERE want_id = ?1")?;
    let ids = statement
        .query_map([want_id], |row| row.get::<_, WarningId>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut logged = Vec::new();
    for id in &ids {
        let mut open = read(connection, id)?;
        if about_held_file(open.kind, open.release_id.as_ref()) {
            open.want_id = None;
            write(connection, &open)?;
        } else {
            logged.push(close(connection, id)?);
        }
    }
    Ok(logged)
}

/// Closes each `still_wanted` Warning about the Title none of whose Parts is still
/// waiting: found, placed or no longer wanted, the question no longer applies.
pub fn close_settled(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut logged = Vec::new();
    let subject = Subject::Title(title_id.clone());
    for warning in open_about(connection, &subject, WarningKind::StillWanted)? {
        let mut settled = true;
        for part in &warning.parts {
            settled &= !waiting(connection, part)?;
        }
        if settled {
            logged.push(close(connection, &warning.id)?);
        }
    }
    Ok(logged)
}

/// Closes each open `file_gone` Warning, of `title_id` or of every Title, whose Parts all
/// have a live file again: the file came back, or another took its place.
pub fn close_back(
    connection: &Connection,
    title_id: Option<&TitleId>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let open = match title_id {
        Some(id) => open_about(
            connection,
            &Subject::Title(id.clone()),
            WarningKind::FileGone,
        )?,
        None => open_of_kinds(connection, &[WarningKind::FileGone])?,
    };
    let mut logged = Vec::new();
    for warning in open {
        let mut back = true;
        for part in &warning.parts {
            back &= want::has_file(connection, &part.id)?;
        }
        if back {
            logged.push(close(connection, &warning.id)?);
            // With a Title, `fulfill` is the caller and settles the Want itself after this.
            if let (None, Some(title)) = (title_id, &warning.title) {
                logged.extend(want::fulfill(connection, &title.id)?);
            }
        }
    }
    Ok(logged)
}

/// Closes each `file_incomplete` about the Title all of whose Parts are among `placed`,
/// which just got a file.
pub fn close_placed(
    connection: &Connection,
    title_id: &TitleId,
    placed: &[PartId],
) -> Result<Vec<LoggedEvent>, StoreError> {
    let subject = Subject::Title(title_id.clone());
    let mut logged = Vec::new();
    for open in open_about(connection, &subject, WarningKind::FileIncomplete)? {
        if open.parts.iter().all(|part| placed.contains(&part.id)) {
            logged.push(close(connection, &open.id)?);
        }
    }
    Ok(logged)
}

/// A Part `still_wanted` asks about: wanted, nothing found for it yet, and not dropped,
/// since a dropped Part is not searched.
fn waiting(connection: &Connection, part: &Part) -> Result<bool, StoreError> {
    let wanted = matches!(part.state, PartState::Missing | PartState::Searching);
    Ok(wanted
        && !want::read_part(connection, &part.id)?.dropped
        && !want::shadowed(connection, &part.id)?)
}

/// Open Warnings of `kind` about `subject`, oldest first.
pub fn open_about(
    connection: &Connection,
    subject: &Subject,
    kind: WarningKind,
) -> Result<Vec<Warning>, StoreError> {
    open_ids(connection, subject, kind)?
        .iter()
        .map(|id| get(connection, id))
        .collect()
}

/// The Parts the open Warnings of `kind` about each of the Titles name, in one statement for
/// them all.
pub fn parts_open_about_titles(
    connection: &Connection,
    title_ids: &[&TitleId],
    kind: WarningKind,
) -> Result<BTreeMap<TitleId, BTreeSet<PartId>>, StoreError> {
    let ids = serde_json::to_string(&title_ids.iter().map(|id| id.as_str()).collect::<Vec<_>>())?;
    let mut statement = connection.prepare(
        "SELECT id, body FROM warning WHERE json_extract(body, '$.kind') = ?1
         AND title_id IN (SELECT value FROM json_each(?2))
         AND json_extract(body, '$.media_path_id') IS NULL
         AND json_extract(body, '$.metadata_source') IS NULL
         AND json_extract(body, '$.indexer_id') IS NULL",
    )?;
    let rows = statement.query_map((kind.as_str(), ids), |row| {
        Ok((row.get::<_, WarningId>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut about: BTreeMap<TitleId, BTreeSet<PartId>> = BTreeMap::new();
    for row in rows {
        let (id, body) = row?;
        let warning: WarningRecord = record::decode("warning", id.as_str(), &body)?;
        if let Some(title_id) = warning.title_id {
            about.entry(title_id).or_default().extend(warning.part_ids);
        }
    }
    Ok(about)
}

fn open_ids(
    connection: &Connection,
    subject: &Subject,
    kind: WarningKind,
) -> Result<Vec<WarningId>, StoreError> {
    let (title_id, media_path_id, metadata_source, indexer_id) = match subject {
        Subject::Title(id) => (Some(id.as_str()), None, None, None),
        Subject::MediaPath(id) => (None, Some(id.as_str()), None, None),
        Subject::MetadataSource(source) => (None, None, Some(source.as_str()), None),
        Subject::Indexer(id) => (None, None, None, Some(id.as_str())),
        Subject::DownloadClient
        | Subject::Library
        | Subject::History
        | Subject::Settings
        | Subject::Automation => (None, None, None, None),
    };
    let mut statement = connection.prepare(
        "SELECT id FROM warning WHERE json_extract(body, '$.kind') = ?1 AND title_id IS ?2
         AND json_extract(body, '$.media_path_id') IS ?3
         AND json_extract(body, '$.metadata_source') IS ?4
         AND json_extract(body, '$.indexer_id') IS ?5 ORDER BY id",
    )?;
    let ids = statement
        .query_map(
            (
                kind.as_str(),
                title_id,
                media_path_id,
                metadata_source,
                indexer_id,
            ),
            |row| row.get::<_, WarningId>(0),
        )?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ids)
}

/// Raises a `metadata_unavailable` about `source` and publishes it, unless one is open.
pub fn source_unavailable(
    connection: &mut Connection,
    bus: &EventBus,
    source: MetadataSourceName,
    reason: String,
    message: String,
) -> Result<(), StoreError> {
    let kind = WarningKind::MetadataUnavailable;
    raise_about_source(connection, bus, kind, source, reason, message)
}

/// Raises the relay's `relay_too_old` and publishes it, unless one is open.
pub fn relay_too_old(
    connection: &mut Connection,
    bus: &EventBus,
    reason: String,
    message: String,
) -> Result<(), StoreError> {
    let (kind, source) = (WarningKind::RelayTooOld, MetadataSourceName::Relay);
    raise_about_source(connection, bus, kind, source, reason, message)
}

fn raise_about_source(
    connection: &mut Connection,
    bus: &EventBus,
    kind: WarningKind,
    source: MetadataSourceName,
    reason: String,
    message: String,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    let subject = Subject::MetadataSource(source);
    if !open_about(&transaction, &subject, kind)?.is_empty() {
        return Ok(());
    }
    let logged = raise(
        &transaction,
        &NewWarning {
            reason: Some(reason),
            ..NewWarning::new(kind, subject, message)
        },
    )?;
    transaction.commit()?;
    bus.publish(logged);
    Ok(())
}

/// `source` answered: closes its `metadata_unavailable`, if open. Whether one was.
pub fn source_available(
    connection: &mut Connection,
    bus: &EventBus,
    source: MetadataSourceName,
) -> Result<bool, StoreError> {
    close_about_source(connection, bus, WarningKind::MetadataUnavailable, source)
}

/// Closes every `metadata_unavailable` about a source this build no longer has, such as
/// Skyhook: no call goes to it, so nothing else would.
pub fn close_about_gone_sources(
    connection: &mut Connection,
    bus: &EventBus,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    let rows = {
        let mut statement = transaction.prepare(
            "SELECT id, body FROM warning WHERE json_extract(body, '$.kind') = ?1
             AND json_extract(body, '$.metadata_source') IS NOT NULL ORDER BY id",
        )?;
        statement
            .query_map([WarningKind::MetadataUnavailable.as_str()], |row| {
                Ok((row.get::<_, WarningId>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?
    };
    let mut logged = Vec::new();
    for (id, body) in rows {
        let record: WarningRecord = record::decode("warning", id.as_str(), &body)?;
        if matches!(record.metadata_source, Some(Word::Retired(_))) {
            logged.push(close(&transaction, &id)?);
        }
    }
    transaction.commit()?;
    for logged in logged {
        bus.publish(logged);
    }
    Ok(())
}

/// A relay answered, or no call goes to it: closes `relay_too_old`, if open. Whether one was.
pub fn relay_not_too_old(connection: &mut Connection, bus: &EventBus) -> Result<bool, StoreError> {
    let (kind, source) = (WarningKind::RelayTooOld, MetadataSourceName::Relay);
    close_about_source(connection, bus, kind, source)
}

fn close_about_source(
    connection: &mut Connection,
    bus: &EventBus,
    kind: WarningKind,
    source: MetadataSourceName,
) -> Result<bool, StoreError> {
    let transaction = connection.transaction()?;
    let logged = close_all(&transaction, &Subject::MetadataSource(source), kind)?;
    transaction.commit()?;
    let closed = !logged.is_empty();
    for logged in logged {
        bus.publish(logged);
    }
    Ok(closed)
}

/// Raises the Indexer's `indexer_failing`, or rewords the open one to `error`, its
/// latest failure: one per Indexer, raised when it started failing. Logs
/// `warning.raised` in the caller's transaction; `None` when the open one already says
/// so. A refusal's `error` already leads with `reason`, so it is not said twice, and
/// [`UNAUTHORIZED`] is the whole reason.
pub fn indexer_failing(
    connection: &Connection,
    indexer_id: &IndexerId,
    reason: &str,
    error: &str,
) -> Result<Option<LoggedEvent>, StoreError> {
    let subject = Subject::Indexer(indexer_id.clone());
    let reason = if error == UNAUTHORIZED { error } else { reason };
    let message = if error == reason || error.starts_with(&format!("{reason}: ")) {
        format!("{indexer_id}: {error}")
    } else {
        format!("{indexer_id}: {reason}: {error}")
    };
    raise_or_reword(
        connection,
        (subject, &[]),
        WarningKind::IndexerFailing,
        (reason, None),
        message,
    )
}

/// Raises a Warning of `kind` about `subject` naming `titles`, or rewords the open one
/// naming them under the same id when `reason`, `client` or `message` changed. A new
/// `reason` or `client` clears its dismissal; new words alone do not, as the problem is
/// the same. `None` when the open one already says so.
fn raise_or_reword(
    connection: &Connection,
    (subject, titles): (Subject, &[TitleId]),
    kind: WarningKind,
    (reason, client): (&str, Option<ClientState>),
    message: String,
) -> Result<Option<LoggedEvent>, StoreError> {
    raise_or_reword_kept_apart(
        connection,
        (subject, titles),
        kind,
        (reason, client),
        message,
        None,
    )
}

/// [`raise_or_reword`], with a `not_merged`'s reason constant.
fn raise_or_reword_kept_apart(
    connection: &Connection,
    (subject, titles): (Subject, &[TitleId]),
    kind: WarningKind,
    (reason, client): (&str, Option<ClientState>),
    message: String,
    kept_apart: Option<KeptApart>,
) -> Result<Option<LoggedEvent>, StoreError> {
    let mut open = None;
    for id in open_ids(connection, &subject, kind)? {
        if read(connection, &id)?.title_ids == titles {
            open = Some(id);
        }
    }
    let Some(open) = open else {
        let new = NewWarning {
            reason: Some(reason.to_owned()),
            client,
            ..NewWarning::new(kind, subject, message)
        };
        return insert_kept_apart(connection, &new, titles.to_vec(), kept_apart).map(Some);
    };
    let mut record = read(connection, &open)?;
    let same_problem = record.reason.as_deref() == Some(reason)
        && record.client == client
        && record.kept_apart == kept_apart;
    // Words that change every poll (a `MostlyDropped` count) log a `warning.raised` each poll:
    // the open Warning has to say the latest failure.
    if same_problem && record.message == message {
        return Ok(None);
    }
    record.message = message;
    if !same_problem {
        record.reason = Some(reason.to_owned());
        record.client = client;
        record.kept_apart = kept_apart;
        record.dismissed = None;
    }
    write_raised(connection, &record).map(Some)
}

/// Raises the Tracker's `tracker_unavailable` unless one is open, logging `warning.raised`
/// in the caller's transaction. `error` is the failure that raised it.
pub fn tracker_unavailable(
    connection: &Connection,
    indexer_id: &IndexerId,
    since: i64,
    error: &str,
) -> Result<Option<LoggedEvent>, StoreError> {
    let subject = Subject::Indexer(indexer_id.clone());
    let kind = WarningKind::TrackerUnavailable;
    if !open_ids(connection, &subject, kind)?.is_empty() {
        return Ok(None);
    }
    let since = date::timestamp(since);
    let new = NewWarning {
        reason: Some(error.to_owned()),
        ..NewWarning::new(
            kind,
            subject,
            format!("{indexer_id}: not answering since {since}: {error}"),
        )
    };
    insert(connection, &new, Vec::new()).map(Some)
}

/// Raises `source`'s `history_unreadable`, or rewords the open one when its cause changed.
/// Logs `warning.raised` in the caller's transaction; `None` when the open one already says so.
pub fn history_unreadable(
    connection: &Connection,
    source: &str,
    message: String,
) -> Result<Option<LoggedEvent>, StoreError> {
    let Some(open) = open_history(connection, source)? else {
        let new = NewWarning {
            reason: Some(source.to_owned()),
            ..NewWarning::new(WarningKind::HistoryUnreadable, Subject::History, message)
        };
        return insert(connection, &new, Vec::new()).map(Some);
    };
    let mut record = read(connection, &open)?;
    if record.message == message {
        return Ok(None);
    }
    record.message = message;
    record.dismissed = None;
    write_raised(connection, &record).map(Some)
}

/// Raises an Automation's `kind`, `automation_failed` or `webhook_failed`, or rewords the open
/// one when it failed another way.
pub fn automation_failed(
    connection: &Connection,
    kind: WarningKind,
    id: &AutomationId,
    name: &str,
    error: &str,
) -> Result<Option<LoggedEvent>, StoreError> {
    let message = format!("{name}: {error}");
    let Some(open) = open_for(connection, &Subject::Automation, kind, id.as_str())? else {
        let new = NewWarning {
            reason: Some(id.as_str().to_owned()),
            ..NewWarning::new(kind, Subject::Automation, message)
        };
        return insert(connection, &new, Vec::new()).map(Some);
    };
    let mut record = read(connection, &open)?;
    if record.message == message {
        return Ok(None);
    }
    record.message = message;
    record.dismissed = None;
    write_raised(connection, &record).map(Some)
}

/// What [`automation_failed`] was told, while its Warning is open.
pub fn automation_error(
    connection: &Connection,
    kind: WarningKind,
    id: &AutomationId,
    name: &str,
) -> Result<Option<String>, StoreError> {
    let Some(open) = open_for(connection, &Subject::Automation, kind, id.as_str())? else {
        return Ok(None);
    };
    let message = read(connection, &open)?.message;
    let error = (message.strip_prefix(name)).and_then(|rest| rest.strip_prefix(": "));
    Ok(Some(error.map(str::to_owned).unwrap_or(message)))
}

/// Closes what [`automation_failed`] raised, if open. `saved`: the save that did, of a
/// `webhook_failed`.
pub fn automation_fixed(
    connection: &Connection,
    kind: WarningKind,
    id: &AutomationId,
    saved: Option<WebhookSave>,
) -> Result<Option<LoggedEvent>, StoreError> {
    (open_for(connection, &Subject::Automation, kind, id.as_str())?)
        .map(|open| close_by(connection, &open, saved))
        .transpose()
}

/// `source`'s history answered: closes its `history_unreadable`, if open, logging
/// `warning.closed` in the caller's transaction.
pub fn history_read(
    connection: &Connection,
    source: &str,
) -> Result<Option<LoggedEvent>, StoreError> {
    open_history(connection, source)?
        .map(|id| close(connection, &id))
        .transpose()
}

fn open_history(connection: &Connection, source: &str) -> Result<Option<WarningId>, StoreError> {
    let kind = WarningKind::HistoryUnreadable;
    open_for(connection, &Subject::History, kind, source)
}

/// The open Warning of `kind` whose reason is `reason`.
fn open_for(
    connection: &Connection,
    subject: &Subject,
    kind: WarningKind,
    reason: &str,
) -> Result<Option<WarningId>, StoreError> {
    for id in open_ids(connection, subject, kind)? {
        if read(connection, &id)?.reason.as_deref() == Some(reason) {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// Raises an `unknown_key` for each of `found` ("file: key") not open yet, and closes each
/// open one `found` no longer holds, logging each in the caller's transaction.
pub fn unknown_keys(
    connection: &Connection,
    found: &BTreeSet<String>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let message = |key: &str| format!("{key}: unknown key, left out");
    about_keys(connection, WarningKind::UnknownKey, found, message)
}

/// Keeps one `setting_needed` open for each key of `needed`, as [`unknown_keys`] does.
pub fn settings_needed(
    connection: &Connection,
    needed: &BTreeSet<String>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let message = |key: &str| format!("{key}: not set, so what needs it is off");
    about_keys(connection, WarningKind::SettingNeeded, needed, message)
}

fn about_keys(
    connection: &Connection,
    kind: WarningKind,
    found: &BTreeSet<String>,
    message: impl Fn(&str) -> String,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut logged = Vec::new();
    let mut open = BTreeSet::new();
    for id in open_ids(connection, &Subject::Settings, kind)? {
        let reason = read(connection, &id)?.reason.unwrap_or_default();
        if found.contains(&reason) {
            open.insert(reason);
        } else {
            logged.push(close(connection, &id)?);
        }
    }
    for key in found.difference(&open) {
        let new = NewWarning {
            reason: Some(key.clone()),
            ..NewWarning::new(kind, Subject::Settings, message(key))
        };
        logged.push(insert(connection, &new, Vec::new())?);
    }
    Ok(logged)
}

/// What an `update_conflict` or an `item_off` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AboutItem {
    pub item: WarningItem,
    pub reason: String,
}

/// Keeps one `item_off` open for each of `off`, in the caller's transaction.
pub fn items_off(
    connection: &Connection,
    off: &[AboutItem],
) -> Result<Vec<LoggedEvent>, StoreError> {
    let message = |about: &AboutItem| format!("{} is off: {}", about.item.name, about.reason);
    about_items(connection, WarningKind::ItemOff, off, message)
}

/// Raises an `update_conflict` for each of `new`, and closes each open one whose field is not
/// `differing` any more, in the caller's transaction.
pub fn update_conflicts(
    connection: &Connection,
    new: Vec<AboutItem>,
    differing: impl Fn(&WarningItem) -> bool,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let kind = WarningKind::UpdateConflict;
    let mut found = new;
    for id in open_ids(connection, &Subject::Settings, kind)? {
        let record = read(connection, &id)?;
        let Some(item) = record.item else {
            continue;
        };
        if differing(&item) && !found.iter().any(|about| about.item == item) {
            let reason = record.reason.unwrap_or_default();
            found.push(AboutItem { item, reason });
        }
    }
    about_items(connection, kind, &found, |about| {
        let WarningItem {
            kind, name, field, ..
        } = &about.item;
        let field = field.as_deref().unwrap_or_default();
        format!(
            "{kind} {name}: yours and ours differ in {field}: {}",
            about.reason
        )
    })
}

/// Each open `update_conflict`, by the field it is about.
pub fn held_back(connection: &Connection) -> Result<Vec<HeldBack>, StoreError> {
    let mut held = Vec::new();
    for warning_id in open_ids(connection, &Subject::Settings, WarningKind::UpdateConflict)? {
        if let Some(item) = read(connection, &warning_id)?.item {
            held.push(HeldBack { item, warning_id });
        }
    }
    Ok(held)
}

/// Keeps one `newer_file` open for each file of `newer`, which gives the Bowerbird it is from.
pub fn newer_files(
    connection: &Connection,
    newer: &BTreeMap<String, String>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let files = newer.keys().cloned().collect();
    let message = |file: &str| {
        let from = newer.get(file).map_or("", String::as_str);
        format!("{file} is from {from}")
    };
    about_keys(connection, WarningKind::NewerFile, &files, message)
}

fn about_items(
    connection: &Connection,
    kind: WarningKind,
    found: &[AboutItem],
    message: impl Fn(&AboutItem) -> String,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut logged = Vec::new();
    let mut open = Vec::new();
    for id in open_ids(connection, &Subject::Settings, kind)? {
        let mut record = read(connection, &id)?;
        let about = (found.iter()).find(|about| Some(&about.item) == record.item.as_ref());
        let Some(about) = about else {
            logged.push(close(connection, &id)?);
            continue;
        };
        open.push(&about.item);
        if record.reason.as_ref() != Some(&about.reason) {
            record.reason = Some(about.reason.clone());
            record.message = message(about);
            record.dismissed = None;
            logged.push(write_raised(connection, &record)?);
        }
    }
    for about in found.iter().filter(|about| !open.contains(&&about.item)) {
        let new = NewWarning {
            item: Some(about.item.clone()),
            reason: Some(about.reason.clone()),
            ..NewWarning::new(kind, Subject::Settings, message(about))
        };
        logged.push(insert(connection, &new, Vec::new())?);
    }
    Ok(logged)
}

/// Keeps one `password_sign_in` open exactly while `open`. An open one is left as it is, so
/// a dismissed one stays dismissed. Logs in the caller's transaction.
pub fn password_sign_in(
    connection: &Connection,
    open: bool,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let message = "auth.password.enabled: on while auth.provider signs people in";
    about_sign_in(connection, WarningKind::PasswordSignIn, open, message)
}

/// Keeps one `provider_allows_no_one` open exactly while `open`, as [`password_sign_in`] does.
pub fn provider_allows_no_one(
    connection: &Connection,
    open: bool,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let message = "auth.allowed_emails and auth.allowed_domains are empty, so auth.provider signs \
                   nobody in";
    about_sign_in(connection, WarningKind::ProviderAllowsNoOne, open, message)
}

fn about_sign_in(
    connection: &Connection,
    kind: WarningKind,
    open: bool,
    message: &str,
) -> Result<Vec<LoggedEvent>, StoreError> {
    if !open {
        return close_all(connection, &Subject::Settings, kind);
    }
    if !open_ids(connection, &Subject::Settings, kind)?.is_empty() {
        return Ok(Vec::new());
    }
    let new = NewWarning::new(kind, Subject::Settings, message.to_owned());
    Ok(vec![insert(connection, &new, Vec::new())?])
}

/// Makes `certificate_failed` and `certificate_ending` match the custom certificate: why its files
/// `failed`, and when the one in use ends once that is soon. Logs in the caller's transaction.
pub fn certificate(
    connection: &Connection,
    failed: Option<&str>,
    ending: Option<&str>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut logged = Vec::new();
    for (kind, reason) in [
        (WarningKind::CertificateFailed, failed),
        (WarningKind::CertificateEnding, ending),
    ] {
        match reason {
            None => logged.extend(close_all(connection, &Subject::Settings, kind)?),
            Some(reason) => logged.extend(raise_or_reword(
                connection,
                (Subject::Settings, &[]),
                kind,
                (reason, None),
                format!("server.custom_certificate: {reason}"),
            )?),
        }
    }
    Ok(logged)
}

/// Closes the `hardlink_refused` and `metadata_expired` an older build raised, dismissed or not:
/// nothing raises them now.
pub(crate) fn close_no_longer_raised(connection: &Connection) -> Result<(), StoreError> {
    for (subject, kind) in [
        (Subject::DownloadClient, WarningKind::HardlinkRefused),
        (Subject::Library, WarningKind::MetadataExpired),
    ] {
        close_all(connection, &subject, kind)?;
    }
    Ok(())
}

/// Makes the open `save_path_overlap` Warnings match `found` (Media path to why): raised or
/// reworded for each, closed for every other. Logs in the caller's transaction.
pub fn save_path_overlaps(
    connection: &Connection,
    found: &BTreeMap<MediaPathId, String>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let kind = WarningKind::SavePathOverlap;
    let mut logged = Vec::new();
    let open: Vec<WarningId> = connection
        .prepare("SELECT id FROM warning WHERE json_extract(body, '$.kind') = ?1 ORDER BY id")?
        .query_map([kind.as_str()], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    for id in open {
        let about = read(connection, &id)?.media_path_id;
        if about.is_none_or(|media_path_id| !found.contains_key(&media_path_id)) {
            logged.push(close(connection, &id)?);
        }
    }
    for (media_path_id, why) in found {
        let subject = (Subject::MediaPath(media_path_id.clone()), &[][..]);
        logged.extend(raise_or_reword(
            connection,
            subject,
            kind,
            (why, None),
            why.clone(),
        )?);
    }
    Ok(logged)
}

/// Raises the Media path's `media_path_full`: a file of `bytes` did not fit, or a Download that
/// needs them is `waiting`. An open one stays
/// as it is, dismissed or not, unless this file is larger: then it is reworded and shows
/// again. Logs `warning.raised` in the caller's transaction.
pub fn media_path_full(
    connection: &Connection,
    media_path_id: &MediaPathId,
    bytes: u64,
    waiting: bool,
) -> Result<Option<LoggedEvent>, StoreError> {
    let kind = WarningKind::MediaPathFull;
    let subject = Subject::MediaPath(media_path_id.clone());
    for id in open_ids(connection, &subject, kind)? {
        if read(connection, &id)?.bytes >= Some(bytes) {
            return Ok(None);
        }
    }
    let size = words::size(bytes);
    let logged = raise_or_reword(
        connection,
        (subject.clone(), &[]),
        kind,
        (&format!("{} · no room for {size}", DiskFault::Full), None),
        format!("Media path {media_path_id} is full: no room for {size}"),
    )?;
    for id in open_ids(connection, &subject, kind)? {
        let mut record = read(connection, &id)?;
        record.bytes = Some(bytes);
        record.waiting = waiting;
        write(connection, &record)?;
    }
    Ok(logged)
}

/// An open `media_path_full`: `bytes` is the most that did not fit.
#[derive(Debug, Clone)]
pub struct FullMediaPath {
    pub id: WarningId,
    pub media_path_id: MediaPathId,
    pub bytes: u64,
    /// Raised for a Download that waits for room, so it goes with the wait.
    pub waiting: bool,
}

pub fn full_media_paths(connection: &Connection) -> Result<Vec<FullMediaPath>, StoreError> {
    let mut full = Vec::new();
    for open in open_of_kinds(connection, &[WarningKind::MediaPathFull])? {
        if let Some(media_path_id) = open.media_path_id {
            let record = read(connection, &open.id)?;
            full.push(FullMediaPath {
                bytes: record.bytes.unwrap_or_default(),
                waiting: record.waiting,
                id: open.id,
                media_path_id,
            });
        }
    }
    Ok(full)
}

/// Raises the download client's `client_unavailable`, or rewords the open one when its
/// `state` or `reason` changed. A reworded one keeps its `raised_at`: it has been
/// unavailable since then. Logs `warning.raised` in the caller's transaction; `None` when
/// the open one already says so.
pub fn client_unavailable(
    connection: &Connection,
    state: ClientState,
    reason: &str,
) -> Result<Option<LoggedEvent>, StoreError> {
    let message = format!("download client: {reason}");
    let kind = WarningKind::ClientUnavailable;
    let cause = (reason, Some(state));
    let subject = (Subject::DownloadClient, &[][..]);
    raise_or_reword(connection, subject, kind, cause, message)
}

/// The download client answered: closes its open `client_unavailable`, logging
/// `warning.closed` in the caller's transaction, except one marked `error`, which a call that
/// worked says nothing about.
pub fn client_available(connection: &Connection) -> Result<Vec<LoggedEvent>, StoreError> {
    let kind = WarningKind::ClientUnavailable;
    let mut closed = Vec::new();
    for id in open_ids(connection, &Subject::DownloadClient, kind)? {
        if get(connection, &id)?.client_down() {
            closed.push(close(connection, &id)?);
        }
    }
    Ok(closed)
}

/// Makes the open `no_media_path` Warnings match `causes`, each cause with the Titles it holds
/// back: one Warning per cause, raised again when its Titles change, closed when no Title has
/// it. Logs in the caller's transaction.
pub fn no_media_path(
    connection: &Connection,
    causes: &BTreeMap<String, Vec<Title>>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let kind = WarningKind::NoMediaPath;
    let message = |cause: &str, titles: &[Title]| {
        let names: Vec<&str> = titles.iter().map(|title| title.name.as_str()).collect();
        format!("no media path takes these {cause}: {}", names.join(", "))
    };
    let ids = |titles: &[Title]| -> Vec<TitleId> { titles.iter().map(|t| t.id.clone()).collect() };
    let mut logged = Vec::new();
    let mut open = BTreeSet::new();
    for id in open_ids(connection, &Subject::Library, kind)? {
        let mut record = read(connection, &id)?;
        let cause = record.reason.clone().unwrap_or_default();
        let Some(titles) = causes.get(&cause) else {
            logged.push(close(connection, &id)?);
            continue;
        };
        open.insert(cause.clone());
        if record.title_ids != ids(titles) {
            record.message = message(&cause, titles);
            record.title_ids = ids(titles);
            record.dismissed = None;
            logged.push(write_raised(connection, &record)?);
        }
    }
    for (cause, titles) in causes {
        if open.contains(cause) {
            continue;
        }
        let new = NewWarning {
            reason: Some(cause.clone()),
            ..NewWarning::new(kind, Subject::Library, message(cause, titles))
        };
        logged.push(insert(connection, &new, ids(titles))?);
    }
    Ok(logged)
}

/// Makes the one `not_imported` name `paths`: raised when a scan finds one, raised again when
/// another joins, closed when none is left. One leaving is taken off in place, with no Event and
/// the dismissal kept. Logs in the caller's transaction.
pub fn not_imported(
    connection: &Connection,
    paths: Vec<String>,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let kind = WarningKind::NotImported;
    let message = format!("on disk and not imported: {}", paths.len());
    let open = open_ids(connection, &Subject::Library, kind)?;
    let Some(open) = open.first() else {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let new = NewWarning {
            paths,
            ..NewWarning::new(kind, Subject::Library, message)
        };
        return Ok(vec![insert(connection, &new, Vec::new())?]);
    };
    if paths.is_empty() {
        return Ok(vec![close(connection, open)?]);
    }
    let mut record = read(connection, open)?;
    if record.paths == paths {
        return Ok(Vec::new());
    }
    let had: BTreeSet<&String> = record.paths.iter().collect();
    let joined = paths.iter().any(|path| !had.contains(path));
    record.paths = paths;
    record.message = message;
    if joined {
        record.dismissed = None;
    }
    if !joined {
        write(connection, &record)?;
        return Ok(Vec::new());
    }
    Ok(vec![write_raised(connection, &record)?])
}

/// Keeps the one `files_copied` naming `media_paths`. `raise` opens it, or not: only a start does.
/// A dismissed one is never raised again, so it never closes. Logs in the caller's transaction.
pub fn files_copied(
    connection: &Connection,
    media_paths: &BTreeSet<MediaPathId>,
    raise: bool,
) -> Result<Option<LoggedEvent>, StoreError> {
    let kind = WarningKind::FilesCopied;
    let paths: Vec<String> = media_paths.iter().map(ToString::to_string).collect();
    let message = format!(
        "files are copied, so take their space twice: {}",
        paths.join(", ")
    );
    let Some(open) = open_ids(connection, &Subject::Library, kind)?.pop() else {
        if paths.is_empty() || !raise {
            return Ok(None);
        }
        let new = NewWarning {
            paths,
            ..NewWarning::new(kind, Subject::Library, message)
        };
        return insert(connection, &new, Vec::new()).map(Some);
    };
    let mut record = read(connection, &open)?;
    if record.dismissed.is_none() && paths.is_empty() {
        return close(connection, &open).map(Some);
    }
    if !paths.is_empty() && record.paths != paths {
        record.paths = paths;
        record.message = message;
        write(connection, &record)?;
    }
    Ok(None)
}

/// Tries in a row a Want's ids find nothing before its `no_match` is raised.
pub const NO_MATCH_AFTER: u32 = 3;

/// Raises a `no_match` about the Want, naming `tried`, unless one is open. Logs in the
/// caller's transaction.
pub fn no_match(
    connection: &Connection,
    title_id: &TitleId,
    want_id: &WantId,
    tried: &[String],
) -> Result<Option<LoggedEvent>, StoreError> {
    let kind = WarningKind::NoMatch;
    if !open_of_want(connection, want_id, kind)?.is_empty() {
        return Ok(None);
    }
    let tried = tried.join(", ");
    let new = NewWarning {
        want_id: Some(want_id.clone()),
        reason: Some(tried.clone()),
        ..NewWarning::new(kind, Subject::Title(title_id.clone()), tried)
    };
    insert(connection, &new, Vec::new()).map(Some)
}

/// Closes the Want's `no_match`: it matched.
pub fn close_no_match(
    connection: &Connection,
    want_id: &WantId,
) -> Result<Vec<LoggedEvent>, StoreError> {
    (open_of_want(connection, want_id, WarningKind::NoMatch)?.iter())
        .map(|id| close(connection, id))
        .collect()
}

fn open_of_want(
    connection: &Connection,
    want_id: &WantId,
    kind: WarningKind,
) -> Result<Vec<WarningId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id FROM warning WHERE want_id = ?1 AND json_extract(body, '$.kind') = ?2
         ORDER BY id",
    )?;
    let ids = statement
        .query_map((want_id.as_str(), kind.as_str()), |row| {
            row.get::<_, WarningId>(0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ids)
}

/// Raises a `not_merged` about `title_id` naming `other`, or rewords the open one when
/// `reason` or its words changed: one per pair. `None` when the open one already says so.
pub fn not_merged(
    connection: &Connection,
    title_id: &TitleId,
    other: &TitleId,
    (kept_apart, reason): (KeptApart, &str),
    message: String,
) -> Result<Option<LoggedEvent>, StoreError> {
    let subject = Subject::Title(title_id.clone());
    let titles = std::slice::from_ref(other);
    let kind = WarningKind::NotMerged;
    let cause = (reason, None);
    raise_or_reword_kept_apart(
        connection,
        (subject, titles),
        kind,
        cause,
        message,
        Some(kept_apart),
    )
}

/// Each open `not_merged`'s Title and the other Title it names: two Titles for one work.
pub fn not_merged_pairs(connection: &Connection) -> Result<Vec<(TitleId, TitleId)>, StoreError> {
    let mut pairs = Vec::new();
    for (id, body) in connection
        .prepare(
            "SELECT id, body FROM warning WHERE json_extract(body, '$.kind') = ?1 ORDER BY id",
        )?
        .query_map([WarningKind::NotMerged.as_str()], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?
    {
        let record: WarningRecord = record::decode("warning", &id, &body)?;
        if let Some(title_id) = record.title_id {
            pairs.extend(
                record
                    .title_ids
                    .into_iter()
                    .map(|other| (title_id.clone(), other)),
            );
        }
    }
    Ok(pairs)
}

/// Closes each open `not_merged` about `title_id` that names none of `apart`, the Titles
/// still kept apart from it.
pub fn close_not_merged_apart(
    connection: &Connection,
    title_id: &TitleId,
    apart: &[TitleId],
) -> Result<Vec<LoggedEvent>, StoreError> {
    let subject = Subject::Title(title_id.clone());
    let mut logged = Vec::new();
    for id in open_ids(connection, &subject, WarningKind::NotMerged)? {
        if !read(connection, &id)?
            .title_ids
            .iter()
            .any(|t| apart.contains(t))
        {
            logged.push(close(connection, &id)?);
        }
    }
    Ok(logged)
}

/// Closes each open `not_merged` about or naming `title_id`, which is being removed.
pub fn close_not_merged_of(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id FROM warning WHERE json_extract(body, '$.kind') = ?1
         AND (title_id = ?2 OR EXISTS
             (SELECT 1 FROM json_each(body, '$.title_ids') WHERE value = ?2))
         ORDER BY id",
    )?;
    let ids = statement
        .query_map(
            (WarningKind::NotMerged.as_str(), title_id.as_str()),
            |row| row.get::<_, WarningId>(0),
        )?
        .collect::<Result<Vec<_>, _>>()?;
    ids.iter().map(|id| close(connection, id)).collect()
}

/// Closes the open `not_merged` of `one` and `other`, raised about either.
pub fn close_not_merged_between(
    connection: &Connection,
    one: &TitleId,
    other: &TitleId,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut logged = Vec::new();
    for (about, named) in [(one, other), (other, one)] {
        let subject = Subject::Title(about.clone());
        for id in open_ids(connection, &subject, WarningKind::NotMerged)? {
            if read(connection, &id)?.title_ids.contains(named) {
                logged.push(close(connection, &id)?);
            }
        }
    }
    Ok(logged)
}

/// The Indexers with an open `indexer_failing` (a closed Warning is deleted).
pub fn failing_indexers(connection: &Connection) -> Result<Vec<IndexerId>, StoreError> {
    indexers_warned(connection, WarningKind::IndexerFailing)
}

/// The Trackers with an open `tracker_unavailable`.
pub fn unavailable_trackers(connection: &Connection) -> Result<Vec<IndexerId>, StoreError> {
    indexers_warned(connection, WarningKind::TrackerUnavailable)
}

fn indexers_warned(
    connection: &Connection,
    kind: WarningKind,
) -> Result<Vec<IndexerId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT json_extract(body, '$.indexer_id') FROM warning
         WHERE json_extract(body, '$.kind') = ?1
           AND json_extract(body, '$.indexer_id') IS NOT NULL",
    )?;
    let ids = statement
        .query_map([kind.as_str()], |row| row.get::<_, String>(0))?
        .map(|id| id.map(IndexerId::new))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ids)
}

/// Stores a `keep` on a Media path's `read_only` Warning. The library area gives it: it owns
/// the Media path's probe.
pub type KeepReadOnly =
    Arc<dyn Fn(&Connection, &MediaPathId) -> Result<(), StoreError> + Send + Sync>;

/// Acts on the answer and closes the Warning, logging `warning.answered`; a `file_incomplete`
/// answered `want` stays open until its new file is placed. `want` looks with `profile_id`,
/// else the Title's Profile, else `fallback`, the asker's New Want Profile.
#[expect(
    clippy::too_many_arguments,
    reason = "the handles other areas give it, beside the answer"
)]
pub fn answer(
    connection: &mut Connection,
    bus: &EventBus,
    id: &WarningId,
    answer: WarningAnswer,
    profile_id: Option<ProfileId>,
    fallback: ProfileId,
    unplaceable_of: &want::UnplaceableOf,
    keep_read_only: &KeepReadOnly,
    by: &str,
) -> Result<Answered, StoreError> {
    let transaction = connection.transaction()?;
    let warning = get(&transaction, id)?;
    if warning.answers.is_empty() {
        return Err(StoreError::Conflict(format!(
            "a {} warning takes no answer: it closes by itself once what it is about is fixed",
            warning.kind
        )));
    }
    if !warning.answers.contains(&answer) {
        let answers: Vec<&str> = warning.answers.iter().map(|a| a.as_str()).collect();
        return Err(StoreError::Conflict(format!(
            "a {} warning takes {}",
            warning.kind,
            answers.join(" or ")
        )));
    }
    // Its file stays until the new one is placed, which closes it.
    let stays = warning.kind == WarningKind::FileIncomplete;
    if !stays {
        record::delete(&transaction, "warning", "id", id.as_str())?;
    }
    let mut logged = vec![event_log::append(
        &transaction,
        &Event::WarningAnswered {
            by: by.to_owned(),
            warning: warning.clone(),
            answer,
        },
    )?];
    let mut want_id = None;
    let mut title_removed = false;
    match (warning.kind, answer, &warning.want_id) {
        (WarningKind::StillWanted, WarningAnswer::Keep, Some(kept)) => {
            want::keep(&transaction, kept)?;
            want_id = Some(kept.clone());
        }
        (WarningKind::StillWanted, WarningAnswer::Cancel, Some(canceled)) => {
            logged.extend(want::cancel_in(&transaction, canceled, By::Caller(by))?.1);
        }
        (WarningKind::ReadOnly, WarningAnswer::Keep, _) => {
            if let Some(media_path_id) = &warning.media_path_id {
                keep_read_only(&transaction, media_path_id)?;
            }
        }
        (WarningKind::PartsUnlisted, WarningAnswer::Keep, _) => {
            for part in &warning.parts {
                want::keep_unlisted(&transaction, &part.id)?;
            }
        }
        (WarningKind::FileGone, WarningAnswer::Want, _) => {
            let (wanted, events) = want_again(
                &transaction,
                &warning,
                profile_id,
                fallback,
                unplaceable_of,
                by,
            )?;
            want_id = Some(wanted);
            logged.extend(events);
        }
        (WarningKind::FileIncomplete, WarningAnswer::Want, _) => {
            let (wanted, events) = want_file_again(
                &transaction,
                &warning,
                profile_id,
                fallback,
                unplaceable_of,
                by,
            )?;
            let mut open = read(&transaction, id)?;
            open.want_id = Some(wanted.clone());
            write(&transaction, &open)?;
            want_id = Some(wanted);
            logged.extend(events);
        }
        (WarningKind::FileGone, WarningAnswer::Remove, _) => {
            // A show with other files on disk keeps them; its gone Parts stay unwanted.
            // Otherwise this is Engine::remove_title with no live files to delete: keep
            // the two in step.
            let title_id = &titled(&warning)?.id;
            if !has_live_file(&transaction, title_id)? {
                let (_, canceled) = want::remove_title(&transaction, title_id, by)?;
                logged.extend(canceled);
                let title = want::title(&transaction, title_id)?;
                logged.push(event_log::append(
                    &transaction,
                    &Event::TitleRemoved {
                        by: by.to_owned(),
                        title,
                        files_deleted: false,
                        files: Vec::new(),
                        kept: Vec::new(),
                    },
                )?);
                title_removed = true;
            }
        }
        _ => {}
    }
    // The closed `file_gone` no longer holds its Title's Want from Done.
    if warning.kind == WarningKind::FileGone && !title_removed {
        logged.extend(want::fulfill(&transaction, &titled(&warning)?.id)?);
    }
    transaction.commit()?;
    for event in logged {
        bus.publish(event);
    }
    Ok(Answered {
        warning,
        want_id,
        title_removed,
    })
}

/// What [`answer`] did, so its caller need not read the event log.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Answered {
    /// As it was before the answer closed it.
    pub warning: Warning,
    /// The want the answer left its parts under: `want` on a `file_gone` (a new want, or the
    /// title's one widened), `keep` on a `still_wanted`. Null otherwise.
    pub want_id: Option<WantId>,
    /// `remove` on a `file_gone` took the title out of the library; false when other files of
    /// it on disk kept it there.
    pub title_removed: bool,
}

/// The gone Parts are wanted again, into the Media path their files were in: `missing`, the
/// Title's Want widened to them, or a new Want for just them. Refused when that Media path is
/// read-only.
fn want_again(
    connection: &Connection,
    warning: &Warning,
    profile_id: Option<ProfileId>,
    fallback: ProfileId,
    unplaceable_of: &want::UnplaceableOf,
    by: &str,
) -> Result<(WantId, Vec<LoggedEvent>), StoreError> {
    let title = titled(warning)?;
    let part_ids: Vec<&PartId> = warning.parts.iter().map(|part| &part.id).collect();
    if let Some(media_path_id) = gone_media_path(connection, &part_ids)? {
        want::pick_media_path(connection, &title.id, &media_path_id)?;
    }
    want::refuse_unplaceable(
        connection,
        unplaceable_of,
        &want::title(connection, &title.id)?,
    )?;
    for part in &warning.parts {
        if want::part(connection, &part.id)?.state == PartState::Skipped {
            want::set_part_state(connection, &part.id, PartState::Missing)?;
        }
    }
    let asked = Asked {
        profile_id,
        fallback,
        by,
    };
    ask_for_parts(connection, title, &warning.parts, asked)
}

/// The incomplete file's Parts are wanted again where it is: `missing`, so its Want, made or
/// reopened, searches for them and any Release that fits replaces the file. Locked
/// stays on: an incomplete file is no copy to better, so it does not hold the swap back.
fn want_file_again(
    connection: &Connection,
    warning: &Warning,
    profile_id: Option<ProfileId>,
    fallback: ProfileId,
    unplaceable_of: &want::UnplaceableOf,
    by: &str,
) -> Result<(WantId, Vec<LoggedEvent>), StoreError> {
    let asked = Asked {
        profile_id,
        fallback,
        by,
    };
    want_parts_again(
        connection,
        titled(warning)?,
        &warning.parts,
        asked,
        unplaceable_of,
    )
}

/// Who asks for Parts again, and under which Profile: `profile_id`, else the Title's, else
/// `fallback` (BEHAVIORS 1.9).
pub struct Asked<'a> {
    pub profile_id: Option<ProfileId>,
    pub fallback: ProfileId,
    pub by: &'a str,
}

/// The held file's Parts are wanted again where it is: `missing`, so its Want, made or
/// reopened, searches for them. Shared by `want` on a `file_incomplete` and Library Doctor's
/// Replace.
pub fn want_parts_again(
    connection: &Connection,
    title: &bowerbird_core::Title,
    parts: &[Part],
    asked: Asked<'_>,
    unplaceable_of: &want::UnplaceableOf,
) -> Result<(WantId, Vec<LoggedEvent>), StoreError> {
    want::refuse_unplaceable(connection, unplaceable_of, title)?;
    // Missing before the Want is made, so it does not read done.
    for part in parts {
        if want::part(connection, &part.id)?.state == PartState::Available {
            want::set_part_state(connection, &part.id, PartState::Missing)?;
        }
    }
    ask_for_parts(connection, title, parts, asked)
}

/// A new Want for the Warning's film or seasons, or the Title's Want widened to them, with
/// `profile_id`, else the Title's Profile, else `fallback` (BEHAVIORS 1.9).
fn ask_for_parts(
    connection: &Connection,
    title: &bowerbird_core::Title,
    parts: &[Part],
    asked: Asked<'_>,
) -> Result<(WantId, Vec<LoggedEvent>), StoreError> {
    let Asked {
        profile_id,
        fallback,
        by,
    } = asked;
    let profile_id = profile_id
        .or_else(|| title.profile_id.clone())
        .unwrap_or(fallback);
    let input = want::NewWant {
        kind: title.kind,
        name: title.name.clone(),
        year: title.year,
        ids: title.ids.clone(),
        // Wanting again what was lost does not follow the show.
        scope: want::asked_scope(title.kind, parts),
        profile_id,
    };
    want::add_in(
        connection,
        input,
        Some(title.id.clone()),
        &want::Picked::default(),
        // `want::remove_title` closes a Title's `file_gone` and `file_incomplete`
        // Warnings, so no answer brings a removed Title back: nothing kept to adopt.
        &want::adopts_nothing(),
        Some(by),
    )
}

/// A `file_gone` and a `file_incomplete` always name their Title.
fn titled(warning: &Warning) -> Result<&bowerbird_core::Title, StoreError> {
    warning
        .title
        .as_ref()
        .ok_or_else(|| StoreError::Conflict(format!("Warning {} names no title", warning.id)))
}

/// Reads the library area's `media_file` table, which the binary always creates.
fn has_live_file(connection: &Connection, title_id: &TitleId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM media_file JOIN part ON part.id = media_file.part_id
             WHERE part.title_id = ?1 AND json_extract(media_file.body, '$.replaced_by') IS NULL
                 AND json_extract(media_file.body, '$.gone_at') IS NULL)",
        [title_id],
        |row| row.get(0),
    )?)
}

/// The Media path the newest gone file of `part_ids` was in. Reads the library area's
/// `media_file` table, as [`has_live_file`] does.
fn gone_media_path(
    connection: &Connection,
    part_ids: &[&PartId],
) -> Result<Option<MediaPathId>, StoreError> {
    let part_ids = serde_json::to_string(part_ids)?;
    Ok(connection
        .query_row(
            "SELECT media_path_id FROM media_file
             WHERE part_id IN (SELECT value FROM json_each(?1))
                 AND json_extract(body, '$.gone_at') IS NOT NULL
             ORDER BY json_extract(body, '$.gone_at') DESC, id DESC LIMIT 1",
            [part_ids],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(MediaPathId::new))
}

/// Raises a `still_wanted` Warning for each matched Want with a Part out at least
/// `after_days` and nothing found yet, unless one is open or the Want was matched or kept
/// less than `after_days` ago: asking for an old film must not ask right back. Searching
/// goes on meanwhile. Returns how many it raised.
pub fn ask_still_wanted(
    connection: &mut Connection,
    bus: &EventBus,
    today: &str,
    after_days: u32,
) -> Result<u32, StoreError> {
    let Some(today) = date::days(today) else {
        return Ok(0);
    };
    let cutoff = today - i64::from(after_days);
    let transaction = connection.transaction()?;
    let candidates: Vec<(WantId, String, Option<String>)> = {
        let mut statement = transaction.prepare(concat!(
            "SELECT want.id, json_extract(want.body, '$.matched_at'),
                 json_extract(want.body, '$.kept_at')
             FROM want JOIN title ON title.id = want.title_id WHERE ",
            matched_want!(),
            " AND ",
            open_want!(),
            "
             AND NOT EXISTS (SELECT 1 FROM warning WHERE warning.want_id = want.id
                 AND json_extract(warning.body, '$.kind') = ?1)
             ORDER BY want.id"
        ))?;
        let rows = statement.query_map([WarningKind::StillWanted.as_str()], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
        rows.collect::<Result<_, _>>()?
    };
    let mut logged = Vec::new();
    for (want_id, matched_at, kept_at) in candidates {
        let recent = |at: Option<&str>| at.and_then(date::days).is_some_and(|at| at > cutoff);
        if recent(Some(&matched_at)) || recent(kept_at.as_deref()) {
            continue;
        }
        let want = want::get(&transaction, &want_id)?;
        let mut asked = Vec::new();
        let parts = want::parts(&transaction, &want.title.id)?;
        let film_year = ReleaseDates::film_year(want.title.kind, want.title.year);
        for part in &parts {
            let out = part::out_day(part, &parts, film_year).is_some_and(|out| out <= cutoff);
            if out && waiting(&transaction, part)? {
                asked.push(part.clone());
            }
        }
        if asked.is_empty() {
            continue;
        }
        let what = match asked.as_slice() {
            [part] if part.season.is_none() => want.title.name.clone(),
            [_] => format!("{}: 1 episode", want.title.name),
            _ => format!("{}: {} episodes", want.title.name, asked.len()),
        };
        let message = format!("{what} out {after_days}+ days, nothing found");
        logged.push(raise(
            &transaction,
            &NewWarning {
                want_id: Some(want_id),
                part_ids: asked.into_iter().map(|part| part.id).collect(),
                ..NewWarning::new(
                    WarningKind::StillWanted,
                    Subject::Title(want.title.id),
                    message,
                )
            },
        )?);
    }
    transaction.commit()?;
    let raised = u32::try_from(logged.len()).unwrap_or(u32::MAX);
    for event in logged {
        bus.publish(event);
    }
    Ok(raised)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]
    use super::*;

    /// A row stored before `title_ids` and the Release existed still reads: the store is frozen at 9e687df6.
    #[test]
    fn a_warning_stored_without_title_ids_decodes() {
        let body = r#"{"id":"warning_0VdityugBYurizRqt","kind":"read_only","title_id":null,
            "media_path_id":"films","metadata_source":null,"indexer_id":null,"client":null,
            "want_id":null,"part_ids":[],"paths":[],"reason":null,"message":"m",
            "raised_at":"2026-12-11T00:00:00Z","dismissed":null}"#;
        let record: WarningRecord = record::decode("warning", "warning_a", body).unwrap();
        assert!(record.title_ids.is_empty());
        assert_eq!(record.release_id, None);
        assert_eq!(record.release_name, None);
    }

    #[tokio::test]
    async fn what_an_older_build_warned_of_and_nothing_raises_now_is_closed() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::testing::store(&dir);
        let left = store
            .call(|c| {
                let body = r#"{"id":"warning_0VdityugBYurizRqu","kind":"hardlink_refused",
                    "title_id":null,"media_path_id":null,"indexer_id":null,"client":null,
                    "want_id":null,"part_ids":[],"paths":["/films"],"reason":"copied",
                    "message":"copied","raised_at":"2026-12-22T00:00:00Z",
                    "dismissed":null}"#;
                c.execute(
                    "INSERT INTO warning (id, body) VALUES ('warning_0VdityugBYurizRqu', ?1)",
                    [body],
                )?;
                let expired = r#"{"id":"warning_0VdityugBYurizRqv","kind":"metadata_expired",
                    "title_id":null,"media_path_id":null,"indexer_id":null,"client":null,
                    "want_id":null,"part_ids":[],"paths":[],"reason":null,"title_ids":[],
                    "message":"expired","raised_at":"2026-12-22T00:00:00Z",
                    "dismissed":null}"#;
                c.execute(
                    "INSERT INTO warning (id, body) VALUES ('warning_0VdityugBYurizRqv', ?1)",
                    [expired],
                )?;
                let raised = list(c)?.len();
                close_no_longer_raised(c)?;
                Ok::<_, StoreError>((raised, list(c)?.len()))
            })
            .await
            .unwrap();
        assert_eq!(left, (2, 0));
    }

    /// A Warning stored about Skyhook, a source that is gone, reads, and closes; one
    /// about a source this build has stays.
    #[tokio::test]
    async fn a_warning_about_a_gone_source_reads_and_closes() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::testing::store(&dir);
        let open = store
            .call(|c| {
                let bus = EventBus::default();
                let (reason, message) = ("down".to_owned(), "TheTVDB: down".to_owned());
                source_unavailable(c, &bus, MetadataSourceName::Tvdb, reason, message)?;
                let body = r#"{"id":"warning_0VdityugBYurizRqu","kind":"metadata_unavailable",
                    "title_id":null,"media_path_id":null,"metadata_source":"skyhook",
                    "indexer_id":null,"client":null,"want_id":null,"part_ids":[],"paths":[],
                    "reason":"down","message":"Skyhook: down",
                    "raised_at":"2026-12-11T00:00:00Z","dismissed":null}"#;
                c.execute(
                    "INSERT INTO warning (id, body) VALUES ('warning_0VdityugBYurizRqu', ?1)",
                    [body],
                )?;
                let listed = list(c)?;
                close_about_gone_sources(c, &bus)?;
                Ok::<_, StoreError>((listed, list(c)?))
            })
            .await
            .unwrap();
        let sources = |warnings: &[Warning]| -> Vec<String> {
            let source = |w: &Warning| w.metadata_source.as_ref().map(ToString::to_string);
            let mut sources: Vec<String> = warnings.iter().filter_map(source).collect();
            sources.sort();
            sources
        };
        let (before, after) = open;
        assert_eq!(sources(&before), ["skyhook", "tvdb"]);
        assert_eq!(sources(&after), ["tvdb"]);
    }
}

//! Want, Title and Part documents: `WantRecord`, `TitleRecord` and `PartRecord`.
//!
//! An `_in` function runs in the caller's transaction. `add_in` returns its Events to
//! publish; `ask_in` and `set_title_in` log none, for a caller that logs one Event for many.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_automations::{Run, Trigger, too_long};
use bowerbird_core::condition::{Known, SeasonYear};
use bowerbird_core::id::{
    IndexerId, JobId, ListId, MediaFileId, MediaPathId, PartId, ProfileId, TitleId, WantId,
};
use bowerbird_core::part;
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadProgress, DownloadState, EpisodeOrder, PartMetadata, Rating,
    ReleaseDates, ShowStatus, ShowType, TitleFacts, TitleMetadata, Unchecked,
};
use bowerbird_core::title::{
    LanguageName, METADATA_LIMIT, METADATA_UNREFRESHED_LIMIT, comparable, comparable_without_year,
    name_and_year, title_name,
};
use bowerbird_core::want::whole_seasons;
use bowerbird_core::{
    AbsoluteNumbers, Announced, Attempt, AttemptOutcome, BestSeen, Caller, Choosing,
    CollectedRelease, Event, EventBus, ExternalIds, FileNumbering, JobOutcome, Judged, KeptApart,
    Kind, LanguagePoints, Languages, LoggedEvent, Missed, Namesakes, NotSearched, Nudge, Part,
    PartActivity, PartChange, PartNumber, PartState, Rate, Resolution, RunningJob, Scope,
    SeasonChange, Selection, Size, Tag, TagOrigin, Title, TitleFlag, Want, WantDetail, WantFacts,
    WantProgress, WantState, Warning, WarningKind, counts_toward_done, date,
};
use bowerbird_profiles::{Fit, Profiles, Rank, TrackerOrder};
use rusqlite::{Connection, OptionalExtension, Params, ToSql, params};
use schemars::JsonSchema;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

use crate::automation::{self, By};
use crate::cleanup;
use crate::other_order;
use crate::tag;
use crate::warning;
use crate::watched::WatchData;
use bowerbird_core::store::StoreError;
use bowerbird_core::store::event_log;
use bowerbird_core::store::record;

/// A Want to add, with the Title as the user named it.
#[derive(Debug, Clone)]
pub struct NewWant {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    pub ids: ExternalIds,
    pub scope: Scope,
    pub profile_id: ProfileId,
}

/// Adds a Want, unmatched until a metadata source matches it, and publishes `title.requested`.
/// It reuses a Title that is the same as the one named, such as one `library_scan` adopted
/// or a Want before it held, so files on disk are not fetched again; a removed Title comes
/// back. When the Title already has a Want, that Want widens to this Scope and takes this
/// Profile: one Want per Title.
pub fn add(
    connection: &mut Connection,
    bus: &EventBus,
    input: NewWant,
    by: &str,
) -> Result<Want, StoreError> {
    add_picked(
        connection,
        bus,
        input,
        &Picked::default(),
        &all_placeable(),
        &adopts_nothing(),
        by,
    )
}

/// What a person picked at title_create besides the Title, its Scope and Profile.
#[derive(Debug, Clone, Default)]
pub struct Picked {
    /// The Media path its files go to.
    pub media_path_id: Option<MediaPathId>,
    /// Tags `added` or `removed`, which the match keeps to.
    pub tags: Vec<(Tag, TagOrigin)>,
    /// What [`PickOf::described`] knows of it, to judge the add by the Tags its match will give.
    pub described: Described,
}

/// What a metadata source says of a Title, when it was asked and answered.
pub type Described = Option<Box<TitleMetadata>>;

/// Finds every Title placeable: for a caller that does not place files.
pub fn all_placeable() -> UnplaceableOf {
    Arc::new(|_, _, _| Ok(HashMap::new()))
}

/// Adopts, in the caller's transaction, the files a removed Title left on disk, once it is
/// asked for again. The library area gives it: only it reads the disk and media files.
pub type AdoptKeptOf = Arc<dyn Fn(&Connection, &TitleId) -> Result<(), StoreError> + Send + Sync>;

/// Adopts nothing: for a caller that does not place files.
pub fn adopts_nothing() -> AdoptKeptOf {
    Arc::new(|_, _| Ok(()))
}

/// Why a Title's files have nowhere to go: nothing is added or started for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unplaceable {
    NotLoaded(NotLoadedMediaPath),
    ReadOnly(ReadOnlyMediaPath),
    NoMediaPath(NoMediaPath),
}

impl Unplaceable {
    /// Why nothing is added or started for the Title, and what to do.
    pub fn refusal(&self) -> String {
        match self {
            Self::NotLoaded(media_path) => media_path.refusal(),
            Self::ReadOnly(media_path) => media_path.refusal(),
            Self::NoMediaPath(none) => none.refusal(),
        }
    }

    /// The NotSearched word, as the Want state it shows as.
    pub const fn not_searched(&self) -> NotSearched {
        match self {
            Self::NotLoaded(_) => NotSearched::NotLoaded,
            Self::ReadOnly(_) => NotSearched::ReadOnly,
            Self::NoMediaPath(_) => NotSearched::NoPlace,
        }
    }

    pub fn read_only(&self) -> Option<&ReadOnlyMediaPath> {
        match self {
            Self::ReadOnly(media_path) => Some(media_path),
            Self::NotLoaded(_) | Self::NoMediaPath(_) => None,
        }
    }
}

/// No Media path takes films, or none takes shows, and none holds the Title's files or was picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoMediaPath {
    pub kind: Kind,
    /// The Library has no Media path at all, so no pick could take it.
    pub none_at_all: bool,
}

/// The refusal of every way a Want is made while the Library has no Media path.
pub const NO_MEDIA_PATH_AT_ALL: &str =
    "the library has no media path: add one in Settings > Storage";

impl NoMediaPath {
    /// "films" or "shows": one `no_media_path` Warning each.
    pub fn cause(&self) -> &'static str {
        if self.kind.is_show() {
            "shows"
        } else {
            "films"
        }
    }

    pub fn refusal(&self) -> String {
        if self.none_at_all {
            return NO_MEDIA_PATH_AT_ALL.to_owned();
        }
        format!(
            "no media path takes this {}: turn on `{}` for one in Settings > Storage, or give \
             title_create a media_path_id",
            self.kind,
            self.cause()
        )
    }
}

/// The Media path a Title's files would go to, while it is not loaded: its disk may not be
/// mounted (BEHAVIORS.md 8.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotLoadedMediaPath {
    pub media_path_id: MediaPathId,
    pub path: PathBuf,
}

impl NotLoadedMediaPath {
    pub fn refusal(&self) -> String {
        format!(
            "media path {} ({}) is not loaded: check it is mounted",
            self.media_path_id,
            self.path.display()
        )
    }
}

/// The Media path a Title's files would go to, when its last Probe found it read-only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadOnlyMediaPath {
    pub media_path_id: MediaPathId,
    pub path: PathBuf,
    /// The Title's live files are there, so picking another Media path changes nothing.
    pub holds_files: bool,
}

impl ReadOnlyMediaPath {
    /// The bare fact, as the `read_only` Warning says it.
    pub fn fact(&self) -> String {
        format!(
            "media path {} ({}) is read-only",
            self.media_path_id,
            self.path.display()
        )
    }

    /// Why nothing is added or started for a Title placed here, and what to do.
    pub fn refusal(&self) -> String {
        if self.holds_files {
            format!("{} and holds its files: make it writable", self.fact())
        } else {
            format!(
                "{}: give title_create a writable media_path_id",
                self.fact()
            )
        }
    }
}

/// The Trackers' rungs for a Title now. The engine area gives it: Trackers live in Config.
pub type TrackerOrderOf = Arc<dyn Fn(&Title) -> TrackerOrder + Send + Sync>;

/// Whether some Tracker in Config now serves the Title, as [`Served`] says. The engine area gives it, as
/// [`TrackerOrderOf`].
pub type HasIndexer = Arc<dyn Fn(&Title) -> bool + Send + Sync>;

/// Every Want's Title, its Media paths and Parts, and its held ones as [`Served::judged_of`] judges them.
#[derive(Debug, Default)]
pub struct WantedTitles {
    pub titles: HashMap<TitleId, Title>,
    pub figures: TitleFigures,
    pub parts: Arc<StoredParts>,
    pub judged: JudgedByTitle,
}

/// What a Title's stored rows say of its files, each a walk of all its Parts.
#[derive(Debug, Clone, Default)]
pub struct TitleFigures {
    /// [`media_paths_of_titles`].
    pub placed: HashMap<TitleId, TitleMediaPaths>,
    /// [`added_at`].
    pub added: HashMap<TitleId, i64>,
    on_disk: HashMap<TitleId, OnDisk>,
    not_found: HashMap<TitleId, u32>,
}

impl TitleFigures {
    pub fn read(connection: &Connection, title_ids: &[&TitleId]) -> Result<Self, StoreError> {
        Ok(Self {
            placed: media_paths_of_titles(connection, title_ids)?,
            added: added_at(connection, title_ids)?,
            on_disk: on_disk(connection, title_ids)?,
            not_found: not_found(connection, title_ids)?,
        })
    }

    /// [`TitleFigures::read`], those of a Title in `wanted` taken from there.
    fn of_page(
        connection: &Connection,
        title_ids: &[&TitleId],
        wanted: Option<&WantedTitles>,
    ) -> Result<Self, StoreError> {
        fn copied<T: Clone>(
            from: &HashMap<TitleId, T>,
            ids: &[&TitleId],
            into: &mut HashMap<TitleId, T>,
        ) {
            let known = ids.iter().filter_map(|id| from.get_key_value(*id));
            into.extend(known.map(|(id, value)| (id.clone(), value.clone())));
        }
        let Some(wanted) = wanted else {
            return Self::read(connection, title_ids);
        };
        let (known, rest): (Vec<&TitleId>, Vec<&TitleId>) =
            (title_ids.iter().copied()).partition(|id| wanted.titles.contains_key(*id));
        let mut figures = match rest.is_empty() {
            true => Self::default(),
            false => Self::read(connection, &rest)?,
        };
        let kept = &wanted.figures;
        copied(&kept.placed, &known, &mut figures.placed);
        copied(&kept.added, &known, &mut figures.added);
        copied(&kept.on_disk, &known, &mut figures.on_disk);
        copied(&kept.not_found, &known, &mut figures.not_found);
        Ok(figures)
    }
}

/// How each held file is judged, by Title and Part.
pub type JudgedByTitle = HashMap<TitleId, HashMap<PartId, Judged>>;

/// Each held file of the Titles judged under its Profile, by Title and Part; none for a Title
/// without a Profile. All at once, so a Profile is compiled once a call. The engine area
/// gives it: a file is measured as Decide measures a Release. A page passes the Parts it read,
/// so they are not read again.
pub type JudgedOf = Arc<
    dyn Fn(&Connection, &[&Title], Option<&StoredParts>) -> Result<JudgedByTitle, StoreError>
        + Send
        + Sync,
>;

/// What a page's Want reads know beyond the store: its Media path, the Indexers and its
/// files judged.
#[derive(Clone)]
pub struct Served {
    pub unplaceable_of: UnplaceableOf,
    /// Used for it, a Tracker with a Feed alone too.
    pub has_indexer: HasIndexer,
    /// A search asks some Tracker: not one with a Feed alone.
    pub is_searched: HasIndexer,
    pub judged_of: JudgedOf,
}

impl Served {
    /// Its files as `wanted` has them judged, read no more; a Title not in it is judged as before.
    fn with_judged(self, wanted: Arc<WantedTitles>) -> Self {
        let rest_of = Arc::clone(&self.judged_of);
        let judged_of: JudgedOf = Arc::new(move |connection, titles, parts| {
            let (known, rest): (Vec<&Title>, Vec<&Title>) =
                (titles.iter().copied()).partition(|title| wanted.titles.contains_key(&title.id));
            let mut judged = match rest.is_empty() {
                true => HashMap::new(),
                false => rest_of(connection, &rest, parts)?,
            };
            let of =
                |title: &Title| Some((title.id.clone(), wanted.judged.get(&title.id)?.clone()));
            judged.extend(known.into_iter().filter_map(of));
            Ok(judged)
        });
        Self { judged_of, ..self }
    }
}

/// When each pending Want's look-up is due, RFC 3339, UTC. The engine area gives it: the Task
/// queue is its.
pub type MatchAtOf = Arc<
    dyn Fn() -> futures::future::BoxFuture<'static, Result<HashMap<WantId, String>, StoreError>>
        + Send
        + Sync,
>;

/// Queues a `title.refresh` Task for each Title, by the Caller, leaving out one already
/// waiting; answers how many it queued. The engine area gives it: the Task queue is its.
pub type RefreshQueueOf = Arc<
    dyn Fn(
            Vec<TitleId>,
            String,
        )
            -> futures::future::BoxFuture<'static, Result<u32, bowerbird_core::OperationError>>
        + Send
        + Sync,
>;

/// Finds why each of the Titles is [`Unplaceable`]; a placeable one is left out. The library
/// area gives it: only it knows the Media paths, their rules and their probes. A page passes
/// the [`media_paths_of_titles`] it read, so they are not read again.
pub type UnplaceableOf = Arc<
    dyn Fn(
            &Connection,
            &[&Title],
            Option<&HashMap<TitleId, TitleMediaPaths>>,
        ) -> Result<HashMap<TitleId, Unplaceable>, StoreError>
        + Send
        + Sync,
>;

/// [`add`], with what a person picked; nothing is added when `unplaceable_of` finds the Title
/// unplaceable.
pub fn add_picked(
    connection: &mut Connection,
    bus: &EventBus,
    input: NewWant,
    picked: &Picked,
    unplaceable_of: &UnplaceableOf,
    adopt_kept_of: &AdoptKeptOf,
    by: &str,
) -> Result<Want, StoreError> {
    let transaction = connection.transaction()?;
    let named = Named {
        kind: input.kind,
        name: &input.name,
        year: input.year,
        ids: &input.ids,
    };
    let back = match find_title(&transaction, &named, None, SameBy::IdOrName)? {
        Some(id) => read_title(&transaction, &id)?.removed_at.is_some(),
        None => false,
    };
    let by_ids = !input.ids.is_empty();
    let (id, mut logged) = add_in(&transaction, input, None, picked, adopt_kept_of, Some(by))?;
    if by_ids {
        note_picked(&transaction, &id, by)?;
    }
    let title_id = read_want(&transaction, &id)?.title_id;
    if let Some(media_path_id) = &picked.media_path_id {
        pick_media_path(&transaction, &title_id, media_path_id)?;
    }
    let new_want = (logged.iter()).any(|one| matches!(one.event, Event::TitleRequested { .. }));
    if back || new_want {
        let ran = automation::fire(&transaction, Trigger::TitleRequested, &title_id, None)?;
        logged.extend(ran);
    }
    // With the Tags the Automations just gave.
    refuse_unplaceable_add(&transaction, unplaceable_of, &title_id, picked)?;
    let want = snapshot(&transaction, &id, &logged)?;
    transaction.commit()?;
    publish(bus, logged);
    Ok(want)
}

/// Notes on a Want not matched yet that `by` picked its entry.
fn note_picked(connection: &Connection, id: &WantId, by: &str) -> Result<(), StoreError> {
    let mut want = read_want(connection, id)?;
    if !want.matched(&read_title(connection, &want.title_id)?) {
        want.picked_by = Some(by.to_owned());
        write_want(connection, &want)?;
    }
    Ok(())
}

/// The Media path `title_id`'s files go to unless its live files are elsewhere.
pub fn pick_media_path(
    connection: &Connection,
    title_id: &TitleId,
    media_path_id: &MediaPathId,
) -> Result<(), StoreError> {
    let mut title = read_title(connection, title_id)?;
    title.picked_media_path_id = Some(media_path_id.clone());
    write_title(connection, &title)
}

/// [`pick_media_path`] for a Title with no pick yet, as an Import's root folder does: a person's
/// pick stands.
pub fn pick_media_path_unless_picked(
    connection: &Connection,
    title_id: &TitleId,
    media_path_id: &MediaPathId,
) -> Result<(), StoreError> {
    if read_title(connection, title_id)?
        .picked_media_path_id
        .is_none()
    {
        pick_media_path(connection, title_id, media_path_id)?;
    }
    Ok(())
}

/// Points every Title picked onto Media path `from` at `to`; returns how many moved.
pub fn move_picked_media_path(
    connection: &Connection,
    from: &MediaPathId,
    to: &MediaPathId,
) -> Result<usize, StoreError> {
    let mut picked = title_records_where(
        connection,
        "json_extract(body, '$.picked_media_path_id') = ?1",
        [from.as_str()],
    )?;
    for title in &mut picked {
        title.picked_media_path_id = Some(to.clone());
        write_title(connection, title)?;
    }
    Ok(picked.len())
}

/// The one refusal of every operation that makes or re-aims a Want: a conflict
/// when `title` is [`Unplaceable`]. While its Media path is not loaded a Want is made, and waits.
pub fn refuse_unplaceable(
    connection: &Connection,
    unplaceable_of: &UnplaceableOf,
    title: &Title,
) -> Result<(), StoreError> {
    match unplaceable_of(connection, &[title], None)?.remove(&title.id) {
        None | Some(Unplaceable::NotLoaded(_)) => Ok(()),
        Some(unplaceable) => Err(StoreError::Conflict(unplaceable.refusal())),
    }
}

/// [`refuse_unplaceable`] for an add: by the Tags its match will give, where its details are known.
pub(crate) fn refuse_unplaceable_add(
    connection: &Connection,
    unplaceable_of: &UnplaceableOf,
    title_id: &TitleId,
    picked: &Picked,
) -> Result<(), StoreError> {
    let judged = match picked.described.as_deref() {
        Some(metadata) => automation::foreseen(connection, title_id, metadata)?,
        None => title(connection, title_id)?,
    };
    refuse_unplaceable(connection, unplaceable_of, &judged)
}

/// The Profile a Want `caller` adds starts with: their New Want Profile while it exists,
/// else the default.
pub fn new_want_profile(
    connection: &Connection,
    profiles: &Profiles,
    caller: &Caller,
) -> Result<ProfileId, StoreError> {
    let stored = bowerbird_auth::new_want_profile::of(connection, caller.user_id())?;
    Ok(in_force(stored, profiles))
}

/// A user's stored New Want Profile while it exists, else the default.
fn in_force(stored: Option<ProfileId>, profiles: &Profiles) -> ProfileId {
    stored
        .filter(|id| profiles.get(id).is_ok())
        .unwrap_or_else(|| profiles.default_profile())
}

/// [`add`] in the caller's transaction, for `title_id` when given rather than the Title
/// `input` names, with the Tags of `picked`; publish the Events after commit.
pub fn add_in(
    transaction: &Connection,
    input: NewWant,
    title_id: Option<TitleId>,
    picked: &Picked,
    adopt_kept_of: &AdoptKeptOf,
    by: Option<&str>,
) -> Result<(WantId, Vec<LoggedEvent>), StoreError> {
    let asked = ask_in(transaction, input, title_id, adopt_kept_of)?;
    let title_id = read_want(transaction, &asked.want_id)?.title_id;
    for (tag, origin) in &picked.tags {
        tag::set(transaction, &title_id, tag, *origin)?;
    }
    let want = get(transaction, &asked.want_id)?;
    let (title_id, matched) = (want.title.id.clone(), want.matched);
    let by = by.map(str::to_owned);
    let event = if asked.created {
        Event::TitleRequested { by, want }
    } else {
        Event::TitleReopened {
            by,
            title: want.title,
            change: "asked again".into(),
        }
    };
    let mut logged = vec![event_log::append(transaction, &event)?];
    if !asked.created || matched {
        logged.extend(fulfill(transaction, &title_id)?);
    }
    Ok((asked.want_id, logged))
}

/// What [`ask_in`] did.
#[derive(Debug)]
pub struct Asked {
    pub want_id: WantId,
    /// False when the Title's Want was widened instead. [`add_in`] fulfills a widened Want,
    /// or a new one that took the Title's match.
    pub created: bool,
}

/// Takes a removed Title back into the Library, first adopting the files it left on disk:
/// otherwise each is fetched again and the Guard calls it a stranger's.
/// True when it was removed.
fn bring_back(
    connection: &Connection,
    adopt_kept_of: &AdoptKeptOf,
    title: &mut TitleRecord,
) -> Result<bool, StoreError> {
    if title.removed_at.is_none() {
        return Ok(false);
    }
    adopt_kept_of(connection, &title.id)?;
    title.removed_at = None;
    Ok(true)
}

/// [`add`] in the caller's transaction, logging nothing: for a caller that logs one Event
/// for many. Asks for `title_id` when given rather than the Title `input` names. A Title
/// with a Want widens it, as [`widen`] does.
pub fn ask_in(
    transaction: &Connection,
    input: NewWant,
    title_id: Option<TitleId>,
    adopt_kept_of: &AdoptKeptOf,
) -> Result<Asked, StoreError> {
    let scope = fitted(input.kind, &input.scope)?;
    let named = Named {
        kind: input.kind,
        name: &input.name,
        year: input.year,
        ids: &input.ids,
    };
    let found = match title_id {
        Some(id) => Some(id),
        None => find_title(transaction, &named, None, SameBy::IdOrName)?,
    };
    let title_id = match found {
        Some(id) => {
            take_pick(transaction, &id, &named)?;
            id
        }
        None => insert_title(transaction, &named, BTreeSet::new())?,
    };
    let mut title = read_title(transaction, &title_id)?;
    title.profile_id = Some(input.profile_id.clone());
    // Before its Want is written, so the Want is judged with its files.
    bring_back(transaction, adopt_kept_of, &mut title)?;
    // Asked (again), perhaps with ids now: the worker tries once more, even on a Title an
    // earlier match left needing a match.
    title.needs_pick = false;
    write_title(transaction, &title)?;
    match held_by(transaction, &title_id, None)? {
        Some(id) => {
            let widened = read_want(transaction, &id)?.scope().widened(&scope);
            set_scope(
                transaction,
                &id,
                &widened,
                &date::today(),
                (Moves::Unskip, &[]),
            )?;
            ask_look_up(transaction, &id)?;
            Ok(Asked {
                want_id: id,
                created: false,
            })
        }
        None => {
            cleanup::refuse_scope(transaction, &title_id, &scope)?;
            // A matched Title's Want takes its match: matching again would be an unasked
            // refresh, replacing its poster, facts and Tags. Stamped now, not with
            // `metadata_at` as first_start does: `missed` reads `matched_at` as the cutoff
            // for failed Jobs, and Jobs before this ask are not this Want's.
            let takes_match = title.matched() && scope_listed(transaction, &title, &scope)?;
            let matched_at = takes_match.then(|| date::timestamp(date::now_seconds()));
            let want = WantRecord::new(title_id.clone(), &scope, matched_at);
            write_want(transaction, &want)?;
            // A matched Title a scan found holds Parts already: those outside the Scope go
            // `skipped` now, as the Want's match would, so the Want never counts them.
            // An unmatched Want's Parts wait for the match to place them.
            if takes_match {
                rescope_parts(
                    transaction,
                    &title_id,
                    &scope,
                    &date::today(),
                    (Moves::Both, &[]),
                )?;
            }
            Ok(Asked {
                want_id: want.id,
                created: true,
            })
        }
    }
}

/// Whether a show's stored Parts already list all `scope` can take now. They are as old as
/// the Title's last fill, and a Want done with `future` off is never refreshed: an episode
/// they lack, or a season or seasonless run that may have grown, needs the worker's match,
/// which reads the source's list.
fn scope_listed(
    connection: &Connection,
    title: &TitleRecord,
    scope: &Scope,
) -> Result<bool, StoreError> {
    if !title.kind.is_show() {
        return Ok(true);
    }
    let Selection::Chosen {
        seasons,
        seasonless,
    } = &scope.selection
    else {
        return Ok(scope.future);
    };
    if !scope.future && (!seasons.is_empty() || *seasonless) {
        return Ok(false);
    }
    let stored = parts(connection, &title.id)?;
    Ok((seasons.iter()).all(|season| stored.iter().any(|part| part.season == Some(*season))))
}

/// The Want of the Title named, if any: the one a repeated title_create widens.
pub fn want_of_named(
    connection: &Connection,
    kind: Kind,
    name: &str,
    year: Option<u16>,
    ids: &ExternalIds,
) -> Result<Option<WantId>, StoreError> {
    let named = Named {
        kind,
        name,
        year,
        ids,
    };
    match find_title(connection, &named, None, SameBy::IdOrName)? {
        Some(title_id) => held_by(connection, &title_id, None),
        None => Ok(None),
    }
}

/// The Title one of `ids` names, if Bowerbird has it.
pub fn title_of_ids(
    connection: &Connection,
    kind: Kind,
    ids: &ExternalIds,
) -> Result<Option<TitleId>, StoreError> {
    if ids.is_empty() {
        return Ok(None);
    }
    let named = Named {
        kind,
        name: "",
        year: None,
        ids,
    };
    find_title(connection, &named, None, SameBy::IdOnly)
}

/// What a repeated title_create names besides the Title's Profile and Scope.
#[derive(Debug, Clone)]
pub struct AskAgain {
    pub kind: Kind,
    pub ids: ExternalIds,
    pub media_path_id: Option<MediaPathId>,
    /// Each `added` or `removed`.
    pub tags: Vec<(Tag, TagOrigin)>,
}

/// Gives the Want's Title what `again` names that differs, and logs one Event for each thing
/// changed: back in the Library if removed, as [`ask_in`] does, with its files still
/// on disk adopted; ids it lacked (an unmatched Want then tries a match again), a Kind, a
/// Media path, Tags added or removed. Answers the Want and the change, none when
/// nothing differed: then nothing is written or logged. A new Media path is refused while
/// it is read-only. One back in the Library fires `title.requested`.
pub fn ask_again(
    connection: &mut Connection,
    bus: &EventBus,
    id: &WantId,
    again: &AskAgain,
    unplaceable_of: &UnplaceableOf,
    adopt_kept_of: &AdoptKeptOf,
    by: &str,
) -> Result<(Want, Option<String>), StoreError> {
    let transaction = connection.transaction()?;
    let want = read_want(&transaction, id)?;
    let mut title = read_title(&transaction, &want.title_id)?;
    let back = bring_back(&transaction, adopt_kept_of, &mut title)?;
    if back {
        title.needs_pick = false;
    }
    let mut rematched = Vec::new();
    if title.kind != again.kind {
        rematched.push(format!("kind {} → {}", title.kind, again.kind));
        set_kind(&mut title, again.kind);
    }
    let ids = title.ids.clone();
    let matched = want.matched(&title);
    set_missing_ids(&mut title, &again.ids);
    if title.ids != ids {
        rematched.push("ids added".to_owned());
        if !matched && title.needs_pick {
            title.needs_pick = false;
            rematched.push("matching again".to_owned());
        }
    }
    let new_media_path = again
        .media_path_id
        .as_ref()
        .filter(|to| title.picked_media_path_id.as_ref() != Some(*to));
    let moved = new_media_path.map(|to| {
        let from = title
            .picked_media_path_id
            .as_ref()
            .map_or("none", MediaPathId::as_str);
        let change = format!("media path {from} → {to}");
        title.picked_media_path_id = Some(to.clone());
        change
    });
    let untagged = title.title();
    for (tag, origin) in &again.tags {
        title.tags.insert(tag.clone(), *origin);
    }
    let tagged = tags_changed(&untagged, &title.title(), &BTreeSet::new());
    if !again.ids.is_empty() {
        note_picked(&transaction, id, by)?;
    }
    // A canceled Want is looked up once it is reopened ([`widen`]).
    if !want.scope().is_empty() {
        ask_look_up(&transaction, id)?;
    }
    if !back && rematched.is_empty() && moved.is_none() && tagged.is_empty() {
        let want = get(&transaction, id)?;
        transaction.commit()?;
        return Ok((want, None));
    }
    write_title(&transaction, &title)?;
    let changed = get(&transaction, id)?;
    if new_media_path.is_some() {
        refuse_unplaceable(&transaction, unplaceable_of, &changed.title)?;
    }
    let (by, title) = (Some(by.to_owned()), changed.title.clone());
    let mut said = Vec::new();
    let mut events = Vec::new();
    if back {
        said.push("back in the library".to_owned());
        events.push(Event::TitleReopened {
            by: by.clone(),
            title: title.clone(),
            change: "back in the library".into(),
        });
    }
    if !rematched.is_empty() {
        let change = rematched.join(" · ");
        said.push(change.clone());
        events.push(Event::TitleMatchUpdated {
            by: by.clone(),
            title: title.clone(),
            change,
        });
    }
    if let Some(change) = moved {
        said.push(change.clone());
        events.push(Event::TitleMediaPathUpdated {
            by: by.clone(),
            title: title.clone(),
            change,
        });
    }
    if !tagged.is_empty() {
        let change = tagged.join(" · ");
        said.push(change.clone());
        events.push(Event::TitleTagsUpdated {
            by,
            automation: None,
            title,
            change,
        });
    }
    let mut logged = (events.iter())
        .map(|event| event_log::append(&transaction, event))
        .collect::<Result<Vec<_>, _>>()?;
    let changed = if back {
        let ran = automation::fire(&transaction, Trigger::TitleRequested, &want.title_id, None)?;
        logged.extend(ran);
        get(&transaction, id)?
    } else {
        changed
    };
    transaction.commit()?;
    publish(bus, logged);
    Ok((changed, Some(said.join(" · "))))
}

/// What a repeated title_create does that only the engine can: with a Profile, gives the Want
/// that Profile as `title_set_profile` does; with none, searches what the Want takes now, as
/// `title_search` does. Answers the Want and what it did, in words.
pub type AskAgainOf = Arc<
    dyn Fn(
            WantId,
            Option<ProfileId>,
            String,
        ) -> futures::future::BoxFuture<
            'static,
            Result<(Want, Option<String>), bowerbird_core::OperationError>,
        > + Send
        + Sync,
>;

/// A pick's answer, awaited off the store.
type Picking = futures::future::BoxFuture<'static, Result<(), bowerbird_core::OperationError>>;

/// What [`PickOf::listed`] found for a `release_name`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickAnswer {
    /// A Tracker lists it and a pick may take it.
    Take,
    /// There is nothing to pick: what the name asks for is not out, or no Tracker lists a
    /// Release a pick may take. The Want is added on Best.
    BestRelease,
}

/// What title_create needs from the engine, which keeps the Trackers' answers and has the
/// metadata source.
#[derive(Clone)]
pub struct PickOf {
    /// Before the Want is written: refuses a name no Tracker lists now for the Title while
    /// others are listed, or one a pick may not take.
    pub listed: Arc<
        dyn Fn(
                PickCheck,
            ) -> futures::future::BoxFuture<
                'static,
                Result<PickAnswer, bowerbird_core::OperationError>,
            > + Send
            + Sync,
    >,
    /// After: matches the Want if it is not yet, then takes the Release by its name, as
    /// `title_search`'s `release_name` does.
    pub take: Arc<dyn Fn(WantId, String, Caller) -> Picking + Send + Sync>,
    /// What the source says of a film or show, while some Media path is read-only: its Tags, so
    /// whether it goes there, are then known before its match. Else none, so Add waits for no
    /// metadata source; none too when the source does not answer.
    pub described: Arc<
        dyn Fn(Kind, ExternalIds) -> futures::future::BoxFuture<'static, Described> + Send + Sync,
    >,
}

/// The Title a `release_name` is checked for, as title_create would write it.
pub struct PickCheck {
    pub kind: Kind,
    pub ids: ExternalIds,
    /// The Profile it would be added with, which judges the Release.
    pub profile_id: ProfileId,
    /// `daily` searches by air date.
    pub tags: Vec<Tag>,
    /// The rules', taken off.
    pub tags_removed: Vec<Tag>,
    pub name: String,
    /// What the Want will then want; none for one that stays as it is.
    pub scope: Option<Scope>,
    /// A person's pick takes what an agent's may not (BEHAVIORS.md 4.8).
    pub by_person: bool,
}

/// The Want as it is, or as its `title.completed` left it when that is among `logged`.
pub(crate) fn snapshot(
    connection: &Connection,
    id: &WantId,
    logged: &[LoggedEvent],
) -> Result<Want, StoreError> {
    for logged in logged {
        if let Event::TitleCompleted { want, .. } = &logged.event
            && want.id == *id
        {
            return Ok(want.clone());
        }
    }
    get(connection, id)
}

pub(crate) fn publish(bus: &EventBus, logged: Vec<LoggedEvent>) {
    for event in logged {
        bus.publish(event);
    }
}

/// Fills an unmatched Want's Title from a metadata source and adds the Parts it lacks,
/// each `missing` or `unreleased` by its release dates on `today`. When the metadata names
/// another Title that is the same, the Want moves to that one and its own empty Title is
/// dropped. Publishes `title.identified` where a Caller picked the entry, and
/// `title.completed` when everything is already on disk; the Want returned is then the one
/// that went. A removed Title it moves to is brought back with its kept files. `now` is its `matched_at`: a search in the same round,
/// at the same `now`, is not from before the match. Take `now` no later than that search.
#[expect(
    clippy::too_many_arguments,
    reason = "adoption is the library area's, passed in as a handle"
)]
pub fn match_title(
    connection: &mut Connection,
    bus: &EventBus,
    id: &WantId,
    metadata: &TitleMetadata,
    namesakes: Option<Namesakes>,
    today: &str,
    now: i64,
    adopt_kept_of: &AdoptKeptOf,
    by: Option<&str>,
) -> Result<Want, StoreError> {
    let transaction = connection.transaction()?;
    let (want, logged) = match_title_in(
        &transaction,
        id,
        metadata,
        namesakes,
        today,
        now,
        adopt_kept_of,
        by,
    )?;
    transaction.commit()?;
    publish(bus, logged);
    // A match nobody picked logs nothing, so open pages hear of it here.
    if by.is_none() {
        bus.nudge(Nudge::Title {
            title_id: want.title.id.clone(),
        });
    }
    Ok(want)
}

/// [`match_title`] in the caller's transaction, with the Events to publish after commit.
#[expect(
    clippy::too_many_arguments,
    reason = "adoption is the library area's, passed in as a handle"
)]
pub fn match_title_in(
    transaction: &Connection,
    id: &WantId,
    metadata: &TitleMetadata,
    namesakes: Option<Namesakes>,
    today: &str,
    now: i64,
    adopt_kept_of: &AdoptKeptOf,
    by: Option<&str>,
) -> Result<(Want, Vec<LoggedEvent>), StoreError> {
    let mut want = get(transaction, id)?;
    if want.matched {
        return Err(StoreError::Conflict(format!(
            "{} is already matched",
            want.title.name
        )));
    }
    if metadata.kind != want.title.kind {
        return Err(StoreError::Conflict(format!(
            "{} is a {}, the match a {}",
            want.title.name, want.title.kind, metadata.kind
        )));
    }
    let named = Named {
        kind: metadata.kind,
        name: &metadata.name,
        year: metadata.year,
        ids: &metadata.ids,
    };
    if let Some(same) = find_title(
        transaction,
        &named,
        Some(&want.title.id),
        SameBy::placed(namesakes),
    )? {
        give_way(transaction, &same, id)?;
        let own = read_title(transaction, &want.title.id)?;
        let mut taken = read_title(transaction, &same)?;
        taken.profile_id = own.profile_id.clone();
        bring_back(transaction, adopt_kept_of, &mut taken)?;
        taken.picked_media_path_id = own
            .picked_media_path_id
            .clone()
            .or(taken.picked_media_path_id);
        take_tags(&mut taken.tags, &own.tags);
        taken.lists.extend(own.lists.iter().cloned());
        taken.kind = metadata.kind;
        write_title(transaction, &taken)?;
        let mut record = read_want(transaction, id)?;
        cleanup::join(transaction, &same, &own.id)?;
        record.title_id = same;
        write_want(transaction, &record)?;
        transaction.execute(
            "DELETE FROM title WHERE id = ?1
             AND NOT EXISTS (SELECT 1 FROM part WHERE title_id = ?1)",
            [&own.id],
        )?;
        want = get(transaction, id)?;
    }
    let mut title = read_title(transaction, &want.title.id)?;
    title.name.clone_from(&metadata.name);
    title.year = metadata.year.or(title.year);
    title.needs_pick = false;
    // A match replaces the aliases, so a wrong pick's do not linger; a refresh adds to them.
    title.aliases.clone_from(&metadata.aliases);
    title.language_names.clone_from(&metadata.language_names);
    title.namesakes = namesakes;
    let before = title.ids.clone();
    cleanup::unmark_all(transaction, &title.id)?;
    take_details(transaction, &mut title, metadata, by.is_some())?;
    let (merged_titles, moved) = merge_holders(transaction, &mut title, &before)?;
    // Read before the match gives their Parts a season.
    let loose = seasonless_files(transaction, &want.title.id)?;
    // A reused Title may hold Parts already: what a scan adopted, or an earlier Want's
    // Parts, skipped under its Scope rather than this one's.
    let merged = merge_parts(
        transaction,
        &want.title.id,
        &want.scope,
        metadata,
        Announced::Before,
        today,
    )?;
    let unlisted = warn_unlisted(transaction, &want.title.id, Some(id), &merged)?;
    let mut record = read_want(transaction, id)?;
    if record.imported
        && let Selection::Chosen {
            seasons,
            seasonless: seasonless @ true,
        } = &mut want.scope.selection
    {
        // Only those files' own seasons join: a person may have left out another that is held.
        let holding = parts_of_files(transaction, &want.title.id, &loose)?;
        seasons.extend(holding.iter().filter_map(|part| part.season));
        *seasonless = holding.iter().any(|part| part.season.is_none());
        record.selection = want.scope.selection.clone();
    }
    // Moved Parts may have a person's `file_gone` answer to keep, and joined ones a file;
    // settle_moved decides both.
    apply_scope(
        transaction,
        &want.title.id,
        &want.scope,
        today,
        Moves::Both,
        &moved,
    )?;
    if !want.scope.is_empty() {
        settle_moved(transaction, &moved, &want.scope, metadata, today)?;
    }
    record.matched_at = Some(date::timestamp(now));
    let asked = std::mem::take(&mut record.import_asked);
    let missing = missing_of(transaction, &want.title.id)?;
    if std::mem::take(&mut record.imported) && by.is_none() && !asked {
        found_missing(transaction, &missing)?;
    } else {
        for id in &missing {
            set_asked(transaction, id, true)?;
        }
    }
    let asker = record.picked_by.take();
    write_want(transaction, &record)?;
    let matched = get(transaction, id)?;
    let mut logged = merged_titles;
    let picked_by = by.map(str::to_owned).or(asker);
    let picked = picked_by.is_some();
    if let Some(by) = picked_by {
        logged.push(event_log::append(
            transaction,
            &Event::TitleIdentified { by, want: matched },
        )?);
    }
    logged.extend(unlisted);
    logged.extend(warning::close_no_match(transaction, id)?);
    logged.extend(fulfill(transaction, &want.title.id)?);
    if picked {
        let ran = automation::fire(transaction, Trigger::TitleIdentified, &want.title.id, None)?;
        logged.extend(ran);
    }
    let want = snapshot(transaction, id, &logged)?;
    Ok((want, logged))
}

/// Marks an unmatched Want as needing a match and publishes `title.match_updated`, unless it
/// already was, or is gone or matched by now.
pub fn mark_needs_pick(
    connection: &mut Connection,
    bus: &EventBus,
    id: &WantId,
    by: Option<&str>,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    let Some(want) = read_want_if_any(&transaction, id)? else {
        return Ok(());
    };
    let mut title = read_title(&transaction, &want.title_id)?;
    if want.matched(&title) || title.needs_pick {
        return Ok(());
    }
    title.needs_pick = true;
    write_title(&transaction, &title)?;
    let want = get(&transaction, id)?;
    let logged = event_log::append(
        &transaction,
        &Event::TitleMatchUpdated {
            by: by.map(str::to_owned),
            title: want.title,
            change: "needs a match".into(),
        },
    )?;
    transaction.commit()?;
    bus.publish(logged);
    Ok(())
}

/// A Job searched for these Parts, or judged what a Feed offered for them, at `now`, Unix
/// seconds.
pub fn set_searched(connection: &Connection, ids: &[PartId], now: i64) -> Result<(), StoreError> {
    for id in ids {
        if let Some(mut part) = read_part_if_any(connection, id)? {
            part.searched_at = Some(date::timestamp(now));
            write_part(connection, &part)?;
        }
    }
    Ok(())
}

/// When any of the Parts was last searched, Unix seconds.
pub fn searched_at(connection: &Connection, ids: &[PartId]) -> Result<Option<i64>, StoreError> {
    let ids: Vec<&str> = ids.iter().map(|id| id.as_str()).collect();
    Ok(connection.query_row(
        "SELECT unixepoch(max(json_extract(body, '$.searched_at'))) FROM part
         WHERE id IN (SELECT value FROM json_each(?1))",
        [serde_json::to_string(&ids)?],
        |row| row.get(0),
    )?)
}

/// Fills `searched_at` from every Part, a skipped one included: a canceled Want's last
/// search still happened.
pub fn with_searched_at(connection: &Connection, want: &mut WantDetail) -> Result<(), StoreError> {
    want.searched_at = title_searched_at(connection, &want.want.title.id)?;
    Ok(())
}

/// When a Title was last searched: `searched_at` and a matched Want's `last_attempt` both
/// read it here, so a card and a page agree.
fn title_searched_at(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Option<String>, StoreError> {
    Ok(connection.query_row(
        "SELECT max(json_extract(body, '$.searched_at')) FROM part WHERE title_id = ?1",
        [title_id],
        |row| row.get(0),
    )?)
}

/// Fills `picked`.
pub fn with_picked(connection: &Connection, wants: &mut [WantDetail]) -> Result<(), StoreError> {
    for want in wants {
        want.picked = picked(connection, &want.want.title.id)?;
    }
    Ok(())
}

/// Fills a canceled Want's `ask_again`. One with no Scope kept asks for the whole Title,
/// as a title_create naming no Scope does.
fn with_ask_again(connection: &Connection, wants: &mut [WantDetail]) -> Result<(), StoreError> {
    for want in wants
        .iter_mut()
        .filter(|want| want.want.state == WantState::Canceled)
    {
        let kept = read_want(connection, &want.want.id)?.canceled_scope;
        want.ask_again = Some(fitted(want.want.title.kind, &kept.unwrap_or_default())?);
    }
    Ok(())
}

/// Fills `refusals` with those that stand: a Release is refused by name, so one per name.
pub fn with_refusals(connection: &Connection, wants: &mut [WantDetail]) -> Result<(), StoreError> {
    let mut statement = connection.prepare(
        "SELECT count(DISTINCT lower(json_extract(refusal.body, '$.release_name')))
         FROM refusal JOIN part ON part.id = refusal.part_id
         WHERE part.title_id = ?1 AND json_extract(part.body, '$.state') = ?2
           AND json_extract(refusal.body, '$.link.ended') IS NOT TRUE",
    )?;
    for want in wants {
        want.refusals = statement
            .query_row((&want.want.title.id, PartState::Missing.as_str()), |row| {
                row.get(0)
            })?;
    }
    Ok(())
}

/// Fills `missed` from the engine's step results: for each missing Part whose latest Job
/// failed at Decide, that Job's last `choose` detail. Read, not stored again: a folded Job
/// keeps only its latest search's steps, so this is always the last look. None from before
/// the Want's match changed.
pub fn with_missed(connection: &Connection, wants: &mut [WantDetail]) -> Result<(), StoreError> {
    for want in wants {
        want.missed = missed(connection, &want.want.title.id)?;
    }
    Ok(())
}

/// [`with_missed`] for one Title.
pub fn missed(connection: &Connection, title_id: &TitleId) -> Result<Vec<Missed>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT (SELECT json_extract(body, '$.detail') FROM step_result
                 WHERE job_id = job.id AND json_extract(body, '$.step') = 'choose'
                 ORDER BY id DESC LIMIT 1)
         FROM job
         WHERE json_extract(job.body, '$.state') = 'failed' AND job.id IN (
             SELECT (SELECT max(job_id) FROM job_part WHERE part_id = part.id)
             FROM part WHERE part.title_id = ?1 AND json_extract(part.body, '$.state') = ?2)
             AND json_extract(job.body, '$.updated_at') >= coalesce((
                 SELECT json_extract(want.body, '$.matched_at') FROM want
                 WHERE want.title_id = ?1), '')
         ORDER BY job.id DESC",
    )?;
    let rows = statement.query_map((title_id, PartState::Missing.as_str()), |row| {
        row.get::<_, Option<String>>(0)
    })?;
    let mut all = Vec::new();
    for detail in rows {
        let Some(detail) = detail? else { continue };
        let mut value: serde_json::Value = serde_json::from_str(&detail)?;
        if value.get("name").and_then(serde_json::Value::as_str) == Some("missed") {
            let mut missed: Missed = serde_json::from_value(value["missed"].take())?;
            missed.write_words();
            all.push(missed);
        }
    }
    Ok(all)
}

/// The Parts of [`missed`] its last search found only Unsure Releases for.
pub fn unsure(missed: &[Missed]) -> HashSet<PartId> {
    (missed.iter())
        .flat_map(|missed| missed.unsure.iter().cloned())
        .collect()
}

/// The step a build that had the `needs_help` state recorded last on a Job, with no reason.
pub const NEEDS_HELP_STEP: &str = "needs help";

/// Fills `best_seen` from `missed`, which must be filled: per season, or for a film, the
/// newest search's best when no Part of it in Scope is held. The Trackers come from that
/// Job's `rule chain` steps, which Retention may have pruned.
pub fn with_best_seen(connection: &Connection, wants: &mut [WantDetail]) -> Result<(), StoreError> {
    let mut parts = connection.prepare(
        "SELECT id, json_extract(body, '$.season'), json_extract(body, '$.state') FROM part
         WHERE title_id = ?1 AND json_extract(body, '$.state') != ?2",
    )?;
    let mut offered = connection.prepare(
        "SELECT DISTINCT json_extract(body, '$.detail.indexer_id') FROM step_result
         WHERE job_id = ?1 AND json_extract(body, '$.step') = 'rule chain'
             AND lower(json_extract(body, '$.release_name')) = lower(?2)
             AND json_extract(body, '$.detail.indexer_id') IS NOT NULL
         ORDER BY 1",
    )?;
    for want in wants {
        want.best_seen.clear();
        if want.missed.iter().all(|missed| missed.best.is_none()) {
            continue;
        }
        let mut season_of: HashMap<PartId, Option<u32>> = HashMap::new();
        let mut held: HashSet<Option<u32>> = HashSet::new();
        let rows = parts.query_map((&want.want.title.id, PartState::Skipped.as_str()), |row| {
            Ok((
                row.get::<_, PartId>(0)?,
                row.get::<_, Option<u32>>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (id, season, state) = row?;
            if state == PartState::Available.as_str() {
                held.insert(season);
            }
            season_of.insert(id, season);
        }
        for missed in &want.missed {
            let Some(best) = &missed.best else { continue };
            let Some(season) = (missed.part_ids.iter()).find_map(|id| season_of.get(id).copied())
            else {
                continue;
            };
            if held.contains(&season) || want.best_seen.iter().any(|seen| seen.season == season) {
                continue;
            }
            let indexers = offered
                .query_map((&missed.job_id, &best.release_name), |row| {
                    Ok(IndexerId::new(row.get::<_, String>(0)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            want.best_seen.push(BestSeen {
                season,
                job_id: missed.job_id.clone(),
                best: best.clone(),
                indexers,
                why: best.ruled_out.short(best.rule.as_deref()).to_owned(),
            });
        }
        want.best_seen.sort_by_key(|seen| seen.season);
    }
    Ok(())
}

/// Fills `last_attempt`: a matched Want's outcome from its last updated Job that was not
/// canceled, at its `searched_at`; an unmatched one's from its Title's match try. A Job's
/// `updated_at` is when it last changed, often its end, not when it searched: it
/// dates only a first search not yet sent, which has no `searched_at`.
pub fn with_last_attempt(
    connection: &Connection,
    wants: &mut [WantDetail],
) -> Result<(), StoreError> {
    let mut job = connection.prepare(
        "SELECT json_extract(job.body, '$.state'), json_extract(job.body, '$.stage'),
             json_extract(job.body, '$.choose_at') IS NOT NULL, job.id,
             json_extract(job.body, '$.updated_at'),
             json_extract(job.body, '$.shadowed_at') IS NOT NULL
         FROM job WHERE json_extract(job.body, '$.state') != 'canceled' AND job.id IN (
             SELECT job_part.job_id FROM part JOIN job_part ON job_part.part_id = part.id
             WHERE part.title_id = ?1 AND json_extract(part.body, '$.state') != ?2)
         ORDER BY json_extract(job.body, '$.updated_at') DESC, job.id DESC LIMIT 1",
    )?;
    let unmatched = (wants.iter()).filter(|want| !want.want.matched);
    let mut look_ups = last_look_ups(connection, unmatched.map(|want| &want.want.title.id))?;
    for want in wants {
        want.last_attempt = if want.want.matched {
            let searched = title_searched_at(connection, &want.want.title.id)?;
            let newest = job
                .query_row((&want.want.title.id, PartState::Skipped.as_str()), |row| {
                    let (state, stage): (String, String) = (row.get(0)?, row.get(1)?);
                    let (choosing, shadowed, id, updated): (bool, bool, JobId, String) =
                        (row.get(2)?, row.get(5)?, row.get(3)?, row.get(4)?);
                    Ok((state, stage, choosing, shadowed, id, updated))
                })
                .optional()?;
            match newest {
                Some((state, stage, choosing, shadowed, id, updated)) => {
                    let ended = match state.as_str() {
                        "failed" => Some(ended_outcome(connection, &id)?),
                        _ => None,
                    };
                    let outcome = job_outcome(&state, &stage, choosing, shadowed, ended);
                    // A search still running is dated no earlier than its Job, so Searching
                    // never stands beside an older search's time.
                    let at = match searched {
                        Some(searched)
                            if outcome != AttemptOutcome::Searching || searched >= updated =>
                        {
                            searched
                        }
                        _ => updated,
                    };
                    Some(Attempt { at, outcome })
                }
                None => None,
            }
        } else {
            look_ups.remove(&want.want.title.id)
        };
    }
    Ok(())
}

/// What the last look-up of each Title not matched yet came to; one whose first has not ended is
/// left out. One canceled reads Canceled until the Title is asked for again.
pub fn last_look_ups<'a>(
    connection: &Connection,
    ids: impl IntoIterator<Item = &'a TitleId>,
) -> Result<HashMap<TitleId, Attempt>, StoreError> {
    let ids: Vec<&TitleId> = ids.into_iter().collect();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut statement = connection.prepare(
        "SELECT asked.value,
             (SELECT json_extract(task.body, '$.ended_at') FROM task WHERE task.id = (
                 SELECT id FROM task WHERE json_extract(body, '$.change.title_id') = asked.value
                     AND json_extract(body, '$.change.kind') = 'title.lookup'
                 ORDER BY id DESC LIMIT 1)
                 AND json_extract(task.body, '$.state') = 'canceled'
                 AND NOT EXISTS (SELECT 1 FROM want WHERE want.title_id = asked.value
                     AND json_extract(want.body, '$.look_up_asked') = 1)),
             json_extract(tried.body, '$.attempted_at'),
             coalesce(json_extract(tried.body, '$.not_found'), 0),
             coalesce(json_array_length(tried.body, '$.candidates'), 0),
             coalesce(json_extract(tried.body, '$.match_refused'), 0)
         FROM json_each(?1) AS asked
             LEFT JOIN match_attempt AS tried ON tried.title_id = asked.value",
    )?;
    let rows = statement.query_map([serde_json::to_string(&ids)?], |row| {
        let (canceled, tried): (Option<String>, Option<String>) = (row.get(1)?, row.get(2)?);
        let (not_found, candidates, refused): (bool, u32, bool) =
            (row.get(3)?, row.get(4)?, row.get(5)?);
        let outcome = match (not_found, candidates, refused) {
            _ if canceled.is_some() => AttemptOutcome::Canceled,
            (true, ..) => AttemptOutcome::NotFound,
            (false, 0, true) => AttemptOutcome::Refused,
            (false, 0, false) => AttemptOutcome::Unanswered,
            (false, ..) => AttemptOutcome::Several,
        };
        let id: TitleId = row.get(0)?;
        Ok(canceled.or(tried).map(|at| (id, Attempt { at, outcome })))
    })?;
    Ok(rows
        .filter_map(Result::transpose)
        .collect::<Result<_, _>>()?)
}

/// A Job's outcome in one word, from its `state` and `stage`, whether it collects to choose,
/// whether it holds a Shadow choice (`shadowed_at`), and a failed one's [`ended_outcome`].
/// Nothing found reads Nothing found yet: a Want with a last search is not canceled, so its
/// Feeds and searches go on looking.
fn job_outcome(
    state: &str,
    stage: &str,
    choosing: bool,
    shadowed: bool,
    ended: Option<JobOutcome>,
) -> AttemptOutcome {
    match (state, ended) {
        ("running", _) if choosing => AttemptOutcome::Choosing,
        ("running", _) if matches!(stage, "search" | "decide") => AttemptOutcome::Searching,
        ("running", _) if shadowed => AttemptOutcome::Shadowed,
        ("running" | "succeeded", _) => AttemptOutcome::Taken,
        (_, Some(JobOutcome::NothingFound)) => AttemptOutcome::NothingFoundYet,
        (_, Some(JobOutcome::NoneFit)) => AttemptOutcome::NoneFit,
        (_, Some(JobOutcome::Canceled)) => AttemptOutcome::Canceled,
        _ => AttemptOutcome::Failed,
    }
}

/// What a failed Job came to, from its newest step but [`NEEDS_HELP_STEP`]: a person's
/// cancel's `refuse` step reads canceled; a `choose` that took nothing reads by its Missed
/// ([`Missed::outcome`]); any other end failed. Every reader of a Job's outcome asks here.
pub fn ended_outcome(connection: &Connection, job_id: &JobId) -> Result<JobOutcome, StoreError> {
    // The same newest step as the engine's `job::last_step`; keep the two in step.
    let newest: Option<(String, Option<String>)> = connection
        .query_row(
            "SELECT json_extract(body, '$.step'), json_extract(body, '$.detail')
             FROM step_result WHERE job_id = ?1 AND json_extract(body, '$.step') != ?2
             ORDER BY id DESC LIMIT 1",
            (job_id, NEEDS_HELP_STEP),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((step, Some(detail))) = newest else {
        return Ok(JobOutcome::Failed);
    };
    if step != "choose" && step != "refuse" {
        return Ok(JobOutcome::Failed);
    }
    let mut value: serde_json::Value = serde_json::from_str(&detail)?;
    match (
        step.as_str(),
        value.get("name").and_then(serde_json::Value::as_str),
    ) {
        // The engine's `StepDetail::Canceled`.
        ("refuse", Some("canceled")) => return Ok(JobOutcome::Canceled),
        ("choose", Some("missed")) => {}
        _ => return Ok(JobOutcome::Failed),
    }
    let missed: Missed = serde_json::from_value(value["missed"].take())?;
    Ok(missed.outcome())
}

/// Fills `released`: the soonest out day of its Parts in Scope.
pub fn with_released(connection: &Connection, wants: &mut [WantDetail]) -> Result<(), StoreError> {
    let mut statement = connection.prepare(
        "SELECT json_group_array(json(json_extract(body, '$.release_dates'))) FROM part
         WHERE title_id = ?1 AND json_extract(body, '$.state') != ?2",
    )?;
    for want in wants {
        let dates: String = statement
            .query_row((&want.want.title.id, PartState::Skipped.as_str()), |row| {
                row.get(0)
            })?;
        want.released = soonest_out(&dates, &want.want.title)?.map(date::date);
    }
    Ok(())
}

/// When each Title's next search starts, RFC 3339, UTC.
#[derive(Debug, Clone, Default)]
pub struct SearchStarts {
    pub at: HashMap<TitleId, String>,
    /// Titles every Tracker of which waits for its limits, and why: `at` is when the first
    /// takes a search again.
    pub held: HashMap<TitleId, NotSearched>,
    /// Every Want's Parts, read and judged for the forecast; none to read them anew.
    pub wanted: Option<Arc<WantedTitles>>,
}

/// [`SearchStarts`] now. The engine area gives it: the pacers live in its memory.
pub type SearchAtOf = Arc<
    dyn Fn() -> futures::future::BoxFuture<'static, Result<SearchStarts, StoreError>> + Send + Sync,
>;

/// What `title_list_wanted` and `title_read` add to a Want beyond its state and when it is due.
pub fn with_detail(
    connection: &Connection,
    profiles: &Profiles,
    order_of: &TrackerOrderOf,
    languages: &[LanguagePoints],
    wants: &mut [WantDetail],
) -> Result<(), StoreError> {
    for want in wants.iter_mut() {
        with_searched_at(connection, want)?;
    }
    with_missed(connection, wants)?;
    with_best_seen(connection, wants)?;
    with_last_attempt(connection, wants)?;
    with_released(connection, wants)?;
    with_refusals(connection, wants)?;
    with_picked(connection, wants)?;
    with_ask_again(connection, wants)?;
    with_choosing(connection, profiles, order_of, languages, wants)
}

/// Fills `choosing` from the engine's choosing Jobs for each Want's Title, ranked as
/// the Job ranks them.
pub fn with_choosing(
    connection: &Connection,
    profiles: &Profiles,
    order_of: &TrackerOrderOf,
    languages: &[LanguagePoints],
    wants: &mut [WantDetail],
) -> Result<(), StoreError> {
    let mut jobs = connection.prepare(
        "SELECT id, json_extract(body, '$.choose_at') FROM job
         WHERE title_id = ?1 AND json_extract(body, '$.state') = 'running'
             AND json_extract(body, '$.choose_at') IS NOT NULL
         ORDER BY id DESC",
    )?;
    // One row per Release, (Indexer, name), ranked as the Job ranks it; then one per name,
    // its best row's: two Indexers offering the same file are one Release to a person.
    // A release_id's rows are one Release kept per Part, so they share what its Tracker says of its languages.
    let mut kept = connection.prepare(
        "SELECT json_extract(body, '$.release.name'),
             json_extract(body, '$.release.indexer_id'),
             min(json_extract(body, '$.published_at')),
             min(json_extract(body, '$.level')), max(json_extract(body, '$.on_target')),
             max(json_extract(body, '$.quality')), max(json_extract(body, '$.bytes_per_hour')),
             max(json_extract(body, '$.release.info_hash')),
             max(json_extract(body, '$.release.seeders')), release_id,
             max(json_extract(body, '$.release.category_language')),
             max(json_extract(body, '$.hdr_preferred')),
             max(json_extract(body, '$.release.added_dub'))
         FROM collected_release
         WHERE part_id IN (SELECT part_id FROM job_part WHERE job_id = ?1)
         GROUP BY release_id",
    )?;
    for want in wants {
        let order = order_of(&want.want.title);
        // A Profile that does not compile chose nothing: nothing to rank.
        let profile = (want.want.title.profile_id.as_ref()).map(|id| profiles.compiled(id));
        let Some(Ok(profile)) = profile else {
            want.choosing.clear();
            continue;
        };
        let title_languages = Languages::new(languages, &want.want.title);
        let found = jobs
            .query_map([&want.want.title.id], |row| {
                Ok((row.get::<_, JobId>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        want.choosing.clear();
        for (job_id, choose_at) in found {
            let mut ranked = kept
                .query_map([&job_id], |row| {
                    let indexer = IndexerId::new(row.get::<_, String>(1)?);
                    let quality: Option<String> = row.get(5)?;
                    let bytes_per_hour: Option<i64> = row.get(6)?;
                    let info_hash: Option<String> = row.get(7)?;
                    let name: String = row.get(0)?;
                    let level: i64 = row.get(3)?;
                    let on_target: bool = row.get(4)?;
                    let fit = Fit {
                        level: usize::try_from(level).unwrap_or(usize::MAX),
                        on_target,
                        bytes_per_hour: bytes_per_hour.and_then(|b| u64::try_from(b).ok()),
                        hdr_preferred: row.get::<_, Option<bool>>(11)?.unwrap_or(false),
                    };
                    let seeders: Option<i64> = row.get(8)?;
                    let category_language: Option<String> = row.get(10)?;
                    let added_dub: Option<String> = row.get(12)?;
                    let rank = Rank::collected(
                        &profile,
                        want.want.title.kind,
                        &title_languages,
                        &name,
                        category_language.and_then(|c| c.parse().ok()),
                        added_dub.and_then(|dub| dub.parse().ok()),
                        fit,
                        seeders.and_then(|s| u32::try_from(s).ok()),
                        &indexer,
                        &order,
                        row.get(9)?,
                    );
                    let release = CollectedRelease {
                        name,
                        indexers: vec![indexer],
                        published_at: row.get(2)?,
                        level: level_number(level),
                        on_target,
                        quality: quality
                            .map(|q| serde_json::from_str(&q).map_err(|e| record::invalid(5, e)))
                            .transpose()?,
                        rate: bytes_per_hour
                            .and_then(|b| u64::try_from(b).ok())
                            .map(|b| Rate::per_hour(Size::from_bytes(b))),
                        info_hashes: info_hash.and_then(|h| h.parse().ok()).into_iter().collect(),
                    };
                    Ok((rank, release))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            ranked.sort_by(|a, b| b.0.cmp(&a.0));
            let mut collected: Vec<CollectedRelease> = Vec::new();
            for (_, row) in ranked {
                let Some(named) = collected.iter_mut().find(|kept| kept.name == row.name) else {
                    collected.push(row);
                    continue;
                };
                named.indexers.extend(row.indexers);
                named.published_at = named.published_at.clone().min(row.published_at);
                named.info_hashes.extend(row.info_hashes);
                named.info_hashes.sort();
                named.info_hashes.dedup();
            }
            let Some(best) = collected.first() else {
                continue;
            };
            want.choosing.push(Choosing {
                job_id,
                choose_at,
                releases: u32::try_from(collected.len()).unwrap_or(u32::MAX),
                best: best.name.clone(),
                level: best.level,
                on_target: best.on_target,
                collected,
            });
        }
    }
    Ok(())
}

/// Stored 0 best; shown 1 best.
fn level_number(stored: i64) -> u32 {
    u32::try_from(stored + 1).unwrap_or(u32::MAX)
}

/// Each Part of the Title with what its running Job adds to its state, whether it counts
/// toward done, and whether it is [`PartActivity::gone`].
pub fn activity(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<HashMap<PartId, PartActivity>, StoreError> {
    let scope = match held_by(connection, title_id, None)? {
        Some(want_id) => Some(read_want(connection, &want_id)?.scope()),
        None => None,
    };
    let title = read_title(connection, title_id)?.title();
    let parts = PageParts::read(connection, &[title_id])?;
    Ok(activities(connection, &[(&title, scope.as_ref())], &parts)?
        .remove(title_id)
        .unwrap_or_default())
}

/// A page's Parts, each read once for its Wants' states, its counts and its judging.
/// Made per request and dropped with it, so no write can leave it stale.
#[derive(Debug)]
pub struct PageParts {
    pub stored: Arc<StoredParts>,
    /// What a Part's running Job or Download adds to its state; most Parts have neither.
    jobs: HashMap<PartId, RunningJob>,
}

impl PageParts {
    fn read(connection: &Connection, title_ids: &[&TitleId]) -> Result<Self, StoreError> {
        let stored = Arc::new(StoredParts::read(connection, title_ids)?);
        Self::running(connection, title_ids, stored)
    }

    /// The Titles' Parts as `stored`, with what runs for them now.
    fn running(
        connection: &Connection,
        title_ids: &[&TitleId],
        stored: Arc<StoredParts>,
    ) -> Result<Self, StoreError> {
        let mut jobs: HashMap<PartId, RunningJob> = HashMap::new();
        for record in title_ids.iter().flat_map(|id| stored.of(id)) {
            if let Some(download) = &record.download {
                let job = jobs.entry(record.part.id.clone()).or_default();
                job.client = Some(download.state);
                job.stuck = download.stuck.as_ref().map(|stuck| stuck.kind);
            }
        }
        let ids =
            serde_json::to_string(&title_ids.iter().map(|id| id.as_str()).collect::<Vec<_>>())?;
        // A Job's `Job::choosing`, one in Fetch that has not reached the client, and one with a
        // Shadow choice. From the running Jobs to their Parts: they are few, and the Parts of a
        // page of Titles are thousands.
        let mut statement = connection.prepare(
            "SELECT job_part.part_id,
                 json_extract(job.body, '$.choose_at') IS NOT NULL
                     AND json_extract(job.body, '$.stage') IN ('search', 'decide'),
                 json_extract(job.body, '$.stage') = 'fetch'
                     AND json_extract(job.body, '$.client_download_id') IS NULL,
                 json_extract(job.body, '$.shadowed_at') IS NOT NULL
             FROM job CROSS JOIN job_part ON job_part.job_id = job.id
             CROSS JOIN part ON part.id = job_part.part_id
             WHERE json_extract(job.body, '$.state') = 'running'
                 AND part.title_id IN (SELECT value FROM json_each(?1))",
        )?;
        let mut rows = statement.query([ids])?;
        while let Some(row) = rows.next()? {
            let job = jobs.entry(row.get(0)?).or_default();
            job.choosing |= row.get::<_, bool>(1)?;
            job.taken |= row.get::<_, bool>(2)?;
            job.shadowed |= row.get::<_, bool>(3)?;
        }
        Ok(Self { stored, jobs })
    }

    fn of(&self, title_id: &TitleId) -> impl Iterator<Item = (&PartRecord, RunningJob)> {
        (self.stored.of(title_id).iter()).map(|record| {
            let job = self.jobs.get(&record.part.id).copied();
            (record, job.unwrap_or_default())
        })
    }
}

/// Titles' Parts as stored, each Title's in no order.
#[derive(Debug, Default)]
pub struct StoredParts(HashMap<TitleId, Vec<PartRecord>>);

impl StoredParts {
    pub fn read(connection: &Connection, title_ids: &[&TitleId]) -> Result<Self, StoreError> {
        let ids =
            serde_json::to_string(&title_ids.iter().map(|id| id.as_str()).collect::<Vec<_>>())?;
        let records = part_records(
            connection,
            "title_id IN (SELECT value FROM json_each(?1))",
            [ids],
        )?;
        let mut parts: HashMap<TitleId, Vec<PartRecord>> = HashMap::new();
        for record in records {
            let of_title = parts.entry(record.part.title_id.clone()).or_default();
            of_title.push(record);
        }
        Ok(Self(parts))
    }

    /// Every Title's.
    pub fn all(connection: &Connection) -> Result<Self, StoreError> {
        let mut parts: HashMap<TitleId, Vec<PartRecord>> = HashMap::new();
        for record in part_records(connection, "TRUE", [])? {
            let of_title = parts.entry(record.part.title_id.clone()).or_default();
            of_title.push(record);
        }
        Ok(Self(parts))
    }

    /// [`missing`], each Part from here: its row is not decoded again.
    pub fn missing(&self, connection: &Connection) -> Result<Vec<WantedPart>, StoreError> {
        let by_id: HashMap<&PartId, &Part> = (self.0.values().flatten())
            .map(|record| (&record.part.id, &record.part))
            .collect();
        let (state, condition) = missing_parts();
        let mut statement = connection.prepare(&wanted_rows("part.id", &condition))?;
        let rows = statement.query_map([state.as_str()], |row| {
            Ok((ProfileId::new(row.get::<_, String>(0)?), row.get(1)?))
        })?;
        let mut missing = Vec::new();
        for row in rows {
            let (profile_id, id): (ProfileId, PartId) = row?;
            // One added since is read when these are: its table changed.
            if let Some(part) = by_id.get(&id) {
                let part = (*part).clone();
                missing.push(WantedPart { profile_id, part });
            }
        }
        Ok(missing)
    }

    /// Those of the Parts still [`PartRecord::asked`], as [`asked`] reads them.
    pub fn asked(&self, parts: &[WantedPart]) -> HashSet<PartId> {
        (self.records(parts))
            .filter(|record| record.asked)
            .map(|record| record.part.id.clone())
            .collect()
    }

    /// [`PartRecord::found_missing_at`] of the Parts that have one.
    pub fn found_missing(&self, parts: &[WantedPart]) -> HashMap<PartId, i64> {
        (self.records(parts))
            .filter_map(|record| Some((record.part.id.clone(), record.found_missing_at?)))
            .collect()
    }

    fn records<'a>(&'a self, parts: &[WantedPart]) -> impl Iterator<Item = &'a PartRecord> {
        let ids: HashSet<PartId> = parts.iter().map(|w| w.part.id.clone()).collect();
        (self.0.values().flatten()).filter(move |record| ids.contains(&record.part.id))
    }

    fn of(&self, title_id: &TitleId) -> &[PartRecord] {
        self.0.get(title_id).map_or(&[], Vec::as_slice)
    }

    /// [`parts_of_titles`] of those of the Titles read.
    pub fn title_parts(&self, title_ids: &[&TitleId]) -> HashMap<TitleId, TitleParts> {
        let mut of_titles = HashMap::new();
        for id in title_ids {
            let mut records: Vec<&PartRecord> = self.of(id).iter().collect();
            if records.is_empty() {
                continue;
            }
            // [`parts`] order: SQL's ascending order puts NULL first, as `None` sorts here.
            records.sort_by(|a, b| {
                (a.part.season, a.part.number, &a.part.id).cmp(&(
                    b.part.season,
                    b.part.number,
                    &b.part.id,
                ))
            });
            let running = (records.iter())
                .filter_map(|record| {
                    Some((
                        record.part.id.clone(),
                        record.running_minutes.filter(|minutes| *minutes > 0)?,
                    ))
                })
                .collect();
            let states = (records.iter())
                .map(|record| (record.part.id.clone(), record.part.state))
                .collect();
            of_titles.insert((*id).clone(), TitleParts { states, running });
        }
        of_titles
    }

    /// [`kept_as_is_of_titles`] of the Titles, of the Parts read; `kept_as_is!` in code.
    pub fn kept_as_is(&self, titles: &[&Title]) -> HashSet<PartId> {
        (titles.iter())
            .flat_map(|title| {
                (self.of(&title.id).iter())
                    .filter(|record| title.locked || record.picked)
                    .map(|record| record.part.id.clone())
            })
            .collect()
    }
}

/// [`activity`] of each Title, given the Scope of its Want or None without one.
fn activities(
    connection: &Connection,
    titles: &[(&Title, Option<&Scope>)],
    parts: &PageParts,
) -> Result<HashMap<TitleId, HashMap<PartId, PartActivity>>, StoreError> {
    let ids: Vec<&TitleId> = titles.iter().map(|(title, _)| &title.id).collect();
    let mut named_gone = warning::parts_open_about_titles(connection, &ids, WarningKind::FileGone)?;
    let mut activities = HashMap::new();
    for (title, scope) in titles {
        let records = parts.stored.of(&title.id);
        let named_gone = named_gone.remove(&title.id).unwrap_or_default();
        let film_year = ReleaseDates::film_year(title.kind, title.year);
        let listed: Vec<&Part> = records.iter().map(|record| &record.part).collect();
        let mut activity = HashMap::new();
        for (record, job) in parts.of(&title.id) {
            let out_day = part::out_day(&record.part, listed.iter().copied(), film_year);
            let gone = record.part.state == PartState::Skipped
                && named_gone.contains(&record.part.id)
                && scope.is_some_and(|scope| scope.includes(&record.part, Announced::Before));
            let part = PartActivity {
                counts: counts_toward_done(&record.part, out_day, record.dropped, title.status),
                gone,
                ..PartActivity::new(record.part.state, job)
            };
            activity.insert(record.part.id.clone(), part);
        }
        activities.insert(title.id.clone(), activity);
    }
    Ok(activities)
}

/// A running Job with a Shadow choice, joined to its Parts; `activity`, `part_counts` and
/// `shadowed` add the Part.
const SHADOWED_JOB: &str = "SELECT 1 FROM job_part JOIN job ON job.id = job_part.job_id
    WHERE json_extract(job.body, '$.state') = 'running'
    AND json_extract(job.body, '$.shadowed_at') IS NOT NULL";

/// A running Job holds the Part with a Shadow choice. Such a Part counts as found: in Active
/// it would be downloading.
pub fn shadowed(connection: &Connection, part_id: &PartId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        &format!("SELECT EXISTS ({SHADOWED_JOB} AND job_part.part_id = ?1)"),
        [part_id],
        |row| row.get(0),
    )?)
}

/// The Want of each of `title_ids` that has one, [`with_state`] and [`with_ask_again`], by Title.
pub fn wants_of_titles(
    connection: &Connection,
    served: &Served,
    title_ids: &[TitleId],
) -> Result<HashMap<TitleId, WantDetail>, StoreError> {
    let parts = PageParts::read(connection, &title_ids.iter().collect::<Vec<_>>())?;
    wants_of_page(connection, served, title_ids, &parts, None)
}

/// [`wants_of_titles`], their Parts read, and their Media paths when read.
fn wants_of_page(
    connection: &Connection,
    served: &Served,
    title_ids: &[TitleId],
    parts: &PageParts,
    placed: Option<&HashMap<TitleId, TitleMediaPaths>>,
) -> Result<HashMap<TitleId, WantDetail>, StoreError> {
    let ids = serde_json::to_string(&title_ids.iter().map(TitleId::as_str).collect::<Vec<_>>())?;
    // In one statement, not a read per Title.
    let mut wants: Vec<WantDetail> = records_where(
        connection,
        "want.title_id IN (SELECT value FROM json_each(?1))",
        [ids],
    )?
    .into_iter()
    .map(|(want, title)| WantDetail::from(want.unstated(&title)))
    .collect();
    with_state_of_page(connection, served, &mut wants, parts, placed)?;
    with_ask_again(connection, &mut wants)?;
    Ok(wants
        .into_iter()
        .map(|detail| (detail.want.title.id.clone(), detail))
        .collect())
}

/// The Titles whose `wants_better_reason` [`with_state`] would show: the Library's Wants
/// better. Of `among` only when given: a page judges its own rows, not the library.
pub fn wanting_better_titles(
    connection: &Connection,
    served: &Served,
    among: Option<&[&TitleId]>,
) -> Result<Vec<TitleId>, StoreError> {
    let among = among
        .map(|ids| serde_json::to_string(&ids.iter().map(|id| id.as_str()).collect::<Vec<_>>()))
        .transpose()?;
    let titles = titles_where(
        connection,
        "(?2 IS NULL OR id IN (SELECT value FROM json_each(?2)))
            AND id IN (SELECT title_id FROM part WHERE json_extract(body, '$.state') = ?1)",
        (PartState::Available.as_str(), among),
    )?;
    let titles: Vec<&Title> = titles.iter().collect();
    let mut wanting = Vec::new();
    for (title_id, judged) in (served.judged_of)(connection, &titles, None)? {
        // A reason needs a file judged short of its Profile: with none, skip reading the Parts.
        if judged.values().all(|judged| judged.reason().is_none()) {
            continue;
        }
        if progress(activity(connection, &title_id)?, &judged)
            .wants_better_reason
            .is_some()
        {
            wanting.push(title_id);
        }
    }
    Ok(wanting)
}

/// The [`WantProgress`] of a Title's Parts, its held files judged as `judged` says.
fn progress(
    activity: HashMap<PartId, PartActivity>,
    judged: &HashMap<PartId, Judged>,
) -> WantProgress {
    WantProgress::of(activity.into_iter().map(|(id, part)| PartActivity {
        judged: judged.get(&id).copied().unwrap_or_default(),
        ..part
    }))
}

/// Each Want's `progress` and `state` with what `served` knows, and its
/// `read_only_media_path` (only while it reads `read_only`) and `not_searched`.
pub fn with_state(
    connection: &Connection,
    served: &Served,
    wants: &mut [WantDetail],
) -> Result<(), StoreError> {
    let ids: Vec<&TitleId> = wants.iter().map(|detail| &detail.want.title.id).collect();
    let parts = PageParts::read(connection, &ids)?;
    with_state_of_page(connection, served, wants, &parts, None)
}

/// [`with_state`], the Wants' Parts read, and their Media paths when read.
fn with_state_of_page(
    connection: &Connection,
    served: &Served,
    wants: &mut [WantDetail],
    parts: &PageParts,
    placed: Option<&HashMap<TitleId, TitleMediaPaths>>,
) -> Result<(), StoreError> {
    let client_down = client_down(connection)?;
    let titles: Vec<&Title> = wants.iter().map(|detail| &detail.want.title).collect();
    let mut judged_by_title = (served.judged_of)(connection, &titles, Some(&parts.stored))?;
    // The Wants in hand give the Scopes, so none is read again per Title.
    let scoped: Vec<(&Title, Option<&Scope>)> = (wants.iter())
        .map(|detail| (&detail.want.title, Some(&detail.want.scope)))
        .collect();
    let mut activities = activities(connection, &scoped, parts)?;
    let ids: Vec<&TitleId> = titles.iter().map(|title| &title.id).collect();
    let not_merged = warning::parts_open_about_titles(connection, &ids, WarningKind::NotMerged)?;
    let mut upgrades = running_upgrades(connection, &ids)?;
    let mut unplaceable_by_title = (served.unplaceable_of)(connection, &titles, placed)?;
    for detail in wants {
        let want = &mut detail.want;
        let judged = judged_by_title.remove(&want.title.id).unwrap_or_default();
        let activity = activities.remove(&want.title.id).unwrap_or_default();
        want.progress = progress(activity, &judged);
        let unplaceable = unplaceable_by_title.remove(&want.title.id);
        let read_only = unplaceable.as_ref().and_then(Unplaceable::read_only);
        let facts = WantFacts {
            no_tracker: !(served.has_indexer)(&want.title),
            not_loaded: matches!(unplaceable, Some(Unplaceable::NotLoaded(_))),
            read_only: read_only.is_some(),
            no_place: matches!(unplaceable, Some(Unplaceable::NoMediaPath(_))),
            not_merged: not_merged.contains_key(&want.title.id),
            ..stored_facts(
                &want.title,
                &want.scope,
                want.matched,
                client_down,
                &(parts.stored.of(&want.title.id).iter())
                    .map(|record| record.part.clone())
                    .collect::<Vec<_>>(),
                upgrades.remove(&want.title.id).unwrap_or_default(),
            )
        };
        want.state = WantState::of(&facts, &want.progress);
        detail.read_only_media_path = read_only
            .filter(|_| want.state == WantState::ReadOnly)
            .map(|media_path| media_path.media_path_id.clone());
        detail.not_searched = NotSearched::of(
            (served.is_searched)(&want.title),
            want.matched,
            unplaceable.as_ref().map(Unplaceable::not_searched),
        );
    }
    Ok(())
}

/// What [`refresh_title`] changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refreshed {
    pub added: Vec<PartId>,
    /// Parts whose release dates changed.
    pub redated: Vec<PartId>,
    /// Parts with a file on disk the metadata does not list; a `parts_unlisted`
    /// Warning names them.
    pub unlisted: Vec<PartId>,
    /// Unlisted Parts whose files went to the episode another list says they are.
    pub(crate) emptied: Vec<PartId>,
}

/// Brings a matched Title's name and Parts up to date with its metadata. A renamed Title
/// keeps its old name as an alias and publishes `title.metadata_refreshed`. A Part the metadata has
/// and the Title lacks (by season and number) is added as [`Announced::Later`], or
/// [`Announced::First`] while the Title lists none: its Want's
/// Scope decides, and without a Want it is `skipped`. A Part merged in from another Title,
/// or given its file, gets its state as [`settle_moved`] says. An existing Part only
/// gets its new release dates, never a new state, since it may be mid-Job or in the
/// Library. Parts the metadata dropped stay: a file may hold one.
///
/// An answer listing no Parts while the last one listed numbered Parts is a conflict and
/// changes nothing (docs/architecture/metadata.md). Taken, it marks every never-listed
/// numbered Part `dropped`.
pub fn refresh_title(
    connection: &mut Connection,
    bus: &EventBus,
    title_id: &TitleId,
    metadata: &TitleMetadata,
    today: &str,
) -> Result<Refreshed, StoreError> {
    let transaction = connection.transaction()?;
    if metadata.parts.is_empty() {
        // Only Parts the last answer listed can be lost; refusing when none are would never
        // stamp the Title.
        let listed = part_records(
            &transaction,
            "title_id = ?1 AND json_extract(body, '$.season') IS NOT NULL
                 AND json_extract(body, '$.number') IS NOT NULL
                 AND json_extract(body, '$.listed') = 1
                 AND coalesce(json_extract(body, '$.dropped'), 0) = 0 LIMIT 1",
            [title_id],
        )?;
        if !listed.is_empty() {
            return Err(StoreError::Conflict(format!(
                "the source listed no episodes for title {title_id}"
            )));
        }
    }
    let (refreshed, mut logged) = refresh_in(
        &transaction,
        title_id,
        metadata,
        Announced::Later,
        Says::All,
        today,
        false,
    )?;
    logged.extend(fulfill(&transaction, title_id)?);
    transaction.commit()?;
    publish(bus, logged);
    Ok(refreshed)
}

/// [`refresh_title`] in the caller's transaction; publish the Events after commit.
/// `announced` is when Parts the Title lacks became known: [`Announced::Before`] at a first
/// match, so `future` never takes a show's back catalog. `picked` is whether a person or agent
/// picked the match it is for.
fn refresh_in(
    transaction: &Connection,
    title_id: &TitleId,
    metadata: &TitleMetadata,
    announced: Announced,
    says: Says,
    today: &str,
    picked: bool,
) -> Result<(Refreshed, Vec<LoggedEvent>), StoreError> {
    let want = match held_by(transaction, title_id, None)? {
        Some(id) => Some(get(transaction, &id)?),
        None => None,
    };
    if want.as_ref().is_some_and(|want| !want.matched) {
        return Err(StoreError::Conflict(format!(
            "title {title_id} has a want not matched yet"
        )));
    }
    let mut record = read_title(transaction, title_id)?;
    let shown = record.title();
    // Earlier names stay aliases, so releases under them still match after a rename.
    let earlier: Vec<String> = std::iter::once(record.name.clone())
        .chain(record.aliases.iter().cloned())
        .collect();
    let before = record.ids.clone();
    record.name.clone_from(&metadata.name);
    let runs = take_details(transaction, &mut record, metadata, picked)?;
    record.aliases = bowerbird_core::title::aliases(
        &record.name,
        metadata.aliases.iter().cloned().chain(earlier),
    );
    // An earlier name keeps its language, as it stays an alias.
    let earlier = std::mem::take(&mut record.language_names);
    record.language_names = bowerbird_core::title::language_names(
        &record.name,
        (metadata.language_names.iter().chain(&earlier))
            .map(|named| (named.name.clone(), named.language)),
    );
    // A removed film is only kept within its source's terms: nobody sees it change, and it
    // keeps its ids, so it never takes in a Title of the Library that holds a new one.
    let removed = record.removed_at.is_some();
    // Taken before merge_holders: a holder's merge logs its own Event.
    let after = record.title();
    let change = (!removed)
        .then(|| refresh_change(&shown, &after, says))
        .flatten();
    let tagged = if removed || says == Says::Rename {
        Vec::new()
    } else {
        tags_changed(&shown, &after, &too_long(&runs))
    };
    let (mut logged, moved) = if removed {
        record.ids = before;
        write_title(transaction, &record)?;
        (Vec::new(), Vec::new())
    } else {
        merge_holders(transaction, &mut record, &before)?
    };
    if let Some(change) = change {
        logged.push(event_log::append(
            transaction,
            &Event::TitleMetadataRefreshed {
                by: None,
                title: record.title(),
                change,
            },
        )?);
    }
    if !tagged.is_empty() {
        // Not the Tags a merge brought: no Automation gave those.
        let after = Title {
            ids: record.ids.clone(),
            ..after
        };
        let event = automation::tags_updated(&runs, &shown, after, &tagged);
        logged.push(event_log::append(transaction, &event)?);
    }
    // No Want: no Scope takes the new Parts.
    let unwanted = Scope::nothing();
    let scope = want.as_ref().map_or(&unwanted, |want| &want.scope);
    let files = cleanup::seasons_of_files(transaction, title_id)?;
    let refreshed = merge_parts(transaction, title_id, scope, metadata, announced, today)?;
    cleanup::moved(transaction, title_id, &files)?;
    // A canceled Want leaves moved Parts as they are.
    if let Some(want) = want.as_ref().filter(|want| !want.scope.is_empty()) {
        settle_moved(transaction, &moved, &want.scope, metadata, today)?;
    }
    let want_id = want.as_ref().map(|want| &want.id);
    logged.extend(warn_unlisted(transaction, title_id, want_id, &refreshed)?);
    Ok((refreshed, logged))
}

/// What a refresh logs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Says {
    /// Name and poster, and the Tags in a `title.tags_updated` of the Automations' own.
    All,
    /// Under a match or merge, whose own Event stands for the Tags and poster.
    Rename,
}

/// What a refresh changed that a person sees, as `title.metadata_refreshed` says it: `renamed from
/// <old> · new poster`; `None` when nothing.
fn refresh_change(before: &Title, after: &Title, says: Says) -> Option<String> {
    let mut said = Vec::new();
    if before.name != after.name {
        said.push(format!("renamed from {}", before.name));
    }
    if says == Says::All && before.poster != after.poster {
        said.push("new poster".into());
    }
    (!said.is_empty()).then(|| said.join(" · "))
}

/// `tagged <new>`, `untagged <gone>` and `not added <too long>: at most 40 characters`, each only
/// when some are; nothing when no Tag changed, so a Tag left out at every run makes no Event of
/// its own.
pub(crate) fn tags_changed(before: &Title, after: &Title, too_long: &BTreeSet<Tag>) -> Vec<String> {
    let joined = |tags: Vec<&Tag>| {
        let tags: Vec<_> = tags.into_iter().map(Tag::as_str).collect();
        tags.join(", ")
    };
    let listed = |of: &Title, not_in: &Title| {
        let tags = of.tags.iter().filter(|tag| !not_in.tags.contains(tag));
        joined(tags.collect())
    };
    let mut said: Vec<String> = [
        ("tagged", listed(after, before)),
        ("untagged", listed(before, after)),
    ]
    .into_iter()
    .filter(|(_, tags)| !tags.is_empty())
    .map(|(verb, tags)| format!("{verb} {tags}"))
    .collect();
    if !said.is_empty() && !too_long.is_empty() {
        let tags = joined(too_long.iter().collect());
        said.push(format!(
            "not added {tags}: at most {} characters",
            Tag::MAX_CHARS
        ));
    }
    said
}

/// Fills a Title a scan adopted, which has no Want, from the metadata source: its name,
/// year, ids, poster, aliases and Tags, and its Parts as a refresh adds them, so what is not
/// on disk is `skipped`. Publishes `title.match_updated`. When the entry is another Title's, the
/// adopted one is merged into it, and that Title comes back with the Parts the refresh added;
/// when merging could lose something, the match is refused and the adopted one gets a
/// `not_merged` naming that Title.
pub fn match_adopted(
    connection: &mut Connection,
    bus: &EventBus,
    title_id: &TitleId,
    metadata: &TitleMetadata,
    namesakes: Option<Namesakes>,
    today: &str,
    by: Option<&str>,
) -> Result<MatchedAdopted, StoreError> {
    let transaction = connection.transaction()?;
    let (matched, logged) =
        match_adopted_in(&transaction, title_id, metadata, namesakes, today, by)?;
    transaction.commit()?;
    publish(bus, logged);
    matched
}

/// The Title an adopted one is now, and what the refresh of one it joined added.
pub type MatchedAdopted = (Title, Option<Vec<PartId>>);

/// [`match_adopted`] in the caller's transaction, with the Events to publish after commit. The
/// inner refusal leaves a `not_merged` Warning to commit.
pub fn match_adopted_in(
    transaction: &Connection,
    title_id: &TitleId,
    metadata: &TitleMetadata,
    namesakes: Option<Namesakes>,
    today: &str,
    by: Option<&str>,
) -> Result<(Result<MatchedAdopted, StoreError>, Vec<LoggedEvent>), StoreError> {
    if held_by(transaction, title_id, None)?.is_some() {
        return Err(StoreError::Conflict(format!(
            "title {title_id} has a want; title_update's match_ids matches it"
        )));
    }
    let mut record = read_title(transaction, title_id)?;
    if let Some((held, matched)) = joins(transaction, &record, metadata, namesakes)? {
        let reason = match matched {
            Ok(adopted) => {
                let (title, added, logged) =
                    join(transaction, held, &adopted, metadata, today, by)?;
                return Ok((Ok((title, Some(added))), logged));
            }
            Err(reason) => reason,
        };
        let logged = raise_not_merged(transaction, &record, &held, &reason)?;
        let refusal = already_this(&held, metadata, Some(&reason.1));
        return Ok((Err(refusal), logged.into_iter().collect()));
    }
    refuse_match(transaction, &record, metadata, SameBy::placed(namesakes))?;
    record.year = metadata.year.or(record.year);
    let (_, mut logged) = take_match(
        transaction,
        record,
        metadata,
        namesakes,
        today,
        by.is_some(),
    )?;
    let (title, changed) = log_matched(transaction, title_id, by, matched_change(namesakes))?;
    logged.extend(changed);
    Ok((Ok((title, None)), logged))
}

/// Why two Titles stay two: its constant and its words.
type Apart = (KeptApart, String);

/// The Title an adopted one's match names, and the adopted one as matched, or why not.
type MatchTarget = (TitleRecord, Result<TitleRecord, Apart>);

/// The Title `metadata` names, with `adopted` as matched to it when it merges in under
/// [`kept_apart_by`]'s rule, or else that rule's reason. Its source may never give
/// the id `adopted` holds, so no refresh of the other would merge them. `None` leaves the
/// refusal to [`refuse_match`].
fn joins(
    transaction: &Connection,
    adopted: &TitleRecord,
    metadata: &TitleMetadata,
    namesakes: Option<Namesakes>,
) -> Result<Option<MatchTarget>, StoreError> {
    if adopted.kind.is_show() != metadata.kind.is_show() {
        return Ok(None);
    }
    let Some(same) = named_holder(transaction, adopted, metadata, SameBy::placed(namesakes))?
    else {
        return Ok(None);
    };
    let held = read_title(transaction, &same)?;
    // `refresh_in` refuses a Want not matched yet; `refuse_match` names the Title instead.
    let unmatched = match held_by(transaction, &held.id, None)? {
        Some(want_id) => !get(transaction, &want_id)?.matched,
        None => false,
    };
    let mut matched = adopted.clone();
    fill_in(&mut matched, metadata);
    // A removed Title's files are left alone; joining would hide these too. No Warning
    // names a removed Title.
    if unmatched || held.removed_at.is_some() {
        return Ok(None);
    }
    let apart = kept_apart_by(transaction, &held, &matched)?;
    Ok(Some((held, apart.map_or(Ok(matched), Err))))
}

/// Merges `adopted` into `held`, and refreshes `held` from the entry they share. Returns
/// `held` as it now is, the Parts the refresh added, and the Events to publish after commit.
fn join(
    transaction: &Connection,
    mut held: TitleRecord,
    adopted: &TitleRecord,
    metadata: &TitleMetadata,
    today: &str,
    by: Option<&str>,
) -> Result<(Title, Vec<PartId>, Vec<LoggedEvent>), StoreError> {
    let mut logged = warning::close_not_merged_of(transaction, &adopted.id)?;
    let moved = merge(transaction, &mut held, adopted)?;
    write_title(transaction, &held)?;
    let (refreshed, refresh_logged) = refresh_in(
        transaction,
        &held.id,
        metadata,
        Announced::Later,
        Says::Rename,
        today,
        by.is_some(),
    )?;
    logged.extend(refresh_logged);
    if let Some(want_id) = held_by(transaction, &held.id, None)? {
        let want = get(transaction, &want_id)?;
        if !want.scope.is_empty() {
            settle_moved(transaction, &moved, &want.scope, metadata, today)?;
        }
    }
    logged.extend(fulfill(transaction, &held.id)?);
    let change = format!("merged {}", name_and_year(&adopted.name, adopted.year));
    let (title, changed) = log_matched(transaction, &held.id, by, change)?;
    logged.extend(changed);
    Ok((title, refreshed.added, logged))
}

/// Matches a matched Title to another entry of the source, as a person picked it: its
/// name, year, ids, poster, aliases and Tags follow the new entry, and its Parts are read
/// against the new entry's by season and number, so each file stays on its Part. A Part
/// with a file the entry does not list is named by a `parts_unlisted` Warning; one with
/// none is skipped. Its Want, Profile, Media path and folder stay; its Want's `matched_at`
/// moves to now, and its Parts are searched again at once. Refused while a Part is
/// searching, downloading or processing, since that Job was judged against the old entry.
/// Runs in the caller's transaction; the Events are to publish after commit.
pub fn rematch(
    transaction: &Connection,
    title_id: &TitleId,
    metadata: &TitleMetadata,
    today: &str,
    by: Option<&str>,
) -> Result<(Refreshed, Vec<LoggedEvent>), StoreError> {
    let mut record = read_title(transaction, title_id)?;
    // An unmatched Want is refused by `refresh_in`, rolling this back.
    if record.ids.is_empty() {
        return Err(StoreError::Conflict(format!(
            "title {title_id} is not matched yet; title_update's match_ids matches it"
        )));
    }
    // By ids alone: a namesake has the same name, and a show's year may be missing.
    if record.ids.shares_any(&metadata.ids) {
        return Err(StoreError::Conflict(format!(
            "{} is matched to this {} already",
            record.name, metadata.kind
        )));
    }
    let fetching = [
        PartState::Searching,
        PartState::Downloading,
        PartState::Processing,
    ];
    let before = parts(transaction, title_id)?;
    if before.iter().any(|part| fetching.contains(&part.state)) {
        return Err(StoreError::Conflict(format!(
            "{} has a download under way; cancel it or wait",
            record.name
        )));
    }
    refuse_match(transaction, &record, metadata, SameBy::IdOrName)?;
    let was = name_and_year(&record.name, record.year);
    record.year = metadata.year;
    record.ids = metadata.ids.clone();
    record.poster = None;
    record.orders.clear();
    // The old entry's: a List that has the new one notes it at its next reading.
    record.lists.clear();
    // What the old entry listed, or a person kept, says nothing of the new one.
    for part in &before {
        let mut part = read_part(transaction, &part.id)?;
        if part.listed || part.unlisted_kept {
            part.listed = false;
            part.unlisted_kept = false;
            write_part(transaction, &part)?;
        }
    }
    let subject = warning::Subject::Title(title_id.clone());
    let mut logged = warning::open_about(transaction, &subject, WarningKind::PartsUnlisted)?
        .iter()
        .map(|open| warning::close(transaction, &open.id))
        .collect::<Result<Vec<_>, _>>()?;
    // No namesakes: those placed the old entry; the folder keeps its name either way.
    let (refreshed, refresh_logged) =
        take_match(transaction, record, metadata, None, today, by.is_some())?;
    logged.extend(refresh_logged);
    for part in parts(transaction, title_id)? {
        let stale = part.season.is_some()
            && part.number.is_some()
            && part.state != PartState::Skipped
            && !read_part(transaction, &part.id)?.listed
            && !has_file(transaction, &part.id)?;
        if stale {
            set_part_state(transaction, &part.id, PartState::Skipped)?;
        }
    }
    // The old entry's searches found the old entry's Releases: the new one is searched
    // at once, as a new Want is.
    for part in parts(transaction, title_id)? {
        let mut record = read_part(transaction, &part.id)?;
        record.searched_at = None;
        record.asked |= part.state == PartState::Missing;
        write_part(transaction, &record)?;
    }
    // So the old entry's last Job keeps its place in History: no later one folds into it.
    if let Some(want) = of_title(transaction, title_id)? {
        let mut want = read_want(transaction, &want.id)?;
        want.matched_at = Some(date::timestamp(date::now_seconds()));
        write_want(transaction, &want)?;
    }
    logged.extend(fulfill(transaction, title_id)?);
    let (_, changed) = log_matched(
        transaction,
        title_id,
        by,
        format!("matched again, was {was}"),
    )?;
    logged.extend(changed);
    Ok((refreshed, logged))
}

/// What refuses a match in [`match_adopted`] and [`rematch`]: the other Kind, or an entry
/// another Title already is. Called before the caller's first write.
fn refuse_match(
    transaction: &Connection,
    record: &TitleRecord,
    metadata: &TitleMetadata,
    same_by: SameBy,
) -> Result<(), StoreError> {
    if record.kind.is_show() != metadata.kind.is_show() {
        return Err(StoreError::Conflict(format!(
            "{} is a {}, the match a {}",
            name_and_year(&record.name, record.year),
            record.kind,
            metadata.kind
        )));
    }
    if let Some(same) = named_holder(transaction, record, metadata, same_by)? {
        let same = read_title(transaction, &same)?;
        return Err(already_this(&same, metadata, None));
    }
    Ok(())
}

/// The refusal of a match naming `same`, which already is the entry `metadata` names: by its
/// name, as a person knows it.
fn already_this(same: &TitleRecord, metadata: &TitleMetadata, reason: Option<&str>) -> StoreError {
    let reason = reason
        .map(|reason| format!(": {reason}"))
        .unwrap_or_default();
    StoreError::Conflict(format!(
        "{} is this {} already{reason}",
        name_and_year(&same.name, same.year),
        metadata.kind
    ))
}

/// Another Title that already is the entry `metadata` names.
fn named_holder(
    transaction: &Connection,
    record: &TitleRecord,
    metadata: &TitleMetadata,
    same_by: SameBy,
) -> Result<Option<TitleId>, StoreError> {
    let named = Named {
        kind: metadata.kind,
        name: &metadata.name,
        year: metadata.year,
        ids: &metadata.ids,
    };
    find_title(transaction, &named, Some(&record.id), same_by)
}

/// The match step [`match_adopted`] and [`rematch`] share, after [`refuse_match`]: gives
/// `record` the entry and refreshes it. Year and ids are the caller's.
fn take_match(
    transaction: &Connection,
    mut record: TitleRecord,
    metadata: &TitleMetadata,
    namesakes: Option<Namesakes>,
    today: &str,
    picked: bool,
) -> Result<(Refreshed, Vec<LoggedEvent>), StoreError> {
    let title_id = record.id.clone();
    record.name.clone_from(&metadata.name);
    record.kind = metadata.kind;
    record.needs_pick = false;
    // A wrong entry's names would match its releases; the refresh adds the source's.
    record.aliases.clear();
    record.language_names.clear();
    record.namesakes = namesakes;
    write_title(transaction, &record)?;
    cleanup::unmark_all(transaction, &title_id)?;
    refresh_in(
        transaction,
        &title_id,
        metadata,
        Announced::Before,
        Says::Rename,
        today,
        picked,
    )
}

/// The Title as matched, and its `title.match_updated` to publish after commit. A match a person or
/// agent picked fires `title.identified`.
fn log_matched(
    transaction: &Connection,
    title_id: &TitleId,
    by: Option<&str>,
    change: String,
) -> Result<(Title, Vec<LoggedEvent>), StoreError> {
    let mut logged = vec![event_log::append(
        transaction,
        &Event::TitleMatchUpdated {
            by: by.map(str::to_owned),
            title: title(transaction, title_id)?,
            change,
        },
    )?];
    if by.is_some() {
        let ran = automation::fire(transaction, Trigger::TitleIdentified, title_id, None)?;
        logged.extend(ran);
    }
    Ok((title(transaction, title_id)?, logged))
}

fn matched_change(namesakes: Option<Namesakes>) -> String {
    match namesakes {
        Some(Namesakes { place, of }) if of > 1 => {
            format!("matched: {place} of {of} with this name and year")
        }
        _ => "matched".into(),
    }
}

/// Marks a Title a scan adopted as needing a match, in the caller's transaction, and logs
/// `title.match_updated` to publish after commit; nothing when it already was or has a Want by
/// now.
pub fn mark_adopted_needs_pick_in(
    transaction: &Connection,
    title_id: &TitleId,
    by: Option<&str>,
) -> Result<Option<LoggedEvent>, StoreError> {
    let Some(mut record) = read_title_if_any(transaction, title_id)? else {
        return Ok(None);
    };
    if record.needs_pick || held_by(transaction, title_id, None)?.is_some() {
        return Ok(None);
    }
    record.needs_pick = true;
    write_title(transaction, &record)?;
    let title = record.title();
    Ok(Some(event_log::append(
        transaction,
        &Event::TitleMatchUpdated {
            by: by.map(str::to_owned),
            title,
            change: "needs a match".into(),
        },
    )?))
}

/// In the Library with a file on disk. Macros, not consts, so `concat!` can build on them.
macro_rules! in_library {
    () => {
        "json_extract(title.body, '$.removed_at') IS NULL
         AND EXISTS (SELECT 1 FROM part CROSS JOIN media_file ON media_file.part_id = part.id
             WHERE part.title_id = title.id
             AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(media_file.body, '$.gone_at') IS NULL)"
    };
}
pub(crate) use in_library;

macro_rules! in_library_unwanted {
    () => {
        concat!(
            in_library!(),
            " AND NOT EXISTS (SELECT 1 FROM want WHERE want.title_id = title.id)"
        )
    };
}

/// The Title, `title` its row, has an id from some metadata source.
macro_rules! has_id {
    () => {
        "(json_extract(title.body, '$.ids.tmdb_id') IS NOT NULL
             OR json_extract(title.body, '$.ids.imdb_id') IS NOT NULL
             OR json_extract(title.body, '$.ids.tvdb_id') IS NOT NULL)"
    };
}

/// [`TitleRecord::matched`], `title` its row.
macro_rules! matched_title {
    () => {
        concat!(
            "(json_extract(title.body, '$.metadata_at') IS NOT NULL AND ",
            has_id!(),
            ")"
        )
    };
}

/// [`WantRecord::matched`], `want` its row and `title` its Title's.
macro_rules! matched_want {
    () => {
        concat!(
            "(json_extract(want.body, '$.matched_at') IS NOT NULL AND ",
            $crate::want::has_id!(),
            ")"
        )
    };
}
pub(crate) use has_id;
pub(crate) use matched_want;

/// [`matched_want`], for other crates' queries.
pub const MATCHED_WANT: &str = matched_want!();

/// A Title not removed and not matched: its Want's match decides, else its own. Reads
/// `title` and `want` LEFT JOINed on the Title.
pub const UNMATCHED_TITLE: &str = concat!(
    "json_extract(title.body, '$.removed_at') IS NULL AND (want.id IS NOT NULL AND NOT ",
    matched_want!(),
    " OR want.id IS NULL AND NOT ",
    matched_title!(),
    ")"
);

/// A file of the Title went from disk; Gone when not also [`IN_LIBRARY`].
const GONE_FILE: &str =
    "EXISTS (SELECT 1 FROM part CROSS JOIN media_file ON media_file.part_id = part.id
     WHERE part.title_id = title.id
     AND json_extract(media_file.body, '$.replaced_by') IS NULL
     AND json_extract(media_file.body, '$.gone_at') IS NOT NULL)";

/// A removed Title's files on disk, one per path however many Parts it holds: live, or gone
/// and listed `removed` by a scan since, as its file is back. 0 for any other Title.
/// `media_file::of_removed` decides that listing, per path; a gone row counted here can still
/// fail `adopt_kept`'s still-its-file check. `'removed'` is `Unmatchable::Removed`'s word.
const KEPT_FILES: &str = "CASE WHEN json_extract(title.body, '$.removed_at') IS NULL THEN 0
     ELSE (SELECT COUNT(DISTINCT media_file.media_path_id || '/' || media_file.path)
         FROM part CROSS JOIN media_file ON media_file.part_id = part.id
         WHERE part.title_id = title.id
         AND json_extract(media_file.body, '$.replaced_by') IS NULL
         AND (json_extract(media_file.body, '$.gone_at') IS NULL
             OR EXISTS (SELECT 1 FROM library_unmatched
                 WHERE library_unmatched.media_path_id = media_file.media_path_id
                 AND library_unmatched.path = media_file.path
                 AND json_extract(library_unmatched.body, '$.reason') = 'removed'))) END";

/// In the Library with a file on disk: what `title_list` and the gauges call held.
pub const IN_LIBRARY: &str = in_library!();

/// In the Library with a file on disk, and no Want.
const IN_LIBRARY_UNWANTED: &str = in_library_unwanted!();

const MATCHED_TITLE: &str = matched_title!();

/// Titles a scan adopted that no metadata source has filled in: [`IN_LIBRARY_UNWANTED`]
/// not [`TitleRecord::matched`], whose match is the worker's other loop.
const ADOPTED_UNMATCHED: &str = concat!("NOT ", matched_title!(), " AND ", in_library_unwanted!());

/// Gives a Title with no Want, or a canceled one, its Want over what it holds whole, under
/// `profile_id`; a show's `future` is `follow`. A canceled Want is asked again, not made anew:
/// it is the Title's one for life (1.4). A new one's `title.requested` is to publish after commit.
/// `None` when that is nothing, as when all of it is marked for cleanup: an empty Scope would read
/// Canceled.
pub fn ask_held_in(
    transaction: &Connection,
    id: &TitleId,
    profile_id: &ProfileId,
    follow: bool,
    by: Option<String>,
) -> Result<Option<(WantId, Vec<LoggedEvent>)>, StoreError> {
    let now = date::timestamp(date::now_seconds());
    let mut title = read_title(transaction, id)?;
    let listed = parts(transaction, id)?;
    let marked = cleanup::marked_of(transaction, id)?;
    let held = |part: &Part| part.state == PartState::Available && !marked(part.season);
    if !listed.iter().any(held) {
        return Ok(None);
    }
    let scope = held_scope(&title, &listed, follow, held);
    if scope.is_empty() {
        return Ok(None);
    }
    title.profile_id = Some(profile_id.clone());
    write_title(transaction, &title)?;
    let canceled = held_by(transaction, id, None)?;
    let mut record = match &canceled {
        Some(want_id) => {
            if !read_want(transaction, want_id)?.scope().is_empty() {
                return Err(StoreError::Conflict(format!(
                    "{} is asked for already",
                    title.name
                )));
            }
            set_scope(
                transaction,
                want_id,
                &scope,
                &date::today(),
                (Moves::Both, &[]),
            )?;
            WantRecord {
                held_scope: true,
                done_at: None,
                ..read_want(transaction, want_id)?
            }
        }
        None => WantRecord {
            held_scope: true,
            ..WantRecord::new(id.clone(), &scope, Some(now.clone()))
        },
    };
    write_want(transaction, &record)?;
    let mut want = get(transaction, &record.id)?;
    if reads_done(transaction, &want)? {
        record.done_at = Some(now);
        write_want(transaction, &record)?;
        want = get(transaction, &record.id)?;
    }
    if canceled.is_some() {
        return Ok(Some((record.id, Vec::new())));
    }
    let logged = event_log::append(transaction, &Event::TitleRequested { by, want })?;
    Ok(Some((record.id, vec![logged])))
}

/// A film, or the seasons of a show whose every listed Part is `held`, which its new episodes
/// join when `future`. A show not matched lists only what a scan found, so none is known whole.
pub(crate) fn held_scope(
    title: &TitleRecord,
    listed: &[Part],
    future: bool,
    held: impl Fn(&Part) -> bool,
) -> Scope {
    if !title.kind.is_show() {
        return Scope {
            selection: Selection::All,
            future: false,
            specials: false,
        };
    }
    let whole = if title.ids.is_empty() {
        BTreeSet::new()
    } else {
        whole_seasons(listed, future, &date::today(), held)
    };
    Scope::seasons(whole, future)
}

/// What importing a Title's files asks for: the film, or each season of the Parts `held`, whole,
/// specials like any other, and with `new_episodes` what is announced later. Episodes a
/// scan named by air date or Absolute number have no season yet: [`WantRecord::imported`] says
/// what the match does.
pub fn imported_scope(title: &Title, held: &[Part], new_episodes: bool) -> Scope {
    let selection = if title.kind.is_show() {
        Selection::Chosen {
            seasons: held.iter().filter_map(|part| part.season).collect(),
            seasonless: held.iter().any(|part| part.season.is_none()),
        }
    } else {
        Selection::All
    };
    Scope {
        selection,
        future: new_episodes && title.kind.is_show(),
        specials: false,
    }
}

/// The live files of the Title's Parts with no season.
fn seasonless_files(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Vec<MediaFileId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT media_file.id FROM part CROSS JOIN media_file ON media_file.part_id = part.id
         WHERE part.title_id = ?1 AND json_extract(part.body, '$.season') IS NULL
         AND json_extract(media_file.body, '$.replaced_by') IS NULL
         AND json_extract(media_file.body, '$.gone_at') IS NULL",
    )?;
    let ids = statement.query_map([title_id], |row| row.get(0))?;
    Ok(ids.collect::<Result<_, _>>()?)
}

/// The Title's Parts that hold `files`.
fn parts_of_files(
    connection: &Connection,
    title_id: &TitleId,
    files: &[MediaFileId],
) -> Result<Vec<Part>, StoreError> {
    let mut statement = connection
        .prepare("SELECT part_id FROM media_file WHERE id IN (SELECT value FROM json_each(?1))")?;
    let ids = statement.query_map([serde_json::to_string(files)?], |row| row.get(0))?;
    let ids: HashSet<PartId> = ids.collect::<Result<_, _>>()?;
    let mut holding = parts(connection, title_id)?;
    holding.retain(|part| ids.contains(&part.id));
    Ok(holding)
}

/// What asking for `parts` of a Title asks for: the film, or those Parts' whole seasons.
pub(crate) fn asked_scope(kind: Kind, parts: &[Part]) -> Scope {
    if kind.is_show() {
        Scope::seasons(parts.iter().filter_map(|part| part.season).collect(), false)
    } else {
        Scope {
            future: false,
            ..Scope::default()
        }
    }
}

/// A Title whose first metadata Bowerbird still looks for on its own: not matched, not removed or
/// canceled, and not waiting for a person's pick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToLookUp {
    pub title_id: TitleId,
    /// None for a Title a scan adopted.
    pub want_id: Option<WantId>,
    /// A scan or an Import brought it, among many: nobody asked for this one by itself.
    pub in_bulk: bool,
    /// Asked for since its look-up was last queued: due now, whatever that one came to.
    pub asked: bool,
}

/// Every [`ToLookUp`], or `only` this Title: Wants first, then what scans adopted, each oldest
/// first.
pub fn to_look_up(
    connection: &Connection,
    only: Option<&TitleId>,
) -> Result<Vec<ToLookUp>, StoreError> {
    let mut titles = wants_to_look_up(connection, only)?;
    let this = only.map_or("", |_| " AND title.id = ?1");
    titles.extend(look_ups(
        connection,
        &format!(
            "SELECT title.id, NULL, 1, 0 FROM title WHERE {ADOPTED_UNMATCHED}
                 AND json_extract(title.body, '$.needs_pick') = 0{this} ORDER BY title.id"
        ),
        only,
    )?);
    Ok(titles)
}

/// [`to_look_up`], of Titles with a Want.
pub fn wants_to_look_up(
    connection: &Connection,
    only: Option<&TitleId>,
) -> Result<Vec<ToLookUp>, StoreError> {
    let this = only.map_or("", |_| " AND title.id = ?1");
    let waiting = concat!(
        "NOT ",
        matched_want!(),
        " AND json_extract(title.body, '$.needs_pick') = 0 AND ",
        open_want!()
    );
    look_ups(
        connection,
        &format!(
            "SELECT title.id, want.id, coalesce(json_extract(want.body, '$.imported'), 0)
                     AND NOT coalesce(json_extract(want.body, '$.from_disk'), 0)
                     AND NOT coalesce(json_extract(want.body, '$.import_asked'), 0),
                 coalesce(json_extract(want.body, '$.look_up_asked'), 0)
             FROM want JOIN title ON title.id = want.title_id WHERE {waiting}{this}
             ORDER BY want.id"
        ),
        only,
    )
}

fn look_ups(
    connection: &Connection,
    sql: &str,
    only: Option<&TitleId>,
) -> Result<Vec<ToLookUp>, StoreError> {
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map(rusqlite::params_from_iter(only), |row| {
        Ok(ToLookUp {
            title_id: row.get(0)?,
            want_id: row.get(1)?,
            in_bulk: row.get(2)?,
            asked: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// How far the worker has come with Titles a scan adopted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdoptedProgress {
    /// Still without metadata, those that need a pick included.
    pub waiting: u32,
    pub needs_pick: u32,
    /// In the Library with metadata and no Want, however it got there: a scan's Title
    /// matched since, or a canceled Want's. Not how many a scan adopted were matched.
    pub library_matched: u32,
}

pub fn adopted_progress(connection: &Connection) -> Result<AdoptedProgress, StoreError> {
    Ok(connection.query_row(
        &format!(
            "SELECT coalesce(sum({ADOPTED_UNMATCHED}), 0),
                 coalesce(sum(({ADOPTED_UNMATCHED})
                     AND json_extract(title.body, '$.needs_pick')), 0),
                 coalesce(sum({MATCHED_TITLE} AND {IN_LIBRARY_UNWANTED}), 0)
             FROM title"
        ),
        [],
        |row| {
            Ok(AdoptedProgress {
                waiting: row.get(0)?,
                needs_pick: row.get(1)?,
                library_matched: row.get(2)?,
            })
        },
    )?)
}

/// How many Wants are not matched and not canceled.
pub fn wants_waiting(connection: &Connection) -> Result<u32, StoreError> {
    Ok(connection.query_row(
        concat!(
            "SELECT count(*) FROM want JOIN title ON title.id = want.title_id WHERE NOT ",
            matched_want!(),
            " AND ",
            crate::want::open_want!()
        ),
        [],
        |row| row.get(0),
    )?)
}

/// Whether a scan adopted the Title and it is not matched, needing a match or not.
pub fn is_adopted_unmatched(connection: &Connection, id: &TitleId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM title WHERE title.id = ?1 AND {ADOPTED_UNMATCHED})"),
        [id],
        |row| row.get(0),
    )?)
}

/// Adds the metadata's Parts the Title lacks, under `scope`, and brings the release dates
/// of those it has up to date, never their state: a Part may be mid-Job or in the
/// Library. A seasonless Part a scan adopted by air date or Absolute number gets the
/// metadata's season and number, so its media file stays with it. `redated` lists those
/// too.
fn merge_parts(
    connection: &Connection,
    title_id: &TitleId,
    scope: &Scope,
    metadata: &TitleMetadata,
    announced: Announced,
    today: &str,
) -> Result<Refreshed, StoreError> {
    let existing = parts(connection, title_id)?;
    let announced = announced.given(metadata.kind, existing.is_empty());
    let absolutes = AbsoluteNumbers::from_metadata(&metadata.parts);
    let mut taken = HashSet::new();
    let mut refreshed = Refreshed::default();
    let marked = cleanup::marked_of(connection, title_id)?;
    for part in &metadata.parts {
        let absolute = absolutes.of(part.season, part.number);
        let same_number = |p: &&Part| (p.season, p.number) == (part.season, part.number);
        let seasonless =
            |p: &&Part| p.season.is_none() && seasonless_is(p, absolute, &part.release_dates.air);
        let free = |p: &&Part| !taken.contains(&p.id);
        let same = existing
            .iter()
            .filter(free)
            .find(same_number)
            .or_else(|| existing.iter().filter(free).find(seasonless));
        let Some(known) = same else {
            refreshed.added.push(add_part(
                connection,
                title_id,
                scope,
                part,
                &metadata.parts,
                ReleaseDates::film_year(metadata.kind, metadata.year),
                // `future` takes none of a season marked for cleanup.
                if marked(part.season) {
                    Announced::Before
                } else {
                    announced
                },
                today,
            )?);
            continue;
        };
        taken.insert(known.id.clone());
        if (known.season, known.number) == (part.season, part.number)
            && known.release_dates == part.release_dates
        {
            continue;
        }
        let mut record = read_part(connection, &known.id)?;
        record.part.season = part.season;
        record.part.number = part.number;
        record.part.release_dates = part.release_dates.clone();
        write_part(connection, &record)?;
        refreshed.redated.push(known.id.clone());
    }
    set_part_details(connection, title_id, &metadata.parts)?;
    // Numbered only: a seasonless Part a scan adopted waits for a match, not a person.
    let numbered = existing
        .iter()
        .filter(|part| part.season.is_some() && part.number.is_some());
    for part in numbered.filter(|part| !taken.contains(&part.id)) {
        if has_file(connection, &part.id)? && !read_part(connection, &part.id)?.unlisted_kept {
            refreshed.unlisted.push(part.id.clone());
        }
    }
    let mut unlisted = Vec::new();
    for id in refreshed.unlisted {
        if give_to_listed(connection, title_id, &id, metadata)? {
            refreshed.emptied.push(id);
        } else {
            unlisted.push(id);
        }
    }
    refreshed.unlisted = unlisted;
    Ok(refreshed)
}

/// Whether the show holds a special that `listed` has no number for and a refresh would ask
/// a person about.
pub fn holds_unlisted_special(
    connection: &Connection,
    title_id: &TitleId,
    listed: &[PartMetadata],
) -> Result<bool, StoreError> {
    for part in parts(connection, title_id)? {
        let unlisted = part.season == Some(0)
            && part.number.is_some()
            && !(listed.iter()).any(|l| (l.season, l.number) == (part.season, part.number));
        if unlisted
            && has_file(connection, &part.id)?
            && !read_part(connection, &part.id)?.unlisted_kept
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Gives an unlisted Part's files to the listed one [`other_order::episode_of`] reads them as.
/// `false`, with nothing changed, when it reads none, that one has
/// a file already, or a Job works on either.
fn give_to_listed(
    connection: &Connection,
    title_id: &TitleId,
    id: &PartId,
    metadata: &TitleMetadata,
) -> Result<bool, StoreError> {
    let from = part(connection, id)?;
    let (Some(season), Some(number)) = (from.season, from.number) else {
        return Ok(false);
    };
    let live = "SELECT media_path_id, path FROM media_file WHERE part_id = ?1
         AND json_extract(body, '$.replaced_by') IS NULL
         AND json_extract(body, '$.gone_at') IS NULL";
    let paths: Vec<String> = connection
        .prepare(live)?
        .query_map([id], |row| row.get(1))?
        .collect::<Result<_, _>>()?;
    let at = PartNumber { season, number };
    let Some(listed) = other_order::episode_of(metadata, at, &paths) else {
        return Ok(false);
    };
    let Some(to) = (parts(connection, title_id)?.into_iter())
        .find(|part| (part.season, part.number) == (listed.season, listed.number))
    else {
        return Ok(false);
    };
    let busy = [
        PartState::Searching,
        PartState::Downloading,
        PartState::Processing,
    ];
    if busy.contains(&from.state) || busy.contains(&to.state) || has_file(connection, &to.id)? {
        return Ok(false);
    }
    // A gone or replaced row at the same path would break the path's uniqueness. This writes
    // the library area's table, as `merge` does.
    connection.execute(
        &format!("DELETE FROM media_file WHERE part_id = ?2 AND (media_path_id, path) IN ({live})"),
        (id, &to.id),
    )?;
    connection.execute(
        "UPDATE media_file SET part_id = ?2, body = json_set(body, '$.part_id', ?2)
         WHERE part_id = ?1",
        (id, &to.id),
    )?;
    hold_part(connection, &to.id, Announced::Before)?;
    let mut title = read_title(connection, title_id)?;
    let mut flagged = false;
    for parts in title.flags.values_mut() {
        if parts.remove(id) {
            parts.insert(to.id.clone());
            flagged = true;
        }
    }
    if flagged {
        write_title(connection, &title)?;
    }
    // Its history can name it for good.
    set_part_state(connection, id, PartState::Skipped)?;
    tracing::info!(%title_id, from = %format!("S{season:02}E{number:02}"),
        to = ?(listed.season, listed.number), "a file is numbered by another episode order");
    Ok(true)
}

/// Keeps the Title's one `parts_unlisted` Warning naming `unlisted`, in the caller's
/// transaction. A Part joining raises it anew; ones the source lists by now leave it in
/// place, the dismissal kept, and the last closes it. A source switch or renumbering must
/// not drop a held file's link without saying so.
fn warn_unlisted(
    connection: &Connection,
    title_id: &TitleId,
    want_id: Option<&WantId>,
    refreshed: &Refreshed,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let logged = warn_about(connection, title_id, want_id, &refreshed.unlisted)?;
    // Only now does no Warning name them.
    for id in &refreshed.emptied {
        delete_unnamed(connection, id)?;
    }
    Ok(logged)
}

fn warn_about(
    connection: &Connection,
    title_id: &TitleId,
    want_id: Option<&WantId>,
    unlisted: &[PartId],
) -> Result<Vec<LoggedEvent>, StoreError> {
    let subject = warning::Subject::Title(title_id.clone());
    let open = warning::open_about(connection, &subject, WarningKind::PartsUnlisted)?;
    let covers = |warning: &&bowerbird_core::Warning| {
        (unlisted.iter()).all(|id| warning.parts.iter().any(|part| &part.id == id))
    };
    if !unlisted.is_empty()
        && let Some(warning) = open.iter().find(covers)
    {
        if warning.parts.len() > unlisted.len() {
            let message = unlisted_message(connection, unlisted)?;
            warning::narrow(connection, &warning.id, unlisted.to_vec(), message)?;
        }
        return Ok(Vec::new());
    }
    let mut logged = (open.iter())
        .map(|warning| warning::close(connection, &warning.id))
        .collect::<Result<Vec<_>, _>>()?;
    if unlisted.is_empty() {
        return Ok(logged);
    }
    logged.push(warning::raise(
        connection,
        &warning::NewWarning {
            want_id: want_id.cloned(),
            part_ids: unlisted.to_vec(),
            // `warning::get` reads them from the Parts, for Warnings already stored too.
            paths: Vec::new(),
            ..warning::NewWarning::new(
                WarningKind::PartsUnlisted,
                subject,
                unlisted_message(connection, unlisted)?,
            )
        },
    )?);
    Ok(logged)
}

fn unlisted_message(connection: &Connection, unlisted: &[PartId]) -> Result<String, StoreError> {
    let mut never = Unlisted::default();
    let mut dropped = Unlisted::default();
    for id in unlisted {
        let record = read_part(connection, id)?;
        let group = if record.listed {
            &mut dropped
        } else {
            &mut never
        };
        group.add(connection, record.part)?;
    }
    Ok([
        never.said("the source does not list"),
        dropped.said("the source no longer lists"),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(". "))
}

/// A Part's files on disk: each one's Media path and its path there.
pub(crate) fn live_files(
    connection: &Connection,
    id: &PartId,
) -> Result<Vec<(String, String)>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT media_path_id, path FROM media_file WHERE part_id = ?1
             AND json_extract(body, '$.replaced_by') IS NULL
             AND json_extract(body, '$.gone_at') IS NULL
         ORDER BY path",
    )?;
    let rows = statement.query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Unlisted Parts of one wording, and the files holding them.
#[derive(Default)]
struct Unlisted {
    names: Vec<String>,
    files: BTreeSet<(String, String)>,
}

impl Unlisted {
    /// Names shown before the rest are counted: a show can hold hundreds.
    const SHOWN: usize = 10;

    fn add(&mut self, connection: &Connection, part: Part) -> Result<(), StoreError> {
        self.files.extend(live_files(connection, &part.id)?);
        self.names.push(match (part.season, part.number) {
            (Some(season), Some(number)) => format!("S{season:02}E{number:02}"),
            _ => part.name.unwrap_or_else(|| part.id.to_string()),
        });
        Ok(())
    }

    /// "2 files the source does not list: S00E300, S00E301", or nothing when empty.
    fn said(&self, verb: &str) -> Option<String> {
        if self.names.is_empty() {
            return None;
        }
        let files = match self.files.len() {
            1 => "1 file".to_owned(),
            n => format!("{n} files"),
        };
        let mut names = self.names[..self.names.len().min(Self::SHOWN)].join(", ");
        if let Some(more) = self.names.len().checked_sub(Self::SHOWN).filter(|n| *n > 0) {
            names.push_str(&format!(" and {more} more"));
        }
        Some(format!("{files} {verb}: {names}"))
    }
}

/// Matched shows still in the Library whose matched Want is open, or done with `future` on
/// so the show returning reopens it. A canceled Want, or a done one taking no new
/// episodes, waits for nothing a lookup could bring: with `future` off it is done only once
/// its seasons are closed (`Scope::closed`). Oldest first.
pub fn refreshed_shows(connection: &Connection) -> Result<Vec<Title>, StoreError> {
    titles_where(
        connection,
        concat!(
            "json_extract(title.body, '$.kind') != ?1
             AND json_extract(title.body, '$.removed_at') IS NULL
             AND EXISTS (SELECT 1 FROM want WHERE want.title_id = title.id AND ",
            matched_want!(),
            " AND (",
            open_want!(),
            " OR (",
            done_want!(),
            " AND coalesce(json_extract(want.body, '$.future'), 0) = 1)))
             ORDER BY title.id"
        ),
        [Kind::Film.as_str()],
    )
}

/// Drops the text a source described a Title with ([`DESCRIBED`]) once it is too old at `now`,
/// Unix seconds: past [`METADATA_LIMIT`] when every refresh since failed, and past
/// [`METADATA_UNREFRESHED_LIMIT`] for a removed show, which nothing refreshes. Name, year, ids,
/// Tags and Parts stay. So does `metadata_at`: one asked for again is due for a refresh at once. Answers how many.
///
/// A show in the Library keeps its status and Episode orders: they decide whether its Want is
/// done and which episodes a Release holds. TMDB gives no orders.
///
/// [`DESCRIBED`]: bowerbird_core::title::DESCRIBED
pub fn forget_described(connection: &Connection, now: i64) -> Result<u64, StoreError> {
    let records = title_records_where(
        connection,
        "json_extract(title.body, '$.metadata_at') IS NOT NULL",
        [],
    )?;
    let mut forgot = 0;
    for record in records {
        let removed_show = record.removed_at.is_some() && record.kind.is_show();
        let kept_for = if removed_show {
            METADATA_UNREFRESHED_LIMIT
        } else {
            METADATA_LIMIT
        };
        let at = record.metadata_at.as_deref().and_then(date::seconds);
        if at.is_none_or(|at| at >= now.saturating_sub(kept_for)) {
            continue;
        }
        // `title::DESCRIBED`'s fields, plus `facts` and `orders`.
        let mut named = TitleRecord {
            poster: None,
            aliases: Vec::new(),
            language_names: Vec::new(),
            show_type: None,
            genre: None,
            rating: None,
            facts: None,
            ..record.clone()
        };
        if record.removed_at.is_some() {
            named.status = None;
            named.orders = Vec::new();
        }
        if named != record {
            write_title(connection, &named)?;
            forgot += 1;
        }
    }
    Ok(forgot)
}

/// Every Title `metadata_refresh` looks up, with when a Metadata source last filled it in, Unix
/// seconds: those in the Library, and removed films, whose name, ids and dates TMDB's terms cap
/// the age of too. A removed show is not: its text is dropped instead ([`forget_described`]).
pub fn filled_titles(connection: &Connection) -> Result<Vec<(Title, i64)>, StoreError> {
    filled_where(connection, None)
}

/// The engine looked `id` up again at `now`, Unix seconds; `refreshed`, its facts are new.
pub fn set_looked_up(
    connection: &Connection,
    id: &TitleId,
    now: i64,
    refreshed: bool,
) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE title SET body = json_set(body, '$.looked_up_at', ?2,
             '$.metadata_at', CASE WHEN ?3 THEN ?2 ELSE json_extract(body, '$.metadata_at') END)
         WHERE id = ?1",
        params![id.as_str(), date::timestamp(now), refreshed],
    )?;
    Ok(())
}

/// When the engine last looked `id` up again, failed or not, Unix seconds.
pub fn looked_up_at(connection: &Connection, id: &TitleId) -> Result<Option<i64>, StoreError> {
    let at: Option<Option<String>> = connection
        .query_row(
            "SELECT json_extract(body, '$.looked_up_at') FROM title WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(at.flatten().as_deref().and_then(date::seconds))
}

/// `id`'s row of [`filled_titles`].
pub fn filled_title(
    connection: &Connection,
    id: &TitleId,
) -> Result<Option<(Title, i64)>, StoreError> {
    Ok(filled_where(connection, Some(id))?.pop())
}

fn filled_where(
    connection: &Connection,
    id: Option<&TitleId>,
) -> Result<Vec<(Title, i64)>, StoreError> {
    let records = title_records_where(
        connection,
        concat!(
            matched_title!(),
            " AND (json_extract(title.body, '$.removed_at') IS NULL
                 OR json_extract(title.body, '$.kind') = ?1)
              AND (?2 IS NULL OR title.id = ?2) ORDER BY title.id"
        ),
        (Kind::Film.as_str(), id.map(TitleId::as_str)),
    )?;
    Ok(records
        .into_iter()
        .filter_map(|record| {
            let at = date::seconds(record.metadata_at.as_deref()?)?;
            Some((record.title(), at))
        })
        .collect())
}

/// Makes every matched Title that is not removed due for a look-up, whatever its age.
pub fn make_refresh_due(connection: &Connection) -> Result<(), StoreError> {
    connection.execute(
        concat!(
            "UPDATE title SET body = json_set(body, '$.refresh_due', json('true')) WHERE ",
            matched_title!(),
            " AND json_extract(title.body, '$.removed_at') IS NULL"
        ),
        [],
    )?;
    Ok(())
}

/// The matched Titles due whatever their age: those of [`make_refresh_due`], and those with no
/// stored facts, which an older build filled or whose Kind changed.
pub fn due_at_any_age(connection: &Connection) -> Result<HashSet<TitleId>, StoreError> {
    let mut statement = connection.prepare(concat!(
        "SELECT title.id FROM title WHERE ",
        matched_title!(),
        " AND json_extract(title.body, '$.removed_at') IS NULL
          AND (json_type(title.body, '$.facts') IS NULL
               OR json_extract(title.body, '$.refresh_due'))"
    ))?;
    let ids = statement.query_map([], |row| row.get(0))?;
    Ok(ids.collect::<Result<_, _>>()?)
}

/// Adds one Part to the Title, `skipped` outside `scope`. Under [`Announced::Later`] the
/// Scope's `future` decides; under [`Announced::First`] its Selection or `future`.
/// `listed` is every Part the source lists; it and `film_year` are what [`part::out_day`] reads.
#[allow(
    clippy::too_many_arguments,
    reason = "the part, and what its out day reads"
)]
pub fn add_part(
    connection: &Connection,
    title_id: &TitleId,
    scope: &Scope,
    metadata: &PartMetadata,
    listed: &[PartMetadata],
    film_year: Option<u16>,
    announced: Announced,
    today: &str,
) -> Result<PartId, StoreError> {
    let part = Part {
        id: PartId::generate(),
        title_id: title_id.clone(),
        state: PartState::Skipped,
        season: metadata.season,
        number: metadata.number,
        name: metadata.name.clone(),
        release_dates: metadata.release_dates.clone(),
        absolute: metadata.absolute,
        tvdb_id: metadata.tvdb_id,
    };
    let out = part::is_out(metadata, listed, film_year, None, today);
    let state = scope.resolve(&part, announced, false, out);
    let record = PartRecord::new(Part { state, ..part });
    write_part(connection, &record)?;
    Ok(record.part.id)
}

/// Whether a change is only planned (rolled back, no Event) or applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Commit {
    Plan,
    Apply,
}

/// `scope` as a Want of `kind` keeps it: a film has nothing announced later, and its one
/// Part is all of it or, canceled, nothing.
fn fitted(kind: Kind, scope: &Scope) -> Result<Scope, StoreError> {
    if kind == Kind::Film && scope.selection != Selection::All && !scope.is_empty() {
        return Err(StoreError::Conflict(
            "a film is one part; its selection is \"all\"".into(),
        ));
    }
    Ok(Scope {
        future: scope.future && kind.is_show(),
        ..scope.clone()
    })
}

/// What a Scope change did, or would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rescoped {
    pub want: Want,
    pub unskipped: Vec<PartChange>,
    pub skipped: Vec<PartChange>,
    /// Nothing in the new Scope is missing and it cannot grow, so the Want is done.
    pub fulfilled: bool,
    /// False when the Want had this Scope and no Part moved: nothing is written or logged.
    pub changed: bool,
}

impl Rescoped {
    /// `3 parts skipped · 1 back`, or `scope changed` when no Part moved; null when
    /// nothing changed.
    pub fn change(&self) -> Option<String> {
        if !self.changed {
            return None;
        }
        let mut words = Vec::new();
        if !self.skipped.is_empty() {
            words.push(format!("{} parts skipped", self.skipped.len()));
        }
        if !self.unskipped.is_empty() {
            words.push(format!("{} back", self.unskipped.len()));
        }
        if words.is_empty() {
            words.push("scope changed".to_owned());
        }
        if self.fulfilled {
            words.push("fulfilled".to_owned());
        }
        Some(words.join(" · "))
    }
}

/// Sets the Want's Scope to the union of what it has and `asked`, which reopens it when done or
/// canceled. Parts only leave `skipped`, except on a canceled Want ([`set_scope`]). A person or
/// an agent asks, so a Title not matched yet is looked up at once.
pub fn widen(
    connection: &mut Connection,
    bus: &EventBus,
    id: &WantId,
    asked: &Scope,
    today: &str,
    by: &str,
) -> Result<Rescoped, StoreError> {
    let transaction = connection.transaction()?;
    let (rescoped, logged) = widen_in(&transaction, id, asked, today, Some(by))?;
    ask_look_up(&transaction, id)?;
    transaction.commit()?;
    publish(bus, logged);
    Ok(rescoped)
}

/// Which way [`apply_scope`] may move a Part. [`set_scope`] takes `Both` on a canceled Want,
/// whatever the caller passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Moves {
    Both,
    Unskip,
}

/// [`widen`] in the caller's transaction, asking for no look-up, answering what it did and the Events to publish
/// after commit: none when the Want already had that Scope and no Part moved.
pub fn widen_in(
    transaction: &Connection,
    id: &WantId,
    asked: &Scope,
    today: &str,
    by: Option<&str>,
) -> Result<(Rescoped, Vec<LoggedEvent>), StoreError> {
    let widened = |before: &Scope| before.widened(asked);
    change_scope_in(
        transaction,
        id,
        widened,
        today,
        (Moves::Unskip, &[]),
        by.map(By::Caller),
    )
}

/// A pick is an ask: the Title's one Want widened to the seasons picked for, which reopens a
/// done or canceled one, else a new matched Want of just those. The Title's
/// Profile, or its Locked, stays. Answers the
/// episodes it unskipped, in order, and the Events to publish after commit.
pub fn ask_pick(
    transaction: &Connection,
    title_id: &TitleId,
    picked: &[Part],
    by: &str,
) -> Result<(Vec<PartNumber>, Vec<LoggedEvent>), StoreError> {
    let scope = asked_scope(title(transaction, title_id)?.kind, picked);
    let today = date::today();
    if let Some(id) = held_by(transaction, title_id, None)? {
        let (rescoped, logged) = widen_in(transaction, &id, &scope, &today, Some(by))?;
        let mut numbers: Vec<PartNumber> = (rescoped.unskipped.iter())
            .filter_map(|change| change.part.part_number())
            .collect();
        numbers.sort();
        return Ok((numbers, logged));
    }
    let logged = new_want_of(transaction, title_id, &scope, &today, by)?;
    Ok((Vec::new(), vec![logged]))
}

/// [`Scope::with_seasons`] for a show's Want, or a new one of those seasons. Refused for a
/// season it does not list, or one not matched, which lists none.
pub fn change_seasons<'a>(
    transaction: &Connection,
    title_id: &TitleId,
    change: &SeasonChange,
    today: &str,
    by: impl Into<By<'a>>,
) -> Result<(Option<String>, Vec<LoggedEvent>), StoreError> {
    let title = title(transaction, title_id)?;
    if !title.kind.is_show() {
        return Err(StoreError::Conflict(format!("{} is a film", title.name)));
    }
    let listed = parts(transaction, title_id)?;
    if let Some(season) = (change.wanted.iter().chain(&change.unwanted))
        .find(|season| !listed.iter().any(|part| part.season == Some(**season)))
    {
        return Err(StoreError::NotFound(format!(
            "{} has no season {season}",
            title.name
        )));
    }
    let before = of_title(transaction, title_id)?.map_or_else(Scope::nothing, |want| want.scope);
    let canceled = before.is_empty();
    // A season announced later that joined is named now: a Scope set anew would drop it.
    let joined = (listed.iter().filter_map(|part| part.season))
        .filter(|season| before.covers_season(Some(*season), &listed))
        .filter(|season| !before.includes_season(Some(*season), Announced::Before))
        .collect();
    let before = before.widened(&Scope::seasons(joined, false));
    let scope = before.with_seasons(change, &listed, title.status, today);
    // Of a season wanted in part the Scope says nothing: those Parts stay as they are. A
    // canceled Want holds none, though its held Parts still read `available`.
    let changed = |season| change.wanted.contains(&season) || change.unwanted.contains(&season);
    let kept: Vec<PartId> = (listed.into_iter())
        .filter(|part| !canceled && part.state != PartState::Skipped)
        .filter(|part| !part.season.is_some_and(changed))
        .map(|part| part.id)
        .collect();
    ask_scope_but(transaction, title_id, &scope, &kept, today, by.into())
}

/// Sets the Scope of the Title's Want whole: an empty one cancels it, any other reopens it, or
/// makes the Title one. Answers what changed in words, and the Events to publish after commit.
pub fn ask_scope<'a>(
    transaction: &Connection,
    title_id: &TitleId,
    scope: &Scope,
    today: &str,
    by: impl Into<By<'a>>,
) -> Result<(Option<String>, Vec<LoggedEvent>), StoreError> {
    ask_scope_but(transaction, title_id, scope, &[], today, by.into())
}

/// [`ask_scope`], leaving the Parts `kept` in the Want unless it is canceled.
fn ask_scope_but(
    transaction: &Connection,
    title_id: &TitleId,
    scope: &Scope,
    kept: &[PartId],
    today: &str,
    by: By<'_>,
) -> Result<(Option<String>, Vec<LoggedEvent>), StoreError> {
    let scope = &fitted(title(transaction, title_id)?.kind, scope)?;
    let id = held_by(transaction, title_id, None)?;
    if scope.is_empty() {
        let Some(id) = id else {
            return Ok((None, Vec::new()));
        };
        let (_, logged) = cancel_in(transaction, &id, by)?;
        return Ok(((!logged.is_empty()).then(|| "canceled".into()), logged));
    }
    if let Some(id) = id {
        let (rescoped, logged) = change_scope_in(
            transaction,
            &id,
            |_| scope.clone(),
            today,
            (Moves::Both, kept),
            Some(by),
        )?;
        ask_look_up(transaction, &id)?;
        return Ok((rescoped.change(), logged));
    }
    if unmatched(transaction, title_id)? {
        return Err(StoreError::Conflict(
            "not matched yet: change its match first".into(),
        ));
    }
    let logged = new_want_of(transaction, title_id, scope, today, by.id())?;
    Ok((Some("wanted".into()), vec![logged]))
}

/// The first Want of a matched Title, over `scope` and no other held Part. Done at once
/// when it holds them all, without `title.completed`: nothing was fetched.
fn new_want_of(
    transaction: &Connection,
    title_id: &TitleId,
    scope: &Scope,
    today: &str,
    by: &str,
) -> Result<LoggedEvent, StoreError> {
    let now = date::timestamp(date::now_seconds());
    let mut record = WantRecord::new(title_id.clone(), scope, Some(now.clone()));
    write_want(transaction, &record)?;
    set_scope(transaction, &record.id, scope, today, (Moves::Both, &[]))?;
    let mut want = get(transaction, &record.id)?;
    if reads_done(transaction, &want)? {
        record.done_at = Some(now);
        write_want(transaction, &record)?;
        want = get(transaction, &record.id)?;
    }
    let event = Event::TitleRequested {
        by: Some(by.to_owned()),
        want,
    };
    event_log::append(transaction, &event)
}

fn change_scope_in(
    transaction: &Connection,
    id: &WantId,
    scope_of: impl FnOnce(&Scope) -> Scope,
    today: &str,
    moves: (Moves, &[PartId]),
    by: Option<By<'_>>,
) -> Result<(Rescoped, Vec<LoggedEvent>), StoreError> {
    let before = get(transaction, id)?;
    let scope = fitted(before.title.kind, &scope_of(&before.scope))?;
    let (unskipped, skipped) = set_scope(transaction, id, &scope, today, moves)?;
    if before.scope == scope && unskipped.is_empty() && skipped.is_empty() {
        let unchanged = Rescoped {
            want: before,
            unskipped,
            skipped,
            fulfilled: false,
            changed: false,
        };
        return Ok((unchanged, Vec::new()));
    }
    let want = get(transaction, id)?;
    let mut logged = vec![event_log::append(
        transaction,
        &Event::TitleScopeUpdated {
            by: by.map(|by| by.id().to_owned()),
            automation: by.and_then(|by| by.automation()),
            want,
            unskipped: unskipped.clone(),
            skipped: skipped.clone(),
        },
    )?];
    let fulfilled = fulfill(transaction, &want_title(transaction, id)?)?;
    let rescoped = Rescoped {
        want: snapshot(transaction, id, &fulfilled)?,
        unskipped,
        skipped,
        fulfilled: count_fulfilled(&fulfilled) > 0,
        changed: true,
    };
    logged.extend(fulfilled);
    Ok((rescoped, logged))
}

fn want_title(connection: &Connection, id: &WantId) -> Result<TitleId, StoreError> {
    connection
        .query_row("SELECT title_id FROM want WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("want {id}")))
}

/// Stores the Want's Scope and, once it is matched, moves its Parts to fit ([`rescope_parts`]),
/// all but those named beside `moves`. Refused where the Scope takes in what is marked for cleanup.
fn set_scope(
    connection: &Connection,
    id: &WantId,
    scope: &Scope,
    today: &str,
    (moves, except): (Moves, &[PartId]),
) -> Result<(Vec<PartChange>, Vec<PartChange>), StoreError> {
    let mut want = read_want(connection, id)?;
    cleanup::refuse_scope(connection, &want.title_id, scope)?;
    let before = want.scope();
    // A canceled Want holds no Part, though its cancel left the held ones `available`: they
    // join only when this Scope names them.
    let moves = if before.is_empty() {
        Moves::Both
    } else {
        moves
    };
    // Set whole, it is a person's Scope: what it leaves out, they left out. One that only adds
    // leaves out nothing that was in it.
    let only_adds = !before.is_empty() && *scope == before.widened(scope);
    if moves == Moves::Both && !only_adds {
        want.held_scope = false;
    }
    want.keep_canceled(scope);
    want.selection = scope.selection.clone();
    want.specials = scope.specials;
    want.future = Some(scope.future);
    want.imported = false;
    want.from_disk = false;
    write_want(connection, &want)?;
    if !want.matched(&read_title(connection, &want.title_id)?) {
        return Ok((Vec::new(), Vec::new()));
    }
    // Narrowed to nothing it is canceled, and an upgrade stops.
    for part in parts(connection, &want.title_id)? {
        if part.state == PartState::Available {
            mark_stopping(connection, &part.id, scope.is_empty())?;
        }
    }
    rescope_parts(connection, &want.title_id, scope, today, (moves, except))
}

/// [`apply_scope`], marking each Part it moves to `missing` [`PartRecord::asked`]: every
/// caller is an ask.
fn rescope_parts(
    connection: &Connection,
    title_id: &TitleId,
    scope: &Scope,
    today: &str,
    (moves, except): (Moves, &[PartId]),
) -> Result<(Vec<PartChange>, Vec<PartChange>), StoreError> {
    let moved = apply_scope(connection, title_id, scope, today, moves, except)?;
    for change in &moved.0 {
        if change.to == PartState::Missing {
            set_asked(connection, &change.part.id, true)?;
        }
    }
    Ok(moved)
}

/// Its Title, if not matched yet, is looked up at once.
fn ask_look_up(connection: &Connection, id: &WantId) -> Result<(), StoreError> {
    let mut want = read_want(connection, id)?;
    if !want.matched(&read_title(connection, &want.title_id)?) {
        want.look_up_asked = true;
        // `imported` stays: the match still reads it for seasonless Parts.
        want.import_asked = want.imported;
        write_want(connection, &want)?;
    }
    Ok(())
}

/// Every look-up asked for has its Task: clears [`WantRecord::look_up_asked`].
pub fn look_ups_queued(connection: &Connection) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE want SET body = json_remove(body, '$.look_up_asked')
         WHERE json_extract(body, '$.look_up_asked') = 1",
        [],
    )?;
    Ok(())
}

/// Marks the Part [`PartRecord::asked`], or clears the mark when a search Job starts for it.
pub fn set_asked(connection: &Connection, id: &PartId, asked: bool) -> Result<(), StoreError> {
    let Some(mut part) = read_part_if_any(connection, id)? else {
        return Ok(());
    };
    if part.asked != asked {
        part.asked = asked;
        write_part(connection, &part)?;
    }
    Ok(())
}

/// An import or a scan found the Parts missing ([`PartRecord::found_missing_at`]).
pub fn found_missing<'a>(
    connection: &Connection,
    ids: impl IntoIterator<Item = &'a PartId>,
) -> Result<(), StoreError> {
    let now = date::now_seconds();
    for id in ids {
        let mut part = read_part(connection, id)?;
        part.asked = false;
        part.found_missing_at = Some(now);
        write_part(connection, &part)?;
    }
    Ok(())
}

/// What a new Want of an import finds missing is [`found_missing`], at its match when it is
/// not matched yet.
pub fn set_imported(connection: &Connection, id: &WantId) -> Result<(), StoreError> {
    let mut want = read_want(connection, id)?;
    if want.matched(&read_title(connection, &want.title_id)?) {
        return found_missing(connection, &missing_of(connection, &want.title_id)?);
    }
    want.imported = true;
    write_want(connection, &want)
}

/// The new Want of an import counts as one a person asked for: what is missing is searched at
/// once, after its match when it is not matched yet.
pub fn ask_imported(connection: &Connection, id: &WantId) -> Result<(), StoreError> {
    let want = read_want(connection, id)?;
    if !want.matched(&read_title(connection, &want.title_id)?) {
        return ask_look_up(connection, id);
    }
    for part_id in missing_of(connection, &want.title_id)? {
        set_asked(connection, &part_id, true)?;
    }
    Ok(())
}

/// [`set_imported`] for a Want made from files found on disk: another folder of the show then
/// widens it ([`widen_from_disk`]).
pub fn set_from_disk(connection: &Connection, id: &WantId) -> Result<(), StoreError> {
    set_imported(connection, id)?;
    let mut want = read_want(connection, id)?;
    want.from_disk = true;
    write_want(connection, &want)
}

/// [`widen_in`] by an import, which is no ask: a Want it made stays [`WantRecord::imported`].
pub fn widen_imported(
    transaction: &Connection,
    id: &WantId,
    asked: &Scope,
    today: &str,
    by: Option<&str>,
) -> Result<(Rescoped, Vec<LoggedEvent>), StoreError> {
    let imported = read_want(transaction, id)?.imported;
    let widened = widen_in(transaction, id, asked, today, by)?;
    if imported {
        let mut want = read_want(transaction, id)?;
        want.imported = true;
        write_want(transaction, &want)?;
    }
    Ok(widened)
}

/// Widens the Want an Import of another folder of the show made ([`WantRecord::from_disk`]) by
/// `asked`; what that finds missing is [`found_missing`]. Any other Want stays as it is: a person set
/// it, or canceled it.
pub fn widen_from_disk(
    transaction: &Connection,
    title_id: &TitleId,
    asked: &Scope,
    today: &str,
    by: &str,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let Some(id) = held_by(transaction, title_id, None)? else {
        return Ok(Vec::new());
    };
    let before = read_want(transaction, &id)?;
    if !before.from_disk || before.scope().is_empty() {
        return Ok(Vec::new());
    }
    let (rescoped, logged) = widen_in(transaction, &id, asked, today, Some(by))?;
    let missing = (rescoped.unskipped.iter())
        .filter(|change| change.to == PartState::Missing)
        .map(|change| &change.part.id);
    found_missing(transaction, missing)?;
    let mut want = read_want(transaction, &id)?;
    (want.imported, want.from_disk) = (before.imported, true);
    write_want(transaction, &want)?;
    Ok(logged)
}

/// A Part a person picked for: no better copy is looked for ([`PartRecord::picked`]).
macro_rules! picked {
    () => {
        "coalesce(json_extract(part.body, '$.picked'), 0)"
    };
}

/// A Part whose file nothing betters: a person picked it, or its Title is Locked. [`StoredParts::kept_as_is`] states it
/// again for a page: change both.
macro_rules! kept_as_is {
    () => {
        concat!(
            "(",
            picked!(),
            " OR coalesce(json_extract(title.body, '$.never_upgrade'), 0))"
        )
    };
}

/// `kept_as_is!` over the `part` table alone.
macro_rules! part_kept_as_is {
    () => {
        concat!(
            "EXISTS (SELECT 1 FROM title WHERE title.id = part.title_id AND ",
            kept_as_is!(),
            ")"
        )
    };
}

/// Marks the Parts [`PartRecord::picked`] or not.
pub fn set_picked(connection: &Connection, ids: &[PartId], picked: bool) -> Result<(), StoreError> {
    for id in ids {
        let Some(mut part) = read_part_if_any(connection, id)? else {
            continue;
        };
        if part.picked != picked {
            part.picked = picked;
            write_part(connection, &part)?;
        }
    }
    Ok(())
}

/// The Title's Parts a person picked for ([`PartRecord::picked`]).
pub fn picked(connection: &Connection, title_id: &TitleId) -> Result<Vec<PartId>, StoreError> {
    let records = part_records(
        connection,
        concat!("title_id = ?1 AND ", picked!()),
        [title_id],
    )?;
    Ok(records.into_iter().map(|record| record.part.id).collect())
}

/// Whether the Part's file is `kept_as_is!`, the rule a search skips it by.
pub fn is_kept_as_is(connection: &Connection, id: &PartId) -> Result<bool, StoreError> {
    let condition = concat!("id = ?1 AND ", part_kept_as_is!());
    Ok(!part_records(connection, condition, [id])?.is_empty())
}

/// The Titles' Parts whose file is `kept_as_is!`, in one read: each Title's body is read
/// once, not once a Part.
pub fn kept_as_is_of_titles(
    connection: &Connection,
    title_ids: &[&TitleId],
) -> Result<HashSet<PartId>, StoreError> {
    let ids = serde_json::to_string(&title_ids.iter().map(|id| id.as_str()).collect::<Vec<_>>())?;
    let mut statement = connection.prepare(concat!(
        "SELECT part.id FROM title CROSS JOIN part ON part.title_id = title.id
         WHERE title.id IN (SELECT value FROM json_each(?1)) AND ",
        kept_as_is!()
    ))?;
    let rows = statement.query_map([ids], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Whether a person picked for the Part ([`PartRecord::picked`]).
pub fn is_picked(connection: &Connection, id: &PartId) -> Result<bool, StoreError> {
    Ok(read_part_if_any(connection, id)?.is_some_and(|part| part.picked))
}

/// Those of the Parts still [`PartRecord::asked`].
pub fn asked(connection: &Connection, ids: &[PartId]) -> Result<HashSet<PartId>, StoreError> {
    let ids: Vec<&str> = ids.iter().map(|id| id.as_str()).collect();
    let mut statement = connection.prepare(
        "SELECT id FROM part WHERE id IN (SELECT value FROM json_each(?1))
             AND coalesce(json_extract(body, '$.asked'), 0)",
    )?;
    let rows = statement.query_map([serde_json::to_string(&ids)?], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Moves the Title's Parts but `except` into or out of `skipped` under `scope`, every Part
/// counting as [`Announced::Before`]. Returns the moves: unskipped, then skipped.
pub(crate) fn apply_scope(
    connection: &Connection,
    title_id: &TitleId,
    scope: &Scope,
    today: &str,
    moves: Moves,
    except: &[PartId],
) -> Result<(Vec<PartChange>, Vec<PartChange>), StoreError> {
    let (mut unskipped, mut skipped) = (Vec::new(), Vec::new());
    let listed = parts(connection, title_id)?;
    let title = read_title(connection, title_id)?;
    let film_year = ReleaseDates::film_year(title.kind, title.year);
    for part in &listed {
        if except.contains(&part.id) {
            continue;
        }
        let has_file = part.state == PartState::Skipped && has_file(connection, &part.id)?;
        let out = part::is_out(part, &listed, film_year, None, today);
        let to = scope.resolve(part, Announced::Before, has_file, out);
        if to == part.state || (to == PartState::Skipped && moves == Moves::Unskip) {
            continue;
        }
        set_part_state(connection, &part.id, to)?;
        let change = PartChange {
            part: part.clone(),
            to,
        };
        if to == PartState::Skipped {
            skipped.push(change);
        } else {
            unskipped.push(change);
        }
    }
    Ok((unskipped, skipped))
}

/// Gives Parts a [`merge`] moved onto a Want's Title, or gave a file, their state under its
/// `scope`.
fn settle_moved(
    connection: &Connection,
    moved: &[PartId],
    scope: &Scope,
    metadata: &TitleMetadata,
    today: &str,
) -> Result<(), StoreError> {
    for id in moved {
        let part = part(connection, id)?;
        let live = has_file(connection, id)?;
        let listed = metadata.parts.iter().any(|listed| {
            part.season.is_some() && (listed.season, listed.number) == (part.season, part.number)
        });
        // Any file row means a person answered `file_gone`: `kept_apart_by` refuses a
        // Title with a Warning other than `not_merged`.
        let stays_skipped =
            part.state == PartState::Skipped && !live && (!listed || has_rows(connection, id)?);
        if stays_skipped {
            continue;
        }
        let out = part::is_out(
            &part,
            &metadata.parts,
            ReleaseDates::film_year(metadata.kind, metadata.year),
            None,
            today,
        );
        let to = scope.resolve(&part, Announced::Before, live, out);
        if to != part.state {
            set_part_state(connection, id, to)?;
        }
    }
    Ok(())
}

/// The Title's Want, if it has one other than `except`.
pub(crate) fn held_by(
    connection: &Connection,
    title_id: &TitleId,
    except: Option<&WantId>,
) -> Result<Option<WantId>, StoreError> {
    Ok(connection
        .query_row(
            "SELECT id FROM want WHERE title_id = ?1 AND id IS NOT ?2",
            (title_id, except.map(WantId::as_str)),
            |row| row.get(0),
        )
        .optional()?)
}

/// One Want per Title: Part state, Scope included, lives on the Title, so a second Want
/// would share the first one's skipped Parts and files. The Title's Want refuses `asking`, the
/// one being matched to it. A canceled one wants nothing and goes: [`last_logged`] still
/// answers for it.
fn give_way(
    connection: &Connection,
    title_id: &TitleId,
    asking: &WantId,
) -> Result<(), StoreError> {
    let Some(id) = held_by(connection, title_id, Some(asking))? else {
        return Ok(());
    };
    if is_canceled(connection, title_id)? {
        record::delete(connection, "want", "id", id.as_str())?;
        return Ok(());
    }
    let Title { name, year, .. } = title(connection, title_id)?;
    let year = year.map_or_else(String::new, |year| format!(" ({year})"));
    Err(StoreError::Conflict(format!(
        "{name}{year} is already wanted"
    )))
}

/// Marks the Title's Want done when it is `available`, logging `title.completed` with the Parts
/// it got, or open again when it no longer does, logging `title.reopened`. Either
/// way a `still_wanted` Warning none of whose Parts is still waiting closes, and so does a
/// `file_gone` whose Parts all have a file again. Every caller that can complete a Want,
/// move a Part off waiting, or add a Part calls this in its own transaction.
pub fn fulfill(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut logged = warning::close_settled(connection, title_id)?;
    logged.extend(warning::close_back(connection, Some(title_id))?);
    let Some(id) = held_by(connection, title_id, None)? else {
        return Ok(logged);
    };
    let want = get(connection, &id)?;
    let done = reads_done(connection, &want)?;
    let mut record = read_want(connection, &id)?;
    // As [`done_want`] reads it: an unmatched Want's stored `done_at` is no reason to reopen.
    if done == (record.done_at.is_some() && want.matched) {
        return Ok(logged);
    }
    record.done_at = done.then(|| date::timestamp(date::now_seconds()));
    write_want(connection, &record)?;
    // A done Want narrowed to nothing is canceled, not reopened.
    if want.state == WantState::Canceled {
        return Ok(logged);
    }
    let event = if done {
        let got: Vec<Part> = parts(connection, title_id)?
            .into_iter()
            .filter(|part| part.state == PartState::Available)
            .collect();
        Event::TitleCompleted { want, parts: got }
    } else {
        Event::TitleReopened {
            by: None,
            title: want.title,
            change: "reopened".into(),
        }
    };
    logged.push(event_log::append(connection, &event)?);
    Ok(logged)
}

fn count_fulfilled(logged: &[LoggedEvent]) -> usize {
    logged
        .iter()
        .filter(|logged| matches!(logged.event, Event::TitleCompleted { .. }))
        .count()
}

/// [`fulfill`] for every matched Want: what the worker runs for Parts a Library scan filled
/// or lost.
pub fn fulfill_all(connection: &mut Connection, bus: &EventBus) -> Result<u32, StoreError> {
    let transaction = connection.transaction()?;
    let titles: Vec<TitleId> = {
        let mut statement = transaction.prepare(concat!(
            "SELECT want.title_id FROM want JOIN title ON title.id = want.title_id WHERE ",
            matched_want!()
        ))?;
        let rows = statement.query_map([], |row| row.get(0))?;
        rows.collect::<Result<_, _>>()?
    };
    let mut logged = Vec::new();
    for title_id in titles {
        logged.extend(fulfill(&transaction, &title_id)?);
    }
    transaction.commit()?;
    let count = u32::try_from(count_fulfilled(&logged)).unwrap_or(u32::MAX);
    publish(bus, logged);
    Ok(count)
}

/// Narrows the Want's Scope to nothing. A Part with a live file is `available`, whatever
/// the Scope said, as for a Title nobody asked for; any other Part is `skipped`. A running
/// Job for any of them, an upgrade included, stops at its next Step, its Download stopping
/// until then. Its open Warnings close, except one about a held file
/// (`warning::close_of_want`).
pub(crate) fn let_go(
    connection: &Connection,
    id: &WantId,
    title_id: &TitleId,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let logged = warning::close_of_want(connection, id)?;
    let mut want = read_want(connection, id)?;
    let nothing = Scope::nothing();
    want.keep_canceled(&nothing);
    want.selection = nothing.selection;
    want.specials = nothing.specials;
    want.future = Some(nothing.future);
    write_want(connection, &want)?;
    for part in parts(connection, title_id)? {
        if part.state == PartState::Available {
            mark_stopping(connection, &part.id, true)?;
            continue;
        }
        let to = if has_file(connection, &part.id)? {
            PartState::Available
        } else {
            PartState::Skipped
        };
        if to != part.state {
            set_part_state(connection, &part.id, to)?;
        }
    }
    Ok(logged)
}

/// [`cancel`] in the caller's transaction, refused while its Download is [`moving`]. The caller
/// publishes what it logged: nothing for one canceled already.
pub fn cancel_unless_moving(
    transaction: &Connection,
    unplaceable_of: &UnplaceableOf,
    id: &WantId,
    by: &str,
) -> Result<(Want, Vec<LoggedEvent>), StoreError> {
    let (want, logged) = cancel_in(transaction, id, By::Caller(by))?;
    if !logged.is_empty() {
        refuse_to_stop_moving(transaction, unplaceable_of, &want.title.id)?;
    }
    Ok((want, logged))
}

/// Withdraws a Want: it stays, reading Canceled, nothing more is searched or fetched for
/// it, a running Job stops, and what is in the Library stays. Asking again widens it back.
/// One canceled already logs nothing.
pub fn cancel(
    connection: &mut Connection,
    bus: &EventBus,
    id: &WantId,
    by: &str,
) -> Result<Want, StoreError> {
    let transaction = connection.transaction()?;
    let (want, logged) = cancel_in(&transaction, id, By::Caller(by))?;
    transaction.commit()?;
    publish(bus, logged);
    Ok(want)
}

fn has_running_job(connection: &Connection, title_id: &TitleId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM job
             WHERE title_id = ?1 AND json_extract(body, '$.state') = 'running')",
        [title_id],
        |row| row.get(0),
    )?)
}

pub(crate) fn cancel_in(
    connection: &Connection,
    id: &WantId,
    by: By<'_>,
) -> Result<(Want, Vec<LoggedEvent>), StoreError> {
    let before = get(connection, id)?;
    if before.scope.is_empty() {
        return Ok((before, Vec::new()));
    }
    let mut logged = let_go(connection, id, &before.title.id)?;
    let want = get(connection, id)?;
    let automation = by.automation();
    // A mark's own Event says that nothing more is wanted.
    if automation.is_none() || has_running_job(connection, &want.title.id)? {
        let event = Event::TitleRequestCanceled {
            by: by.id().to_owned(),
            automation,
            want: want.clone(),
        };
        logged.push(event_log::append(connection, &event)?);
    }
    logged.extend(fulfill(connection, &want.title.id)?);
    Ok((want, logged))
}

/// What [`set_title_in`] changes; `None` keeps it.
#[derive(Debug, Clone, Default)]
pub struct TitleChange {
    pub profile_id: Option<ProfileId>,
    /// Keeps the Profile, under which the Want's missing Parts are still fetched.
    pub locked: Option<bool>,
}

/// Changes a Title's Profile or Locked, each apart, in the caller's transaction,
/// logging nothing: the caller logs `title.match_updated`. Its Want, if any, looks with that
/// Profile. A Locked set here is a person's, which an Import leaves alone.
pub fn set_title_in(
    transaction: &Connection,
    id: &TitleId,
    change: &TitleChange,
) -> Result<Title, StoreError> {
    let title = title(transaction, id)?;
    if title.removed {
        return Err(StoreError::Conflict(format!(
            "{} is removed; title_create brings it back",
            title.name
        )));
    }
    let profile_id = change.profile_id.clone().or(title.profile_id.clone());
    if profile_id.is_none() && change.locked.is_none() {
        return Err(StoreError::Conflict(format!(
            "{} has no profile; give profile_id",
            title.name
        )));
    }
    let mut record = read_title(transaction, id)?;
    record.profile_id = profile_id;
    if let Some(locked) = change.locked {
        record.locked = locked;
        record.locked_chosen = true;
    }
    write_title(transaction, &record)?;
    Ok(record.title())
}

/// The Title has no id to search by: Want it again has nothing to look for. An id a scan
/// read from a file is enough, and `metadata_at` without one is not.
pub fn unmatched(connection: &Connection, id: &TitleId) -> Result<bool, StoreError> {
    Ok(read_title(connection, id)?.ids.is_empty())
}

/// Whether a person set the Title's Locked ([`set_title_in`]).
pub fn locked_chosen(connection: &Connection, id: &TitleId) -> Result<bool, StoreError> {
    Ok(read_title(connection, id)?.locked_chosen)
}

/// Gives the Title its Profile and no Want, in the caller's transaction, logging nothing: an
/// Import, for what it holds and does not ask for.
pub fn set_profile_in(
    connection: &Connection,
    id: &TitleId,
    profile_id: &ProfileId,
) -> Result<(), StoreError> {
    let mut record = read_title(connection, id)?;
    record.profile_id = Some(profile_id.clone());
    write_title(connection, &record)
}

/// Sets the Title's Locked and keeps its Profile, in the caller's transaction,
/// logging nothing: an Import, for what its source holds unmonitored. Its held files are
/// then never replaced, while its missing Parts are still fetched under the Profile.
pub fn set_locked_in(
    connection: &Connection,
    id: &TitleId,
    locked: bool,
) -> Result<Title, StoreError> {
    let mut record = read_title(connection, id)?;
    record.locked = locked;
    write_title(connection, &record)?;
    Ok(record.title())
}

/// Takes the Title out of the Library: hidden from lists, no longer refreshed, and a scan
/// leaves its files alone. Its Want is canceled and its `file_gone`, `file_incomplete` and
/// `file_longer` Warnings close: a removed Title's files are not asked about. A `not_merged`
/// about or naming it closes: removing one of the two settles it. Run in the caller's
/// transaction, which deletes files when settings permit; the returned Events are logged,
/// to publish after commit.
pub fn remove_title(
    connection: &Connection,
    id: &TitleId,
    by: &str,
) -> Result<(Title, Vec<LoggedEvent>), StoreError> {
    let mut logged = Vec::new();
    let subject = warning::Subject::Title(id.clone());
    for kind in [
        WarningKind::FileGone,
        WarningKind::FileIncomplete,
        WarningKind::FileLonger,
    ] {
        for open in warning::open_about(connection, &subject, kind)? {
            logged.push(warning::close(connection, &open.id)?);
        }
    }
    logged.extend(warning::close_not_merged_of(connection, id)?);
    cleanup::forget(connection, id)?;
    if let Some(want_id) = held_by(connection, id, None)? {
        logged.extend(cancel_in(connection, &want_id, By::Caller(by))?.1);
    }
    let mut title = read_title(connection, id)?;
    title.removed_at = title
        .removed_at
        .or_else(|| Some(date::timestamp(date::now_seconds())));
    write_title(connection, &title)?;
    Ok((title.title(), logged))
}

/// Reads the library area's `media_file` table, which the binary always creates. Only
/// live rows count, as in `media_file::live`: a replaced row's file is gone.
pub(crate) fn has_file(connection: &Connection, id: &PartId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM media_file WHERE part_id = ?1
             AND json_extract(body, '$.replaced_by') IS NULL
             AND json_extract(body, '$.gone_at') IS NULL)",
        [&id],
        |row| row.get(0),
    )?)
}

/// SQLite's INTEGER is signed.
fn sql_id(id: Option<u64>) -> Result<Option<i64>, rusqlite::Error> {
    id.map(i64::try_from)
        .transpose()
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

pub fn get(connection: &Connection, id: &WantId) -> Result<Want, StoreError> {
    let record = read_want(connection, id)?;
    let title = read_title(connection, &record.title_id)?;
    record.into_want(connection, &title)
}

/// A Want deleted when fulfilled or canceled, before Wants stayed, as its last
/// `title.completed` or `title.request_canceled` left it: Events, Jobs and Warnings still name it.
fn last_logged(connection: &Connection, id: &WantId) -> Result<Want, StoreError> {
    let not_found = || StoreError::NotFound(format!("want {id}"));
    let payload: String = connection
        .query_row(
            "SELECT payload FROM event WHERE name IN ('title.completed', 'title.request_canceled')
                 AND json_extract(payload, '$.want.id') = ?1
             ORDER BY seq DESC LIMIT 1",
            [id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(not_found)?;
    match serde_json::from_str(&payload)? {
        Event::TitleCompleted { want, .. } | Event::TitleRequestCanceled { want, .. } => Ok(want),
        _ => Err(not_found()),
    }
}

/// The Title of a Want, one [`last_logged`] too.
pub fn title_of_want(connection: &Connection, id: &WantId) -> Result<TitleId, StoreError> {
    match read_want(connection, id) {
        Err(StoreError::NotFound(_)) => Ok(last_logged(connection, id)?.title.id),
        want => Ok(want?.title_id),
    }
}

bowerbird_core::text_enum! {
    /// The order `title_list_wanted` gives wants in. Ties go by `state`.
    #[derive(Default)]
    pub enum WantSort ("want sort") {
        // Unlike `TitleSort` there is no `order_by`: a Want's state is worked out in Rust,
        // not SQL.
        /// In the order of its values: those needing a person first.
        #[default]
        State = "state",
        /// The Title's, A to Z.
        Name = "name",
        /// Newest `added_at` first.
        Added = "added",
        /// Newest first; those without one after.
        Released = "released",
        /// Newest `last_attempt` first; never tried after.
        Attempted = "attempted",
        /// Soonest `search_at`, or `match_at` while not matched, first; those with neither
        /// after.
        Next = "next",
    }
}

/// How many wants are in one state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct StateCount {
    pub state: WantState,
    pub wants: u32,
}

/// When each Want is next matched or searched, from the engine's [`MatchAtOf`] and
/// [`SearchAtOf`].
#[derive(Debug, Clone, Default)]
pub struct Due {
    pub matches: HashMap<WantId, String>,
    pub searches: SearchStarts,
}

impl Due {
    pub async fn of(
        match_at_of: &MatchAtOf,
        search_at_of: &SearchAtOf,
    ) -> Result<Self, StoreError> {
        Ok(Self {
            matches: match_at_of().await?,
            searches: search_at_of().await?,
        })
    }

    /// Sets `match_at` on the unmatched, and `search_at` and why it waits on the matched.
    pub fn fill(&self, wants: &mut [WantDetail]) {
        for want in wants {
            if want.want.matched {
                let id = &want.want.title.id;
                want.search_at = self.searches.at.get(id).cloned();
                want.not_searched = (want.not_searched).or(self.searches.held.get(id).copied());
            } else {
                want.match_at = self.matches.get(&want.want.id).cloned();
            }
        }
    }
}

/// Whether `title_list_wanted` shows a Want in `state`: one of `states`, or with none named, an
/// [`open_want!`] one (an Off target Want is fulfilled, so not open).
fn shown(states: Option<&[WantState]>, state: WantState, open: bool) -> bool {
    match states {
        Some(states) => states.contains(&state),
        None => open,
    }
}

/// One page of [`list`].
#[derive(Debug)]
pub struct Listed {
    pub wants: Vec<WantDetail>,
    pub total: u32,
    /// Every Want whose name contains `name`, whatever `states` keeps, in state order.
    pub by_state: Vec<StateCount>,
    /// How many of those are [`open_want!`].
    pub open: u32,
}

/// The typed name as [`name_has!`] binds it. One of punctuation alone filters nothing: an
/// empty text is in every name.
fn name_bound(name: Option<&str>) -> Option<String> {
    name.map(comparable).filter(|name| !name.is_empty())
}

/// The Title's name holds `$typed`, bound as [`comparable`] gives it: case and punctuation
/// aside on both sides. A macro, as `in_library!` is: it `concat!`s into the const `TITLE_FILTER`.
macro_rules! name_has {
    ($typed:literal) => {
        concat!(
            "instr(comparable(json_extract(title.body, '$.name')), ",
            $typed,
            ") > 0"
        )
    };
}

/// The Wants whose name contains `name` and whose state is [`shown`], with `missing` only those
/// with a Part out and missing, in `sort` order, each
/// [`with_state`], [`with_out_date`] and `due` filled, and what `sort` reads; `limit` from
/// `offset`.
#[expect(
    clippy::too_many_arguments,
    reason = "title_list_wanted's input, with what other areas serve"
)]
pub fn list(
    connection: &Connection,
    name: Option<&str>,
    states: Option<&[WantState]>,
    sort: WantSort,
    served: &Served,
    due: &Due,
    offset: u32,
    limit: u32,
    missing: bool,
) -> Result<Listed, StoreError> {
    // Every Want is read and its state worked out, done ones too: whether a done Want's file
    // is off target is a judgment, not a stored fact.
    let named = concat!("(?1 IS NULL OR ", name_has!("?1"), ")");
    let pattern = name_bound(name);
    // Progress and state are left to `with_state`, which works them out once.
    let mut wants: Vec<WantDetail> = records_where(connection, named, [&pattern])?
        .into_iter()
        .map(|(want, title)| WantDetail::from(want.unstated(&title)))
        .collect();
    let open: HashSet<WantId> = connection
        .prepare(concat!(
            "SELECT want.id FROM want JOIN title ON title.id = want.title_id WHERE ",
            open_want!()
        ))?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    match &due.searches.wanted {
        Some(wanted) => {
            let ids: Vec<&TitleId> = wants.iter().map(|detail| &detail.want.title.id).collect();
            let parts = PageParts::running(connection, &ids, Arc::clone(&wanted.parts))?;
            let served = served.clone().with_judged(Arc::clone(wanted));
            with_state_of_page(
                connection,
                &served,
                &mut wants,
                &parts,
                Some(&wanted.figures.placed),
            )?;
        }
        None => with_state(connection, served, &mut wants)?,
    }
    let mut counts: BTreeMap<usize, StateCount> = BTreeMap::new();
    for want in &wants {
        let state = want.want.state;
        counts
            .entry(state.rank())
            .or_insert(StateCount { state, wants: 0 })
            .wants += 1;
    }
    let is_open = |want: &WantDetail| open.contains(&want.want.id);
    let open_count =
        u32::try_from(wants.iter().filter(|want| is_open(want)).count()).unwrap_or(u32::MAX);
    wants.retain(|want| {
        shown(states, want.want.state, is_open(want))
            && (!missing || want.want.progress.missing > 0)
    });
    due.fill(&mut wants);
    match sort {
        WantSort::Released => with_released(connection, &mut wants)?,
        WantSort::Attempted => with_last_attempt(connection, &mut wants)?,
        WantSort::State | WantSort::Name | WantSort::Added | WantSort::Next => {}
    }
    wants.sort_by(|a, b| sorted(sort, a, b).then_with(|| by_state(a).cmp(&by_state(b))));
    let total = u32::try_from(wants.len()).unwrap_or(u32::MAX);
    let mut page: Vec<WantDetail> = wants
        .into_iter()
        .skip(offset as usize)
        .take(limit as usize)
        .collect();
    with_out_date(connection, &mut page)?;
    Ok(Listed {
        wants: page,
        total,
        by_state: counts.into_values().collect(),
        open: open_count,
    })
}

fn by_state(want: &WantDetail) -> (usize, &WantId) {
    (want.want.state.rank(), &want.want.id)
}

/// `sort`'s own order of two Wants; `Equal` leaves them to [`by_state`].
fn sorted(sort: WantSort, a: &WantDetail, b: &WantDetail) -> std::cmp::Ordering {
    // Those with a value first; `newest` descending, `soonest` ascending.
    fn soonest(a: Option<&String>, b: Option<&String>) -> std::cmp::Ordering {
        (a.is_none(), a).cmp(&(b.is_none(), b))
    }
    fn newest(a: Option<&String>, b: Option<&String>) -> std::cmp::Ordering {
        (a.is_none(), std::cmp::Reverse(a)).cmp(&(b.is_none(), std::cmp::Reverse(b)))
    }
    fn next(want: &WantDetail) -> Option<&String> {
        want.search_at.as_ref().or(want.match_at.as_ref())
    }
    fn attempted(want: &WantDetail) -> Option<&String> {
        want.last_attempt.as_ref().map(|attempt| &attempt.at)
    }
    let name = |want: &WantDetail| {
        let title = &want.want.title;
        (title.name.to_lowercase(), title.year)
    };
    match sort {
        WantSort::State => std::cmp::Ordering::Equal,
        WantSort::Name => name(a).cmp(&name(b)),
        WantSort::Added => newest(Some(&a.want.added_at), Some(&b.want.added_at)),
        WantSort::Released => newest(a.released.as_ref(), b.released.as_ref()),
        WantSort::Attempted => newest(attempted(a), attempted(b)),
        WantSort::Next => soonest(next(a), next(b)),
    }
}

/// A Want neither [`done_want`] nor canceled (its Scope empty, as [`Scope::is_empty`]),
/// `want` its row and `title` its Title's. A macro, not a const, so `concat!` can build on it.
macro_rules! open_want {
    () => {
        concat!(
            "((json_extract(want.body, '$.done_at') IS NULL OR NOT ",
            $crate::want::matched_want!(),
            ") AND NOT ",
            $crate::want::canceled_want!(),
            ")"
        )
    };
}
pub(crate) use open_want;

/// The SQL test of a canceled Want, `want` its row: its Scope empty, as [`Scope::is_empty`].
macro_rules! canceled_want {
    () => {
        "(coalesce(json_extract(want.body, '$.future'), 0) = 0
             AND coalesce(json_array_length(want.body, '$.selection.seasons'), 1) = 0
             AND coalesce(json_extract(want.body, '$.selection.seasonless'), 0) = 0)"
    };
}
pub(crate) use canceled_want;

/// The SQL test of a done Want, `want` its row and `title` its Title's: `done_at` set and
/// [`matched_want`]. A `done_at` an older build wrote on a Want it read as matched stays
/// stored; done needs a match first.
macro_rules! done_want {
    () => {
        concat!(
            "(json_extract(want.body, '$.done_at') IS NOT NULL AND ",
            $crate::want::matched_want!(),
            ")"
        )
    };
}
use done_want;

/// The `release_dates` of the Want's Parts not out yet, as one JSON array.
const UNRELEASED_DATES: &str =
    "(SELECT json_group_array(json(json_extract(part.body, '$.release_dates')))
     FROM part WHERE part.title_id = want.title_id
         AND json_extract(part.body, '$.state') = 'unreleased')";

/// The soonest [`ReleaseDates::out_day`] of `title`'s [`UNRELEASED_DATES`]: Rust's, so not SQL.
fn soonest_out(dates: &str, title: &Title) -> Result<Option<i64>, StoreError> {
    let dates: Vec<ReleaseDates> = serde_json::from_str(dates)?;
    let film_year = ReleaseDates::film_year(title.kind, title.year);
    Ok((dates.iter())
        .filter_map(|dates| dates.out_day(film_year))
        .min())
}

/// Each Want's `out_date`: the soonest of its Parts not out yet.
pub fn with_out_date(connection: &Connection, wants: &mut [WantDetail]) -> Result<(), StoreError> {
    let mut statement = connection.prepare(&format!(
        "SELECT {UNRELEASED_DATES} FROM want WHERE want.id = ?1"
    ))?;
    for want in wants {
        let dates: String = statement.query_row([&want.want.id], |row| row.get(0))?;
        want.out_date = soonest_out(&dates, &want.want.title)?.map(date::date);
    }
    Ok(())
}

/// When the Want took its current match ([`WantRecord::matched_at`]).
pub fn matched_at(connection: &Connection, id: &WantId) -> Result<Option<String>, StoreError> {
    Ok(connection
        .query_row(
            "SELECT json_extract(body, '$.matched_at') FROM want WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()?
        .flatten())
}

/// The Title's Want, if it has one.
pub fn of_title(connection: &Connection, title_id: &TitleId) -> Result<Option<Want>, StoreError> {
    match held_by(connection, title_id, None)? {
        Some(id) => Ok(Some(get(connection, &id)?)),
        None => Ok(None),
    }
}

/// A Title Bowerbird has, with its Want and whether the Library holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct KnownTitle {
    pub title: Title,
    /// None on a removed Title: its canceled Want is not what asking again opens.
    pub want_id: Option<WantId>,
    pub held: bool,
    /// Not held, and a file of it went from disk; never on a removed Title.
    pub gone: bool,
    /// Files of a removed Title a scan found on disk ([`KEPT_FILES`]).
    pub kept: u32,
}

/// Known Titles that `condition` (and what follows it) selects.
fn known_where(
    connection: &Connection,
    condition: &str,
    params: impl Params,
) -> Result<Vec<KnownTitle>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "SELECT title.id, title.body,
             (SELECT want.id FROM want WHERE want.title_id = title.id LIMIT 1),
             {IN_LIBRARY},
             {GONE_FILE},
             {KEPT_FILES}
         FROM title WHERE {condition}"
    ))?;
    let rows = statement.query_map(params, |row| {
        let held: bool = row.get(3)?;
        let gone_file: bool = row.get(4)?;
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<WantId>>(2)?,
            held,
            gone_file && !held,
            row.get::<_, u32>(5)?,
        ))
    })?;
    let mut known = Vec::new();
    for row in rows {
        let (id, body, want_id, held, gone, kept) = row?;
        let record: TitleRecord = record::decode("title", &id, &body)?;
        let removed = record.removed_at.is_some();
        known.push(KnownTitle {
            title: record.title(),
            want_id: want_id.filter(|_| !removed),
            held,
            gone: gone && !removed,
            kept,
        });
    }
    Ok(known)
}

/// The Title sharing any of these ids, whichever Metadata source gave them. Show Kinds
/// count as one, as in [`is_same`]; prefers a Title not removed.
pub fn by_ids(
    connection: &Connection,
    kind: Kind,
    ids: &ExternalIds,
) -> Result<Option<KnownTitle>, StoreError> {
    if ids.is_empty() {
        return Ok(None);
    }
    let known = known_where(
        connection,
        "(json_extract(title.body, '$.ids.tmdb_id') = ?1
             OR json_extract(title.body, '$.ids.imdb_id') = ?2
             OR json_extract(title.body, '$.ids.tvdb_id') = ?3)
         AND (json_extract(title.body, '$.kind') = ?4
             OR (?5 AND json_extract(title.body, '$.kind') != 'film'))
         ORDER BY json_extract(title.body, '$.removed_at') IS NOT NULL, title.id LIMIT 1",
        (
            sql_id(ids.tmdb_id)?,
            &ids.imdb_id,
            sql_id(ids.tvdb_id)?,
            kind.as_str(),
            kind.is_show(),
        ),
    )?;
    Ok(known.into_iter().next())
}

/// Every Title, held, wanted, removed or neither: what a search by name ranks locally.
pub fn known_titles(connection: &Connection) -> Result<Vec<KnownTitle>, StoreError> {
    known_where(connection, "1", [])
}

/// The other Titles of `title`'s Kind, not removed, that share one of its release names: a
/// Release under that name may be either. Only those few are read whole.
pub fn same_named(connection: &Connection, title: &Title) -> Result<Vec<Title>, StoreError> {
    let names = title.release_names();
    let mut statement = connection.prepare(
        "SELECT id, json_extract(body, '$.name'), json_extract(body, '$.aliases') FROM title
         WHERE json_extract(body, '$.kind') = ?1
           AND json_extract(body, '$.removed_at') IS NULL
           AND id IS NOT ?2",
    )?;
    let rows = statement.query_map((title.kind.as_str(), title.id.as_str()), |row| {
        Ok((
            row.get::<_, TitleId>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
        ))
    })?;
    let mut same = Vec::new();
    for row in rows {
        let (id, name, aliases) = row?;
        let aliases: Vec<String> = match aliases {
            Some(aliases) => serde_json::from_str(&aliases)?,
            None => Vec::new(),
        };
        let theirs = bowerbird_core::title::release_names(std::iter::once(&name).chain(&aliases));
        if theirs.iter().any(|name| names.contains(name)) {
            same.push(id);
        }
    }
    same.iter().map(|id| self::title(connection, id)).collect()
}

/// The Title and its [`same_named`] Titles, as Decide reads them, for `release_explain`.
pub fn title_of(store: bowerbird_core::store::Store) -> bowerbird_profiles::TitleOf {
    Arc::new(move |id| {
        let store = store.clone();
        Box::pin(async move {
            let read = store.call(move |connection| {
                let title = self::title(connection, &id)?;
                let same = same_named(connection, &title)?;
                Ok((title, same))
            });
            Ok(read.await?)
        })
    })
}

/// Titles (not removed) per Profile; a Profile no Title has is absent. [`profile_in_use`]
/// repeats this WHERE: change both together.
pub fn titles_by_profile(connection: &Connection) -> Result<BTreeMap<ProfileId, u32>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT json_extract(body, '$.profile_id'), count(*) FROM title
         WHERE json_extract(body, '$.removed_at') IS NULL
           AND json_extract(body, '$.profile_id') IS NOT NULL
         GROUP BY 1",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((ProfileId::new(row.get::<_, String>(0)?), row.get(1)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// How many Titles [`profile_in_use`] names; the count covers the rest.
const NAMED: usize = 5;

/// Why removing Profile `profile_id` is refused: the Titles [`titles_by_profile`] counts for
/// it, by name. A Want's Profile is its Title's, so this covers Wants too.
pub fn profile_in_use(
    connection: &Connection,
    profile_id: &ProfileId,
) -> Result<Option<String>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT json_extract(body, '$.name'), json_extract(body, '$.year') FROM title
         WHERE json_extract(body, '$.removed_at') IS NULL
           AND json_extract(body, '$.profile_id') = ?1
         ORDER BY 1 COLLATE NOCASE, 2",
    )?;
    let rows = statement.query_map([profile_id.as_str()], |row| {
        let name: String = row.get(0)?;
        Ok(bowerbird_core::title::name_and_year(&name, row.get(1)?))
    })?;
    let names = rows.collect::<Result<Vec<_>, _>>()?;
    let shown = names[..names.len().min(NAMED)].join(", ");
    let more = match names.len().saturating_sub(NAMED) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    Ok(match names.len() {
        0 => None,
        1 => Some(format!("used by 1 title: {shown}")),
        n => Some(format!("used by {n} titles: {shown}{more}")),
    })
}

/// Gives every Title on Profile `from`, removed ones included, `to`: a rename, so nothing is
/// searched or logged per Title.
pub fn rename_profile(
    connection: &Connection,
    from: &ProfileId,
    to: &ProfileId,
) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE title SET body = json_set(body, '$.profile_id', ?2)
         WHERE json_extract(body, '$.profile_id') = ?1",
        [from.as_str(), to.as_str()],
    )?;
    Ok(())
}

/// The Title [`ask_in`] with no `title_id` would ask for, removed ones included.
pub fn find(
    connection: &Connection,
    kind: Kind,
    name: &str,
    year: Option<u16>,
    ids: &ExternalIds,
) -> Result<Option<Title>, StoreError> {
    let named = Named {
        kind,
        name,
        year,
        ids,
    };
    match find_title(connection, &named, None, SameBy::IdOrName)? {
        Some(id) => Ok(Some(title(connection, &id)?)),
        None => Ok(None),
    }
}

pub fn title(connection: &Connection, id: &TitleId) -> Result<Title, StoreError> {
    Ok(read_title(connection, id)?.title())
}

/// Every Title upgraded with `profile_id`, removed ones aside.
pub fn titles_with_profile(
    connection: &Connection,
    profile_id: &ProfileId,
) -> Result<Vec<Title>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id FROM title WHERE json_extract(body, '$.removed_at') IS NULL
           AND json_extract(body, '$.profile_id') = ?1 ORDER BY id",
    )?;
    let ids = statement
        .query_map([profile_id.as_str()], |row| row.get::<_, TitleId>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    ids.iter().map(|id| title(connection, id)).collect()
}

/// Which Titles `titles` returns. Every filter given narrows: they combine with AND.
#[derive(Debug, Clone, Default)]
pub struct TitleFilter {
    /// Empty: every Kind.
    pub kinds: Vec<Kind>,
    /// Part of the name, case aside.
    pub name: Option<String>,
    /// `Some(true)`: only Titles the Library holds; `Some(false)`: only those it does not;
    /// `None`: both.
    pub held: Option<bool>,
    /// Titles with every one of these Tags.
    pub tags: Vec<Tag>,
    /// Titles whose every live file is at least this resolution, and that have one.
    pub min_resolution: Option<Resolution>,
    /// Titles with a live file below this resolution: the held Titles `min_resolution`
    /// leaves out.
    pub below_resolution: Option<Resolution>,
    /// Titles with a live file whose resolution is unknown.
    pub resolution_unknown: bool,
    /// Titles upgraded with this Profile.
    pub profile_id: Option<ProfileId>,
    /// Titles of this year or later; one with no year is left out.
    pub min_year: Option<u16>,
    /// Titles of this year or earlier; one with no year is left out.
    pub max_year: Option<u16>,
    /// Titles rated at least this; one with no rating is left out.
    pub min_rating: Option<Rating>,
    /// Only Locked Titles.
    pub locked: bool,
    /// Only Titles with an open Warning, a dismissed one included.
    pub warned: bool,
    /// `Some(true)`: only Titles [`PartCounts::complete`]; `Some(false)`: only those not.
    pub complete: Option<bool>,
    /// Only Titles no player says were watched.
    pub unwatched: bool,
    /// Only these Titles: the wants crate cannot judge a file against a Profile, nor place a
    /// Title in a Media path, so the caller does.
    pub title_ids: Option<Vec<TitleId>>,
    pub sort: TitleSort,
    pub offset: u32,
    pub limit: u32,
}

bowerbird_core::text_enum! {
    /// The order `title_list` gives titles in.
    #[derive(Default)]
    pub enum TitleSort ("title sort") {
        /// A leading The, A or An aside.
        #[default]
        Name = "name",
        /// Newest first; no year last.
        Year = "year",
        /// The one whose newest file arrived last first; those with no file last, newest first.
        Added = "added",
        /// Most bytes on disk first.
        Size = "size",
        /// Newest first, a show by its first episode; no date last.
        Released = "released",
        /// Latest first; marked watched with no date next, never watched last.
        Watched = "watched",
    }
}

impl TitleSort {
    /// No index: wants.md has the timings.
    fn order_by(self) -> String {
        match self {
            Self::Name => format!("{SORT_NAME}, json_extract(title.body, '$.year'), title.id"),
            Self::Year => format!(
                "json_extract(title.body, '$.year') IS NULL, \
                 json_extract(title.body, '$.year') DESC, {SORT_NAME}, title.id"
            ),
            // SQLite sorts null last here. A Title's id dates it, for those with no file.
            Self::Added => format!("{ADDED} DESC, title.id DESC"),
            Self::Size => format!("{HELD_BYTES} DESC, {SORT_NAME}, title.id"),
            Self::Released => {
                format!("{RELEASED} IS NULL, {RELEASED} DESC, {SORT_NAME}, title.id")
            }
            Self::Watched => {
                format!("{WATCHED} IS NULL, {WATCHED} DESC, {SORT_NAME}, title.id")
            }
        }
    }
}

/// The earliest day any of the Title's Parts came out. Specials are left out: a show's
/// season 0 may hold clips older than the show.
const RELEASED: &str = "(SELECT MIN(day.value) FROM part, json_each(json_array(
        json_extract(part.body, '$.release_dates.cinema'),
        json_extract(part.body, '$.release_dates.digital'),
        json_extract(part.body, '$.release_dates.physical'),
        json_extract(part.body, '$.release_dates.air'))) AS day
    WHERE part.title_id = title.id AND day.value IS NOT NULL
        AND coalesce(json_extract(part.body, '$.season'), 1) != 0)";

/// When the Title was last watched; `''` when watched with no date, null when never.
const WATCHED: &str = "(SELECT coalesce(json_extract(watched.body, '$.at'), '')
    FROM watched WHERE watched.title_id = title.id
        AND json_extract(watched.body, '$.never_played') IS NULL)";

/// When the Title's newest file arrived, RFC 3339; null when it holds none. An upgrade keeps the
/// arrival of the file it replaced (`MediaFile::arrived`). From `media_file_live_arrived` alone.
const ADDED: &str = "(SELECT max(coalesce(json_extract(media_file.body, '$.arrived_at'),
        json_extract(media_file.body, '$.added_at')))
    FROM part CROSS JOIN media_file ON media_file.part_id = part.id
    WHERE part.title_id = title.id AND json_extract(media_file.body, '$.replaced_by') IS NULL
        AND json_extract(media_file.body, '$.gone_at') IS NULL)";

/// When each Title's newest file arrived, in Unix seconds; a Title holding none is left out.
pub fn added_at(
    connection: &Connection,
    title_ids: &[&TitleId],
) -> Result<HashMap<TitleId, i64>, StoreError> {
    let ids = serde_json::to_string(&title_ids.iter().map(|id| id.as_str()).collect::<Vec<_>>())?;
    let mut statement = connection.prepare(&format!(
        "SELECT title.id, {ADDED} FROM title WHERE title.id IN (SELECT value FROM json_each(?1))"
    ))?;
    let rows = statement.query_map([ids], |row| {
        Ok((row.get::<_, TitleId>(0)?, row.get::<_, Option<String>>(1)?))
    })?;
    let mut added = HashMap::new();
    for row in rows {
        let (id, at) = row?;
        if let Some(seconds) = at.as_deref().and_then(date::seconds) {
            added.insert(id, seconds);
        }
    }
    Ok(added)
}

/// Those of `title_ids` an open Warning names, a dismissed one included: what
/// [`TitleFilter::warned`] keeps.
pub fn warned(
    connection: &Connection,
    title_ids: &[&TitleId],
) -> Result<HashSet<TitleId>, StoreError> {
    let ids = serde_json::to_string(&title_ids.iter().map(|id| id.as_str()).collect::<Vec<_>>())?;
    let mut statement = connection.prepare(
        "SELECT DISTINCT warning.title_id FROM warning
         WHERE warning.title_id IN (SELECT value FROM json_each(?1))",
    )?;
    let rows = statement.query_map([ids], |row| row.get::<_, TitleId>(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Bytes of the Title's live files, a multi-episode file once: what `title_list` serves
/// and sorts by.
const HELD_BYTES: &str = "(SELECT coalesce(sum(held_file.bytes), 0) FROM (
        SELECT DISTINCT media_file.media_path_id, media_file.path,
            json_extract(media_file.body, '$.bytes') AS bytes
        FROM part CROSS JOIN media_file ON media_file.part_id = part.id
        WHERE part.title_id = title.id
        AND json_extract(media_file.body, '$.replaced_by') IS NULL
        AND json_extract(media_file.body, '$.gone_at') IS NULL) AS held_file)";

/// A title's parts counted by the one rule `title_list`, `title_read` and each season on
/// the title page share. All of them read each part by [`held_state`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct PartCounts {
    /// Parts out and not `skipped`, whether a want covers them or they are already in the
    /// library.
    pub parts_out: u32,
    /// Of `parts_out`, the ones `available`.
    pub parts_available: u32,
    /// Parts not out yet and not `skipped`; not in `parts_out`.
    pub parts_unreleased: u32,
    /// What held parts count against, on the card and by [`PartCounts::complete`]: the parts
    /// [`counted_out`]. Every episode out, `skipped` ones too, and a special only once wanted
    /// or held; a show's seasons add up to its title's.
    pub parts_out_all: u32,
    /// Parts `processing`: fetched, their files being put in place.
    pub parts_processing: u32,
    /// Parts `missing`, and those a running job holds with a shadow choice.
    pub parts_missing: u32,
}

impl PartCounts {
    /// `parts` are whole seasons of one Title, for [`part::out_day`]; `shadowed` holds the
    /// Parts a running Job holds with a Shadow choice.
    pub fn of<'a>(
        parts: impl IntoIterator<Item = &'a Part>,
        shadowed: &HashSet<PartId>,
        film_year: Option<u16>,
        today: &str,
    ) -> Self {
        let parts: Vec<&Part> = parts.into_iter().collect();
        let mut counts = Self::default();
        for part in &parts {
            counts.add(part, shadowed.contains(&part.id), &parts, film_year, today);
        }
        counts
    }

    /// Complete: every Part counted out is held, wanted or not.
    /// Comparing counts is enough because the `available` Parts are a subset of the
    /// [`counted_out`] ones: a held special is no longer `skipped`.
    pub fn complete(&self) -> bool {
        self.parts_available >= self.parts_out_all
    }

    fn add(
        &mut self,
        part: &Part,
        shadowed: bool,
        listed: &[&Part],
        film_year: Option<u16>,
        today: &str,
    ) {
        let one = |yes: bool| u32::from(yes);
        // A searching or missing Part with a Shadow choice counts as missing, as in
        // `PartActivity::new`.
        let shadowed = shadowed && matches!(part.state, PartState::Searching | PartState::Missing);
        self.parts_out += one(!matches!(
            part.state,
            PartState::Skipped | PartState::Unreleased
        ));
        self.parts_available += one(part.state == PartState::Available);
        self.parts_unreleased += one(part.state == PartState::Unreleased);
        self.parts_out_all += one(counted_out(part, listed, film_year, today));
        self.parts_processing += one(part.state == PartState::Processing);
        self.parts_missing += one(part.state == PartState::Missing || shadowed);
    }
}

/// Marks a Part that now holds a file `available`, but one its Want leaves out: that stays
/// `skipped`, and the Library reads it by [`held_state`] (1.3). `announced` is how a Part no
/// chosen season names counts: [`Announced::Later`] for a file that comes back, since the Part
/// may have joined by `future` before it went.
pub fn hold_part(
    connection: &Connection,
    id: &PartId,
    announced: Announced,
) -> Result<(), StoreError> {
    let part = part(connection, id)?;
    if part.state == PartState::Skipped
        && let Some(want_id) = held_by(connection, &part.title_id, None)?
    {
        let want = read_want(connection, &want_id)?;
        let scope = want.scope();
        let covered = scope.is_empty()
            || !want.matched(&read_title(connection, &part.title_id)?)
            || scope.includes(&part, Announced::Before)
            || scope.includes(&part, announced);
        if !covered {
            return Ok(());
        }
    }
    set_part_state(connection, id, PartState::Available)
}

/// A Part's state as the Library reads it: one holding a live file is `available`, though
/// its Want's Scope leaves it `skipped`. The stored state is the Want's, so the Want never
/// counts, judges or searches it.
pub fn held_state(part: &Part, holds_file: bool) -> PartState {
    if holds_file && part.state == PartState::Skipped {
        PartState::Available
    } else {
        part.state
    }
}

/// The `skipped` Parts of `title_ids` that hold a live file.
fn skipped_holding_files(
    connection: &Connection,
    title_ids: &[&str],
) -> Result<HashSet<PartId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT part.id FROM part CROSS JOIN media_file ON media_file.part_id = part.id
         WHERE part.title_id IN (SELECT value FROM json_each(?1))
         AND json_extract(part.body, '$.state') = 'skipped'
         AND json_extract(media_file.body, '$.replaced_by') IS NULL
         AND json_extract(media_file.body, '$.gone_at') IS NULL",
    )?;
    let rows = statement.query_map([serde_json::to_string(title_ids)?], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// A title with counts of its parts and wants, as `title_list` and `title_read` give it.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct TitleSummary {
    pub title: Title,
    #[serde(flatten)]
    pub counts: PartCounts,
    /// Its want's `state`, by [`WantState::of_title`].
    pub want_state: Option<WantState>,
    /// While `want_state` is `not_matched`, what its last look-up came to; null while the first
    /// is under way.
    pub look_up: Option<AttemptOutcome>,
    /// In the library: at least one of its files is on disk. A title wanted with nothing
    /// held yet is only a want.
    pub held: bool,
    /// Its running downloads, one each, by the first episode each covers.
    pub downloads: Vec<DownloadProgress>,
    /// A running job holds one of its `available` parts: an upgrade.
    pub upgrading: bool,
    /// Bytes of its files on disk, a multi-episode file once.
    pub bytes: u64,
    /// The lowest resolution of its files on disk; null when one of them has none read,
    /// or none is on disk.
    pub resolution: Option<Resolution>,
    /// `cut_short`, `empty` or `unreadable` when one of its files on disk is: not whole.
    pub unchecked: Option<Unchecked>,
    /// How many of its files a refused scan found missing from their path, until a scan
    /// finds them moved or marks them gone.
    pub not_found: u32,
    /// What a player last said was watched of it; null when never watched, or no player
    /// syncs watch data.
    pub watched: Option<WatchData>,
}

/// One page of `title_list`.
#[derive(Debug)]
pub struct TitleListPage {
    pub titles: Vec<TitleSummary>,
    /// Titles matching the filter in all.
    pub total: u32,
    /// Those of `titles` [`wanting_better_titles`] keeps.
    pub wanting_better: HashSet<TitleId>,
    /// The Parts of `titles`.
    pub parts: PageParts,
    /// Of `titles`.
    pub figures: TitleFigures,
}

/// A leading article does not count in the order, so The Godfather sorts under G, beside
/// the initials the UI draws for it.
const SORT_NAME: &str = "CASE
        WHEN json_extract(title.body, '$.name') LIKE 'the %'
            THEN substr(json_extract(title.body, '$.name'), 5)
        WHEN json_extract(title.body, '$.name') LIKE 'an %'
            THEN substr(json_extract(title.body, '$.name'), 4)
        WHEN json_extract(title.body, '$.name') LIKE 'a %'
            THEN substr(json_extract(title.body, '$.name'), 3)
        ELSE json_extract(title.body, '$.name')
    END COLLATE NOCASE";

/// Every filter of a [`TitleFilter`], bound by [`FilterParams`]. `CROSS JOIN` keeps SQLite off
/// the live-by-Media-path index, which walks every live file for each Title (wants.md has the
/// timings). Locked is read at its stored key, `$.never_upgrade`. Tags compare without `-`, as
/// `Tag` does.
const TITLE_FILTER: &str = concat!(
    "json_extract(title.body, '$.removed_at') IS NULL
         AND (:kinds IS NULL
             OR json_extract(title.body, '$.kind') IN (SELECT value FROM json_each(:kinds)))
         AND (:name IS NULL OR ",
    name_has!(":name"),
    ")
         AND (:held IS NULL OR :held = (",
    in_library!(),
    "))
         AND (:tags IS NULL OR NOT EXISTS (SELECT 1 FROM json_each(:tags) AS wanted_tag
             WHERE NOT EXISTS (SELECT 1 FROM json_each(title.body, '$.tags') AS tag
                 WHERE replace(tag.key, '-', '') = replace(wanted_tag.value, '-', '')
                 AND tag.value <> 'removed')))
         AND (:resolutions IS NULL OR (",
    in_library!(),
    " AND NOT EXISTS (SELECT 1 FROM part CROSS JOIN media_file ON media_file.part_id = part.id
             WHERE part.title_id = title.id
             AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(media_file.body, '$.gone_at') IS NULL
             AND coalesce(json_extract(media_file.body, '$.quality.resolution'), '')
                 NOT IN (SELECT value FROM json_each(:resolutions)))))
         AND (:below IS NULL OR EXISTS (SELECT 1 FROM part CROSS JOIN media_file
             ON media_file.part_id = part.id
             WHERE part.title_id = title.id
             AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(media_file.body, '$.gone_at') IS NULL
             AND coalesce(json_extract(media_file.body, '$.quality.resolution'), '')
                 NOT IN (SELECT value FROM json_each(:below))))
         AND (NOT :unknown OR EXISTS (SELECT 1 FROM part CROSS JOIN media_file
             ON media_file.part_id = part.id
             WHERE part.title_id = title.id
             AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(media_file.body, '$.gone_at') IS NULL
             AND json_extract(media_file.body, '$.quality.resolution') IS NULL))
         AND (:title_ids IS NULL OR title.id IN (SELECT value FROM json_each(:title_ids)))
         AND (:profile IS NULL OR json_extract(title.body, '$.profile_id') = :profile)
         AND (:min_year IS NULL OR json_extract(title.body, '$.year') >= :min_year)
         AND (:max_year IS NULL OR json_extract(title.body, '$.year') <= :max_year)
         AND (:min_rating IS NULL OR json_extract(title.body, '$.rating') >= :min_rating)
         AND (NOT :locked OR json_extract(title.body, '$.never_upgrade'))
         AND (NOT :warned OR EXISTS (SELECT 1 FROM warning WHERE warning.title_id = title.id))
         AND (NOT :unwatched OR NOT EXISTS (SELECT 1 FROM watched WHERE watched.title_id = title.id
             AND json_extract(watched.body, '$.never_played') IS NULL))
         AND (:complete IS NULL
             OR :complete = (title.id NOT IN (SELECT value FROM json_each(:incomplete))))"
);

/// A [`TitleFilter`]'s values as [`TITLE_FILTER`] binds them.
struct FilterParams<'a> {
    filter: &'a TitleFilter,
    kinds: Option<String>,
    name: Option<String>,
    tags: Option<String>,
    resolutions: Option<String>,
    below: Option<String>,
    title_ids: Option<String>,
    profile: Option<String>,
    incomplete: Option<String>,
    /// Stored as its score, so compared as one.
    min_rating: Option<f64>,
}

impl<'a> FilterParams<'a> {
    fn new(connection: &Connection, filter: &'a TitleFilter) -> Result<Self, StoreError> {
        fn json_unless_empty<T: Serialize>(list: &[T]) -> Result<Option<String>, StoreError> {
            Ok(if list.is_empty() {
                None
            } else {
                Some(serde_json::to_string(list)?)
            })
        }
        // The resolutions at or above a level; a file with none read is below every level.
        let at_least = |level: Resolution| {
            let at_least: Vec<Resolution> = Resolution::ALL
                .iter()
                .copied()
                .filter(|resolution| *resolution >= level)
                .collect();
            serde_json::to_string(&at_least)
        };
        Ok(Self {
            filter,
            kinds: json_unless_empty(&filter.kinds)?,
            name: name_bound(filter.name.as_deref()),
            tags: json_unless_empty(&filter.tags)?,
            resolutions: filter.min_resolution.map(at_least).transpose()?,
            below: filter.below_resolution.map(at_least).transpose()?,
            title_ids: filter
                .title_ids
                .as_ref()
                .map(serde_json::to_string)
                .transpose()?,
            profile: filter.profile_id.as_ref().map(|id| id.as_str().to_owned()),
            min_rating: filter.min_rating.map(Rating::score),
            incomplete: match filter.complete {
                Some(_) => Some(serde_json::to_string(&incomplete_titles(connection)?)?),
                None => None,
            },
        })
    }

    fn bound(&self) -> [(&'static str, &dyn ToSql); 17] {
        [
            (":kinds", &self.kinds),
            (":name", &self.name),
            (":held", &self.filter.held),
            (":tags", &self.tags),
            (":resolutions", &self.resolutions),
            (":below", &self.below),
            (":unknown", &self.filter.resolution_unknown),
            (":title_ids", &self.title_ids),
            (":profile", &self.profile),
            (":min_year", &self.filter.min_year),
            (":max_year", &self.filter.max_year),
            (":min_rating", &self.min_rating),
            (":locked", &self.filter.locked),
            (":warned", &self.filter.warned),
            (":unwatched", &self.filter.unwatched),
            (":complete", &self.filter.complete),
            (":incomplete", &self.incomplete),
        ]
    }
}

/// The Titles not [`PartCounts::complete`], by the same count the card reads: out-ness hangs on
/// dates and today, so SQL cannot say it. Only a Title with a Part not `available` can be one.
fn incomplete_titles(connection: &Connection) -> Result<Vec<TitleId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT part.title_id FROM part
         WHERE json_extract(part.body, '$.state') != 'available'",
    )?;
    let rows = statement.query_map([], |row| row.get::<_, TitleId>(0))?;
    let candidates: Vec<TitleId> = rows.collect::<Result<_, _>>()?;
    Ok(part_counts(connection, &candidates)?
        .into_iter()
        .filter(|(_, counts)| !counts.complete())
        .map(|(id, _)| id)
        .collect())
}

/// One page of Titles in the filter's order, and how many match the filter in all.
pub fn titles(
    connection: &Connection,
    served: &Served,
    filter: &TitleFilter,
) -> Result<TitleListPage, StoreError> {
    titles_from(connection, served, filter, None, None)
}

/// [`titles`], reading no more what `parts` and `wanted` hold.
pub fn titles_from(
    connection: &Connection,
    served: &Served,
    filter: &TitleFilter,
    parts: Option<&Arc<StoredParts>>,
    wanted: Option<&Arc<WantedTitles>>,
) -> Result<TitleListPage, StoreError> {
    let params = FilterParams::new(connection, filter)?;
    let order = filter.sort.order_by();
    // The count rides on the page's own walk of the filter, not a second one.
    let mut statement = connection.prepare(&format!(
        "SELECT title.id, count(*) OVER () FROM title
         WHERE {TITLE_FILTER}
         ORDER BY {order}
         LIMIT :limit OFFSET :offset"
    ))?;
    let paging: [(&str, &dyn ToSql); 2] = [(":limit", &filter.limit), (":offset", &filter.offset)];
    let bound: Vec<(&str, &dyn ToSql)> = params.bound().into_iter().chain(paging).collect();
    let rows = statement.query_map(&bound[..], |row| {
        Ok((row.get::<_, TitleId>(0)?, row.get::<_, u32>(1)?))
    })?;
    let mut ids: Vec<TitleId> = Vec::new();
    let mut total = None;
    for row in rows {
        let (id, matching) = row?;
        total = Some(matching);
        ids.push(id);
    }
    // An empty page carries no count: past the end it is counted on its own.
    let total = match total {
        Some(total) => total,
        // Empty from the first row on means nothing matches.
        None if filter.offset == 0 && filter.limit > 0 => 0,
        None => connection.query_row(
            &format!("SELECT count(*) FROM title WHERE {TITLE_FILTER}"),
            &params.bound()[..],
            |row| row.get(0),
        )?,
    };
    let id_refs: Vec<&TitleId> = ids.iter().collect();
    let titles = listed(connection, &id_refs, filter.held, wanted.map(Arc::as_ref))?;
    let parts = match parts {
        Some(parts) => PageParts::running(connection, &id_refs, Arc::clone(parts))?,
        None => PageParts::read(connection, &id_refs)?,
    };
    let served = &match wanted {
        Some(wanted) => served.clone().with_judged(Arc::clone(wanted)),
        None => served.clone(),
    };
    let figures = TitleFigures::of_page(connection, &id_refs, wanted.map(Arc::as_ref))?;
    let wants = wants_of_page(connection, served, &ids, &parts, Some(&figures.placed))?;
    // A Want's progress already judged its files: only a Title without one is judged again.
    let mut wanting_better: HashSet<TitleId> = (wants.iter())
        .filter(|(_, detail)| detail.want.progress.wants_better_reason.is_some())
        .map(|(id, _)| id.clone())
        .collect();
    let without: Vec<&TitleId> = ids.iter().filter(|id| !wants.contains_key(*id)).collect();
    if !without.is_empty() {
        wanting_better.extend(wanting_better_titles(connection, served, Some(&without))?);
    }
    Ok(TitleListPage {
        titles: summaries(connection, titles, wants, (&parts, &figures))?,
        total,
        wanting_better,
        parts,
        figures,
    })
}

/// Each Title in the order of `ids`, with whether it is [`IN_LIBRARY`], which a filter on `held`
/// has said already.
fn listed(
    connection: &Connection,
    ids: &[&TitleId],
    held: Option<bool>,
    wanted: Option<&WantedTitles>,
) -> Result<Vec<(Title, bool)>, StoreError> {
    let kept = |id: &TitleId| wanted.and_then(|wanted| wanted.titles.get(id));
    let json = |ids: &[&TitleId]| {
        serde_json::to_string(&ids.iter().map(|id| id.as_str()).collect::<Vec<_>>())
    };
    let rest: Vec<&TitleId> = (ids.iter().copied())
        .filter(|id| kept(id).is_none())
        .collect();
    let mut read: HashMap<TitleId, Title> = match rest.is_empty() {
        true => HashMap::new(),
        false => titles_where(
            connection,
            "id IN (SELECT value FROM json_each(?1))",
            [json(&rest)?],
        )?
        .into_iter()
        .map(|title| (title.id.clone(), title))
        .collect(),
    };
    let in_library: HashMap<TitleId, bool> = match held {
        Some(held) => ids.iter().map(|id| ((*id).clone(), held)).collect(),
        None => connection
            .prepare(&format!(
                "SELECT title.id, {IN_LIBRARY} FROM title
                 WHERE title.id IN (SELECT value FROM json_each(?1))"
            ))?
            .query_map([json(ids)?], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?,
    };
    Ok((ids.iter())
        .filter_map(|id| {
            let title = read.remove(*id).or_else(|| kept(id).cloned())?;
            Some((title, in_library.get(*id).copied().unwrap_or_default()))
        })
        .collect())
}

/// What the store knows of a Title's Media path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TitleMediaPaths {
    /// The Media path its live files are in.
    pub current: Option<MediaPathId>,
    /// The Media path a person picked at title_create, or a move's Tasks move it to.
    pub picked: Option<MediaPathId>,
}

/// The Media path of the Title's newest live file, where its next ones go too. While a file is
/// outside the picked Media path, the newest of those: a Title whose move is part done stays
/// where it is moving from. `picked` reads the Title's body once, not once a file: a
/// long show's holds its Episode orders, tens of kB.
const NEWEST_FILE_MEDIA_PATH: &str = "(SELECT media_file.media_path_id
     FROM (SELECT json_extract(title.body, '$.picked_media_path_id') AS id) AS picked
     CROSS JOIN part CROSS JOIN media_file ON media_file.part_id = part.id
     WHERE part.title_id = title.id
     AND json_extract(media_file.body, '$.replaced_by') IS NULL
     AND json_extract(media_file.body, '$.gone_at') IS NULL
     ORDER BY media_file.media_path_id IS picked.id,
         media_file.id DESC
     LIMIT 1)";

/// The Title's Media paths; none for a Title not stored.
pub fn media_paths_of_title(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<TitleMediaPaths, StoreError> {
    Ok(media_paths_of_titles(connection, &[title_id])?
        .remove(title_id)
        .unwrap_or_default())
}

/// Each stored Title's Media paths, in one statement.
pub fn media_paths_of_titles(
    connection: &Connection,
    title_ids: &[&TitleId],
) -> Result<HashMap<TitleId, TitleMediaPaths>, StoreError> {
    let ids = serde_json::to_string(&title_ids.iter().map(|id| id.as_str()).collect::<Vec<_>>())?;
    let mut statement = connection.prepare(&format!(
        "SELECT title.id, {NEWEST_FILE_MEDIA_PATH},
             json_extract(title.body, '$.picked_media_path_id')
         FROM title WHERE title.id IN (SELECT value FROM json_each(?1))"
    ))?;
    let rows = statement.query_map([ids], |row| {
        Ok((
            row.get::<_, TitleId>(0)?,
            TitleMediaPaths {
                current: row.get::<_, Option<String>>(1)?.map(MediaPathId::new),
                picked: row.get::<_, Option<String>>(2)?.map(MediaPathId::new),
            },
        ))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Every Title the filter matches, its paging aside, with its Media paths: for the caller to
/// place each with `media_path_choice::choose`, which the wants crate cannot call.
pub fn titles_to_place(
    connection: &Connection,
    filter: &TitleFilter,
) -> Result<Vec<(Title, TitleMediaPaths)>, StoreError> {
    let params = FilterParams::new(connection, filter)?;
    let mut statement = connection.prepare(&format!(
        "SELECT title.id, title.body, {NEWEST_FILE_MEDIA_PATH} FROM title WHERE {TITLE_FILTER}"
    ))?;
    let rows = statement.query_map(&params.bound()[..], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
        ))
    })?;
    let mut placing = Vec::new();
    for row in rows {
        let (id, body, current) = row?;
        let record: TitleRecord = record::decode("title", &id, &body)?;
        let media_paths = TitleMediaPaths {
            current: current.map(MediaPathId::new),
            picked: record.picked_media_path_id.clone(),
        };
        placing.push((record.title(), media_paths));
    }
    Ok(placing)
}

/// One Title as `title_list` would list it.
pub fn summary(
    connection: &Connection,
    served: &Served,
    id: &TitleId,
) -> Result<TitleSummary, StoreError> {
    let title = title(connection, id)?;
    let held: bool = connection.query_row(
        &format!("SELECT {IN_LIBRARY} FROM title WHERE title.id = ?1"),
        [id],
        |row| row.get(0),
    )?;
    let parts = PageParts::read(connection, &[id])?;
    let wants = wants_of_page(connection, served, std::slice::from_ref(id), &parts, None)?;
    let figures = TitleFigures::read(connection, &[id])?;
    let mut summaries = summaries(connection, vec![(title, held)], wants, (&parts, &figures))?;
    summaries
        .pop()
        .ok_or_else(|| StoreError::NotFound(format!("title {id}")))
}

/// Each Title, with whether it is held, counted; `wants` is [`wants_of_titles`] of them.
fn summaries(
    connection: &Connection,
    titles: Vec<(Title, bool)>,
    wants: HashMap<TitleId, WantDetail>,
    read: (&PageParts, &TitleFigures),
) -> Result<Vec<TitleSummary>, StoreError> {
    let held: HashSet<&TitleId> = titles
        .iter()
        .filter_map(|(title, held)| held.then_some(&title.id))
        .collect();
    let states = wants
        .into_iter()
        .filter_map(|(id, detail)| {
            let state = detail.want.state.of_title(held.contains(&id))?;
            Some((id, state))
        })
        .collect();
    counted(connection, titles, states, Some(read))
}

/// Each listed Want's Title as `title_list` counts it, so the Wants page and the Library
/// draw one card. Its state is the Want's, already worked out. `counted` hands each Title's
/// figures to one card only, which holds because `want.title_id` is UNIQUE.
pub fn want_summaries(
    connection: &Connection,
    wants: &[WantDetail],
) -> Result<Vec<TitleSummary>, StoreError> {
    let ids: Vec<&str> = wants
        .iter()
        .map(|detail| detail.want.title.id.as_str())
        .collect();
    let mut statement = connection.prepare(&format!(
        "SELECT title.id, {IN_LIBRARY} FROM title WHERE title.id IN (SELECT value FROM json_each(?1))"
    ))?;
    let held = statement
        .query_map([serde_json::to_string(&ids)?], |row| {
            Ok((row.get::<_, TitleId>(0)?, row.get::<_, bool>(1)?))
        })?
        .collect::<Result<HashMap<TitleId, bool>, _>>()?;
    let titles = wants
        .iter()
        .map(|detail| {
            let title = detail.want.title.clone();
            // Never a miss: each Want was just read joined to its Title row.
            let held = held.get(&title.id).copied().unwrap_or_default();
            (title, held)
        })
        .collect();
    let states = wants
        .iter()
        .map(|detail| (detail.want.title.id.clone(), detail.want.state))
        .collect();
    counted(connection, titles, states, None)
}

/// `read`: the Titles' Parts and figures when already read.
fn counted(
    connection: &Connection,
    titles: Vec<(Title, bool)>,
    mut states: HashMap<TitleId, WantState>,
    read: Option<(&PageParts, &TitleFigures)>,
) -> Result<Vec<TitleSummary>, StoreError> {
    let ids: Vec<TitleId> = titles.iter().map(|(title, _)| title.id.clone()).collect();
    let mut downloads = downloads(connection, &ids)?;
    let mut counts = match read {
        Some((parts, _)) => {
            let film_years = (titles.iter())
                .map(|(title, _)| {
                    (
                        title.id.clone(),
                        ReleaseDates::film_year(title.kind, title.year),
                    )
                })
                .collect();
            let read = (ids.iter())
                .flat_map(|id| parts.stored.of(id).iter().map(|record| record.part.clone()))
                .collect();
            let shadowed = (ids.iter())
                .flat_map(|id| parts.of(id))
                .filter(|(_, job)| job.shadowed)
                .map(|(record, _)| record.part.id.clone())
                .collect();
            counts_of(connection, &ids, read, &shadowed, &film_years)?
        }
        None => part_counts(connection, &ids)?,
    };
    let (on_disk, not_found) = match read {
        Some((_, figures)) => (&figures.on_disk, &figures.not_found),
        None => {
            let ids: Vec<&TitleId> = ids.iter().collect();
            (&on_disk(connection, &ids)?, &not_found(connection, &ids)?)
        }
    };
    let mut watched = crate::watched::of_titles(connection, &ids)?;
    let upgrading: HashSet<TitleId> = upgrades(connection, &ids)?
        .into_iter()
        .map(|upgrade| upgrade.title_id)
        .collect();
    let unmatched = (states.iter()).filter(|(_, state)| **state == WantState::NotMatched);
    let mut look_ups = last_look_ups(connection, unmatched.map(|(id, _)| id))?;
    let summaries: Vec<TitleSummary> = titles
        .into_iter()
        .map(|(title, held)| {
            let OnDisk {
                bytes,
                resolution,
                unchecked,
            } = on_disk.get(&title.id).copied().unwrap_or_default();
            TitleSummary {
                downloads: downloads.remove(&title.id).unwrap_or_default(),
                want_state: states.remove(&title.id),
                look_up: look_ups.remove(&title.id).map(|last| last.outcome),
                upgrading: upgrading.contains(&title.id),
                counts: counts.remove(&title.id).unwrap_or_default(),
                not_found: not_found.get(&title.id).copied().unwrap_or_default(),
                watched: watched.remove(&title.id),
                title,
                held,
                bytes,
                resolution,
                unchecked,
            }
        })
        .collect();
    Ok(summaries)
}

/// An `available` part a running job holds: an upgrade.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct PartUpgrade {
    #[serde(skip)]
    pub title_id: TitleId,
    pub part_id: PartId,
    pub job_id: JobId,
}

/// Every [`UPGRADE`] of the Titles: the one rule behind `upgrading` and `title_read`'s
/// `upgrades`. A done Want's working word counts only a [`WORKING_UPGRADE`].
pub fn upgrades(
    connection: &Connection,
    title_ids: &[TitleId],
) -> Result<Vec<PartUpgrade>, StoreError> {
    let ids = serde_json::to_string(&title_ids.iter().map(TitleId::as_str).collect::<Vec<_>>())?;
    let mut statement = connection.prepare(&format!(
        "SELECT part.title_id, part.id, job.id FROM part {UPGRADE}
             AND part.title_id IN (SELECT value FROM json_each(?1))
         ORDER BY part.id"
    ))?;
    let rows = statement.query_map([ids], |row| {
        Ok(PartUpgrade {
            title_id: row.get(0)?,
            part_id: row.get(1)?,
            job_id: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[derive(Debug, Clone, Copy, Default)]
struct OnDisk {
    bytes: u64,
    /// Unknown is lowest.
    resolution: Option<Resolution>,
    unchecked: Option<Unchecked>,
}

/// How many live files of each Title are marked `not_found`, a multi-episode file once.
fn not_found(
    connection: &Connection,
    title_ids: &[&TitleId],
) -> Result<HashMap<TitleId, u32>, StoreError> {
    let ids = serde_json::to_string(&title_ids.iter().map(|id| id.as_str()).collect::<Vec<_>>())?;
    let mut statement = connection.prepare(
        "SELECT part.title_id, count(DISTINCT media_file.media_path_id || '/' || media_file.path)
         FROM part CROSS JOIN media_file ON media_file.part_id = part.id
         WHERE part.title_id IN (SELECT value FROM json_each(?1))
         AND json_extract(media_file.body, '$.not_found') = 1
         AND json_extract(media_file.body, '$.replaced_by') IS NULL
         AND json_extract(media_file.body, '$.gone_at') IS NULL
         GROUP BY part.title_id",
    )?;
    let rows = statement.query_map([&ids], |row| {
        Ok((row.get::<_, TitleId>(0)?, row.get::<_, u32>(1)?))
    })?;
    let mut counts = HashMap::new();
    for row in rows {
        let (id, count) = row?;
        counts.insert(id, count);
    }
    Ok(counts)
}

/// Each held Title's [`HELD_BYTES`], lowest resolution on disk, and whether a file is
/// cut short, empty or unreadable.
fn on_disk(
    connection: &Connection,
    title_ids: &[&TitleId],
) -> Result<HashMap<TitleId, OnDisk>, StoreError> {
    let ids = serde_json::to_string(&title_ids.iter().map(|id| id.as_str()).collect::<Vec<_>>())?;
    let mut on_disk = HashMap::new();
    let mut statement = connection.prepare(&format!(
        "SELECT title.id, {HELD_BYTES} FROM title
         WHERE title.id IN (SELECT value FROM json_each(?1))"
    ))?;
    let rows = statement.query_map([&ids], |row| {
        Ok((row.get::<_, TitleId>(0)?, row.get::<_, i64>(1)?))
    })?;
    for row in rows {
        let (id, bytes) = row?;
        if let Ok(bytes @ 1..) = u64::try_from(bytes) {
            on_disk.insert(
                id,
                OnDisk {
                    bytes,
                    ..OnDisk::default()
                },
            );
        }
    }
    // Two walks, each from its covering index, not one reading every file's body.
    let mut statement = connection.prepare(
        "SELECT DISTINCT part.title_id, json_extract(media_file.body, '$.quality.resolution')
         FROM part CROSS JOIN media_file ON media_file.part_id = part.id
         WHERE part.title_id IN (SELECT value FROM json_each(?1))
         AND json_extract(media_file.body, '$.replaced_by') IS NULL
         AND json_extract(media_file.body, '$.gone_at') IS NULL",
    )?;
    let rows = statement.query_map([&ids], |row| {
        Ok((row.get::<_, TitleId>(0)?, row.get::<_, Option<String>>(1)?))
    })?;
    let mut lowest: HashMap<TitleId, Option<Resolution>> = HashMap::new();
    for row in rows {
        let (id, resolution) = row?;
        // A resolution this build does not know counts as unknown.
        let resolution: Option<Resolution> = resolution
            .and_then(|text| serde_json::from_value(serde_json::Value::String(text)).ok());
        let low = lowest.entry(id).or_insert(resolution);
        *low = (*low).min(resolution);
    }
    // With the resolution, so the last unfinished one listed is the one a single walk of both
    // would end on.
    let mut statement = connection.prepare(
        "SELECT DISTINCT part.title_id, json_extract(media_file.body, '$.quality.resolution'),
             json_extract(media_file.body, '$.unchecked')
         FROM part CROSS JOIN media_file ON media_file.part_id = part.id
         WHERE part.title_id IN (SELECT value FROM json_each(?1))
         AND json_extract(media_file.body, '$.unchecked') IS NOT NULL
         AND json_extract(media_file.body, '$.replaced_by') IS NULL
         AND json_extract(media_file.body, '$.gone_at') IS NULL",
    )?;
    let rows = statement.query_map([&ids], |row| {
        Ok((row.get::<_, TitleId>(0)?, row.get::<_, String>(2)?))
    })?;
    for row in rows {
        let (id, unchecked) = row?;
        let unfinished = unchecked.parse().ok().filter(|why| {
            matches!(
                why,
                Unchecked::CutShort | Unchecked::Empty | Unchecked::Unreadable
            )
        });
        if unfinished.is_some() {
            on_disk.entry(id).or_default().unchecked = unfinished;
        }
    }
    for (id, resolution) in lowest {
        on_disk.entry(id).or_default().resolution = resolution;
    }
    Ok(on_disk)
}

/// Counted against a show's held episodes: out ([`part::is_out`] among `listed`), `skipped`
/// ones too. A special counts only out and not `skipped`: a show is wanted without its
/// specials unless asked, so one nobody wanted is no gap.
fn counted_out(part: &Part, listed: &[&Part], film_year: Option<u16>, today: &str) -> bool {
    part::is_out(
        part,
        listed.iter().copied(),
        film_year,
        Some(part.state),
        today,
    ) && (part.season != Some(0) || part.state != PartState::Skipped)
}

/// Each Title's [`PartCounts`], its Parts read by [`held_state`].
fn part_counts(
    connection: &Connection,
    title_ids: &[TitleId],
) -> Result<HashMap<TitleId, PartCounts>, StoreError> {
    let ids: Vec<&str> = title_ids.iter().map(|id| id.as_str()).collect();
    let parts = parts_where(
        connection,
        "title_id IN (SELECT value FROM json_each(?1))",
        [serde_json::to_string(&ids)?],
    )?;
    let film_years: HashMap<TitleId, Option<u16>> = titles_where(
        connection,
        "title.id IN (SELECT value FROM json_each(?1))",
        [serde_json::to_string(&ids)?],
    )?
    .into_iter()
    .map(|title| (title.id, ReleaseDates::film_year(title.kind, title.year)))
    .collect();
    let mut statement = connection.prepare(&format!(
        "SELECT part.id FROM part WHERE title_id IN (SELECT value FROM json_each(?1))
         AND EXISTS ({SHADOWED_JOB} AND job_part.part_id = part.id)"
    ))?;
    let shadowed = statement
        .query_map([serde_json::to_string(&ids)?], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    counts_of(connection, title_ids, parts, &shadowed, &film_years)
}

/// [`part_counts`] of the Titles' `parts`.
fn counts_of(
    connection: &Connection,
    title_ids: &[TitleId],
    mut parts: Vec<Part>,
    shadowed: &HashSet<PartId>,
    film_years: &HashMap<TitleId, Option<u16>>,
) -> Result<HashMap<TitleId, PartCounts>, StoreError> {
    let ids: Vec<&str> = title_ids.iter().map(|id| id.as_str()).collect();
    let holding = skipped_holding_files(connection, &ids)?;
    for part in &mut parts {
        part.state = held_state(part, holding.contains(&part.id));
    }
    let today = date::today();
    let mut of_title: HashMap<&TitleId, Vec<&Part>> = HashMap::new();
    for part in &parts {
        of_title.entry(&part.title_id).or_default().push(part);
    }
    Ok(of_title
        .into_iter()
        .map(|(id, parts)| {
            let film_year = film_years.get(id).copied().flatten();
            (
                id.clone(),
                PartCounts::of(parts, shadowed, film_year, &today),
            )
        })
        .collect())
}

/// The Title of every Want.
pub fn wanted_titles(connection: &Connection) -> Result<Vec<Title>, StoreError> {
    let wants = records_where(connection, "TRUE", [])?;
    Ok(wants.into_iter().map(|(_, title)| title.title()).collect())
}

/// The open Wants not matched yet: what each misses is known at its match.
pub fn not_matched(connection: &Connection) -> Result<u32, StoreError> {
    let count = concat!(
        "SELECT count(*) FROM want JOIN title ON title.id = want.title_id WHERE ",
        open_want!(),
        " AND NOT ",
        matched_want!()
    );
    Ok(connection.query_row(count, [], |row| row.get(0))?)
}

/// The Title of every matched Want, oldest Want first.
pub fn matched_titles(connection: &Connection) -> Result<Vec<Title>, StoreError> {
    let wants = records_where(
        connection,
        concat!(matched_want!(), " ORDER BY want.id"),
        [],
    )?;
    Ok(wants.into_iter().map(|(_, title)| title.title()).collect())
}

/// A Part to search for, with its Title's Profile.
#[derive(Debug, Clone, PartialEq)]
pub struct WantedPart {
    pub profile_id: ProfileId,
    pub part: Part,
}

/// Which `missing` Parts are looked for, by a search and a Feed alike:
/// not one the source dropped.
const SEARCHED: &str = "NOT coalesce(json_extract(part.body, '$.dropped'), 0)";

/// Every `missing` Part of a Title with a matched Want, oldest Title first, that is
/// [`SEARCHED`].
pub fn missing(connection: &Connection) -> Result<Vec<WantedPart>, StoreError> {
    let (state, condition) = missing_parts();
    wanted(connection, state, &condition)
}

fn missing_parts() -> (PartState, String) {
    let condition = format!(
        "EXISTS (SELECT 1 FROM want WHERE want.title_id = title.id AND {MATCHED_WANT})
         AND {SEARCHED}"
    );
    (PartState::Missing, condition)
}

/// The Title's `missing` Parts that are [`SEARCHED`].
pub fn missing_of(connection: &Connection, title_id: &TitleId) -> Result<Vec<PartId>, StoreError> {
    let records = part_records(
        connection,
        &format!("title_id = ?1 AND json_extract(part.body, '$.state') = ?2 AND {SEARCHED}"),
        params![title_id, PartState::Missing.as_str()],
    )?;
    Ok(records.into_iter().map(|record| record.part.id).collect())
}

/// Every `available` Part whose Title's Want is matched and open: what a Feed may upgrade. Only
/// a Want looks for better. Not while the Title's `file_gone` is open: the gone file reopened the Want, and nothing downloads until a person answers
/// (BEHAVIORS.md 8.4).
pub fn available(connection: &Connection) -> Result<Vec<WantedPart>, StoreError> {
    wanted(connection, PartState::Available, AVAILABLE)
}

const AVAILABLE: &str = concat!(
    "json_extract(title.body, '$.removed_at') IS NULL
     AND EXISTS (SELECT 1 FROM want WHERE want.title_id = title.id AND ",
    matched_want!(),
    " AND ",
    open_want!(),
    ")
     AND NOT EXISTS (SELECT 1 FROM warning WHERE warning.title_id = title.id
         AND json_extract(warning.body, '$.kind') = 'file_gone')
     AND NOT ",
    kept_as_is!()
);

/// Every `available` Part of a matched, fulfilled Want. A Feed Release or an ask may still
/// replace its file.
pub fn available_done(connection: &Connection) -> Result<Vec<WantedPart>, StoreError> {
    wanted(connection, PartState::Available, AVAILABLE_DONE)
}

const AVAILABLE_DONE: &str = concat!(
    "json_extract(title.body, '$.removed_at') IS NULL
     AND EXISTS (SELECT 1 FROM want WHERE want.title_id = title.id AND ",
    matched_want!(),
    " AND ",
    done_want!(),
    ")
     AND NOT ",
    kept_as_is!()
);

/// The Title's `available` Parts a search may bring a better file for: [`available`]'s and
/// [`available_done`]'s, an open `file_gone` or not. That holds back a Feed; a search is asked for.
pub fn available_of(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Vec<WantedPart>, StoreError> {
    wanted_with(
        connection,
        AVAILABLE_OF,
        params![PartState::Available.as_str(), title_id],
    )
}

const AVAILABLE_OF: &str = concat!(
    "title.id = ?2 AND json_extract(title.body, '$.removed_at') IS NULL
     AND EXISTS (SELECT 1 FROM want WHERE want.title_id = title.id AND ",
    matched_want!(),
    " AND (",
    open_want!(),
    " OR ",
    done_want!(),
    "))
     AND NOT ",
    kept_as_is!()
);

/// Whether the Title's Want is open: then a Feed and an ask upgrade its held files.
pub fn is_open(connection: &Connection, title_id: &TitleId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        concat!(
            "SELECT EXISTS (SELECT 1 FROM want JOIN title ON title.id = want.title_id
             WHERE want.title_id = ?1 AND ",
            open_want!(),
            ")"
        ),
        [title_id],
        |row| row.get(0),
    )?)
}

/// [`is_open`] and [`is_done`] of each of the Titles, in one read; a Title with no Want has no
/// entry.
pub fn open_or_done(
    connection: &Connection,
    title_ids: &[&TitleId],
) -> Result<HashMap<TitleId, (bool, bool)>, StoreError> {
    let ids = serde_json::to_string(&title_ids.iter().map(|id| id.as_str()).collect::<Vec<_>>())?;
    let mut statement = connection.prepare(concat!(
        "SELECT want.title_id, ",
        open_want!(),
        ", ",
        done_want!(),
        " FROM want JOIN title ON title.id = want.title_id
         WHERE want.title_id IN (SELECT value FROM json_each(?1))"
    ))?;
    let rows = statement.query_map([ids], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Whether the Title's Want is done: then a Release replaces a held file only from a higher
/// Level.
pub fn is_done(connection: &Connection, title_id: &TitleId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        concat!(
            "SELECT EXISTS (SELECT 1 FROM want JOIN title ON title.id = want.title_id
             WHERE want.title_id = ?1 AND ",
            done_want!(),
            ")"
        ),
        [title_id],
        |row| row.get(0),
    )?)
}

/// Whether the Title's Want has a [`WantRecord::held_scope`]: nobody left out its `skipped`
/// Parts.
pub fn is_held_scope(connection: &Connection, title_id: &TitleId) -> Result<bool, StoreError> {
    match held_by(connection, title_id, None)? {
        Some(id) => Ok(read_want(connection, &id)?.held_scope),
        None => Ok(false),
    }
}

/// Whether the Title has a Want that is not matched ([`matched_want`]): nothing is searched
/// for it (BEHAVIORS.md 1.2).
pub fn is_not_matched(connection: &Connection, title_id: &TitleId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        concat!(
            "SELECT EXISTS (SELECT 1 FROM want JOIN title ON title.id = want.title_id
                 WHERE want.title_id = ?1 AND NOT ",
            matched_want!(),
            ")"
        ),
        [title_id],
        |row| row.get(0),
    )?)
}

/// Whether the Title's Want is canceled: then no Part of it is wanted, a held one included.
pub fn is_canceled(connection: &Connection, title_id: &TitleId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        concat!(
            "SELECT EXISTS (SELECT 1 FROM want WHERE want.title_id = ?1 AND ",
            canceled_want!(),
            ")"
        ),
        [title_id],
        |row| row.get(0),
    )?)
}

/// Why nothing cancels a Download between its last byte and its place in the Library.
pub const MOVING: &str = "its download is moving into the library";

/// A running Job whose Download is complete and not placed yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moving {
    pub job_id: JobId,
    picked: bool,
    pub(crate) part_ids: Vec<PartId>,
}

/// The Title's Jobs nothing may cancel (BEHAVIORS.md 5.15). None while no Media path takes the
/// Title, or its Media path is not loaded: such a Download moves nowhere, so it can still be
/// canceled.
pub fn moving(
    connection: &Connection,
    unplaceable_of: &UnplaceableOf,
    title_id: &TitleId,
) -> Result<Vec<Moving>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT job.id, coalesce(json_extract(job.body, '$.picked'), 0),
             json_group_array(part.id)
         FROM job JOIN job_part ON job_part.job_id = job.id JOIN part ON part.id = job_part.part_id
         WHERE job.title_id = ?1 AND json_extract(job.body, '$.state') = 'running'
             AND json_extract(job.body, '$.client_download_id') IS NOT NULL
         GROUP BY job.id
         HAVING json_extract(job.body, '$.stage') IN ('process', 'place')
             OR json_extract(job.body, '$.stage') = 'fetch'
                 AND max(coalesce(json_extract(part.body, '$.download.state') = ?2
                     AND json_extract(part.body, '$.download.client_download_id')
                         = json_extract(job.body, '$.client_download_id'), 0))",
    )?;
    let rows = statement.query_map(
        params![title_id, DownloadState::Completed.as_str()],
        |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, String>(2)?)),
    )?;
    let mut moving = Vec::new();
    for row in rows {
        let (job_id, picked, part_ids) = row?;
        moving.push(Moving {
            job_id,
            picked,
            part_ids: serde_json::from_str(&part_ids)?,
        });
    }
    if moving.is_empty() {
        return Ok(moving);
    }
    if moves_nowhere(connection, unplaceable_of, &title(connection, title_id)?)? {
        moving.clear();
    }
    Ok(moving)
}

/// Whether the Title's complete Download waits: no Media path takes it, or its own is not
/// loaded.
pub fn moves_nowhere(
    connection: &Connection,
    unplaceable_of: &UnplaceableOf,
    title: &Title,
) -> Result<bool, StoreError> {
    let why = unplaceable_of(connection, &[title], None)?.remove(&title.id);
    Ok(matches!(
        why,
        Some(Unplaceable::NoMediaPath(_) | Unplaceable::NotLoaded(_))
    ))
}

/// Refuses a change, in the transaction that made it, that leaves a [`moving`] Job nothing
/// to place.
pub fn refuse_to_stop_moving(
    connection: &Connection,
    unplaceable_of: &UnplaceableOf,
    title_id: &TitleId,
) -> Result<(), StoreError> {
    let moving = moving(connection, unplaceable_of, title_id)?;
    if moving.is_empty() {
        return Ok(());
    }
    let title = title(connection, title_id)?;
    let canceled = title.removed || is_canceled(connection, title_id)?;
    let parts = parts(connection, title_id)?;
    for job in moving {
        let held = parts.iter().filter(|part| job.part_ids.contains(&part.id));
        if canceled || wants_none(&title, job.picked, held) {
            return Err(StoreError::Conflict(MOVING.into()));
        }
    }
    Ok(())
}

/// Whether none of a Job's Parts is wanted any more. A Re-scope leaving a Part out leaves it
/// `skipped`, held or not (BEHAVIORS.md 1.28). A Locked Title wants no better file, unless a
/// person `picked` one.
pub fn wants_none<'a>(
    title: &Title,
    picked: bool,
    mut held: impl Iterator<Item = &'a Part>,
) -> bool {
    let kept = |part: &Part| title.locked && !picked && part.state == PartState::Available;
    held.all(|part| part.state == PartState::Skipped || kept(part))
}

fn wanted_rows(columns: &str, condition: &str) -> String {
    format!(
        "SELECT json_extract(title.body, '$.profile_id'), {columns}
         FROM title JOIN part ON part.title_id = title.id
         WHERE json_extract(title.body, '$.profile_id') IS NOT NULL
             AND json_extract(part.body, '$.state') = ?1 AND {condition}
         ORDER BY title.id, json_extract(part.body, '$.season'),
             json_extract(part.body, '$.number'), part.id"
    )
}

fn wanted(
    connection: &Connection,
    state: PartState,
    condition: &str,
) -> Result<Vec<WantedPart>, StoreError> {
    wanted_with(connection, condition, [state.as_str()])
}

/// [`wanted`], its state `?1` and what else `condition` names in `params`.
fn wanted_with(
    connection: &Connection,
    condition: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<WantedPart>, StoreError> {
    let mut statement = connection.prepare(&wanted_rows("part.id, part.body", condition))?;
    let rows = statement.query_map(params, |row| {
        Ok((
            ProfileId::new(row.get::<_, String>(0)?),
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut wanted = Vec::new();
    for row in rows {
        let (profile_id, id, body) = row?;
        let record: PartRecord = record::decode("part", &id, &body)?;
        wanted.push(WantedPart {
            profile_id,
            part: record.part,
        });
    }
    Ok(wanted)
}

/// Every Part of the Title, in scope or not.
pub fn parts(connection: &Connection, title_id: &TitleId) -> Result<Vec<Part>, StoreError> {
    parts_where(
        connection,
        "title_id = ?1 ORDER BY json_extract(body, '$.season'),
             json_extract(body, '$.number'), id",
        [title_id],
    )
}

/// What judging a Title's files reads of its Parts: each one's state, in [`parts`] order, and
/// [`running_minutes`].
#[derive(Debug, Clone, Default)]
pub struct TitleParts {
    pub states: Vec<(PartId, PartState)>,
    pub running: HashMap<PartId, u32>,
}

/// [`TitleParts`] of each Title, in one statement for them all and without reading each
/// Part whole; a Title with no Part has no entry.
pub fn parts_of_titles(
    connection: &Connection,
    title_ids: &[&TitleId],
) -> Result<HashMap<TitleId, TitleParts>, StoreError> {
    let ids = serde_json::to_string(&title_ids.iter().map(|id| id.as_str()).collect::<Vec<_>>())?;
    let mut statement = connection.prepare(
        "SELECT id, title_id, json_extract(body, '$.state'),
             json_extract(body, '$.running_minutes')
         FROM part WHERE title_id IN (SELECT value FROM json_each(?1))
         ORDER BY json_extract(body, '$.season'), json_extract(body, '$.number'), id",
    )?;
    let rows = statement.query_map([ids], |row| {
        let state: String = row.get(2)?;
        Ok((
            row.get::<_, PartId>(0)?,
            row.get::<_, TitleId>(1)?,
            state
                .parse::<PartState>()
                .map_err(|e| record::invalid(2, e))?,
            row.get::<_, Option<i64>>(3)?,
        ))
    })?;
    let mut of_titles: HashMap<TitleId, TitleParts> = HashMap::new();
    for row in rows {
        let (id, title_id, state, minutes) = row?;
        let of_title = of_titles.entry(title_id).or_default();
        if let Some(minutes) = minutes.and_then(|minutes| u32::try_from(minutes).ok())
            && minutes > 0
        {
            of_title.running.insert(id.clone(), minutes);
        }
        of_title.states.push((id, state));
    }
    Ok(of_titles)
}

pub fn part(connection: &Connection, id: &PartId) -> Result<Part, StoreError> {
    Ok(read_part(connection, id)?.part)
}

/// The Title [`is_same`] as the one a file's names say, removed ones too. A matched show
/// counts: its new episodes are adopted into it.
pub fn title_named(
    connection: &Connection,
    kind: Kind,
    name: &str,
    year: Option<u16>,
    ids: &ExternalIds,
) -> Result<Option<Title>, StoreError> {
    let named = Named {
        kind,
        name,
        year,
        ids,
    };
    (find_title(connection, &named, None, SameBy::IdOrName)?)
        .map(|id| title(connection, &id))
        .transpose()
}

/// The Title [`is_same`] as the one named, or a new one; `true` when it was created. `None`
/// when that Title was removed: its files are left alone.
pub fn title_for(
    connection: &Connection,
    kind: Kind,
    name: &str,
    year: Option<u16>,
    ids: &ExternalIds,
) -> Result<Option<(TitleId, bool)>, StoreError> {
    let named = Named {
        kind,
        name,
        year,
        ids,
    };
    found_or_new(connection, &named, SameBy::IdOrName)
}

/// [`title_for`] for ids read from a folder's name, as a scan of an older build made the
/// Title: it is joined by name only once a search placed it first.
#[cfg(any(test, feature = "testing"))]
pub fn title_for_folder_id(
    connection: &Connection,
    kind: Kind,
    name: &str,
    year: Option<u16>,
    ids: &ExternalIds,
) -> Result<Option<(TitleId, bool)>, StoreError> {
    let named = Named {
        kind,
        name,
        year,
        ids,
    };
    match found_or_new(connection, &named, SameBy::IdOnly)? {
        Some((id, true)) => {
            let mut record = read_title(connection, &id)?;
            record.named_by_folder = true;
            write_title(connection, &record)?;
            Ok(Some((id, true)))
        }
        found => Ok(found),
    }
}

/// Whether a Title still needs a search to place it among its namesakes: one created from
/// a folder id, until its match.
pub fn needs_place(connection: &Connection, id: &TitleId) -> Result<bool, StoreError> {
    let record = read_title(connection, id)?;
    Ok(record.named_by_folder && record.namesakes.is_none())
}

fn found_or_new(
    connection: &Connection,
    named: &Named<'_>,
    by: SameBy,
) -> Result<Option<(TitleId, bool)>, StoreError> {
    match find_title(connection, named, None, by)? {
        Some(id) if title(connection, &id)?.removed => Ok(None),
        Some(id) => Ok(Some((id, false))),
        None => Ok(Some((
            insert_title(connection, named, BTreeSet::new())?,
            true,
        ))),
    }
}

/// [`title_for`] the Title a person picked for a file on disk, given the pick's ids and Kind
/// when it was there already.
pub fn picked_title(
    connection: &Connection,
    kind: Kind,
    name: &str,
    year: Option<u16>,
    ids: &ExternalIds,
) -> Result<Option<(TitleId, bool)>, StoreError> {
    let found = title_for(connection, kind, name, year, ids)?;
    if let Some((id, false)) = &found {
        let named = Named {
            kind,
            name,
            year,
            ids,
        };
        take_pick(connection, id, &named)?;
    }
    Ok(found)
}

/// Gives the Title another Kind until its next match or refresh. Its facts are of the old Kind's
/// entry, so they go.
fn set_kind(title: &mut TitleRecord, kind: Kind) {
    if title.kind != kind {
        title.kind = kind;
        title.facts = None;
    }
}

/// A person picked `named` for an existing Title: fill the ids it lacks and take the Kind,
/// since a scan only guessed the show Kind and the person knows it.
fn take_pick(connection: &Connection, id: &TitleId, named: &Named<'_>) -> Result<(), StoreError> {
    let mut title = read_title(connection, id)?;
    set_missing_ids(&mut title, named.ids);
    set_kind(&mut title, named.kind);
    write_title(connection, &title)
}

/// The import names the Title a scan adopted its files into: as [`take_pick`], and while no
/// metadata source has named it, its name and year too, and it no longer needs a match.
pub fn take_import(
    connection: &Connection,
    id: &TitleId,
    kind: Kind,
    name: &str,
    year: Option<u16>,
    ids: &ExternalIds,
) -> Result<(), StoreError> {
    let mut title = read_title(connection, id)?;
    set_missing_ids(&mut title, ids);
    set_kind(&mut title, kind);
    if title.metadata_at.is_none() {
        title.name = title_name(name);
        title.year = year.or(title.year);
        title.needs_pick = false;
    }
    write_title(connection, &title)
}

/// A Title as a person, a scan or a metadata source names it, before it has a row.
pub(crate) struct Named<'a> {
    pub kind: Kind,
    pub name: &'a str,
    pub year: Option<u16>,
    pub ids: &'a ExternalIds,
}

/// Whether `existing` is the Title `named` names. An external id both sides carry decides
/// alone, so a translated or retitled name still matches; otherwise the year must agree
/// (remakes) and the names compare equal. Show Kinds count as one, since a scan can only
/// guess which a show is; a show's year counts only when both sides have one, since
/// Sonarr's default folder name has none.
fn is_same(existing: &TitleRecord, named: &Named<'_>) -> bool {
    same_by_id(existing, named).unwrap_or_else(|| same_by_name(existing, named))
}

/// `None` when no id both sides carry decides.
fn same_by_id(existing: &TitleRecord, named: &Named<'_>) -> Option<bool> {
    if existing.kind.is_show() != named.kind.is_show() {
        return Some(false);
    }
    if let (Some(a), Some(b)) = (existing.ids.tmdb_id, named.ids.tmdb_id) {
        return Some(a == b);
    }
    if let (Some(a), Some(b)) = (&existing.ids.imdb_id, &named.ids.imdb_id) {
        return Some(a == b);
    }
    if let (Some(a), Some(b)) = (existing.ids.tvdb_id, named.ids.tvdb_id) {
        return Some(a == b);
    }
    None
}

fn same_by_name(existing: &TitleRecord, named: &Named<'_>) -> bool {
    let years = existing.year == named.year
        || (named.kind.is_show() && (existing.year.is_none() || named.year.is_none()));
    let year = named.year.or(existing.year);
    let wanted = comparable_without_year(named.name, year);
    // A name with no letters or digits would match every other such name.
    !wanted.is_empty() && years && comparable_without_year(&existing.name, year) == wanted
}

/// What can make two Titles the same in [`find_title`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SameBy {
    IdOrName,
    /// An id in a folder name, or a namesake the source placed after its first: the name
    /// belongs to the first.
    IdOnly,
}

impl SameBy {
    fn placed(namesakes: Option<Namesakes>) -> Self {
        if namesakes.is_some_and(|n| !n.is_first()) {
            Self::IdOnly
        } else {
            Self::IdOrName
        }
    }
}

/// The first Title by id [`is_same`] as `named`, other than `except`; one an id decides
/// wins over one only the name does. A later namesake, or a Title from a folder id not yet
/// placed, is never the same by name: a plain folder means the source's first.
fn find_title(
    connection: &Connection,
    named: &Named<'_>,
    except: Option<&TitleId>,
    by: SameBy,
) -> Result<Option<TitleId>, StoreError> {
    // As it is kept, so a cut name finds its Title again.
    let name = title_name(named.name);
    let named = &Named {
        name: &name,
        ..*named
    };
    let ids = named.ids;
    let by_id = !ids.is_empty();
    let show = named.kind.is_show();
    // Without an id only a Title of the same year can match: skip reading the others.
    let mut statement = connection.prepare(
        "SELECT id, body FROM title
         WHERE (json_extract(body, '$.kind') = ?1
             OR (?5 AND json_extract(body, '$.kind') != 'film'))
         AND (?2 OR json_extract(body, '$.year') IS ?3
             OR (?5 AND (json_extract(body, '$.year') IS NULL OR ?3 IS NULL)))
         AND id IS NOT ?4
         ORDER BY id",
    )?;
    let rows = statement.query_map(
        (
            named.kind.as_str(),
            by_id,
            named.year,
            except.map(TitleId::as_str),
            show,
        ),
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
    )?;
    let mut by_its_name = None;
    for row in rows {
        let (id, body) = row?;
        let title: TitleRecord = record::decode("title", &id, &body)?;
        match same_by_id(&title, named) {
            Some(true) => return Ok(Some(title.id)),
            Some(false) => {}
            None if by == SameBy::IdOrName
                && by_its_name.is_none()
                && !title.later_namesake()
                && is_same(&title, named) =>
            {
                by_its_name = Some(title.id);
            }
            None => {}
        }
    }
    Ok(by_its_name)
}

pub(crate) fn insert_title(
    connection: &Connection,
    named: &Named<'_>,
    lists: BTreeSet<ListId>,
) -> Result<TitleId, StoreError> {
    let title = TitleRecord {
        id: TitleId::generate(),
        kind: named.kind,
        name: title_name(named.name),
        year: named.year,
        ids: named.ids.clone(),
        poster: None,
        aliases: Vec::new(),
        show_type: None,
        status: None,
        profile_id: None,
        locked: false,
        locked_chosen: false,
        picked_media_path_id: None,
        removed_at: None,
        needs_pick: false,
        metadata_at: None,
        looked_up_at: None,
        refresh_due: false,
        tags: BTreeMap::new(),
        namesakes: None,
        named_by_folder: false,
        orders: Vec::new(),
        genre: None,
        rating: None,
        flags: BTreeMap::new(),
        language_names: Vec::new(),
        facts: None,
        lists,
    };
    write_title(connection, &title)?;
    Ok(title.id)
}

/// Keeps the ids a Title has; fills only those it lacks.
fn set_missing_ids(title: &mut TitleRecord, ids: &ExternalIds) {
    title.ids.tmdb_id = title.ids.tmdb_id.or(ids.tmdb_id);
    if title.ids.imdb_id.is_none() {
        title.ids.imdb_id.clone_from(&ids.imdb_id);
    }
    title.ids.tvdb_id = title.ids.tvdb_id.or(ids.tvdb_id);
}

/// Each season's first year, by its number.
pub fn season_years(metadata: &TitleMetadata) -> Vec<SeasonYear> {
    let mut years = BTreeMap::<u32, Option<u16>>::new();
    for part in &metadata.parts {
        let Some(number) = part.season.filter(|number| *number > 0) else {
            continue;
        };
        let aired: Option<u16> = (part.release_dates.air.as_deref())
            .and_then(|date| date.get(..4))
            .and_then(|year| year.parse().ok());
        let year = years.entry(number).or_default();
        *year = (*year).into_iter().chain(aired).min();
    }
    (years.into_iter())
        .map(|(number, year)| SeasonYear { number, year })
        .collect()
}

/// What a metadata source says of a matched Title, but its name and aliases, which a
/// match and a refresh each set their own way. Ids it learns later, such as a new
/// show's TVDB id, fill in; none is lost.
pub(crate) fn fill_in(title: &mut TitleRecord, metadata: &TitleMetadata) {
    let ids = &metadata.ids;
    title.ids.tmdb_id = ids.tmdb_id.or(title.ids.tmdb_id);
    if ids.imdb_id.is_some() {
        title.ids.imdb_id.clone_from(&ids.imdb_id);
    }
    title.ids.tvdb_id = ids.tvdb_id.or(title.ids.tvdb_id);
    if metadata.poster.is_some() {
        title.poster.clone_from(&metadata.poster);
    }
    title.show_type = metadata.facts.show_type;
    title.status = metadata.status;
    title.genre = metadata.facts.genre();
    title.rating = metadata.facts.rating;
    // A source with no orders (TMDB, a local fill) says nothing of them: the last stay until
    // a rematch clears them.
    if !metadata.orders.is_empty() {
        title.orders.clone_from(&metadata.orders);
    }
    title.metadata_at = Some(date::timestamp(date::now_seconds()));
    title.refresh_due = false;
    title.facts = Some(KeptFacts {
        year: metadata.year,
        said: metadata.facts.clone(),
        seasons: season_years(metadata),
    });
}

/// [`fill_in`], and fires `title.metadata_refreshed`: not for another match a person or agent
/// `picked` for a Title that had details, which fires `title.identified` alone. Returns the Tags
/// left out as too long.
fn take_details(
    connection: &Connection,
    title: &mut TitleRecord,
    metadata: &TitleMetadata,
    picked: bool,
) -> Result<Vec<Run>, StoreError> {
    let first = title.facts.is_none();
    fill_in(title, metadata);
    if first || !picked {
        return automation::refreshed(connection, title);
    }
    Ok(Vec::new())
}

/// One Title per external id: each other Title holding one of `record`'s ids is merged
/// into it when nothing would be lost. Otherwise `record` goes back to `before` for each id
/// they share, so the other keeps it alone, and `record` gets a `not_merged` Warning naming
/// the other, unless that one was removed. Call after [`take_details`]; writes `record`, and logs
/// one `title.match_updated` per Title merged, to publish after commit. Returns those Events and
/// the Parts [`merge`] returned, for [`settle_moved`].
fn merge_holders(
    transaction: &Connection,
    record: &mut TitleRecord,
    before: &ExternalIds,
) -> Result<(Vec<LoggedEvent>, Vec<PartId>), StoreError> {
    let (mut logged, mut moved) = (Vec::new(), Vec::new());
    let mut apart = Vec::new();
    for other in id_holders(transaction, record)? {
        if let Some(reason) = kept_apart_by(transaction, record, &other)? {
            let ids = &mut record.ids;
            if ids.tmdb_id.is_some() && ids.tmdb_id == other.ids.tmdb_id {
                ids.tmdb_id = before.tmdb_id;
            }
            if ids.imdb_id.is_some() && ids.imdb_id == other.ids.imdb_id {
                ids.imdb_id.clone_from(&before.imdb_id);
            }
            if ids.tvdb_id.is_some() && ids.tvdb_id == other.ids.tvdb_id {
                ids.tvdb_id = before.tvdb_id;
            }
            if other.removed_at.is_none() {
                apart.push((other, reason));
            }
            continue;
        }
        logged.extend(warning::close_not_merged_of(transaction, &other.id)?);
        moved.extend(merge(transaction, record, &other)?);
        logged.push(event_log::append(
            transaction,
            &Event::TitleMatchUpdated {
                by: None,
                title: record.title(),
                change: format!("merged {}", name_and_year(&other.name, other.year)),
            },
        )?);
    }
    write_title(transaction, record)?;
    let apart_ids: Vec<TitleId> = apart.iter().map(|(other, _)| other.id.clone()).collect();
    logged.extend(warning::close_not_merged_apart(
        transaction,
        &record.id,
        &apart_ids,
    )?);
    for (other, reason) in apart {
        logged.extend(raise_not_merged(transaction, record, &other, &reason)?);
    }
    Ok((logged, moved))
}

/// The one `not_merged` about `record` naming `other`, kept apart by `reason`.
fn raise_not_merged(
    transaction: &Connection,
    record: &TitleRecord,
    other: &TitleRecord,
    (why, reason): &Apart,
) -> Result<Option<LoggedEvent>, StoreError> {
    let message = format!(
        "{}: not merged with {}: {reason}",
        name_and_year(&record.name, record.year),
        name_and_year(&other.name, other.year),
    );
    warning::not_merged(transaction, &record.id, &other.id, (*why, reason), message)
}

/// The other Titles of `record`'s film or show side holding one of its ids.
fn id_holders(
    connection: &Connection,
    record: &TitleRecord,
) -> Result<Vec<TitleRecord>, StoreError> {
    let ids = &record.ids;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut statement = connection.prepare(
        "SELECT id, body FROM title WHERE id != ?1
             AND (json_extract(body, '$.kind') != 'film') = ?2
             AND (json_extract(body, '$.ids.tmdb_id') = ?3
                 OR json_extract(body, '$.ids.imdb_id') = ?4
                 OR json_extract(body, '$.ids.tvdb_id') = ?5)
         ORDER BY id",
    )?;
    let rows = statement.query_map(
        params![
            record.id.as_str(),
            record.kind.is_show(),
            sql_id(ids.tmdb_id)?,
            ids.imdb_id,
            sql_id(ids.tvdb_id)?,
        ],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
    )?;
    let mut holders = Vec::new();
    for row in rows {
        let (id, body) = row?;
        holders.push(record::decode("title", &id, &body)?);
    }
    Ok(holders)
}

/// Why `other` cannot join `record` losing nothing, as a constant and in words; `None` when
/// it can.
fn kept_apart_by(
    connection: &Connection,
    record: &TitleRecord,
    other: &TitleRecord,
) -> Result<Option<Apart>, StoreError> {
    let named = Named {
        kind: record.kind,
        name: &record.name,
        year: record.year,
        ids: &record.ids,
    };
    if same_by_id(other, &named) != Some(true) {
        return Ok(Some((
            KeptApart::IdsDiffer,
            "their other ids differ".to_owned(),
        )));
    }
    let name = name_and_year(&other.name, other.year);
    let chosen = if other.profile_id.is_some() {
        Some((KeptApart::HasProfile, "has a profile"))
    } else if other.locked {
        Some((KeptApart::Locked, "is locked"))
    } else if other.picked_media_path_id.is_some() {
        Some((KeptApart::PickedMediaPath, "has a picked media path"))
    } else if other.removed_at.is_some() {
        Some((KeptApart::Removed, "was removed"))
    } else {
        None
    };
    if let Some((why, chosen)) = chosen {
        return Ok(Some((why, format!("{name} {chosen}"))));
    }
    // Its own `not_merged` is no reason: the merge is what closes it.
    let busy: Option<String> = connection.query_row(
        "SELECT CASE
             WHEN EXISTS (SELECT 1 FROM want WHERE title_id = ?1) THEN 'has_want'
             WHEN EXISTS (SELECT 1 FROM job WHERE title_id = ?1) THEN 'has_download'
             WHEN EXISTS (SELECT 1 FROM warning WHERE title_id = ?1
                 AND json_extract(body, '$.kind') != ?2) THEN 'has_warning'
         END",
        (&other.id, WarningKind::NotMerged.as_str()),
        |row| row.get(0),
    )?;
    let busy = match busy.as_deref() {
        Some("has_want") => Some((KeptApart::HasWant, "has a request")),
        Some("has_download") => Some((KeptApart::HasDownload, "has a download")),
        Some("has_warning") => Some((KeptApart::HasWarning, "has a warning")),
        _ => None,
    };
    if let Some((why, busy)) = busy {
        return Ok(Some((why, format!("{name} {busy}"))));
    }
    let fetching = [
        PartState::Searching,
        PartState::Downloading,
        PartState::Processing,
    ];
    let own = parts(connection, &record.id)?;
    let theirs = parts(connection, &other.id)?;
    let absolutes = AbsoluteNumbers::from_parts(&[own.as_slice(), &theirs].concat());
    // Own Parts one of `theirs` already brings files to: a second would double them.
    let mut taken = HashSet::new();
    for part in &theirs {
        let Some(same) = same_part(record.kind, &own, part, &absolutes) else {
            continue;
        };
        if !has_rows(connection, &part.id)? {
            continue;
        }
        let what = episode_of(record.kind, same, part);
        if fetching.contains(&same.state) || has_rows(connection, &same.id)? {
            return Ok(Some((
                KeptApart::BothHold,
                format!("both hold or fetch {what}"),
            )));
        }
        if !taken.insert(&same.id) {
            return Ok(Some((
                KeptApart::HeldTwice,
                format!("{name} holds {what} twice"),
            )));
        }
    }
    Ok(None)
}

/// `record`'s Part that `part` of another Title is: a film's one Part, or the same season
/// and number. Else a seasonless Part paired with a numbered one by [`seasonless_is`], as
/// [`merge_parts`] pairs them, so one episode never ends up on two Parts.
fn same_part<'a>(
    kind: Kind,
    own: &'a [Part],
    part: &Part,
    absolutes: &AbsoluteNumbers,
) -> Option<&'a Part> {
    let same_number = || {
        own.iter()
            .find(|same| (same.season, same.number) == (part.season, part.number))
    };
    if !kind.is_show() {
        return same_number();
    }
    let numbered = |p: &Part| p.season.is_some() && p.number.is_some();
    if numbered(part)
        && let Some(same) = same_number()
    {
        return Some(same);
    }
    let pairs = |seasonless: &Part, numbered: &Part| {
        let absolute = absolutes.of(numbered.season, numbered.number);
        seasonless_is(seasonless, absolute, &numbered.release_dates.air)
    };
    own.iter()
        .find(|same| match (numbered(same), numbered(part)) {
            (true, false) => pairs(part, same),
            (false, true) => pairs(same, part),
            _ => false,
        })
}

/// Whether `seasonless` is the numbered episode with Absolute number `absolute` that airs
/// on `air`: by Absolute number when both have one, else by air date. A seasonless Part's
/// number is its Absolute number.
fn seasonless_is(seasonless: &Part, absolute: Option<u32>, air: &Option<String>) -> bool {
    match (seasonless.number, absolute) {
        (Some(one), Some(other)) => one == other,
        _ => air.is_some() && seasonless.release_dates.air == *air,
    }
}

/// How a `not_merged` names the episode both Titles hold.
fn episode_of(kind: Kind, same: &Part, part: &Part) -> String {
    if !kind.is_show() {
        return "the film".to_owned();
    }
    // `same_part` pairs only when one side is numbered.
    [part, same]
        .into_iter()
        .find_map(|p| p.season.zip(p.number))
        .map_or_else(String::new, |(season, number)| {
            format!("S{season:02}E{number:02}")
        })
}

/// Any media file row, live, gone or replaced: a moved row must not meet one of its path.
fn has_rows(connection: &Connection, id: &PartId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM media_file WHERE part_id = ?1)",
        [id],
        |row| row.get(0),
    )?)
}

/// Adds a person's Tags of `other`, over those Automations added.
fn take_tags(tags: &mut BTreeMap<Tag, TagOrigin>, other: &BTreeMap<Tag, TagOrigin>) {
    for (tag, origin) in other {
        if origin.is_by_hand() && !tags.get(tag).is_some_and(|own| own.is_by_hand()) {
            tags.insert(tag.clone(), *origin);
        }
    }
}

/// Moves `other`'s Parts onto `record`, and drops `other`'s row. A Part `record` has too
/// gives it its files, and goes; [`kept_apart_by`] lets only one bring files. Any other
/// moves as it is. Returns the moved Parts and `record`'s that gained a live file. A
/// person's Tags, and ids `record` lacks, come along.
fn merge(
    transaction: &Connection,
    record: &mut TitleRecord,
    other: &TitleRecord,
) -> Result<Vec<PartId>, StoreError> {
    let own = parts(transaction, &record.id)?;
    let theirs = parts(transaction, &other.id)?;
    let absolutes = AbsoluteNumbers::from_parts(&[own.as_slice(), &theirs].concat());
    let mut moved = Vec::new();
    for (flag, parts) in &other.flags {
        let flagged = record.flags.entry(*flag).or_default();
        flagged.extend(
            (theirs.iter())
                .filter(|part| parts.contains(&part.id))
                .map(|part| {
                    let same = same_part(record.kind, &own, part, &absolutes);
                    same.map_or_else(|| part.id.clone(), |same| same.id.clone())
                }),
        );
    }
    for part in theirs {
        let Some(same) = same_part(record.kind, &own, &part, &absolutes) else {
            let mut record_part = read_part(transaction, &part.id)?;
            record_part.part.title_id = record.id.clone();
            write_part(transaction, &record_part)?;
            moved.push(part.id);
            continue;
        };
        // Writes the library area's `media_file` table: bowerbird-library depends on this
        // crate, so its write functions are out of reach.
        transaction.execute(
            "UPDATE media_file SET part_id = ?2, body = json_set(body, '$.part_id', ?2)
             WHERE part_id = ?1",
            (&part.id, &same.id),
        )?;
        if has_file(transaction, &same.id)? {
            // A Want's Scope may leave it out: `settle_moved` decides.
            set_part_state(transaction, &same.id, PartState::Available)?;
            if !moved.contains(&same.id) {
                moved.push(same.id.clone());
            }
        }
        record::delete(transaction, "part", "id", part.id.as_str())?;
    }
    take_tags(&mut record.tags, &other.tags);
    record.lists.extend(other.lists.iter().cloned());
    let ids = &mut record.ids;
    ids.tmdb_id = ids.tmdb_id.or(other.ids.tmdb_id);
    ids.tvdb_id = ids.tvdb_id.or(other.ids.tvdb_id);
    if ids.imdb_id.is_none() {
        ids.imdb_id.clone_from(&other.ids.imdb_id);
    }
    cleanup::join(transaction, &record.id, &other.id)?;
    record::delete(transaction, "title", "id", other.id.as_str())?;
    Ok(moved)
}

/// A film's one Part, with no season or number; created `missing` if the Title has none.
pub fn film_part(connection: &Connection, title_id: &TitleId) -> Result<PartId, StoreError> {
    let existing: Option<PartId> = connection
        .query_row(
            "SELECT id FROM part WHERE title_id = ?1 AND json_extract(body, '$.season') IS NULL
             ORDER BY id LIMIT 1",
            [&title_id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = existing {
        return Ok(id);
    }
    let part = PartRecord::new(Part {
        id: PartId::generate(),
        title_id: title_id.clone(),
        state: PartState::Missing,
        season: None,
        number: None,
        name: None,
        release_dates: ReleaseDates::default(),
        absolute: None,
        tvdb_id: None,
    });
    write_part(connection, &part)?;
    Ok(part.part.id)
}

/// Deletes a seasonless Part that no file row (gone ones too), Job or refusal, collected
/// Release or open Warning names: a scan's reading of a file name that a move proved
/// wrong. Kept, it stays a stray `skipped` episode, since the match pairs the metadata's
/// episode with the numbered Part. Returns whether it went.
pub fn delete_seasonless_guess(
    connection: &Connection,
    part_id: &PartId,
) -> Result<bool, StoreError> {
    Ok(read_part(connection, part_id)?.part.season.is_none()
        && delete_unnamed(connection, part_id)?)
}

fn delete_unnamed(connection: &Connection, part_id: &PartId) -> Result<bool, StoreError> {
    Ok(connection.execute(
        "DELETE FROM part WHERE id = ?1
             AND NOT EXISTS (SELECT 1 FROM media_file WHERE part_id = ?1)
             AND NOT EXISTS (SELECT 1 FROM job_part WHERE part_id = ?1)
             AND NOT EXISTS (SELECT 1 FROM refusal WHERE part_id = ?1)
             AND NOT EXISTS (SELECT 1 FROM collected_release WHERE part_id = ?1)
             AND NOT EXISTS (SELECT 1 FROM warning, json_each(warning.body, '$.part_ids')
                 WHERE json_each.value = ?1)",
        [part_id],
    )? == 1)
}

/// The show's Part the file names; created `missing` if the Title has none. A Part known
/// only by air date or Absolute number is seasonless until a match gives it the metadata's
/// season and number; until then an absolute one holds its Absolute number in `number`.
pub fn show_part(
    connection: &Connection,
    title_id: &TitleId,
    numbering: &FileNumbering,
) -> Result<PartId, StoreError> {
    if let Some(id) = find_show_part(connection, title_id, numbering)? {
        return Ok(id);
    }
    new_show_part(connection, title_id, numbering)
}

fn new_show_part(
    connection: &Connection,
    title_id: &TitleId,
    numbering: &FileNumbering,
) -> Result<PartId, StoreError> {
    let (season, number, air) = match numbering {
        FileNumbering::Numbered(at) => (Some(at.season), Some(at.number), None),
        FileNumbering::Aired(date) => (None, None, Some(date.clone())),
        FileNumbering::Absolute(absolute) => (None, Some(*absolute), None),
    };
    let part = PartRecord::new(Part {
        id: PartId::generate(),
        title_id: title_id.clone(),
        state: PartState::Missing,
        season,
        number,
        name: None,
        release_dates: ReleaseDates {
            air,
            ..ReleaseDates::default()
        },
        absolute: None,
        tvdb_id: None,
    });
    write_part(connection, &part)?;
    Ok(part.part.id)
}

/// A show's numbered Parts, read once: [`find_show_part`] reads every Part of the Title per
/// call, so a scan adopting one show's thousands of episodes took minutes.
pub struct ShowParts {
    title_id: TitleId,
    numbered: HashMap<PartNumber, PartId>,
}

impl ShowParts {
    pub fn read(connection: &Connection, title_id: &TitleId) -> Result<Self, StoreError> {
        let mut statement = connection.prepare(
            "SELECT id, json_extract(body, '$.season'), json_extract(body, '$.number')
             FROM part WHERE title_id = ?1 ORDER BY id",
        )?;
        let rows = statement.query_map([title_id], |row| {
            Ok((
                row.get::<_, PartId>(0)?,
                row.get::<_, Option<u32>>(1)?,
                row.get::<_, Option<u32>>(2)?,
            ))
        })?;
        let mut numbered = HashMap::new();
        for row in rows {
            if let (id, Some(season), Some(number)) = row? {
                numbered.entry(PartNumber { season, number }).or_insert(id);
            }
        }
        Ok(Self {
            title_id: title_id.clone(),
            numbered,
        })
    }

    /// [`show_part`] of this show.
    pub fn part(
        &mut self,
        connection: &Connection,
        numbering: &FileNumbering,
    ) -> Result<PartId, StoreError> {
        let FileNumbering::Numbered(at) = numbering else {
            return show_part(connection, &self.title_id, numbering);
        };
        if let Some(id) = self.numbered.get(at) {
            return Ok(id.clone());
        }
        let id = new_show_part(connection, &self.title_id, numbering)?;
        self.numbered.insert(*at, id.clone());
        Ok(id)
    }
}

/// [`show_part`] without creating one.
pub fn find_show_part(
    connection: &Connection,
    title_id: &TitleId,
    numbering: &FileNumbering,
) -> Result<Option<PartId>, StoreError> {
    let title = &title_id;
    Ok(match numbering {
        FileNumbering::Numbered(at) => connection
            .query_row(
                "SELECT id FROM part WHERE title_id = ?1 AND json_extract(body, '$.season') = ?2
                     AND json_extract(body, '$.number') = ?3
                 ORDER BY id LIMIT 1",
                (title, at.season, at.number),
                |row| row.get(0),
            )
            .optional()?,
        FileNumbering::Aired(date) => connection
            .query_row(
                "SELECT id FROM part WHERE title_id = ?1
                     AND json_extract(body, '$.release_dates.air') = ?2
                 ORDER BY json_extract(body, '$.season') IS NULL, id LIMIT 1",
                (title, date),
                |row| row.get(0),
            )
            .optional()?,
        // Counting is only sound once a match has brought every Part; before that, the
        // seasonless Part holding the number.
        FileNumbering::Absolute(absolute) => {
            let matched = read_title(connection, title_id)?.matched();
            let all = parts(connection, title_id)?;
            let found = if matched {
                AbsoluteNumbers::from_parts(&all)
                    .part_number(*absolute)
                    .and_then(|at| {
                        all.iter()
                            .find(|p| (p.season, p.number) == (Some(at.season), Some(at.number)))
                    })
            } else {
                None
            };
            found
                .or_else(|| {
                    all.iter()
                        .find(|p| p.season.is_none() && p.number == Some(*absolute))
                })
                .map(|p| p.id.clone())
        }
    })
}

/// Any state but `downloading`, `skipped` or `missing` forgets the Download progress: a Job
/// settles its held Parts `available` at every step, which clears an upgrade's. `skipped`
/// keeps it, stopping, while its Job runs ([`set_stopping`]), since the Download stays in the
/// client until the Job ends; [`forget_download`] clears it then. `missing` keeps it
/// while its Job runs. [`mark_stopping`] marks an `available` one.
pub fn set_part_state(
    connection: &Connection,
    id: &PartId,
    state: PartState,
) -> Result<(), StoreError> {
    let Some(mut part) = read_part_if_any(connection, id)? else {
        return Ok(());
    };
    part.part.state = state;
    match state {
        PartState::Downloading => {}
        PartState::Skipped => set_stopping(connection, &mut part, true)?,
        PartState::Missing => {
            let held = match &part.download {
                Some(download) => running_job_holds(connection, id, &download.client_download_id)?,
                None => false,
            };
            if !held {
                part.download = None;
            }
        }
        _ => part.download = None,
    }
    write_part(connection, &part)
}

/// A running Job holds the Part with that Download. Only `client_download_id` is matched: a
/// `seeding_out` holder is never running.
fn running_job_holds(
    connection: &Connection,
    part_id: &PartId,
    client_download_id: &ClientDownloadId,
) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM job_part JOIN job ON job.id = job_part.job_id
             WHERE job_part.part_id = ?1
             AND json_extract(job.body, '$.state') = 'running'
             AND json_extract(job.body, '$.client_download_id') = ?2)",
        (part_id, client_download_id.as_str()),
        |row| row.get(0),
    )?)
}

/// Marks a held Part's Download progress stopping, or clears the mark when the Want is asked
/// again before its Job stopped.
fn mark_stopping(connection: &Connection, id: &PartId, stopping: bool) -> Result<(), StoreError> {
    let Some(mut part) = read_part_if_any(connection, id)? else {
        return Ok(());
    };
    let before = part.download.clone();
    set_stopping(connection, &mut part, stopping)?;
    if part.download == before {
        return Ok(());
    }
    write_part(connection, &part)
}

/// The one rule for a Part's Download progress reading stopping: only while a running
/// Job holds the Part with that Download, since only that Job's end clears the mark. Progress
/// that outlived its Job is dropped instead, whether marking or unmarking.
fn set_stopping(
    connection: &Connection,
    part: &mut PartRecord,
    stopping: bool,
) -> Result<(), StoreError> {
    let Some(download) = &mut part.download else {
        return Ok(());
    };
    if running_job_holds(connection, &part.part.id, &download.client_download_id)? {
        download.stopping = stopping;
    } else {
        part.download = None;
    }
    Ok(())
}

/// Clears a Part's Download progress, as its Job ends.
pub fn forget_download(connection: &Connection, id: &PartId) -> Result<(), StoreError> {
    let Some(mut part) = read_part_if_any(connection, id)? else {
        return Ok(());
    };
    if part.download.take().is_some() {
        write_part(connection, &part)?;
    }
    Ok(())
}

/// What [`set_download`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeptDownload {
    /// Whether any figure changed.
    pub changed: bool,
    /// Whether it is stuck, and was not as stored before.
    pub now_stuck: bool,
}

/// Keeps the progress on each of its Parts still `downloading`, or `available` or `missing`
/// while an upgrade downloads; the next state set clears it. A held Part relies on its Job ending
/// through `job::apply`, which settles it: any other way out leaves the progress showing.
/// Writes only a Part whose figures changed.
pub fn set_download(
    connection: &Connection,
    progress: &DownloadProgress,
) -> Result<KeptDownload, StoreError> {
    let (mut changed, mut was_stuck) = (false, false);
    for id in &progress.part_ids {
        let Some(mut part) = read_part_if_any(connection, id)? else {
            continue;
        };
        let held = match part.part.state {
            PartState::Downloading | PartState::Available => true,
            // Checked: a poll that lands after its Job ended would mark a missing Part
            // downloading for good.
            PartState::Missing => running_job_holds(connection, id, &progress.client_download_id)?,
            _ => false,
        };
        let known = part.download.as_ref();
        let same = known.is_some_and(|known| known.same_as(progress));
        was_stuck |= known.is_some_and(|known| {
            known.client_download_id == progress.client_download_id && known.stuck.is_some()
        });
        if held && !same {
            // The client never says stopping: a canceled Want's upgrade keeps the mark.
            let stopping = part.download.as_ref().is_some_and(|known| {
                known.stopping && known.client_download_id == progress.client_download_id
            });
            part.download = Some(DownloadProgress {
                stopping,
                ..progress.clone()
            });
            write_part(connection, &part)?;
            changed = true;
        }
    }
    Ok(KeptDownload {
        changed,
        now_stuck: changed && progress.stuck.is_some() && !was_stuck,
    })
}

/// The Download progress of each Title's Parts, one per Download, by the first episode
/// each covers.
pub fn downloads(
    connection: &Connection,
    title_ids: &[TitleId],
) -> Result<HashMap<TitleId, Vec<DownloadProgress>>, StoreError> {
    let ids: Vec<&str> = title_ids.iter().map(|id| id.as_str()).collect();
    let mut statement = connection.prepare(
        "SELECT title_id, json_extract(body, '$.download') FROM part
         WHERE json_extract(body, '$.download') IS NOT NULL
             AND title_id IN (SELECT value FROM json_each(?1))
         ORDER BY json_extract(body, '$.season'), json_extract(body, '$.number'),
             json_extract(body, '$.download.client_download_id')",
    )?;
    let rows = statement.query_map([serde_json::to_string(&ids)?], |row| {
        let text: String = row.get(1)?;
        let progress: DownloadProgress =
            serde_json::from_str(&text).map_err(|e| record::invalid(1, e))?;
        Ok((row.get::<_, TitleId>(0)?, progress))
    })?;
    let mut downloads: HashMap<TitleId, Vec<DownloadProgress>> = HashMap::new();
    for row in rows {
        let (title_id, progress) = row?;
        let of_title = downloads.entry(title_id).or_default();
        // Parts written apart can differ by a poll: the earliest episode's progress wins,
        // unless it is a skipped Part's copy, frozen when it was skipped, and a held Part's
        // live copy follows. Jobs sharing a Download each name their own Parts.
        match of_title
            .iter_mut()
            .find(|known| known.client_download_id == progress.client_download_id)
        {
            Some(known) => {
                let mut other = progress;
                if known.stopping && !other.stopping {
                    std::mem::swap(known, &mut other);
                }
                known.part_ids.append(&mut other.part_ids);
                known.part_ids.sort_unstable();
                known.part_ids.dedup();
            }
            None => of_title.push(progress),
        }
    }
    Ok(downloads)
}

/// The progress of the Download these Parts are in, if one is running: stopping only when
/// every Part's copy is.
pub fn download_of(
    connection: &Connection,
    part_ids: &[PartId],
) -> Result<Option<DownloadProgress>, StoreError> {
    let ids: Vec<&str> = part_ids.iter().map(|id| id.as_str()).collect();
    let text: Option<String> = connection
        .query_row(
            "SELECT json_extract(body, '$.download') FROM part
             WHERE json_extract(body, '$.download') IS NOT NULL
                 AND id IN (SELECT value FROM json_each(?1))
             ORDER BY coalesce(json_extract(body, '$.download.stopping'), 0), id LIMIT 1",
            [serde_json::to_string(&ids)?],
            |row| row.get(0),
        )
        .optional()?;
    Ok(text.map(|text| serde_json::from_str(&text)).transpose()?)
}

/// Gives each Part the metadata's name, running time, Absolute number and episode id,
/// matched by season and number, and marks it `listed`. A running time the source stops
/// giving is kept; an Absolute number is not, since another source's numbers would collide
/// with the count that replaces them. That holds for a Part the source no longer lists too:
/// one stale number would put the whole Title in source mode. An episode id goes the same
/// way: under another numbering it may name another episode.
fn set_part_details(
    connection: &Connection,
    title_id: &TitleId,
    parts: &[PartMetadata],
) -> Result<(), StoreError> {
    let stored = part_records(connection, "title_id = ?1", [title_id])?;
    let mut changed = stored.clone();
    for record in &mut changed {
        record.part.absolute = None;
        record.part.tvdb_id = None;
        let at = (record.part.season, record.part.number);
        record.dropped = at.0.is_some()
            && at.1.is_some()
            && !parts.iter().any(|part| (part.season, part.number) == at);
        for part in parts.iter().filter(|part| (part.season, part.number) == at) {
            record.listed = true;
            record.part.name.clone_from(&part.name);
            record.running_minutes = part.running_minutes.or(record.running_minutes);
            record.part.absolute = part.absolute;
            record.part.tvdb_id = part.tvdb_id;
        }
    }
    for (record, before) in changed.iter().zip(&stored) {
        if record != before {
            write_part(connection, record)?;
        }
    }
    Ok(())
}

/// Each Part's running time in minutes, where the metadata source gave one.
pub fn running_minutes(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<HashMap<PartId, u32>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, json_extract(body, '$.running_minutes') FROM part
         WHERE title_id = ?1 AND json_extract(body, '$.running_minutes') > 0",
    )?;
    let rows = statement.query_map([title_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Moves every `unreleased` Part that is out on `today` to `missing`, and returns them.
pub fn mark_out(connection: &mut Connection, today: &str) -> Result<Vec<PartId>, StoreError> {
    let transaction = connection.transaction()?;
    let unreleased = parts_where(
        &transaction,
        "json_extract(body, '$.state') = ?1",
        [PartState::Unreleased.as_str()],
    )?;
    let mut listed: HashMap<TitleId, (Option<u16>, Vec<Part>)> = HashMap::new();
    let mut out = Vec::new();
    for part in unreleased {
        if !listed.contains_key(&part.title_id) {
            let title = read_title(&transaction, &part.title_id)?;
            let film_year = ReleaseDates::film_year(title.kind, title.year);
            let of_title = parts(&transaction, &part.title_id)?;
            listed.insert(part.title_id.clone(), (film_year, of_title));
        }
        let (film_year, of_title) = &listed[&part.title_id];
        if part::is_out(&part, of_title, *film_year, None, today) {
            set_part_state(&transaction, &part.id, PartState::Missing)?;
            out.push(part.id);
        }
    }
    transaction.commit()?;
    Ok(out)
}

/// A Title as stored. [`Title`] is built from it: `removed` for `removed_at`, and in
/// `tags` only the Tags it has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TitleRecord {
    pub id: TitleId,
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    /// Empty until a metadata source matches the Title.
    pub ids: ExternalIds,
    /// An image URL from the metadata source.
    pub poster: Option<String>,
    /// Other names the metadata source knows it by.
    pub aliases: Vec<String>,
    /// See `Title::language_names`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub language_names: Vec<LanguageName>,
    /// A show's, as of the last match or refresh.
    pub show_type: Option<ShowType>,
    /// A show's, as of the last match or refresh.
    pub status: Option<ShowStatus>,
    /// Set by a Want and kept after it; `None` for a Title only adopted from disk.
    pub profile_id: Option<ProfileId>,
    /// Its held files are never replaced. Stored under its first name.
    #[serde(rename = "never_upgrade")]
    pub locked: bool,
    /// A person set `locked`, on or off ([`set_title_in`]): an Import never sets it Locked.
    #[serde(
        rename = "never_upgrade_chosen",
        default,
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub locked_chosen: bool,
    /// The Media path a person picked at title_create; files already in a Media path win over it.
    pub picked_media_path_id: Option<MediaPathId>,
    /// Taken out of the Library; a scan does not take its files in again.
    pub removed_at: Option<String>,
    /// The name matched several Titles and nothing narrowed them: the worker stops trying
    /// until title_update picks one or title_create asks again. On the Title, since one a scan
    /// adopted has no Want and can need one too.
    pub needs_pick: bool,
    /// When a metadata source last filled the Title in; `None` for one a scan adopted
    /// that has not been matched yet. Ids alone do not say so: a scan reads them from
    /// containers and .nfo files.
    pub metadata_at: Option<String>,
    /// When the engine last looked it up again, failed or not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub looked_up_at: Option<String>,
    /// Due for a look-up whatever its age, until a source next fills it in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub refresh_due: bool,
    /// Every Tag with where it came from. `removed` keeps an Automation from adding it again.
    pub tags: BTreeMap<Tag, TagOrigin>,
    /// The Lists it is or was on: one taken off a List keeps it.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub lists: BTreeSet<ListId>,
    /// What Automations read. `None` until a match or refresh by a build that keeps it, and once
    /// [`forget_described`] dropped it. Not on [`Title`], as `orders`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facts: Option<KeptFacts>,
    /// See [`Namesakes`]; kept from the match, since the folder is named from it later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namesakes: Option<Namesakes>,
    /// Created from an id in a folder's name ([`title_for_folder_id`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub named_by_folder: bool,
    /// A show's other Episode orders, as of the last match or refresh. Not on [`Title`],
    /// which every Event holding one would copy whole.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub orders: Vec<EpisodeOrder>,
    /// As of the last match or refresh; absent before either.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<Rating>,
    /// Each flag set, with the Parts it is about: never none.
    #[serde(
        default,
        deserialize_with = "read_flags",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub flags: BTreeMap<TitleFlag, BTreeSet<PartId>>,
}

/// What the source said of a Title at its last match or refresh, whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct KeptFacts {
    /// The source's: a Title keeps the year of its match.
    pub year: Option<u16>,
    pub said: TitleFacts,
    /// Empty when an older build stored them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seasons: Vec<SeasonYear>,
}

/// An older build stored two flags that are one now: it is about the Parts of both.
fn read_flags<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<TitleFlag, BTreeSet<PartId>>, D::Error> {
    let stored = BTreeMap::<String, BTreeSet<PartId>>::deserialize(deserializer)?;
    let mut flags = BTreeMap::<TitleFlag, BTreeSet<PartId>>::new();
    for (flag, parts) in stored {
        let flag = flag.parse().map_err(D::Error::custom)?;
        flags.entry(flag).or_default().extend(parts);
    }
    Ok(flags)
}

impl TitleRecord {
    /// Not to be joined by name: placed after the source's first, or from a folder id and
    /// not placed yet.
    fn later_namesake(&self) -> bool {
        self.namesakes
            .map_or(self.named_by_folder, |namesakes| !namesakes.is_first())
    }

    /// Filled in by a metadata source, with an id to search by. Older builds stored
    /// `metadata_at` on Titles with no id: those are not confirmed (1.2).
    fn matched(&self) -> bool {
        self.metadata_at.is_some() && !self.ids.is_empty()
    }

    /// What Automations read of it; `None` without [`KeptFacts`].
    pub(crate) fn known(&self) -> Option<Known<'_>> {
        let facts = self.facts.as_ref()?;
        Some(Known {
            kind: self.kind,
            year: facts.year,
            status: self.status,
            lists: Some(&self.lists),
            facts: Some(&facts.said),
            seasons: &facts.seasons,
        })
    }

    pub(crate) fn title(&self) -> Title {
        Title {
            id: self.id.clone(),
            kind: self.kind,
            name: self.name.clone(),
            year: self.year,
            ids: self.ids.clone(),
            poster: self.poster.clone(),
            aliases: self.aliases.clone(),
            profile_id: self.profile_id.clone(),
            locked: self.locked,
            removed: self.removed_at.is_some(),
            needs_pick: self.needs_pick,
            tags: self
                .tags
                .iter()
                .filter(|(_, origin)| **origin != TagOrigin::Removed)
                .map(|(tag, _)| tag.clone())
                .collect(),
            show_type: self.show_type,
            status: self.status,
            namesakes: self.namesakes,
            genre: self.genre.clone(),
            rating: self.rating,
            original_language: (self.facts.as_ref()).and_then(|facts| facts.said.own_language()),
            language_names: self.language_names.clone(),
            premiere_year: (self.facts.as_ref()).and_then(|facts| facts.said.premiere_year),
        }
    }
}

/// The Title's flags.
pub fn flags(connection: &Connection, id: &TitleId) -> Result<Vec<TitleFlag>, StoreError> {
    Ok(read_title(connection, id)?.flags.into_keys().collect())
}

/// Whether one of `parts` of the Title carries `flag`.
pub fn is_flagged(
    connection: &Connection,
    id: &TitleId,
    flag: TitleFlag,
    parts: &[PartId],
) -> Result<bool, StoreError> {
    let title = read_title(connection, id)?;
    Ok((title.flags.get(&flag)).is_some_and(|flagged| parts.iter().any(|p| flagged.contains(p))))
}

/// Sets `flag` for `parts` of the Title; answers whether some of them lacked it.
pub fn set_flag(
    connection: &Connection,
    id: &TitleId,
    flag: TitleFlag,
    parts: &[PartId],
) -> Result<bool, StoreError> {
    let mut title = read_title(connection, id)?;
    let flagged = title.flags.entry(flag).or_default();
    let known = flagged.len();
    flagged.extend(parts.iter().cloned());
    let added = flagged.len() > known;
    if added {
        write_title(connection, &title)?;
    }
    Ok(added)
}

/// Takes `flag` from `parts`: the Title has it no more once it is about none.
pub fn clear_flag(
    connection: &Connection,
    id: &TitleId,
    flag: TitleFlag,
    parts: &[PartId],
) -> Result<(), StoreError> {
    let mut title = read_title(connection, id)?;
    let Some(flagged) = title.flags.get_mut(&flag) else {
        return Ok(());
    };
    flagged.retain(|part| !parts.contains(part));
    if flagged.is_empty() {
        title.flags.remove(&flag);
    }
    write_title(connection, &title)
}

/// Every Title with `flag`, and the Parts it is about.
pub fn flagged(
    connection: &Connection,
    flag: TitleFlag,
) -> Result<Vec<(TitleId, BTreeSet<PartId>)>, StoreError> {
    let titles = title_records_where(
        connection,
        "json_extract(body, '$.flags') IS NOT NULL ORDER BY id",
        [],
    )?;
    Ok((titles.into_iter())
        .filter_map(|mut title| Some((title.id, title.flags.remove(&flag)?)))
        .collect())
}

/// A show's other Episode orders; empty for a film or a source that gives none.
pub fn orders(connection: &Connection, id: &TitleId) -> Result<Vec<EpisodeOrder>, StoreError> {
    Ok(read_title(connection, id)?.orders)
}

/// [`title`] and [`orders`] in one read, for Decide.
pub fn title_and_orders(
    connection: &Connection,
    id: &TitleId,
) -> Result<(Title, Vec<EpisodeOrder>), StoreError> {
    let record = read_title(connection, id)?;
    Ok((record.title(), record.orders))
}

/// The one write of a Title.
pub(crate) fn write_title(connection: &Connection, title: &TitleRecord) -> Result<(), StoreError> {
    record::put(connection, "title", "id", title.id.as_str(), title)
}

pub(crate) fn read_title(connection: &Connection, id: &TitleId) -> Result<TitleRecord, StoreError> {
    read_title_if_any(connection, id)?.ok_or_else(|| StoreError::NotFound(format!("title {id}")))
}

fn read_title_if_any(
    connection: &Connection,
    id: &TitleId,
) -> Result<Option<TitleRecord>, StoreError> {
    record::get(connection, "title", "id", id.as_str())
}

/// The Titles `condition` (and what follows it) selects from `title`.
fn titles_where(
    connection: &Connection,
    condition: &str,
    params: impl Params,
) -> Result<Vec<Title>, StoreError> {
    Ok(title_records_where(connection, condition, params)?
        .into_iter()
        .map(|record| record.title())
        .collect())
}

/// Every Title not removed.
pub(crate) fn live_titles(connection: &Connection) -> Result<Vec<Title>, StoreError> {
    titles_where(connection, "json_extract(body, '$.removed_at') IS NULL", [])
}

/// [`titles_where`] as stored.
fn title_records_where(
    connection: &Connection,
    condition: &str,
    params: impl Params,
) -> Result<Vec<TitleRecord>, StoreError> {
    let mut statement =
        connection.prepare(&format!("SELECT id, body FROM title WHERE {condition}"))?;
    let rows = statement.query_map(params, |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut records = Vec::new();
    for row in rows {
        let (id, body) = row?;
        records.push(record::decode("title", &id, &body)?);
    }
    Ok(records)
}

/// A Part as stored: [`Part`] with what pages do not show on each Part. `download` is not
/// on `Part`, which every Event holding one compares whole, and a float cannot be `Eq`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct PartRecord {
    #[serde(flatten)]
    pub part: Part,
    /// When a Job last searched for it, or judged what a Feed offered for it.
    pub searched_at: Option<String>,
    /// The metadata source's running time: what a Level's sizes per hour are measured
    /// against.
    pub running_minutes: Option<u32>,
    /// The latest progress of the Download holding it, while it is `downloading`.
    pub download: Option<DownloadProgress>,
    /// A person answered keep on a `parts_unlisted` naming it: refreshes stop asking.
    pub unlisted_kept: bool,
    /// The metadata source has listed it at some match or refresh. A `parts_unlisted`
    /// Warning says "no longer" only of these: a file a scan numbered as an episode the
    /// source never had was never listed.
    #[serde(default)]
    pub listed: bool,
    /// A numbered Part the source no longer lists, as of the last match or refresh: it
    /// counts toward done only with a file ([`counts_toward_done`]) and is not searched.
    #[serde(default)]
    pub dropped: bool,
    /// An ask moved it into its Want's Scope, `missing`, the match of a Want asked for found it
    /// missing, Shadow took its Title over ([`ask_imported`]), or its Title's match changed, and no search Job has started for it since:
    /// searched at once, whatever its earlier Jobs ([`asked`]). A Part the worker cannot place
    /// yet keeps the mark, spending no search meanwhile.
    #[serde(default)]
    pub asked: bool,
    /// When an import or a scan last found it missing: it counts as searched then, so it gets no
    /// first search. An ask, or the staggered search, searches it all the same.
    #[serde(
        default,
        with = "date::stored_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub found_missing_at: Option<i64>,
    /// A person picked the Release for it (Choose): its file is their choice, so no
    /// better Release replaces it until the person asks again: Search now, another pick, or a Profile change.
    #[serde(default)]
    pub picked: bool,
}

impl PartRecord {
    pub(crate) fn new(part: Part) -> Self {
        Self {
            part,
            searched_at: None,
            running_minutes: None,
            download: None,
            unlisted_kept: false,
            listed: false,
            dropped: false,
            asked: false,
            found_missing_at: None,
            picked: false,
        }
    }
}

/// The one write of a Part.
pub(crate) fn write_part(connection: &Connection, part: &PartRecord) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO part (id, title_id, body) VALUES (?1, ?2, ?3)
         ON CONFLICT (id) DO UPDATE SET title_id = excluded.title_id, body = excluded.body",
        params![
            part.part.id.as_str(),
            part.part.title_id.as_str(),
            record::encode(part)?
        ],
    )?;
    Ok(())
}

pub(crate) fn read_part(connection: &Connection, id: &PartId) -> Result<PartRecord, StoreError> {
    read_part_if_any(connection, id)?.ok_or_else(|| StoreError::NotFound(format!("part {id}")))
}

fn read_part_if_any(
    connection: &Connection,
    id: &PartId,
) -> Result<Option<PartRecord>, StoreError> {
    record::get(connection, "part", "id", id.as_str())
}

/// The Part Records `condition` (and what follows it) selects from `part`.
fn part_records(
    connection: &Connection,
    condition: &str,
    params: impl Params,
) -> Result<Vec<PartRecord>, StoreError> {
    let mut statement =
        connection.prepare(&format!("SELECT id, body FROM part WHERE {condition}"))?;
    let rows = statement.query_map(params, |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut parts = Vec::new();
    for row in rows {
        let (id, body) = row?;
        parts.push(record::decode("part", &id, &body)?);
    }
    Ok(parts)
}

fn parts_where(
    connection: &Connection,
    condition: &str,
    params: impl Params,
) -> Result<Vec<Part>, StoreError> {
    let records = part_records(connection, condition, params)?;
    Ok(records.into_iter().map(|record| record.part).collect())
}

/// A Want as stored. [`Want`] adds its Title and progress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WantRecord {
    pub id: WantId,
    pub title_id: TitleId,
    pub selection: Selection,
    pub specials: bool,
    /// The Scope's `future`. `None` in a record written while it lived on the Title as
    /// `follow`, until the first start ([`crate::first_start`]) fills it in.
    #[serde(default)]
    pub future: Option<bool>,
    /// `None` until a metadata source matches the Title; set again when a person changes the
    /// match, which also restarts the still_wanted wait.
    pub matched_at: Option<String>,
    /// When a person last said it is still wanted; the next ask waits from here.
    pub kept_at: Option<String>,
    pub added_at: String,
    /// When it last became done; `None` while open. `title.completed` is logged once each
    /// time this is set.
    #[serde(default)]
    pub done_at: Option<String>,
    /// The Scope it had when last canceled, which Ask again asks for ([`with_ask_again`]).
    /// Left in place on reopen: read only while canceled, and the next cancel overwrites it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canceled_scope: Option<Scope>,
    /// Its Scope was made from the seasons its Title held ([`held_scope`]) and no person has set
    /// anything out of it since, so nobody left out the Parts outside it (4.4). A change that only
    /// adds keeps it. A record from an older build reads false: a person's Scope.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held_scope: bool,
    /// An import made it and its Title is not matched yet: what the match finds missing is
    /// [`found_missing`], and seasonless Parts in its Scope become the seasons the match puts
    /// them in. A person's change of its Scope or match clears it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub imported: bool,
    /// An Import of files found on disk made it, and nothing has changed its Scope since. A
    /// record from an older build reads false: a person's Scope.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_disk: bool,
    /// Asked for since its Title's look-up was last queued, so what an earlier one found, or its
    /// cancel, no longer counts ([`look_ups_queued`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub look_up_asked: bool,
    /// An import made it, and before the match a person or an agent asked for it by itself, or
    /// Shadow took it over after setup ([`ask_imported`]). Its
    /// look-up is then no background Task, and what the match finds missing is asked for.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub import_asked: bool,
    /// Who asked for it by an entry's ids, until its match. The worker's match can come before the
    /// asker's own, so the first of them fires `title.identified` for this Caller.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picked_by: Option<String>,
}

impl WantRecord {
    /// Keeps the Scope it has before it is set to `next`, when `next` cancels it.
    fn keep_canceled(&mut self, next: &Scope) {
        let before = self.scope();
        if next.is_empty() && !before.is_empty() {
            self.canceled_scope = Some(before);
        }
    }

    pub(crate) fn new(title_id: TitleId, scope: &Scope, matched_at: Option<String>) -> Self {
        Self {
            id: WantId::generate(),
            title_id,
            selection: scope.selection.clone(),
            specials: scope.specials,
            future: Some(scope.future),
            look_up_asked: matched_at.is_none(),
            matched_at,
            kept_at: None,
            added_at: date::timestamp(date::now_seconds()),
            done_at: None,
            canceled_scope: None,
            held_scope: false,
            imported: false,
            from_disk: false,
            import_asked: false,
            picked_by: None,
        }
    }

    pub(crate) fn scope(&self) -> Scope {
        Scope {
            selection: self.selection.clone(),
            future: self.future.unwrap_or(false),
            specials: self.specials,
        }
    }

    /// `matched_at` is not trusted on a Title with no id; as [`matched_want`].
    pub(crate) fn matched(&self, title: &TitleRecord) -> bool {
        self.matched_at.is_some() && !title.ids.is_empty()
    }

    fn into_want(self, connection: &Connection, title: &TitleRecord) -> Result<Want, StoreError> {
        let mut want = self.unstated(title);
        want.progress = WantProgress::of(activity(connection, &title.id)?.into_values());
        let facts = stored_facts_of(connection, &want, client_down(connection)?)?;
        want.state = WantState::of(&facts, &want.progress);
        Ok(want)
    }

    /// The Want with `progress` and `state` left unset for the caller to fill.
    fn unstated(self, title: &TitleRecord) -> Want {
        let (scope, matched) = (self.scope(), self.matched(title));
        Want {
            id: self.id,
            scope,
            title: title.title(),
            matched,
            progress: WantProgress::default(),
            state: WantState::NotStarted,
            added_at: self.added_at,
        }
    }
}

/// Whether the Want is `available` once a running upgrade's working word is set aside.
/// `want` must be the store's, unjudged: judged, an off-target file would flip it between
/// fulfilled and reopened.
pub(crate) fn reads_done(connection: &Connection, want: &Want) -> Result<bool, StoreError> {
    let client_down = client_down(connection)?;
    let facts = stored_facts_of(connection, want, client_down)?;
    Ok(WantState::done(&facts, &want.progress))
}

fn client_down(connection: &Connection) -> Result<bool, StoreError> {
    let open = warning::open_about(
        connection,
        &warning::Subject::DownloadClient,
        WarningKind::ClientUnavailable,
    )?;
    Ok(open.iter().any(Warning::client_down))
}

/// What [`WantState::of`] reads from the store alone, given the Title's Parts and
/// [`running_upgrades`]; [`with_state`] adds the rest.
fn stored_facts(
    title: &Title,
    scope: &Scope,
    matched: bool,
    client_down: bool,
    parts: &[Part],
    upgrades: WantProgress,
) -> WantFacts {
    WantFacts {
        needs_pick: title.needs_pick,
        matched,
        canceled: scope.is_empty(),
        closed: scope.closed(title.status, parts),
        lists_none: parts.is_empty(),
        client_down,
        upgrades,
        ..WantFacts::default()
    }
}

/// [`stored_facts`] of one Want, read.
fn stored_facts_of(
    connection: &Connection,
    want: &Want,
    client_down: bool,
) -> Result<WantFacts, StoreError> {
    let upgrades = running_upgrades(connection, &[&want.title.id])?
        .remove(&want.title.id)
        .unwrap_or_default();
    Ok(stored_facts(
        &want.title,
        &want.scope,
        want.matched,
        client_down,
        &parts(connection, &want.title.id)?,
        upgrades,
    ))
}

/// Each Title's held files whose upgrade a running Job has taken past Decide, counted as
/// their Parts would be: queued until the client starts it, then its Download's own word,
/// then processing. A Title with none has no entry.
fn running_upgrades(
    connection: &Connection,
    title_ids: &[&TitleId],
) -> Result<HashMap<TitleId, WantProgress>, StoreError> {
    let ids = serde_json::to_string(&title_ids.iter().map(|id| id.as_str()).collect::<Vec<_>>())?;
    let mut statement = connection.prepare(&format!(
        "SELECT part.id, part.body, json_extract(job.body, '$.stage'),
             json_extract(job.body, '$.client_download_id') IS NULL
         FROM job CROSS JOIN job_part ON job_part.job_id = job.id
             CROSS JOIN part ON part.id = job_part.part_id
         WHERE {UPGRADING} {WORKING_UPGRADE}
             AND part.title_id IN (SELECT value FROM json_each(?1))"
    ))?;
    let rows = statement.query_map([ids], |row| {
        Ok((
            row.get::<_, PartId>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, bool>(3)?,
        ))
    })?;
    let mut upgrades: HashMap<TitleId, Vec<PartActivity>> = HashMap::new();
    for row in rows {
        let (id, body, stage, unsent) = row?;
        let record: PartRecord = record::decode("part", id.as_str(), &body)?;
        let of_title = upgrades.entry(record.part.title_id.clone()).or_default();
        if stage != "fetch" {
            of_title.push(PartActivity::new(
                PartState::Processing,
                RunningJob::default(),
            ));
            continue;
        }
        let download = record.download.as_ref().filter(|_| !unsent);
        // An unsent add reads Queued through `client`: a Downloading Part ignores `taken`.
        let job = RunningJob {
            client: download
                .map(|download| download.state)
                .or(unsent.then_some(DownloadState::Queued)),
            stuck: download
                .and_then(|download| download.stuck.as_ref())
                .map(|stuck| stuck.kind),
            ..RunningJob::default()
        };
        // The Part stays `available`; Downloading only makes it count by its Download's word.
        of_title.push(PartActivity::new(PartState::Downloading, job));
    }
    Ok(upgrades
        .into_iter()
        .map(|(id, parts)| (id, WantProgress::of(parts)))
        .collect())
}

/// An upgrade, `job` and `part` its rows: a running Job on an available Part.
macro_rules! upgrading {
    () => {
        "json_extract(part.body, '$.state') = 'available'
        AND json_extract(job.body, '$.state') = 'running'"
    };
}
const UPGRADING: &str = upgrading!();

/// [`UPGRADING`], joined from `part`.
const UPGRADE: &str = concat!(
    "JOIN job_part ON job_part.part_id = part.id
    JOIN job ON job.id = job_part.job_id
    WHERE ",
    upgrading!()
);

/// An [`UPGRADE`] that gives a done Want a working word: one past Decide, and not a Shadow choice,
/// which fetches nothing. Search and Decide may yet find nothing, so the Want is `available` until
/// then.
const WORKING_UPGRADE: &str =
    "AND json_extract(job.body, '$.stage') IN ('fetch', 'process', 'place')
        AND json_extract(job.body, '$.shadowed_at') IS NULL";

/// The one write of a Want.
pub(crate) fn write_want(connection: &Connection, want: &WantRecord) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO want (id, title_id, body) VALUES (?1, ?2, ?3)
         ON CONFLICT (id) DO UPDATE SET title_id = excluded.title_id, body = excluded.body",
        params![
            want.id.as_str(),
            want.title_id.as_str(),
            record::encode(want)?
        ],
    )?;
    Ok(())
}

pub(crate) fn read_want(connection: &Connection, id: &WantId) -> Result<WantRecord, StoreError> {
    read_want_if_any(connection, id)?.ok_or_else(|| StoreError::NotFound(format!("want {id}")))
}

fn read_want_if_any(
    connection: &Connection,
    id: &WantId,
) -> Result<Option<WantRecord>, StoreError> {
    record::get(connection, "want", "id", id.as_str())
}

/// The Wants `condition` takes and their Titles, as stored.
fn records_where(
    connection: &Connection,
    condition: &str,
    params: impl Params,
) -> Result<Vec<(WantRecord, TitleRecord)>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "SELECT want.id, want.body, title.id, title.body
         FROM want JOIN title ON title.id = want.title_id WHERE {condition}"
    ))?;
    let rows = statement.query_map(params, |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    let mut records = Vec::new();
    for row in rows {
        let (want_id, want_body, title_id, title_body) = row?;
        let want: WantRecord = record::decode("want", &want_id, &want_body)?;
        let title: TitleRecord = record::decode("title", &title_id, &title_body)?;
        records.push((want, title));
    }
    Ok(records)
}

/// Sets when a person last said the Want is still wanted.
pub(crate) fn keep(connection: &Connection, id: &WantId) -> Result<(), StoreError> {
    let mut want = read_want(connection, id)?;
    want.kept_at = Some(date::timestamp(date::now_seconds()));
    write_want(connection, &want)
}

/// A person answered keep on a `parts_unlisted` naming the Part.
pub(crate) fn keep_unlisted(connection: &Connection, id: &PartId) -> Result<(), StoreError> {
    let mut part = read_part(connection, id)?;
    part.unlisted_kept = true;
    write_part(connection, &part)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::AutomationId;
    use bowerbird_core::plugin::{EpisodeOrderName, OrderedEpisode};
    use bowerbird_core::{PartNumber, WarningAnswer, WarningKind};

    use super::*;
    use crate::{testing, warning};

    const TODAY: &str = "2026-12-11";

    async fn with_store<T: Send + 'static>(
        f: impl FnOnce(&mut Connection) -> Result<T, StoreError> + Send + 'static,
    ) -> T {
        let dir = tempfile::tempdir().unwrap();
        testing::store(&dir).call(f).await.unwrap()
    }

    /// The default `title_list_wanted` page from `offset`, a hundred long.
    fn listed(
        connection: &Connection,
        sort: WantSort,
        offset: u32,
    ) -> Result<Vec<WantDetail>, StoreError> {
        let served = testing::served();
        Ok(list(
            connection,
            None,
            None,
            sort,
            &served,
            &Due::default(),
            offset,
            100,
            false,
        )?
        .wants)
    }

    fn edit_want(
        connection: &Connection,
        id: &WantId,
        edit: impl FnOnce(&mut WantRecord),
    ) -> Result<(), StoreError> {
        let mut want = read_want(connection, id)?;
        edit(&mut want);
        write_want(connection, &want)
    }

    fn edit_title(
        connection: &Connection,
        id: &TitleId,
        edit: impl FnOnce(&mut TitleRecord),
    ) -> Result<(), StoreError> {
        let mut title = read_title(connection, id)?;
        edit(&mut title);
        write_title(connection, &title)
    }

    fn bare_title(id: String, kind: Kind, name: &str) -> TitleRecord {
        TitleRecord {
            id: id.parse().unwrap(),
            kind,
            name: name.into(),
            year: None,
            ids: ExternalIds::default(),
            poster: None,
            aliases: Vec::new(),
            show_type: None,
            status: None,
            profile_id: None,
            locked: false,
            locked_chosen: false,
            picked_media_path_id: None,
            removed_at: None,
            needs_pick: false,
            metadata_at: None,
            looked_up_at: None,
            refresh_due: false,
            tags: BTreeMap::new(),
            namesakes: None,
            named_by_folder: false,
            orders: Vec::new(),
            genre: None,
            rating: None,
            flags: BTreeMap::new(),
            language_names: Vec::new(),
            facts: None,
            lists: BTreeSet::new(),
        }
    }

    /// A Part written by an older build has no `picked`: nobody picked for it.
    #[test]
    fn a_part_stored_without_picked_reads_as_not_picked() {
        let body = r#"{"id":"part_0VdiYHxQU2XywSZjz","title_id":"title_0VdiYHxQU2XywSZjz","state":"available","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null,"searched_at":null,"running_minutes":null,"download":null,"unlisted_kept":false,"listed":true,"dropped":false,"asked":false}"#;
        let record: PartRecord = record::decode("part", "part_0VdiYHxQU2XywSZjz", body).unwrap();
        assert!(!record.picked, "an older part was never picked");
    }

    /// A seasonless Part goes only when nothing names it: a numbered one, one with a gone
    /// file row, one a Job, a refusal or an open Warning names all stay.
    #[tokio::test]
    async fn only_a_seasonless_part_nothing_names_is_deleted() {
        let kept = with_store(|connection| {
            let title = bare_title(TitleId::generate().to_string(), Kind::Show, "Copper");
            write_title(connection, &title)?;
            let part = |numbering| show_part(connection, &title.id, &numbering).unwrap();
            let free = part(FileNumbering::Absolute(1));
            let numbered = part(FileNumbering::Numbered(PartNumber {
                season: 1,
                number: 2,
            }));
            let gone = part(FileNumbering::Absolute(3));
            connection.execute(
                "INSERT INTO media_file (id, part_id, media_path_id, path, body)
                     VALUES ('a', ?1, 'media', 'Copper - 03.mkv',
                         json_object('gone_at', '2026-12-01T00:00:00Z'))",
                [&gone],
            )?;
            let in_job = part(FileNumbering::Absolute(4));
            testing::job(
                connection,
                "job_1",
                title.id.as_str(),
                &[in_job.as_str()],
                "running",
                0,
            );
            let warned = part(FileNumbering::Absolute(5));
            warning::raise(
                connection,
                &warning::NewWarning {
                    part_ids: vec![warned.clone()],
                    ..warning::NewWarning::new(
                        WarningKind::PartsUnlisted,
                        warning::Subject::Title(title.id.clone()),
                        "unlisted".into(),
                    )
                },
            )?;
            let refused = part(FileNumbering::Absolute(6));
            connection.execute(
                "INSERT INTO refusal (id, part_id, job_id, body)
                     VALUES ('refusal_1', ?1, 'job_1', '{}')",
                [&refused],
            )?;
            let mut kept = Vec::new();
            for id in [&free, &numbered, &gone, &in_job, &warned, &refused] {
                let deleted = delete_seasonless_guess(connection, id)?;
                kept.push((deleted, read_part_if_any(connection, id)?.is_some()));
            }
            Ok(kept)
        })
        .await;
        assert_eq!(
            kept,
            [
                (true, false),
                (false, true),
                (false, true),
                (false, true),
                (false, true),
                (false, true)
            ]
        );
    }

    /// `namesakes` and `named_by_folder` are skipped when unset, so a body without them
    /// must read back.
    #[test]
    fn a_title_stored_without_namesakes_reads() {
        let id = TitleId::generate();
        let placed = TitleRecord {
            namesakes: Some(Namesakes { place: 2, of: 3 }),
            named_by_folder: true,
            ..bare_title(id.to_string(), Kind::Film, "Halloween")
        };
        let mut body: serde_json::Value =
            serde_json::from_str(&record::encode(&placed).unwrap()).unwrap();
        assert_eq!(body["namesakes"], serde_json::json!({"place": 2, "of": 3}));
        assert_eq!(body["named_by_folder"], true);
        let fields = body.as_object_mut().unwrap();
        fields.remove("namesakes");
        fields.remove("named_by_folder");
        let bare: TitleRecord = record::decode("title", id.as_str(), &body.to_string()).unwrap();
        assert_eq!((bare.namesakes, bare.named_by_folder), (None, false));
    }

    fn bare_part(id: String, title_id: String) -> Part {
        Part {
            id: id.parse().unwrap(),
            title_id: title_id.parse().unwrap(),
            state: PartState::Missing,
            season: None,
            number: None,
            name: None,
            release_dates: ReleaseDates::default(),
            absolute: None,
            tvdb_id: None,
        }
    }

    fn input() -> NewWant {
        NewWant {
            kind: Kind::Film,
            name: "Dune".into(),
            year: Some(2021),
            ids: ExternalIds::default(),
            scope: Scope::default(),
            profile_id: ProfileId::new("hd"),
        }
    }

    fn show(scope: Scope) -> NewWant {
        NewWant {
            kind: Kind::Show,
            name: "Severance".into(),
            year: Some(2022),
            scope,
            ..input()
        }
    }

    fn episode(season: u32, number: u32, digital: &str) -> PartMetadata {
        PartMetadata {
            absolute: None,
            running_minutes: None,
            season: Some(season),
            number: Some(number),
            name: None,
            release_dates: ReleaseDates {
                digital: Some(digital.into()),
                ..ReleaseDates::default()
            },
            tvdb_id: None,
        }
    }

    fn show_metadata() -> TitleMetadata {
        TitleMetadata {
            ids: ExternalIds {
                tmdb_id: Some(95396),
                ..ExternalIds::default()
            },
            parts: vec![
                episode(1, 1, "2022-02-18"),
                episode(1, 2, "2022-02-18"),
                episode(2, 1, "2025-01-17"),
                episode(3, 1, "2099-01-01"),
            ],
            ..TitleMetadata::new(Kind::Show, "Severance", Some(2022))
        }
    }

    fn film_metadata(digital: &str) -> TitleMetadata {
        TitleMetadata {
            ids: ExternalIds {
                tmdb_id: Some(438631),
                ..ExternalIds::default()
            },
            parts: vec![PartMetadata {
                absolute: None,
                running_minutes: None,
                season: None,
                number: None,
                name: None,
                release_dates: ReleaseDates {
                    digital: Some(digital.into()),
                    ..ReleaseDates::default()
                },
                tvdb_id: None,
            }],
            ..TitleMetadata::new(Kind::Film, "Dune", Some(2021))
        }
    }

    fn states(connection: &Connection, title_id: &TitleId) -> Vec<(u32, u32, PartState)> {
        let parts = parts(connection, title_id).unwrap();
        let rows = parts.iter().map(|p| {
            let (season, number) = (p.season.unwrap(), p.number.unwrap());
            (season, number, p.state)
        });
        rows.collect()
    }

    fn chosen(seasons: &[u32], future: bool) -> Scope {
        Scope::seasons(seasons.iter().copied().collect(), future)
    }

    /// What a Job's Place does to the store: a live media file, the Part `available`, and
    /// the Want fulfilled when that was its last missing Part.
    fn place(connection: &Connection, part_id: &PartId) -> Result<(), StoreError> {
        connection.execute(
            "INSERT INTO media_file (id, part_id, media_path_id, path, body)
             VALUES (?1, ?2, 'films', ?1, '{}')",
            (bowerbird_core::id::MediaFileId::generate(), part_id),
        )?;
        set_part_state(connection, part_id, PartState::Available)?;
        fulfill(connection, &part(connection, part_id)?.title_id)?;
        Ok(())
    }

    fn event_names(connection: &Connection) -> Vec<String> {
        let mut statement = connection
            .prepare("SELECT name FROM event ORDER BY seq")
            .unwrap();
        let rows = statement.query_map([], |row| row.get(0)).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    }

    /// Each Event after the `after`-th, by name, with its Caller.
    fn events_by(connection: &Connection, after: usize) -> Vec<(String, Option<String>)> {
        let mut statement = connection
            .prepare("SELECT name, json_extract(payload, '$.by') FROM event ORDER BY seq")
            .unwrap();
        let rows = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap();
        let all: Vec<(String, Option<String>)> = rows.collect::<Result<_, _>>().unwrap();
        all.into_iter().skip(after).collect()
    }

    /// BEHAVIORS.md 1.8: a film is always exactly one of in the Library, wanted, or neither.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Where {
        Library,
        Wanted,
        Absent,
    }

    fn where_is(connection: &Connection, name: &str) -> Where {
        let named = Named {
            kind: Kind::Film,
            name,
            year: Some(2021),
            ids: &ExternalIds::default(),
        };
        let Some(id) = find_title(connection, &named, None, SameBy::IdOrName).unwrap() else {
            return Where::Absent;
        };
        let title = title(connection, &id).unwrap();
        let wanted = of_title(connection, &id)
            .unwrap()
            .is_some_and(|want| !matches!(want.state, WantState::Available | WantState::Canceled));
        let held = !title.removed
            && parts(connection, &id)
                .unwrap()
                .iter()
                .any(|part| part.state == PartState::Available);
        match (wanted, held, title.removed) {
            (true, _, false) => Where::Wanted,
            (false, true, false) => Where::Library,
            (false, _, true) | (false, false, false) => Where::Absent,
            (true, _, true) => panic!("a removed title has a want"),
        }
    }

    #[derive(Debug, Clone, Copy)]
    enum Step {
        Ask,
        Match,
        Place,
        Cancel,
        Remove,
    }

    #[tokio::test]
    async fn a_film_is_in_the_library_wanted_or_absent() {
        use Step::{Ask, Cancel, Match, Place, Remove};
        use Where::{Absent, Library, Wanted};
        let steps = [
            (Ask, Wanted),
            (Cancel, Absent),
            (Ask, Wanted),
            (Match, Wanted),
            (Place, Library),
            (Remove, Absent),
            // The same Want, matched already: done at once with the file held.
            (Ask, Library),
            (Cancel, Library),
            (Remove, Absent),
            (Ask, Library),
        ];
        let seen = with_store(move |connection| {
            let bus = EventBus::default();
            let mut want: Option<Want> = None;
            let mut seen = Vec::new();
            for (step, _) in &steps {
                match step {
                    Ask => want = Some(add(connection, &bus, input(), "local")?),
                    Match => {
                        let id = want.as_ref().unwrap().id.clone();
                        let matched = match_title(
                            connection,
                            &bus,
                            &id,
                            &film_metadata("2021-11-23"),
                            None,
                            TODAY,
                            date::now_seconds(),
                            &adopts_nothing(),
                            None,
                        )?;
                        want = Some(matched);
                    }
                    Place => {
                        let title_id = &want.as_ref().unwrap().title.id;
                        let part = film_part(connection, title_id)?;
                        place(connection, &part)?;
                    }
                    Cancel => {
                        cancel(connection, &bus, &want.as_ref().unwrap().id, "local")?;
                    }
                    Remove => {
                        let title_id = want.as_ref().unwrap().title.id.clone();
                        let transaction = connection.transaction()?;
                        remove_title(&transaction, &title_id, "local")?;
                        transaction.commit()?;
                    }
                }
                seen.push(where_is(connection, "Dune"));
            }
            Ok(seen)
        })
        .await;
        let expected: Vec<Where> = steps.iter().map(|(_, at)| *at).collect();
        assert_eq!(seen, expected, "{steps:?}");
    }

    /// A show with Parts in mixed states reads as the first that holds, a choosing
    /// Job and a queued Download included, in `title_read` and `title_list` alike.
    #[tokio::test]
    async fn a_show_reads_as_the_first_state_its_parts_are_in() {
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(Scope::default()), "local")?;
            assert_eq!(want.state, WantState::NotMatched);
            // S01E01, S01E02 and S02E01 out, S03E01 not.
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &show_metadata(),
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            assert_eq!(want.state, WantState::Missing);
            let p = parts(connection, &want.title.id)?;
            let read = |c: &Connection| get(c, &want.id).unwrap();

            set_part_state(connection, &p[0].id, PartState::Searching)?;
            assert_eq!(read(connection).state, WantState::Searching);
            testing::job(
                connection,
                "job_1",
                want.title.id.as_str(),
                &[p[0].id.as_str()],
                "running",
                0,
            );
            connection.execute(
                "UPDATE job SET body = json_set(body, '$.choose_at', '2026-12-12T17:33:00Z')",
                [],
            )?;
            assert_eq!(read(connection).state, WantState::Choosing);

            set_part_state(connection, &p[1].id, PartState::Downloading)?;
            let download = |state: &str| {
                connection.execute(
                    "UPDATE part SET body = json_set(body, '$.download',
                         json_object('client_download_id', 'abc',
                             'part_ids', json_array(id), 'state', ?2, 'progress', 0.5,
                             'reported_at', '2026-12-12T00:00:00Z'))
                     WHERE id = ?1",
                    (&p[1].id, state),
                )
            };
            download("queued")?;
            assert_eq!(read(connection).state, WantState::Queued);
            download("downloading")?;
            assert_eq!(read(connection).state, WantState::Downloading);

            set_part_state(connection, &p[2].id, PartState::Missing)?;
            let want = read(connection);
            assert_eq!(want.state, WantState::Downloading);
            assert_eq!(
                want.progress,
                WantProgress {
                    parts: 4,
                    choosing: 1,
                    downloading: 1,
                    missing: 1,
                    unreleased: 1,
                    ..WantProgress::default()
                }
            );
            let filter = TitleFilter {
                limit: 10,
                ..TitleFilter::default()
            };
            let listed = titles(connection, &testing::served(), &filter)?;
            assert_eq!(listed.titles[0].want_state, Some(WantState::Downloading));
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn tags_in_use_skip_removed_ones() {
        with_store(|connection| {
            let bus = EventBus::default();
            add(connection, &bus, input(), "local")?;
            let title = add(connection, &bus, show(Scope::default()), "local")?
                .title
                .id;
            let added = Tag::new("standup").unwrap();
            let removed = Tag::new("dystopia").unwrap();
            tag::set(connection, &title, &added, TagOrigin::Added)?;
            tag::set(connection, &title, &removed, TagOrigin::Removed)?;
            let in_use = tag::in_use(connection)?;
            assert!(in_use.contains(&added));
            assert!(!in_use.contains(&removed));
            assert!(
                in_use.windows(2).all(|pair| pair[0] < pair[1]),
                "{in_use:?}"
            );
            Ok(())
        })
        .await;
    }

    /// `parts_out_all` counts a skipped Part that is out, and an `unreleased` one whose
    /// date has passed, but not one still to come.
    #[tokio::test]
    async fn parts_out_all_counts_every_part_out() {
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(Scope::default()), "local")?;
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &show_metadata(),
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let p = parts(connection, &want.title.id)?;
            set_part_state(connection, &p[0].id, PartState::Skipped)?;
            set_part_state(connection, &p[2].id, PartState::Unreleased)?;
            let filter = TitleFilter {
                limit: 10,
                ..TitleFilter::default()
            };
            let listed = &titles(connection, &testing::served(), &filter)?.titles[0];
            assert_eq!(
                (listed.counts.parts_out, listed.counts.parts_out_all),
                (1, 3)
            );
            Ok(())
        })
        .await;
    }

    /// A special counts only once held, aired or not; a `processing` Part is counted apart.
    #[tokio::test]
    async fn parts_out_all_leaves_out_specials_not_held() {
        with_store(|connection| {
            let bus = EventBus::default();
            let mut metadata = show_metadata();
            metadata.parts.push(episode(0, 1, "2021-12-01"));
            metadata.parts.push(episode(0, 2, "2021-12-02"));
            let want = add(connection, &bus, show(Scope::default()), "local")?;
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &metadata,
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let p = parts(connection, &want.title.id)?;
            let id = |season, number| {
                let part = p
                    .iter()
                    .find(|part| (part.season, part.number) == (Some(season), Some(number)));
                part.unwrap().id.clone()
            };
            set_part_state(connection, &id(0, 1), PartState::Available)?;
            set_part_state(connection, &id(1, 1), PartState::Processing)?;
            let filter = TitleFilter {
                limit: 10,
                ..TitleFilter::default()
            };
            let listed = &titles(connection, &testing::served(), &filter)?.titles[0];
            // Three aired episodes and the held special; the unheld special and S3 are out.
            assert_eq!(
                (listed.counts.parts_out_all, listed.counts.parts_processing),
                (4, 1)
            );
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_fulfilled_want_stays_done_and_is_logged_once() {
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(chosen(&[1], false)), "local")?;
            assert!(!want.matched);
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &show_metadata(),
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            assert_eq!(want.progress.parts, 2);
            assert_eq!(want.progress.missing, 2);
            let title_id = want.title.id.clone();
            let s1 = parts(connection, &title_id)?;

            place(connection, &s1[0].id)?;
            let partly = get(connection, &want.id)?;
            assert_eq!((partly.progress.available, partly.progress.missing), (1, 1));

            place(connection, &s1[1].id)?;
            assert_eq!(get(connection, &want.id)?.state, WantState::Available);
            assert!(read_want(connection, &want.id)?.done_at.is_some());
            assert!(fulfill(connection, &title_id)?.is_empty(), "logged once");
            let listed = listed(connection, WantSort::State, 0)?;
            assert!(
                listed.is_empty(),
                "title_list_wanted leaves a done want out"
            );
            let title = title(connection, &title_id)?;
            assert_eq!(
                title.profile_id,
                Some(ProfileId::new("hd")),
                "the profile stays"
            );
            assert_eq!(
                states(connection, &title_id),
                [
                    (1, 1, PartState::Available),
                    (1, 2, PartState::Available),
                    (2, 1, PartState::Skipped),
                    (3, 1, PartState::Skipped)
                ]
            );
            let payload: String = connection.query_row(
                "SELECT payload FROM event WHERE name = 'title.completed'",
                [],
                |row| row.get(0),
            )?;
            let Event::TitleCompleted { want: gone, parts } = serde_json::from_str(&payload)?
            else {
                panic!("{payload}");
            };
            assert_eq!(gone.id, want.id);
            assert_eq!(gone.title.name, "Severance");
            assert_eq!(parts.len(), 2, "what it got");
            assert!(
                available(connection)?.is_empty(),
                "a done want searches nothing"
            );
            assert_eq!(
                available_done(connection)?.len(),
                2,
                "a feed may still move its files up a level"
            );
            assert!(missing(connection)?.is_empty());
            Ok(())
        })
        .await;
    }

    /// What a Feed may replace: neither an open Want's file nor a done
    /// one's while the film is Locked or its file picked.
    #[tokio::test]
    async fn no_locked_or_picked_file_is_offered_for_an_upgrade() {
        with_store(|connection| {
            let mut offered = Vec::new();
            let states = [(1, false, false), (2, true, false), (3, false, true)];
            for (tmdb_id, locked, picked) in states {
                let bus = EventBus::default();
                let ids = ExternalIds {
                    tmdb_id: Some(tmdb_id),
                    ..ExternalIds::default()
                };
                let want = add(connection, &bus, NewWant { ids, ..input() }, "local")?;
                let part_id = film_part(connection, &want.title.id)?;
                place(connection, &part_id)?;
                set_picked(connection, std::slice::from_ref(&part_id), picked)?;
                edit_title(connection, &want.title.id, |title| title.locked = locked)?;
                for done in [true, false] {
                    edit_want(connection, &want.id, |want| {
                        want.matched_at = Some(TODAY.into());
                        want.done_at = done.then(|| TODAY.into());
                    })?;
                    let mut found = available(connection)?;
                    found.extend(available_done(connection)?);
                    offered.push(found.iter().any(|found| found.part.id == part_id));
                }
            }
            assert_eq!(offered, [true, true, false, false, false, false]);
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_new_episode_joins_the_one_want_and_without_one_is_skipped() {
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(chosen(&[1], true)), "local")?;
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &show_metadata(),
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let title_id = want.title.id.clone();

            let mut metadata = show_metadata();
            metadata.parts.push(episode(3, 2, "2099-01-08"));
            let refreshed = refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            assert_eq!(refreshed.added.len(), 1);
            assert_eq!(
                part(connection, &refreshed.added[0])?.state,
                PartState::Unreleased
            );
            let same = of_title(connection, &title_id)?.expect("the want stays");
            assert_eq!(same.id, want.id);
            assert_eq!(same.scope, chosen(&[1], true), "future takes it");
            assert_eq!(same.progress.unreleased, 1);
            let wants: u32 =
                connection.query_row("SELECT COUNT(*) FROM want", [], |row| row.get(0))?;
            assert_eq!(wants, 1);

            cancel(connection, &bus, &want.id, "local")?;
            metadata.parts.push(episode(3, 3, "2099-01-15"));
            let refreshed = refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            assert_eq!(
                part(connection, &refreshed.added[0])?.state,
                PartState::Skipped,
                "canceled"
            );
            let canceled = of_title(connection, &title_id)?.expect("the want stays");
            assert_eq!(canceled.state, WantState::Canceled);
            Ok(())
        })
        .await;
    }

    /// A canceled Want on a Title holding nothing still lists canceled.
    #[tokio::test]
    async fn a_canceled_want_holding_nothing_lists_canceled() {
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(Scope::default()), "local")?;
            cancel(connection, &bus, &want.id, "local")?;
            let filter = TitleFilter {
                limit: 10,
                ..TitleFilter::default()
            };
            let listed = titles(connection, &testing::served(), &filter)?;
            assert_eq!(listed.titles[0].want_state, Some(WantState::Canceled));
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_closed_want_waiting_on_an_unreleased_episode_is_still_refreshed() {
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(chosen(&[3], false)), "local")?;
            let mut metadata = show_metadata();
            metadata.status = Some(ShowStatus::Ended);
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &metadata,
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let parts = parts(connection, &want.title.id)?;
            assert!(want.scope.closed(want.title.status, &parts));
            assert_eq!(want.progress.unreleased, 1);
            let shows = refreshed_shows(connection)?;
            assert_eq!(shows.len(), 1, "its air date can still move");
            assert_eq!(shows[0].id, want.title.id);
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn the_first_start_moves_follow_onto_the_want_once() {
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(chosen(&[1], false)), "local")?;
            let title_id = want.title.id.clone();
            connection.execute(
                "UPDATE title SET body = json_set(body, '$.follow', json('true')) WHERE id = ?1",
                [&title_id],
            )?;
            connection.execute(
                "UPDATE want SET body = json_remove(body, '$.future') WHERE id = ?1",
                [&want.id],
            )?;
            assert_eq!(read_want(connection, &want.id)?.future, None);
            assert!(!get(connection, &want.id)?.scope.future, "read as off");

            use crate::first_start::first_start;
            assert_eq!(first_start(connection)?.kept, 1);
            assert_eq!(read_want(connection, &want.id)?.future, Some(true));
            let follow: Option<String> = connection.query_row(
                "SELECT json_type(body, '$.follow') FROM title WHERE id = ?1",
                [&title_id],
                |row| row.get(0),
            )?;
            assert_eq!(follow, None, "the key is gone");

            let stored = |connection: &Connection| -> Result<Vec<String>, StoreError> {
                let mut statement = connection.prepare(
                    "SELECT body FROM title UNION ALL SELECT body FROM want
                     UNION ALL SELECT payload FROM event",
                )?;
                let rows = statement.query_map([], |row| row.get(0))?;
                Ok(rows.collect::<Result<_, _>>()?)
            };
            let before = stored(connection)?;
            assert!(!first_start(connection)?.any());
            assert_eq!(
                stored(connection)?,
                before,
                "a second start changes nothing"
            );
            Ok(())
        })
        .await;
    }

    /// A Part the source drops counts only with a file, and is not searched; listed
    /// again, it counts and reopens the Want.
    #[tokio::test]
    async fn a_dropped_part_lets_its_want_be_done_and_a_relisted_one_reopens_it() {
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(chosen(&[1], false)), "local")?;
            let mut metadata = show_metadata();
            metadata.status = Some(ShowStatus::Ended);
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &metadata,
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let title_id = want.title.id.clone();
            let s1 = parts(connection, &title_id)?;
            place(connection, &s1[0].id)?;

            let full = metadata.clone();
            metadata.parts.remove(1);
            refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            assert!(read_part(connection, &s1[1].id)?.dropped);
            assert!(missing(connection)?.is_empty(), "not searched");
            assert_eq!(get(connection, &want.id)?.state, WantState::Available);
            let fulfilled: i64 = connection.query_row(
                "SELECT count(*) FROM event WHERE name = 'title.completed'",
                [],
                |row| row.get(0),
            )?;
            assert_eq!(fulfilled, 1);

            refresh_title(connection, &bus, &title_id, &full, TODAY)?;
            assert!(!read_part(connection, &s1[1].id)?.dropped);
            let reopened = get(connection, &want.id)?;
            assert_eq!(reopened.state, WantState::Missing);
            assert_eq!(read_want(connection, &want.id)?.done_at, None);
            let change: String = connection.query_row(
                "SELECT json_extract(payload, '$.change') FROM event
                 WHERE name = 'title.reopened' ORDER BY seq DESC LIMIT 1",
                [],
                |row| row.get(0),
            )?;
            assert_eq!(change, "reopened");
            Ok(())
        })
        .await;
    }

    /// TMDB, or a local fill, gives no Episode orders and
    /// says nothing of them; another entry's orders are not this one's.
    #[tokio::test]
    async fn a_fill_with_no_orders_keeps_the_last_until_a_rematch() {
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(chosen(&[1], false)), "local")?;
            let mut metadata = show_metadata();
            metadata.orders = vec![EpisodeOrder {
                order: EpisodeOrderName::Dvd,
                episodes: vec![OrderedEpisode {
                    tvdb_id: 9,
                    season: 1,
                    number: 2,
                }],
            }];
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &metadata,
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let title_id = want.title.id.clone();
            let kept = metadata.orders.clone();
            metadata.orders = Vec::new();
            refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            assert_eq!(orders(connection, &title_id)?, kept);

            metadata.ids.tmdb_id = Some(95_397);
            rematch(connection, &title_id, &metadata, TODAY, None)?;
            assert_eq!(orders(connection, &title_id)?, []);
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_refresh_takes_the_new_name_and_keeps_the_old_as_an_alias() {
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(chosen(&[1], false)), "local")?;
            let mut metadata = show_metadata();
            metadata.name = "Night Ferry".into();
            metadata.aliases = vec!["Nattfärjan".into()];
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &metadata,
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let title_id = want.title.id.clone();
            assert_eq!(want.title.name, "Night Ferry");

            metadata.name = "The Night Ferry".into();
            refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            let renamed = title(connection, &title_id)?;
            assert_eq!(renamed.name, "The Night Ferry");
            assert_eq!(renamed.aliases, ["Nattfärjan", "Night Ferry"]);
            assert_eq!(
                title_changes(connection)?.last().map(String::as_str),
                Some("Bowerbird: renamed from Night Ferry")
            );

            metadata.aliases = Vec::new();
            refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            let again = title(connection, &title_id)?;
            assert_eq!(again.name, "The Night Ferry");
            assert_eq!(
                again.aliases,
                ["Nattfärjan", "Night Ferry"],
                "a later refresh keeps earlier names"
            );
            Ok(())
        })
        .await;
    }

    /// Each change a refresh or an Automation logged after who made it, oldest first.
    fn title_changes(connection: &Connection) -> rusqlite::Result<Vec<String>> {
        connection
            .prepare(
                "SELECT coalesce(json_extract(payload, '$.automation'), 'Bowerbird') || ': '
                     || json_extract(payload, '$.change') FROM event
                 WHERE name IN ('title.metadata_refreshed', 'title.tags_updated') ORDER BY id",
            )?
            .query_map([], |row| row.get(0))?
            .collect()
    }

    #[tokio::test]
    async fn a_refresh_logs_the_tags_and_poster_it_changed_but_keeps_a_persons_tags() {
        with_store(|connection| {
            let bus = EventBus::default();
            let genres = serde_json::json!({
                "name": "Genres", "triggers": ["title.metadata_refreshed"], "form": {"add_facts": ["genre"]}
            });
            let genres = serde_json::from_value(genres).unwrap();
            crate::testing::save_automation(connection, &AutomationId::new("genres"), &genres)?;
            let want = add(connection, &bus, show(chosen(&[1], false)), "local")?;
            let mut metadata = show_metadata();
            metadata.facts.genres = vec!["drama".into(), "mystery".into()];
            metadata.poster = Some("https://posters.example/a.jpg".into());
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &metadata,
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let title_id = want.title.id.clone();
            let [added, removed] = ["favorite", "drama"].map(|raw| Tag::new(raw).unwrap());
            tag::set(connection, &title_id, &added, TagOrigin::Added)?;
            tag::set(connection, &title_id, &removed, TagOrigin::Removed)?;
            let logged = title_changes(connection)?.len();

            metadata.facts.genres = vec!["comedy".into()];
            metadata.poster = Some("https://posters.example/b.jpg".into());
            refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            assert_eq!(
                title_changes(connection)?[logged..],
                ["Bowerbird: new poster", "Genres: tagged comedy"]
            );
            let logged = title_changes(connection)?.len();
            let long = "a".repeat(Tag::MAX_CHARS + 1);
            metadata.facts.genres = vec!["comedy".into(), long.clone()];
            refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            assert!(title_changes(connection)?[logged..].is_empty(), "left out alone");
            metadata.facts.genres.push("noir".into());
            refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            let said = title_changes(connection)?[logged..].join("\n");
            assert!(said.starts_with("Genres: tagged noir · "), "{said}");
            assert!(said.contains(&long), "the event names what it left out: {said}");
            let tags = title(connection, &title_id)?.tags;
            assert!(tags.contains(&added), "a person's tag stays");
            assert!(
                !tags.contains(&removed),
                "a tag a person removed stays removed"
            );
            Ok(())
        })
        .await;
    }

    /// The same at a match, a refresh and a new file: a person's word outlasts an Automation, and a
    /// Tag one added stays once it is changed, and at another entry's match.
    #[tokio::test]
    async fn a_persons_tags_outlast_a_match_a_refresh_and_a_new_file() {
        with_store(|connection| {
            let bus = EventBus::default();
            let mine = |connection: &Connection, add: &str| {
                let one = serde_json::from_value(serde_json::json!({
                    "name": "Mine", "triggers": ["title.metadata_refreshed", "title.placed"],
                    "form": {
                        "conditions": [{"fact": "genre", "test": "is", "values": ["Mystery"]}],
                        "add": [add, "cozy"],
                        "remove": ["drama"],
                    }
                }))
                .unwrap();
                crate::testing::save_automation(connection, &AutomationId::new("mine"), &one)
            };
            let read = |connection: &Connection, title_id: &TitleId| {
                let tags = read_title(connection, title_id).unwrap().tags;
                (tags.iter())
                    .map(|(tag, origin)| format!("{tag} {origin}"))
                    .collect::<Vec<_>>()
            };

            mine(connection, "anime")?;
            let want = add(connection, &bus, show(chosen(&[1], false)), "local")?;
            let mut metadata = show_metadata();
            metadata.facts.genres = vec!["Mystery".into()];
            let match_to = |connection: &mut Connection, metadata: &TitleMetadata| {
                match_title(
                    connection,
                    &bus,
                    &want.id,
                    metadata,
                    None,
                    TODAY,
                    date::now_seconds(),
                    &adopts_nothing(),
                    None,
                )
            };
            let title_id = match_to(connection, &metadata)?.title.id;
            assert_eq!(
                read(connection, &title_id),
                ["anime automation", "cozy automation"],
                "the match"
            );
            assert_eq!(
                title(connection, &title_id)?.numbering(),
                bowerbird_core::Numbering::Absolute
            );

            let [cozy, drama] = ["cozy", "drama"].map(|raw| Tag::new(raw).unwrap());
            tag::set(connection, &title_id, &cozy, TagOrigin::Removed)?;
            tag::set(connection, &title_id, &drama, TagOrigin::Added)?;
            refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            let by_hand = ["anime automation", "cozy removed", "drama added"];
            assert_eq!(read(connection, &title_id), by_hand, "a refresh");

            mine(connection, "noir")?;
            assert_eq!(read(connection, &title_id), by_hand, "a save runs nothing");
            let logged = title_changes(connection)?.len();
            for _ in 0..2 {
                automation::fire(connection, Trigger::TitlePlaced, &title_id, None)?;
            }
            let changed = [
                "anime automation",
                "cozy removed",
                "drama added",
                "noir automation",
            ];
            assert_eq!(read(connection, &title_id), changed, "a new file");
            assert_eq!(
                title_changes(connection)?[logged..],
                ["Mine: tagged noir"],
                "once"
            );
            crate::testing::delete_automation(connection, &AutomationId::new("mine"))?;
            refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            assert_eq!(read(connection, &title_id), changed, "deleted");
            metadata.ids = ExternalIds {
                tvdb_id: Some(990_001),
                ..ExternalIds::default()
            };
            rematch(connection, &title_id, &metadata, TODAY, None)?;
            assert_eq!(read(connection, &title_id), changed, "another entry");
            Ok(())
        })
        .await;
    }

    /// A Tag a person added is there in both, and one a person took away in neither.
    #[tokio::test]
    async fn a_test_and_a_real_run_read_the_same_tags() {
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(chosen(&[1], false)), "local")?;
            let metadata = show_metadata();
            let adopts = adopts_nothing();
            let now = date::now_seconds();
            let want = match_title(
                connection, &bus, &want.id, &metadata, None, TODAY, now, &adopts, None,
            )?;
            let id = &want.title.id;
            for (tag, origin) in [("mine", TagOrigin::Added), ("not", TagOrigin::Removed)] {
                tag::set(connection, id, &Tag::new(tag).unwrap(), origin)?;
            }
            let one: bowerbird_automations::Automation =
                serde_json::from_value(serde_json::json!({
                    "name": "One", "triggers": ["title.placed"],
                    "code": r#"fn run(event) {
                        event.title.tags.filter(|tag| tag == "mine" || tag == "not")
                            .map(|tag| tag_add("saw " + tag))
                            + [tag_add("mine"), tag_add("not"), tag_remove("mine")]
                            + [tag_add(["a-studio-with-a-name-of-more-than-forty-characters"])]
                    }"#,
                }))
                .unwrap();
            let samples = automation::samples_of(connection, Trigger::TitlePlaced, id)?;
            let tested = bowerbird_automations::test(&one, samples).unwrap();
            let saw = Tag::new("saw mine").unwrap();
            let long = Tag::new("a-studio-with-a-name-of-more-than-forty-characters").unwrap();
            assert_eq!(
                tested[0].actions,
                [
                    bowerbird_automations::Action::TagAdd { tag: saw.clone() },
                    bowerbird_automations::Action::TagTooLong { tag: long.clone() },
                ],
                "{tested:?}"
            );

            crate::testing::save_automation(connection, &AutomationId::new("one"), &one)?;
            automation::fire(connection, Trigger::TitlePlaced, id, None)?;
            let tags = read_title(connection, id)?.tags;
            let given: Vec<_> = (tags.into_iter())
                .filter(|(_, origin)| *origin == TagOrigin::Automation)
                .map(|(tag, _)| tag)
                .collect();
            assert_eq!(given, [saw]);
            let said = title_changes(connection)?.pop().unwrap();
            assert!(said.contains(long.as_str()), "left out of both: {said}");
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_refresh_that_changes_nothing_logs_nothing() {
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(chosen(&[1], false)), "local")?;
            let mut metadata = show_metadata();
            metadata.facts.genres = vec!["drama".into()];
            metadata.poster = Some("https://posters.example/a.jpg".into());
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &metadata,
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let logged = title_changes(connection)?;
            refresh_title(connection, &bus, &want.title.id, &metadata, TODAY)?;
            assert_eq!(title_changes(connection)?, logged);
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn an_answer_with_no_episodes_changes_nothing() {
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(chosen(&[1], false)), "local")?;
            let mut metadata = show_metadata();
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &metadata,
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let before = parts(connection, &want.title.id)?;
            metadata.parts.clear();
            let refused = refresh_title(connection, &bus, &want.title.id, &metadata, TODAY);
            assert!(
                matches!(refused, Err(StoreError::Conflict(_))),
                "{refused:?}"
            );
            assert_eq!(parts(connection, &want.title.id)?, before);
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_source_without_absolute_numbers_clears_them_on_every_part() {
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(chosen(&[1, 2], false)), "local")?;
            let mut metadata = show_metadata();
            for (absolute, part) in (1..).zip(&mut metadata.parts) {
                part.absolute = Some(absolute * 10);
            }
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &metadata,
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let title_id = want.title.id.clone();
            let held = parts(connection, &title_id)?
                .into_iter()
                .find(|part| (part.season, part.number) == (Some(2), Some(1)))
                .unwrap();
            assert_eq!(held.absolute, Some(30));
            place(connection, &held.id)?;

            // The new source numbers no Part and no longer lists S02E01.
            let mut switched = show_metadata();
            switched.parts.retain(|part| part.season != Some(2));
            refresh_title(connection, &bus, &title_id, &switched, TODAY)?;
            let parts = parts(connection, &title_id)?;
            assert!(
                parts.iter().all(|part| part.absolute.is_none()),
                "{parts:?}"
            );
            let numbers = AbsoluteNumbers::from_parts(&parts);
            assert_eq!(numbers.of(Some(2), Some(1)), Some(3), "counted");
            Ok(())
        })
        .await;
    }

    /// A scan numbers two specials the source never had, in one file each: the first match
    /// says the source does not list them, not that it stopped. A Part the source drops at
    /// a later refresh is the one that is no longer listed.
    #[tokio::test]
    async fn unlisted_parts_say_whether_the_source_ever_listed_them() {
        with_store(|connection| {
            let bus = EventBus::default();
            let title_id = format!("title_{:017}", 1);
            write_title(
                connection,
                &bare_title(title_id.clone(), Kind::Show, "Lantern Hollow"),
            )?;
            for (n, (season, number)) in (1_i64..).zip([(1, 1), (0, 300), (0, 301)]) {
                let part = bare_part(format!("part_{n:017}"), title_id.clone());
                write_part(
                    connection,
                    &PartRecord::new(Part {
                        state: PartState::Available,
                        season: Some(season),
                        number: Some(number),
                        ..part
                    }),
                )?;
                connection.execute(
                    "INSERT INTO media_file (id, part_id, media_path_id, path, body)
                     VALUES (printf('media_file_%017d', ?1), printf('part_%017d', ?1), 'tv',
                         printf('Lantern Hollow/%d.mkv', ?1), '{}')",
                    [n],
                )?;
            }
            let title_id: TitleId = title_id.parse().unwrap();
            let mut metadata = show_metadata();
            metadata.name = "Lantern Hollow".into();
            metadata.parts = vec![episode(1, 1, "2024-03-01"), episode(1, 2, "2024-03-08")];
            match_adopted(connection, &bus, &title_id, &metadata, None, TODAY, None)?;
            let open = |connection: &Connection| {
                warning::open_about(
                    connection,
                    &warning::Subject::Title(title_id.clone()),
                    WarningKind::PartsUnlisted,
                )
            };
            let first = open(connection)?;
            assert_eq!(first.len(), 1, "one per title");
            assert_eq!(
                first[0].message,
                "2 files the source does not list: S00E300, S00E301"
            );

            metadata.parts.remove(0);
            refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            let later = open(connection)?;
            assert_eq!(later.len(), 1, "replaces the first");
            assert_eq!(
                later[0].message,
                "2 files the source does not list: S00E300, S00E301. \
                 1 file the source no longer lists: S01E01"
            );
            assert_eq!(
                later[0].paths,
                [
                    "Lantern Hollow/2.mkv",
                    "Lantern Hollow/3.mkv",
                    "Lantern Hollow/1.mkv"
                ],
                "in the parts' order"
            );

            // Some listed since: they leave it, and a person's dismissal stands.
            warning::dismiss(connection, &bus, Some(&later[0].id), false, "local")?;
            let listed = [
                episode(1, 1, "2024-03-01"),
                episode(0, 300, "2024-04-01"),
                episode(0, 301, "2024-04-02"),
            ];
            metadata.parts.extend(listed[..2].iter().cloned());
            refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            let left = open(connection)?;
            assert_eq!(left.len(), 1);
            assert_eq!(left[0].paths, ["Lantern Hollow/3.mkv"]);
            assert!(left[0].dismissed.is_some());

            metadata.parts.extend(listed[2..].iter().cloned());
            refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            assert!(open(connection)?.is_empty(), "all listed: nothing to ask");
            Ok(())
        })
        .await;
    }

    /// Two specials under TMDB's numbers: the open Warning about both closes as each file goes
    /// to its listed episode. One whose episode holds a file already keeps its Warning.
    #[tokio::test]
    async fn a_special_under_tmdbs_number_joins_its_listed_episode_unless_that_holds_a_file() {
        with_store(|connection| {
            let bus = EventBus::default();
            let mut specials = chosen(&[0, 1], false);
            specials.specials = true;
            let want = add(connection, &bus, show(specials), "local")?;
            let named = |number, name: &str, air: &str| {
                let mut special = episode(0, number, air);
                special.release_dates.air = Some(air.into());
                special.name = Some(name.into());
                special
            };
            let mut metadata = show_metadata();
            metadata.parts.extend([
                named(14, "The Lexington Letter", "2022-03-01"),
                named(15, "Inside Lumon", "2022-04-01"),
            ]);
            let match_it = |connection: &mut Connection, metadata: &TitleMetadata| {
                let (now, none) = (date::now_seconds(), adopts_nothing());
                match_title(
                    connection, &bus, &want.id, metadata, None, TODAY, now, &none, None,
                )
            };
            let title_id = match_it(connection, &metadata)?.title.id;
            for number in [1, 2] {
                let at = FileNumbering::Numbered(PartNumber { season: 0, number });
                let part = show_part(connection, &title_id, &at)?;
                place(connection, &part)?;
                connection.execute(
                    "UPDATE media_file SET path = ?2 WHERE part_id = ?1",
                    (
                        &part,
                        format!("Severance/Severance.S00E0{number}.1080p.mkv"),
                    ),
                )?;
            }
            let open = |connection: &Connection| {
                let subject = warning::Subject::Title(title_id.clone());
                warning::open_about(connection, &subject, WarningKind::PartsUnlisted)
            };
            let held = |connection: &Connection| -> Result<Vec<_>, StoreError> {
                let mut held = Vec::new();
                for part in parts(connection, &title_id)? {
                    if has_file(connection, &part.id)? {
                        held.push((part.season.unwrap(), part.number.unwrap(), part.state));
                    }
                }
                held.sort_by_key(|(season, number, _)| (*season, *number));
                Ok(held)
            };
            refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            assert_eq!(open(connection)?[0].parts.len(), 2, "TMDB not asked");
            assert!(holds_unlisted_special(
                connection,
                &title_id,
                &metadata.parts
            )?);

            metadata.tmdb_parts = vec![named(1, "Lexington Letter", "2022-03-05")];
            refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            let there = PartState::Available;
            assert_eq!(held(connection)?, [(0, 2, there), (0, 14, there)]);
            assert_eq!(open(connection)?[0].parts.len(), 1, "one still unlisted");
            let gone = PartNumber {
                season: 0,
                number: 1,
            };
            let gone = find_show_part(connection, &title_id, &FileNumbering::Numbered(gone))?;
            assert_eq!(gone, None, "the unlisted episode is no more");

            // Another file of the episode just filled.
            metadata.tmdb_parts = vec![named(2, "Lexington Letter", "2022-03-05")];
            refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            assert_eq!(held(connection)?, [(0, 2, there), (0, 14, there)], "held");
            assert_eq!(open(connection)?.len(), 1, "held");

            metadata.tmdb_parts = vec![named(2, "Inside Lumon", "2022-04-01")];
            refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            assert_eq!(held(connection)?, [(0, 14, there), (0, 15, there)]);
            assert!(open(connection)?.is_empty(), "nothing to ask");
            assert!(!holds_unlisted_special(
                connection,
                &title_id,
                &metadata.parts
            )?);
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn asking_again_changes_the_open_want() {
        with_store(|connection| {
            let bus = EventBus::default();
            let first = add(connection, &bus, show(chosen(&[2], false)), "local")?;
            let first = match_title(
                connection,
                &bus,
                &first.id,
                &show_metadata(),
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let again = add(
                connection,
                &bus,
                NewWant {
                    profile_id: ProfileId::new("2160p-compressed"),
                    ..show(chosen(&[1, 2], false))
                },
                "local",
            )?;
            assert_eq!(again.id, first.id, "one want per title");
            assert_eq!(
                again.title.profile_id,
                Some(ProfileId::new("2160p-compressed"))
            );
            assert_eq!(again.progress.missing, 3);
            assert_eq!(listed(connection, WantSort::State, 0)?.len(), 1);
            assert!(event_names(connection).contains(&"title.reopened".to_owned()));

            // Same show, named so only the match can tell.
            let typo = add(
                connection,
                &bus,
                NewWant {
                    name: "Severence".into(),
                    ..show(chosen(&[1], false))
                },
                "local",
            )?;
            assert_ne!(typo.title.id, first.title.id);
            let refused = match_title(
                connection,
                &bus,
                &typo.id,
                &show_metadata(),
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            );
            assert!(
                matches!(refused, Err(StoreError::Conflict(_))),
                "{refused:?}"
            );
            assert!(!get(connection, &typo.id)?.matched);
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn canceling_leaves_the_library_alone() {
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(Scope::default()), "local")?;
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &show_metadata(),
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let title_id = want.title.id.clone();
            let s1e1 = parts(connection, &title_id)?[0].id.clone();
            place(connection, &s1e1)?;
            let s1e2 = parts(connection, &title_id)?[1].id.clone();
            set_part_state(connection, &s1e2, PartState::Downloading)?;

            let canceled = cancel(connection, &bus, &want.id, "local")?;
            assert_eq!(canceled.id, want.id);
            assert_eq!(canceled.state, WantState::Canceled);
            assert_eq!(canceled.scope, Scope::nothing());
            assert_eq!(
                states(connection, &title_id),
                [
                    (1, 1, PartState::Available),
                    (1, 2, PartState::Skipped),
                    (2, 1, PartState::Skipped),
                    (3, 1, PartState::Skipped)
                ],
                "the file stays; the rest is no longer wanted, so a running job stops"
            );
            let logged = event_names(connection).len();
            assert_eq!(cancel(connection, &bus, &want.id, "local")?, canceled);
            assert_eq!(event_names(connection).len(), logged, "canceled already");

            let again = add(connection, &bus, show(chosen(&[2], false)), "local")?;
            assert_eq!(again.id, want.id);
            assert_eq!(again.scope, chosen(&[2], false));
            assert_eq!(
                states(connection, &title_id),
                [
                    (1, 1, PartState::Skipped),
                    (1, 2, PartState::Skipped),
                    (2, 1, PartState::Missing),
                    (3, 1, PartState::Skipped)
                ],
                "asking again takes what it names; a held part joins only when named"
            );
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_removed_title_is_hidden_and_not_adopted() {
        with_store(|connection| {
            let bus = EventBus::default();
            let (id, created) = title_for(
                connection,
                Kind::Film,
                "Dune",
                Some(2021),
                &ExternalIds::default(),
            )?
            .unwrap();
            assert!(created);
            let transaction = connection.transaction()?;
            let (removed, logged) = remove_title(&transaction, &id, "local")?;
            transaction.commit()?;
            assert!(removed.removed && logged.is_empty());
            assert_eq!(
                title_for(
                    connection,
                    Kind::Film,
                    "Dune",
                    Some(2021),
                    &ExternalIds::default()
                )?,
                None,
                "a scan leaves it"
            );
            let filter = TitleFilter {
                limit: 10,
                ..TitleFilter::default()
            };
            assert_eq!(
                titles(connection, &testing::served(), &filter)?.total,
                0,
                "hidden"
            );
            let back = add(connection, &bus, input(), "local")?;
            assert_eq!(back.title.id, id, "asking again brings it back");
            assert!(!back.title.removed);
            assert_eq!(titles(connection, &testing::served(), &filter)?.total, 1);
            Ok(())
        })
        .await;
    }

    /// `ask` wants the gone film again under a new Want; `remove` takes it out.
    #[tokio::test]
    async fn a_gone_file_is_asked_for_again_or_removed() {
        with_store(|connection| {
            let bus = EventBus::default();
            let gone = |connection: &mut Connection, name: &str| {
                let (title_id, _) = title_for(
                    connection,
                    Kind::Film,
                    name,
                    Some(2021),
                    &ExternalIds {
                        tmdb_id: Some(u64::from(name.as_bytes()[0])),
                        ..ExternalIds::default()
                    },
                )?
                .unwrap();
                let part_id = film_part(connection, &title_id)?;
                set_part_state(connection, &part_id, PartState::Skipped)?;
                warning::raise(
                    connection,
                    &warning::NewWarning {
                        part_ids: vec![part_id.clone()],
                        ..warning::NewWarning::new(
                            WarningKind::FileGone,
                            warning::Subject::Title(title_id.clone()),
                            "gone".into(),
                        )
                    },
                )?;
                let id = warning::list(connection)?.pop().unwrap().id;
                Ok::<_, StoreError>((title_id, part_id, id))
            };
            let (dune, part, asked) = gone(connection, "Dune")?;
            let before = event_names(connection).len();
            // No Profile given and none on the Title: the asker's.
            let answered = warning::answer(
                connection,
                &bus,
                &asked,
                WarningAnswer::Want,
                None,
                ProfileId::new("hd"),
                &all_placeable(),
                &testing::keep_nowhere(),
                "user_ada",
            )?;
            let ada = Some("user_ada".to_owned());
            assert_eq!(
                events_by(connection, before),
                [
                    ("warning.answered".to_owned(), ada.clone()),
                    ("title.requested".to_owned(), ada.clone()),
                ]
            );
            assert_eq!(super::part(connection, &part)?.state, PartState::Missing);
            let want = of_title(connection, &dune)?.unwrap();
            assert_eq!(want.title.profile_id, Some(ProfileId::new("hd")));
            assert_eq!(answered.want_id, Some(want.id), "the answer names its want");

            let (heat, _, removed) = gone(connection, "Heat")?;
            let before = event_names(connection).len();
            let answered = warning::answer(
                connection,
                &bus,
                &removed,
                WarningAnswer::Remove,
                None,
                bowerbird_profiles::Profiles::shipped().default_profile(),
                &all_placeable(),
                &testing::keep_nowhere(),
                "user_ada",
            )?;
            assert_eq!(
                events_by(connection, before),
                [
                    ("warning.answered".to_owned(), ada.clone()),
                    ("title.removed".to_owned(), ada),
                ]
            );
            assert!(title(connection, &heat)?.removed);
            assert!(answered.title_removed);
            assert!(warning::list(connection)?.is_empty());
            Ok(())
        })
        .await;
    }

    /// The match names a film a scan holds under another name: the Want joins it, with the Tag it
    /// was added with.
    #[tokio::test]
    async fn a_want_that_joins_a_held_title_brings_its_tags() {
        with_store(|connection| {
            let mut metadata = film_metadata("2026-06-01");
            metadata.ids.imdb_id = Some("tt9000001".into());
            let ids = ExternalIds {
                imdb_id: metadata.ids.imdb_id.clone(),
                ..ExternalIds::default()
            };
            let held = title_for(connection, Kind::Film, "Elsewhere", Some(1990), &ids)?;
            let (held, _) = held.unwrap();
            let kids = Tag::new("kids").unwrap();
            let bus = EventBus::default();
            let want = add(connection, &bus, input(), "local")?;
            tag::set(connection, &want.title.id, &kids, TagOrigin::Added)?;
            assert_ne!(want.title.id, held);
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &metadata,
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            assert_eq!(want.title.id, held);
            assert_eq!(read_title(connection, &held)?.tags[&kids], TagOrigin::Added);
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_want_long_out_with_nothing_found_asks_if_still_wanted() {
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, input(), "local")?;
            // Out on 2026-06-01: 193 days before TODAY.
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &film_metadata("2026-06-01"),
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            assert_eq!(
                warning::ask_still_wanted(connection, &bus, TODAY, 180)?,
                0,
                "just asked for"
            );
            edit_want(connection, &want.id, |want| {
                want.matched_at = Some("2026-06-01T00:00:00Z".into());
            })?;
            assert_eq!(
                warning::ask_still_wanted(connection, &bus, TODAY, 200)?,
                0,
                "too soon"
            );
            edit_want(connection, &want.id, |want| {
                want.matched_at = Some("2025-01-01T00:00:00Z".into());
            })?;
            assert_eq!(
                warning::ask_still_wanted(connection, &bus, TODAY, 200)?,
                0,
                "asked for long ago, but out only 193 days"
            );
            assert_eq!(warning::ask_still_wanted(connection, &bus, TODAY, 180)?, 1);
            assert_eq!(
                warning::ask_still_wanted(connection, &bus, TODAY, 180)?,
                0,
                "open"
            );
            let open = warning::list(connection)?;
            assert_eq!(open.len(), 1);
            assert_eq!(open[0].kind, WarningKind::StillWanted);
            assert_eq!(open[0].want_id.as_ref(), Some(&want.id));
            assert_eq!(
                open[0].answers,
                [WarningAnswer::Keep, WarningAnswer::Cancel]
            );

            warning::answer(
                connection,
                &bus,
                &open[0].id,
                WarningAnswer::Keep,
                None,
                bowerbird_profiles::Profiles::shipped().default_profile(),
                &all_placeable(),
                &testing::keep_nowhere(),
                "local",
            )?;
            assert!(warning::list(connection)?.is_empty());
            assert!(get(connection, &want.id).is_ok(), "kept, still searched");
            let soon = "2027-01-01";
            assert_eq!(
                warning::ask_still_wanted(connection, &bus, soon, 180)?,
                0,
                "just kept"
            );
            edit_want(connection, &want.id, |want| {
                want.kept_at = Some("2026-01-01T00:00:00Z".into());
            })?;
            assert_eq!(
                warning::ask_still_wanted(connection, &bus, TODAY, 180)?,
                1,
                "again"
            );

            let open = warning::list(connection)?;
            warning::answer(
                connection,
                &bus,
                &open[0].id,
                WarningAnswer::Cancel,
                None,
                bowerbird_profiles::Profiles::shipped().default_profile(),
                &all_placeable(),
                &testing::keep_nowhere(),
                "local",
            )?;
            assert_eq!(get(connection, &want.id)?.state, WantState::Canceled);
            edit_want(connection, &want.id, |want| {
                want.kept_at = Some("2026-01-01T00:00:00Z".into());
            })?;
            assert_eq!(
                warning::ask_still_wanted(connection, &bus, TODAY, 180)?,
                0,
                "a canceled want is not asked about"
            );
            let names = event_names(connection);
            for name in [
                "warning.raised",
                "warning.answered",
                "title.request_canceled",
            ] {
                assert!(names.contains(&name.to_owned()), "{name}: {names:?}");
            }
            Ok(())
        })
        .await;
    }

    /// A dropped Part is not searched, so `still_wanted` neither asks about it nor stays
    /// open over it.
    #[tokio::test]
    async fn a_dropped_part_raises_no_still_wanted_and_settles_an_open_one() {
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(chosen(&[1], false)), "local")?;
            let mut metadata = show_metadata();
            metadata.status = Some(ShowStatus::Ended);
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &metadata,
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let title_id = want.title.id.clone();
            edit_want(connection, &want.id, |want| {
                want.matched_at = Some("2025-01-01T00:00:00Z".into());
            })?;
            place(connection, &parts(connection, &title_id)?[0].id)?;
            assert_eq!(warning::ask_still_wanted(connection, &bus, TODAY, 180)?, 1);

            metadata.parts.remove(1);
            refresh_title(connection, &bus, &title_id, &metadata, TODAY)?;
            assert_eq!(get(connection, &want.id)?.state, WantState::Available);
            assert!(warning::list(connection)?.is_empty(), "settled");
            assert_eq!(warning::ask_still_wanted(connection, &bus, TODAY, 180)?, 0);
            Ok(())
        })
        .await;
    }

    /// A `still_wanted` Warning closes once nothing it asks about is still waiting.
    #[tokio::test]
    async fn a_still_wanted_warning_closes_when_it_no_longer_applies() {
        for (case, closes) in [
            ("searching", false),
            ("downloading", true),
            ("placed", true),
            ("canceled", true),
            ("removed", true),
        ] {
            with_store(move |connection| {
                let bus = EventBus::default();
                let want = add(connection, &bus, input(), "local")?;
                let want = match_title(
                    connection,
                    &bus,
                    &want.id,
                    &film_metadata("2026-06-01"),
                    None,
                    TODAY,
                    date::now_seconds(),
                    &adopts_nothing(),
                    None,
                )?;
                edit_want(connection, &want.id, |want| {
                    want.matched_at = Some("2026-06-01T00:00:00Z".into());
                })?;
                assert_eq!(warning::ask_still_wanted(connection, &bus, TODAY, 180)?, 1);
                let part_id = parts(connection, &want.title.id)?[0].id.clone();
                match case {
                    "searching" => {
                        set_part_state(connection, &part_id, PartState::Searching)?;
                        fulfill(connection, &want.title.id)?;
                    }
                    "downloading" => {
                        set_part_state(connection, &part_id, PartState::Downloading)?;
                        fulfill(connection, &want.title.id)?;
                    }
                    "placed" => place(connection, &part_id)?,
                    "canceled" => {
                        cancel(connection, &bus, &want.id, "local")?;
                    }
                    _ => {
                        remove_title(connection, &want.title.id, "local")?;
                    }
                }
                let open = warning::list(connection)?;
                assert_eq!(open.is_empty(), closes, "{case}: {open:?}");
                let names = event_names(connection);
                let closed = names.iter().any(|name| name == "warning.closed");
                assert_eq!(closed, closes, "{case}: {names:?}");
                Ok(())
            })
            .await;
        }
    }

    /// A matched film named `name`, out on `digital`, added at `added_at`.
    fn matched_film(
        connection: &mut Connection,
        name: &str,
        tmdb_id: u64,
        digital: &str,
        added_at: &str,
    ) -> Result<Want, StoreError> {
        let bus = EventBus::default();
        let input = NewWant {
            name: name.into(),
            ..input()
        };
        let want = add(connection, &bus, input, "local")?;
        let metadata = TitleMetadata {
            name: name.into(),
            ids: ExternalIds {
                tmdb_id: Some(tmdb_id),
                ..ExternalIds::default()
            },
            ..film_metadata(digital)
        };
        let adopts = adopts_nothing();
        match_title(
            connection,
            &bus,
            &want.id,
            &metadata,
            None,
            TODAY,
            date::now_seconds(),
            &adopts,
            None,
        )?;
        edit_want(connection, &want.id, |want| want.added_at = added_at.into())?;
        get(connection, &want.id)
    }

    #[tokio::test]
    async fn wants_sort_by_name_added_and_release_before_paging() {
        with_store(|connection| {
            let ember = matched_film(
                connection,
                "Ember Road",
                1,
                "2001-05-01",
                "2026-03-01T00:00:00Z",
            )?;
            let lantern = matched_film(
                connection,
                "lantern Harbor",
                2,
                "2024-02-01",
                "2026-01-01T00:00:00Z",
            )?;
            let quiet = matched_film(
                connection,
                "Quiet Meadow",
                3,
                "2012-09-01",
                "2026-02-01T00:00:00Z",
            )?;
            let ids = |sort, offset| -> Result<Vec<WantId>, StoreError> {
                let wants = listed(connection, sort, offset)?;
                Ok(wants.into_iter().map(|want| want.want.id).collect())
            };
            let (e, l, q) = (ember.id.clone(), lantern.id.clone(), quiet.id.clone());
            assert_eq!(
                ids(WantSort::Name, 0)?,
                [e.clone(), l.clone(), q.clone()],
                "case aside"
            );
            assert_eq!(
                ids(WantSort::Added, 0)?,
                [e.clone(), q.clone(), l.clone()],
                "newest first"
            );
            assert_eq!(
                ids(WantSort::Released, 0)?,
                [l.clone(), q.clone(), e.clone()],
                "newest first"
            );
            assert_eq!(
                ids(WantSort::Released, 2)?,
                std::slice::from_ref(&e),
                "paged after sorting"
            );
            let released = listed(connection, WantSort::Released, 0)?[0]
                .released
                .clone();
            assert_eq!(released.as_deref(), Some("2024-02-01"));
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn the_next_and_last_attempt_orders_put_those_without_one_last() {
        with_store(|connection| {
            let ember = matched_film(
                connection,
                "Ember Road",
                1,
                "2001-05-01",
                "2026-03-01T00:00:00Z",
            )?;
            let lantern = matched_film(
                connection,
                "Lantern Harbor",
                2,
                "2024-02-01",
                "2026-01-01T00:00:00Z",
            )?;
            let quiet = matched_film(
                connection,
                "Quiet Meadow",
                3,
                "2012-09-01",
                "2026-02-01T00:00:00Z",
            )?;
            let due = Due {
                matches: HashMap::new(),
                searches: SearchStarts {
                    at: HashMap::from([
                        (ember.title.id.clone(), "2026-12-12T09:00:00Z".to_owned()),
                        (quiet.title.id.clone(), "2026-12-12T08:00:00Z".to_owned()),
                    ]),
                    held: HashMap::new(),
                    wanted: None,
                },
            };
            let served = testing::served();
            let next = list(
                connection,
                None,
                None,
                WantSort::Next,
                &served,
                &due,
                0,
                10,
                false,
            )?;
            let ids: Vec<&WantId> = next.wants.iter().map(|want| &want.want.id).collect();
            assert_eq!(ids, [&quiet.id, &ember.id, &lantern.id]);
            assert_eq!(
                next.wants[0].search_at.as_deref(),
                Some("2026-12-12T08:00:00Z")
            );
            for (want, at, searched) in [
                (&ember, "2026-12-10T10:00:00Z", 1_796_896_800),
                (&lantern, "2026-12-11T10:00:00Z", 1_796_983_200),
            ] {
                let part_id = parts(connection, &want.title.id)?[0].id.clone();
                let title_id = &want.title.id;
                insert_job(
                    connection,
                    title_id,
                    &[&part_id],
                    None,
                    ("failed", "decide"),
                    at,
                    true,
                )?;
                set_searched(connection, std::slice::from_ref(&part_id), searched)?;
            }
            let last = list(
                connection,
                None,
                None,
                WantSort::Attempted,
                &served,
                &due,
                0,
                10,
                false,
            )?;
            let ids: Vec<&WantId> = last.wants.iter().map(|want| &want.want.id).collect();
            assert_eq!(
                ids,
                [&lantern.id, &ember.id, &quiet.id],
                "newest first, never last"
            );
            let attempt = last.wants[0].last_attempt.clone().map(|a| a.outcome);
            assert_eq!(attempt, Some(AttemptOutcome::NoneFit));
            Ok(())
        })
        .await;
    }

    /// A Job for `part_ids` in `state` at `stage`, last updated at `updated_at`, holding the
    /// client's Download `held`; with `missed`, its `choose` step judged one Release and took
    /// nothing.
    fn insert_job(
        connection: &Connection,
        title_id: &TitleId,
        part_ids: &[&PartId],
        held: Option<&str>,
        (state, stage): (&str, &str),
        updated_at: &str,
        missed: bool,
    ) -> Result<JobId, StoreError> {
        let job_id = JobId::generate();
        let mut body =
            serde_json::json!({ "state": state, "stage": stage, "updated_at": updated_at });
        if let Some(held) = held {
            body["client_download_id"] = held.into();
        }
        connection.execute(
            "INSERT INTO job (id, title_id, body) VALUES (?1, ?2, ?3)",
            (&job_id, title_id, body.to_string()),
        )?;
        for part_id in part_ids {
            connection.execute(
                "INSERT INTO job_part (job_id, part_id) VALUES (?1, ?2)",
                (&job_id, part_id),
            )?;
        }
        if missed {
            let missed = serde_json::json!({
                "job_id": job_id, "part_ids": part_ids, "profile_id": "hd",
                "releases": 1, "asked": 1, "causes": [], "unsearched": [],
            });
            let step = serde_json::json!({
                "step": "choose", "outcome": "failed",
                "detail": { "name": "missed", "missed": missed },
            });
            connection.execute(
                "INSERT INTO step_result (id, job_id, body) VALUES (?1, ?2, ?3)",
                (JobId::generate().as_str(), &job_id, step.to_string()),
            )?;
        }
        Ok(job_id)
    }

    #[tokio::test]
    async fn the_last_attempt_reads_the_newest_job_not_canceled_or_the_match_try() {
        with_store(|connection| {
            let ember = matched_film(
                connection,
                "Ember Road",
                1,
                "2001-05-01",
                "2026-03-01T00:00:00Z",
            )?;
            let part_id = parts(connection, &ember.title.id)?[0].id.clone();
            let attempt = |connection: &Connection| -> Result<Option<Attempt>, StoreError> {
                let mut want = WantDetail::from(get(connection, &ember.id)?);
                with_last_attempt(connection, std::slice::from_mut(&mut want))?;
                Ok(want.last_attempt)
            };
            let at = |at: &str, outcome| {
                Some(Attempt {
                    at: at.into(),
                    outcome,
                })
            };
            assert_eq!(attempt(connection)?, None, "no job");
            let job = |connection: &Connection, state, updated_at| {
                insert_job(
                    connection,
                    &ember.title.id,
                    &[&part_id],
                    None,
                    state,
                    updated_at,
                    false,
                )
            };
            const DAY: i64 = 86_400;
            let dec_10 = 1_796_896_800;
            job(connection, ("running", "search"), "2026-12-10T09:00:00Z")?;
            assert_eq!(
                attempt(connection)?,
                at("2026-12-10T09:00:00Z", AttemptOutcome::Searching),
                "a first search not sent yet: its job's time"
            );
            set_searched(connection, std::slice::from_ref(&part_id), dec_10)?;
            assert_eq!(
                attempt(connection)?,
                at("2026-12-10T10:00:00Z", AttemptOutcome::Searching),
            );
            // A new search Job after that search reads its own time, not the older search's.
            job(connection, ("running", "search"), "2026-12-10T11:00:00Z")?;
            assert_eq!(
                attempt(connection)?,
                at("2026-12-10T11:00:00Z", AttemptOutcome::Searching),
                "a search running since after the last one"
            );
            job(connection, ("succeeded", "place"), "2026-12-11T10:00:00Z")?;
            let taken = at("2026-12-10T10:00:00Z", AttemptOutcome::Taken);
            assert_eq!(attempt(connection)?, taken, "when it searched, not ended");
            job(connection, ("canceled", "search"), "2026-12-12T10:00:00Z")?;
            assert_eq!(attempt(connection)?, taken, "canceled skipped");
            // Searched on the 12th, failed on the 13th; the Want page reads the 12th.
            job(connection, ("failed", "fetch"), "2026-12-13T10:00:00Z")?;
            set_searched(connection, std::slice::from_ref(&part_id), dec_10 + 2 * DAY)?;
            let mut want = WantDetail::from(get(connection, &ember.id)?);
            with_searched_at(connection, &mut want)?;
            assert_eq!(want.searched_at.as_deref(), Some("2026-12-12T10:00:00Z"));
            assert_eq!(
                attempt(connection)?,
                at("2026-12-12T10:00:00Z", AttemptOutcome::Failed)
            );

            let bus = EventBus::default();
            let unmatched = add(
                connection,
                &bus,
                NewWant {
                    name: "Nameless".into(),
                    ..input()
                },
                "local",
            )?;
            let tried = |connection: &Connection| -> Result<Option<Attempt>, StoreError> {
                let mut want = WantDetail::from(get(connection, &unmatched.id)?);
                with_last_attempt(connection, std::slice::from_mut(&mut want))?;
                Ok(want.last_attempt)
            };
            assert_eq!(tried(connection)?, None, "never tried");
            for (not_found, candidates, word) in [
                (true, "[]", AttemptOutcome::NotFound),
                (false, "[{}, {}]", AttemptOutcome::Several),
                (false, "[]", AttemptOutcome::Unanswered),
            ] {
                connection.execute(
                    "INSERT OR REPLACE INTO match_attempt (title_id, body) VALUES (?1,
                         json_object('attempted_at', '2026-12-11T10:00:00Z',
                             'not_found', json(?2), 'candidates', json(?3)))",
                    (&unmatched.title.id, not_found.to_string(), candidates),
                )?;
                let attempt = tried(connection)?;
                let expected = Attempt {
                    at: "2026-12-11T10:00:00Z".into(),
                    outcome: word,
                };
                assert_eq!(attempt, Some(expected));
            }
            Ok(())
        })
        .await;
    }

    #[test]
    fn a_jobs_outcome_is_one_word() {
        use AttemptOutcome::{
            Canceled, Choosing, Failed, NoneFit, NothingFoundYet, Searching, Shadowed, Taken,
        };
        let (nothing, none_fit, failed, canceled) = (
            Some(JobOutcome::NothingFound),
            Some(JobOutcome::NoneFit),
            Some(JobOutcome::Failed),
            Some(JobOutcome::Canceled),
        );
        for (state, stage, choosing, shadowed, ended, word) in [
            ("running", "decide", true, false, None, Choosing),
            ("running", "search", false, false, None, Searching),
            ("running", "decide", false, false, None, Searching),
            ("running", "fetch", false, false, None, Taken),
            ("running", "fetch", false, true, None, Shadowed),
            ("succeeded", "place", false, false, None, Taken),
            ("failed", "decide", false, false, none_fit, NoneFit),
            ("failed", "decide", false, false, nothing, NothingFoundYet),
            ("failed", "decide", false, false, failed, Failed),
            ("failed", "fetch", false, false, failed, Failed),
            ("failed", "fetch", false, false, canceled, Canceled),
        ] {
            assert_eq!(
                job_outcome(state, stage, choosing, shadowed, ended),
                word,
                "{state} {stage} {ended:?}"
            );
        }
    }

    #[tokio::test]
    async fn every_state_is_counted_whatever_the_filter_keeps() {
        with_store(|connection| {
            let bus = EventBus::default();
            add(
                connection,
                &bus,
                NewWant {
                    name: "Nameless".into(),
                    ..input()
                },
                "local",
            )?;
            matched_film(
                connection,
                "Ember Road",
                1,
                "2099-05-01",
                "2026-03-01T00:00:00Z",
            )?;
            let done = matched_film(
                connection,
                "Quiet Meadow",
                3,
                "2012-09-01",
                "2026-02-01T00:00:00Z",
            )?;
            place(connection, &parts(connection, &done.title.id)?[0].id)?;
            let gone = matched_film(
                connection,
                "Lantern Harbor",
                2,
                "2024-02-01",
                "2026-01-01T00:00:00Z",
            )?;
            cancel(connection, &bus, &gone.id, "local")?;
            let served = testing::served();
            let counted =
                |states: Option<&[WantState]>| -> Result<Vec<(WantState, u32)>, StoreError> {
                    let listed = list(
                        connection,
                        None,
                        states,
                        WantSort::State,
                        &served,
                        &Due::default(),
                        0,
                        1,
                        false,
                    )?;
                    Ok(listed
                        .by_state
                        .into_iter()
                        .map(|count| (count.state, count.wants))
                        .collect())
                };
            let every = [
                (WantState::NotMatched, 1),
                (WantState::Unreleased, 1),
                (WantState::Available, 1),
                (WantState::Canceled, 1),
            ];
            assert_eq!(
                counted(None)?,
                every,
                "done and canceled counted though not read"
            );
            assert_eq!(counted(Some(&[WantState::Unreleased]))?, every);
            assert_eq!(
                counted(Some(&[WantState::Available, WantState::Canceled]))?,
                every
            );
            // Statement 1.26: the name reads past punctuation and case, in the counts too.
            let named = list(
                connection,
                Some("lantern-HARBOR!"),
                None,
                WantSort::State,
                &served,
                &Due::default(),
                0,
                1,
                false,
            )?;
            assert_eq!(
                named.by_state,
                [StateCount {
                    state: WantState::Canceled,
                    wants: 1
                }]
            );
            let open = list(
                connection,
                Some("ember road"),
                None,
                WantSort::State,
                &served,
                &Due::default(),
                0,
                1,
                false,
            )?;
            assert_eq!(open.total, 1);
            let punctuation = list(
                connection,
                Some("!!"),
                None,
                WantSort::State,
                &served,
                &Due::default(),
                0,
                1,
                false,
            )?;
            assert_eq!(
                punctuation.by_state.len(),
                every.len(),
                "no name, no filter"
            );
            Ok(())
        })
        .await;
    }

    /// The Wants page reads each Want's Parts once to work out its progress and state,
    /// all of them in one statement.
    #[tokio::test]
    async fn the_wants_page_reads_each_wants_parts_once() {
        with_store(|connection| {
            for (n, name) in ["Ember Road", "Quiet Meadow", "Lantern Harbor"]
                .into_iter()
                .enumerate()
            {
                matched_film(
                    connection,
                    name,
                    u64::try_from(n).unwrap() + 1,
                    "2012-09-01",
                    "2026-03-01T00:00:00Z",
                )?;
            }
            let ran = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
            let sink = std::sync::Arc::clone(&ran);
            connection.trace_v2(
                rusqlite::trace::TraceEventCodes::SQLITE_TRACE_STMT,
                Some(move |event: rusqlite::trace::TraceEvent<'_>| {
                    if let rusqlite::trace::TraceEvent::Stmt(statement, _) = event {
                        let sql = statement.sql();
                        sink.lock()
                            .unwrap()
                            .push(sql.split_whitespace().collect::<Vec<_>>().join(" "));
                    }
                }),
            )?;
            let listed = list(
                connection,
                None,
                None,
                WantSort::State,
                &testing::served(),
                &Due::default(),
                0,
                10,
                false,
            )?;
            assert_eq!(listed.total, 3);
            let ran = ran.lock().unwrap();
            let runs = |of: &str| ran.iter().filter(|sql| sql.contains(of)).count();
            // One read of the Parts of every Want listed, not one a Want.
            assert_eq!(runs("FROM part WHERE title_id = ?1"), 0, "no read a want");
            assert_eq!(
                runs("'$.choose_at') IS NOT NULL"),
                1,
                "the listed wants' parts in one read"
            );
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn wants_and_events_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let added = testing::store(&dir)
            .call(|connection| add(connection, &EventBus::default(), input(), "local"))
            .await
            .unwrap();
        assert!(!added.matched);
        assert_eq!(added.title.kind, Kind::Film);

        let store = testing::store(&dir);
        let wants = store
            .call(|connection| listed(connection, WantSort::State, 0))
            .await
            .unwrap();
        let wants: Vec<Want> = wants.into_iter().map(|detail| detail.want).collect();
        assert_eq!(wants, vec![added.clone()]);
        let (name, payload): (String, String) = store
            .call(|connection| {
                Ok(
                    connection.query_row("SELECT name, payload FROM event", [], |row| {
                        Ok((row.get(0)?, row.get(1)?))
                    })?,
                )
            })
            .await
            .unwrap();
        assert_eq!(name, "title.requested");
        let event: Event = serde_json::from_str(&payload).unwrap();
        assert_eq!(
            event,
            Event::TitleRequested {
                by: Some("local".into()),
                want: added
            }
        );

        let tampered = store
            .call(|connection| Ok(connection.execute("DELETE FROM event", [])?))
            .await;
        assert!(tampered.is_err(), "the event log accepted a delete");
    }

    #[tokio::test]
    async fn titles_filter_page_and_count() {
        let (page, article, shows, literal, held, gone) = with_store(|connection| {
            for (n, kind, name) in [
                (1, Kind::Film, "Alien"),
                (2, Kind::Film, "Aliens"),
                (3, Kind::Show, "Alien: Earth"),
                (4, Kind::Film, "100%_Wolf"),
                (5, Kind::Show, "The Alienist"),
                (6, Kind::Film, "Alien 3"),
            ] {
                let mut title = bare_title(format!("title_{n:017}"), kind, name);
                title.profile_id = Some(ProfileId::new("p"));
                if name == "Alien 3" {
                    title.removed_at = Some("2026-12-11T00:00:00Z".into());
                }
                write_title(connection, &title)?;
            }
            for (n, (title, state)) in [
                (1, PartState::Available),
                (3, PartState::Skipped),
                (3, PartState::Missing),
                (3, PartState::Missing),
                (3, PartState::Missing),
                (3, PartState::Unreleased),
            ]
            .into_iter()
            .enumerate()
            {
                let part = bare_part(format!("part_{:017}", n + 1), format!("title_{title:017}"));
                write_part(connection, &PartRecord::new(Part { state, ..part }))?;
            }
            let mut want = WantRecord::new(
                format!("title_{:017}", 3).parse().unwrap(),
                &Scope::default(),
                None,
            );
            want.id = format!("want_{:017}", 1).parse().unwrap();
            write_want(connection, &want)?;
            // Alien has a live file beside a replaced one and a gone one; Alien: Earth's is gone.
            connection.execute(
                "INSERT INTO media_file (id, part_id, media_path_id, path, body)
                 VALUES (printf('media_file_%017d', 1), printf('part_%017d', 1), 'r', 'a', '{}'),
                        (printf('media_file_%017d', 2), printf('part_%017d', 1), 'r', 'b', '{\"replaced_by\":\"a\"}'),
                        (printf('media_file_%017d', 3), printf('part_%017d', 3), 'r', 'c', '{\"gone_at\":\"2026-12-11T00:00:00Z\"}'),
                        (printf('media_file_%017d', 4), printf('part_%017d', 1), 'r', 'd', '{\"gone_at\":\"2026-12-11T00:00:00Z\"}')",
                [],
            )?;
            let filter = |kinds: Vec<Kind>, name: &str, offset| TitleFilter {
                kinds,
                name: Some(name.to_owned()),
                held: None,
                offset,
                limit: 1,
                ..TitleFilter::default()
            };
            let served = testing::served();
            let page = titles(connection, &served, &filter(vec![], "ALIEN", 1))?;
            let article = titles(connection, &served, &filter(vec![], "alien", 2))?;
            let shows = titles(connection, &served, &filter(vec![Kind::Show], "alien", 0))?;
            let literal = titles(connection, &served, &filter(vec![], "%_", 0))?;
            let names = |held| {
                let filter = TitleFilter {
                    held: Some(held),
                    limit: 10,
                    ..filter(vec![], "alien", 0)
                };
                titles(connection, &served, &filter).map(|page| {
                    page.titles
                        .into_iter()
                        .map(|summary| (summary.title.name, summary.held))
                        .collect::<Vec<_>>()
                })
            };
            let held = (names(true)?, names(false)?);
            let mut gone: Vec<String> = known_titles(connection)?
                .into_iter()
                .filter(|known| known.gone)
                .map(|known| known.title.name)
                .collect();
            gone.sort();
            Ok((page, article, shows, literal, held, gone))
        })
        .await;
        assert_eq!(gone, ["Alien: Earth"], "gone: a file went and none is live");
        assert_eq!(
            page.total, 4,
            "case aside, every kind, the removed one hidden"
        );
        assert_eq!(
            held.0,
            [("Alien".to_owned(), true)],
            "held: only a live file counts"
        );
        assert_eq!(
            held.1,
            [
                ("Alien: Earth".to_owned(), false),
                ("The Alienist".to_owned(), false),
                ("Aliens".to_owned(), false)
            ],
            "not held: wanted, gone or never on disk"
        );
        assert_eq!(page.titles[0].title.name, "Alien: Earth", "second by name");
        assert_eq!(
            article.titles[0].title.name, "The Alienist",
            "sorts as Alienist, before Aliens"
        );
        let show = &shows.titles[0];
        assert_eq!(
            (
                show.counts.parts_out,
                show.counts.parts_available,
                show.counts.parts_unreleased,
                show.counts.parts_missing,
                show.want_state.is_some(),
            ),
            (3, 0, 1, 3, true),
            "wanted, available, unreleased, missing, open want"
        );
        assert_eq!(
            literal.titles[0].title.name, "100%_Wolf",
            "% and _ match themselves"
        );
        assert_eq!(literal.titles.len(), 1);
    }

    #[tokio::test]
    async fn titles_sort_by_name_year_or_added() {
        let sorted = with_store(|connection| {
            // Titles made in `n` order; `arrived` is the day its file did.
            for (n, name, year, arrived) in [
                (1, "The Birds", Some(1963), Some(2)),
                (2, "Alien", Some(1979), Some(3)),
                (3, "Cube", None, None),
                (4, "Aliens", Some(1986), None),
                (5, "Arrival", Some(1979), Some(1)),
            ] {
                let mut title = bare_title(format!("title_{n:017}"), Kind::Film, name);
                title.year = year;
                write_title(connection, &title)?;
                let part = bare_part(format!("part_{n:017}"), format!("title_{n:017}"));
                write_part(connection, &PartRecord::new(part))?;
                if let Some(arrived) = arrived {
                    connection.execute(
                        "INSERT INTO media_file (id, part_id, media_path_id, path, body)
                         VALUES (printf('media_file_%017d', ?2), printf('part_%017d', ?2), 'r', ?2,
                             json_object('added_at', printf('2026-12-%02dT00:00:00Z', ?1)))",
                        (arrived, n),
                    )?;
                }
            }
            let mut sorted = Vec::new();
            for sort in [TitleSort::Name, TitleSort::Year, TitleSort::Added] {
                let filter = TitleFilter {
                    held: None,
                    sort,
                    // A page past the first, so the page is chosen in the same order.
                    offset: 1,
                    limit: 3,
                    ..TitleFilter::default()
                };
                let page = titles(connection, &testing::served(), &filter)?;
                sorted.push(
                    page.titles
                        .into_iter()
                        .map(|summary| summary.title.name)
                        .collect::<Vec<_>>(),
                );
            }
            Ok(sorted)
        })
        .await;
        assert_eq!(sorted[0], ["Aliens", "Arrival", "The Birds"], "by name");
        assert_eq!(
            sorted[1],
            ["Alien", "Arrival", "The Birds"],
            "newest year first, a tie by name, no year last"
        );
        assert_eq!(
            sorted[2],
            ["The Birds", "Arrival", "Aliens"],
            "latest file first, whenever the title was made; no file last"
        );
    }

    #[test]
    fn same_title_by_id_else_by_name_and_year() {
        let ids = |tmdb_id, imdb_id: Option<&str>| ExternalIds {
            tmdb_id,
            imdb_id: imdb_id.map(Into::into),
            tvdb_id: None,
        };
        let existing = |name: &str, year, ids| TitleRecord {
            id: TitleId::generate(),
            kind: Kind::Film,
            name: name.into(),
            year,
            ids,
            poster: None,
            aliases: Vec::new(),
            show_type: None,
            status: None,
            profile_id: None,
            locked: false,
            locked_chosen: false,
            picked_media_path_id: None,
            removed_at: None,
            needs_pick: false,
            metadata_at: None,
            looked_up_at: None,
            refresh_due: false,
            tags: BTreeMap::new(),
            namesakes: None,
            named_by_folder: false,
            orders: Vec::new(),
            genre: None,
            rating: None,
            flags: BTreeMap::new(),
            language_names: Vec::new(),
            facts: None,
            lists: BTreeSet::new(),
        };
        let named = |name, year, ids| Named {
            kind: Kind::Film,
            name,
            year,
            ids,
        };
        let none = ids(None, None);
        let adopted = existing("Spider-Man - No Way Home", Some(2021), none.clone());
        assert!(is_same(
            &adopted,
            &named("Spider Man: No Way Home", Some(2021), &none)
        ));
        assert!(!is_same(&adopted, &named("Spider-Man", Some(2021), &none)));
        assert!(
            !is_same(&adopted, &named("Spider-Man - No Way Home", None, &none)),
            "remakes"
        );
        let dune = ids(Some(438631), None);
        assert!(
            is_same(
                &existing("Dune", Some(2021), none.clone()),
                &named("Dune", Some(2021), &dune)
            ),
            "an id only one side has is no evidence"
        );
        let matched = existing("Dune: Part One", Some(2021), dune.clone());
        assert!(
            is_same(&matched, &named("Duna", Some(2022), &dune)),
            "the id decides"
        );
        let other = ids(Some(1), None);
        assert!(!is_same(&matched, &named("Dune", Some(2021), &other)));
        let imdb = existing("Dune", Some(2021), ids(None, Some("tt1160419")));
        let other = ids(None, Some("tt0087182"));
        assert!(!is_same(&imdb, &named("Dune", Some(2021), &other)));
        let mut show = existing("Dune", Some(2021), none.clone());
        show.kind = Kind::Show;
        assert!(!is_same(&show, &named("Dune", Some(2021), &none)));
        let shown = |name, year| Named {
            kind: Kind::Show,
            name,
            year,
            ids: &none,
        };
        assert!(is_same(&show, &shown("Dune", None)));
        show.year = None;
        assert!(
            is_same(&show, &shown("Dune", Some(2021))),
            "a folder without a year"
        );
        assert!(!is_same(&show, &shown("Dune Prophecy", Some(2024))));
        assert!(!is_same(
            &existing("!!", None, none.clone()),
            &named("?", None, &none)
        ));
    }

    #[tokio::test]
    async fn a_want_reuses_the_title_a_scan_adopted() {
        with_store(|connection| {
            let bus = EventBus::default();
            let (adopted, created) = title_for(
                connection,
                Kind::Film,
                "Dune",
                Some(2021),
                &ExternalIds::default(),
            )?
            .unwrap();
            assert!(created);
            let part = film_part(connection, &adopted)?;
            place(connection, &part)?;

            // Without a year only the match can tell, and the Want moves then.
            let mut undated = input();
            undated.year = None;
            let undated = add(connection, &bus, undated, "local")?;
            assert_ne!(undated.title.id, adopted);
            let matched = match_title(
                connection,
                &bus,
                &undated.id,
                &film_metadata("2021-11-23"),
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            assert_eq!(matched.title.id, adopted);
            assert_eq!(matched.state, WantState::Available, "the film is on disk");
            assert_eq!(
                title(connection, &adopted)?.profile_id,
                Some(ProfileId::new("hd")),
                "the adopted title took the want's profile"
            );
            assert_eq!(parts(connection, &adopted)?.len(), 1, "no second part");
            let dropped: i64 = connection.query_row(
                "SELECT count(*) FROM title WHERE id = ?1",
                [&undated.title.id],
                |row| row.get(0),
            )?;
            assert_eq!(dropped, 0, "the empty title is gone");
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_want_keeps_locked_on_the_title_it_moves_to() {
        with_store(|connection| {
            let bus = EventBus::default();
            let (adopted, _) = title_for(
                connection,
                Kind::Film,
                "Dune",
                Some(2021),
                &ExternalIds::default(),
            )?
            .unwrap();
            edit_title(connection, &adopted, |title| title.locked = true)?;
            let mut undated = input();
            undated.year = None;
            let undated = add(connection, &bus, undated, "local")?;
            let matched = match_title(
                connection,
                &bus,
                &undated.id,
                &film_metadata("2021-11-23"),
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            assert_eq!(matched.title.id, adopted);
            let title = title(connection, &adopted)?;
            assert_eq!(title.profile_id, Some(ProfileId::new("hd")));
            assert!(title.locked, "an ask keeps Locked");
            Ok(())
        })
        .await;
    }

    /// The Want's Scope set to `scope`, whichever way its Parts move.
    fn rescope(
        connection: &mut Connection,
        id: &WantId,
        scope: Scope,
    ) -> Result<Rescoped, StoreError> {
        let both = (Moves::Both, &[][..]);
        Ok(change_scope_in(
            connection,
            id,
            |_| scope,
            TODAY,
            both,
            Some(By::Caller("local")),
        )?
        .0)
    }

    #[tokio::test]
    async fn a_scope_narrows_and_widens_without_losing_files() {
        use PartState::{Available, Missing, Skipped, Unreleased};
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(chosen(&[2], false)), "local")?;
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &show_metadata(),
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let title = want.title.id;
            assert_eq!(
                states(connection, &title),
                [
                    (1, 1, Skipped),
                    (1, 2, Skipped),
                    (2, 1, Missing),
                    (3, 1, Skipped)
                ],
                "matched under the scope"
            );

            let narrow = chosen(&[1, 2, 3], false);
            rescope(connection, &want.id, narrow)?;
            assert_eq!(
                states(connection, &title),
                [
                    (1, 1, Missing),
                    (1, 2, Missing),
                    (2, 1, Missing),
                    (3, 1, Unreleased)
                ]
            );

            let s2e1 = parts(connection, &title)?[2].id.clone();
            place(connection, &s2e1)?;
            let elsewhere = rescope(connection, &want.id, chosen(&[1], false))?;
            assert_eq!(
                states(connection, &title),
                [
                    (1, 1, Missing),
                    (1, 2, Missing),
                    (2, 1, Skipped),
                    (3, 1, Skipped)
                ],
                "the filed part is outside the scope"
            );
            assert!(!elsewhere.fulfilled);

            let nothing = rescope(connection, &want.id, chosen(&[2], false))?;
            assert!(nothing.fulfilled, "only the filed part is in scope");
            let done = of_title(connection, &title)?.map(|want| want.state);
            assert_eq!(done, Some(WantState::Available));
            assert_eq!(
                states(connection, &title),
                [
                    (1, 1, Skipped),
                    (1, 2, Skipped),
                    (2, 1, Available),
                    (3, 1, Skipped)
                ],
                "a want done: what has a file is available"
            );
            Ok(())
        })
        .await;
    }

    /// A Want an older build stored with single episodes: a season it takes whole stays wanted,
    /// one in part does not and keeps its files.
    #[tokio::test]
    async fn a_stored_want_of_single_episodes_rounds_down_to_whole_seasons_once() {
        use PartState::{Available, Missing, Skipped, Unreleased};
        with_store(|connection| {
            let bus = EventBus::default();
            let mut listed = show_metadata();
            let mut out = listed.parts[2].clone();
            (out.season, out.number) = (Some(3), Some(0));
            listed.parts.push(out);
            let stored = |connection: &mut Connection,
                          name: &str,
                          parts: &[(u32, u32)],
                          future: bool|
             -> Result<Want, StoreError> {
                let ask = NewWant {
                    name: name.into(),
                    ..show(Scope::default())
                };
                let want = add(connection, &bus, ask, "local")?;
                let mut metadata = listed.clone();
                metadata.name = name.into();
                metadata.ids = ExternalIds {
                    tvdb_id: Some(name.len() as u64),
                    ..ExternalIds::default()
                };
                let want = match_title(
                    connection,
                    &bus,
                    &want.id,
                    &metadata,
                    None,
                    TODAY,
                    date::now_seconds(),
                    &adopts_nothing(),
                    None,
                )?;
                for part in super::parts(connection, &want.title.id)? {
                    let number = part.part_number().unwrap();
                    if !parts.contains(&(number.season, number.number)) {
                        set_part_state(connection, &part.id, Skipped)?;
                    }
                }
                let parts: Vec<_> = (parts.iter())
                    .map(|(season, number)| serde_json::json!({"season": season, "number": number}))
                    .collect();
                connection.execute(
                    "UPDATE want SET body = json_set(body, '$.future', json(?2),
                         '$.selection', json(?3)) WHERE id = ?1",
                    params![
                        want.id,
                        future.to_string(),
                        serde_json::json!({"seasons": [], "parts": parts}).to_string()
                    ],
                )?;
                Ok(want)
            };
            let some = stored(connection, "Some", &[(1, 1), (2, 1)], false)?;
            let first = super::parts(connection, &some.title.id)?[0].id.clone();
            place(connection, &first)?;
            let one = stored(connection, "Only one", &[(1, 2)], false)?;
            let airing = stored(connection, "Airing in part", &[(2, 1), (3, 1)], true)?;
            let coming = stored(connection, "The rest is to come", &[(2, 1), (3, 0)], true)?;

            assert_eq!(crate::whole_seasons::round_down(connection)?, 4);
            let some = get(connection, &some.id)?;
            assert_eq!(some.scope, chosen(&[2], false));
            assert_eq!(
                states(connection, &some.title.id),
                [
                    (1, 1, Skipped),
                    (1, 2, Skipped),
                    (2, 1, Missing),
                    (3, 0, Skipped),
                    (3, 1, Skipped)
                ]
            );
            assert!(has_file(connection, &first)?, "its file stays");
            let one = get(connection, &one.id)?;
            assert_eq!(one.state, WantState::Canceled);
            let kept = read_want(connection, &one.id)?.canceled_scope;
            assert_eq!(kept, Some(chosen(&[1], false)), "what Ask again asks for");
            let airing = get(connection, &airing.id)?;
            assert_eq!(airing.scope, chosen(&[2], false), "new episodes stop");
            let coming = get(connection, &coming.id)?;
            assert_eq!(coming.scope, chosen(&[2, 3], true));
            assert_eq!(
                states(connection, &coming.title.id)[3..],
                [(3, 0, Missing), (3, 1, Unreleased)]
            );
            assert!(!states(connection, &some.title.id).contains(&(1, 1, Available)));

            assert_eq!(crate::whole_seasons::round_down(connection)?, 0);
            Ok(())
        })
        .await;
    }

    /// A season Switch off on an `all` Want keeps the seasonless Parts, which only
    /// `seasonless` can name; a Scope of only them is open, not canceled.
    #[tokio::test]
    async fn a_scope_of_only_seasonless_parts_stays_open() {
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(Scope::default()), "local")?;
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &show_metadata(),
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let title = want.title.id;
            let loose = bare_part(format!("part_{:017}", 99), title.to_string());
            write_part(connection, &PartRecord::new(loose))?;
            let only = Scope {
                selection: Selection::Chosen {
                    seasons: BTreeSet::new(),
                    seasonless: true,
                },
                future: false,
                specials: false,
            };
            rescope(connection, &want.id, only)?;
            for part in parts(connection, &title)? {
                let kept = part.season.is_none();
                assert_eq!(part.state == PartState::Missing, kept, "{part:?}");
            }
            assert!(is_open(connection, &title)?);
            assert_ne!(get(connection, &want.id)?.state, WantState::Canceled);
            Ok(())
        })
        .await;
    }

    /// A film the source gives no date at all, matched on [`TODAY`] with `year`: the Want's
    /// state then, and after `mark_out` on `later`.
    async fn undated_film(year: Option<u16>, later: &'static str) -> (WantState, WantState) {
        with_store(move |connection| {
            let bus = EventBus::default();
            let asked = NewWant {
                name: "Saltmere".into(),
                year,
                ..input()
            };
            let want = add(connection, &bus, asked, "local")?;
            let metadata = TitleMetadata {
                name: "Saltmere".into(),
                year,
                parts: vec![PartMetadata::default()],
                ..film_metadata("2021-11-23")
            };
            let want = match_title(
                connection,
                &bus,
                &want.id,
                &metadata,
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            mark_out(connection, later)?;
            Ok((want.state, get(connection, &want.id)?.state))
        })
        .await
    }

    /// 6.1.
    #[tokio::test]
    async fn a_film_with_no_dates_and_this_years_year_reads_not_out_yet() {
        assert_eq!(
            undated_film(Some(2026), TODAY).await,
            (WantState::Unreleased, WantState::Unreleased)
        );
        assert_eq!(
            undated_film(Some(2026), "2027-01-01").await,
            (WantState::Unreleased, WantState::Missing),
            "out once its year ends"
        );
    }

    /// 6.1.
    #[tokio::test]
    async fn a_film_with_no_dates_and_no_year_reads_not_out_yet() {
        assert_eq!(
            undated_film(None, "2099-01-01").await,
            (WantState::Unreleased, WantState::Unreleased)
        );
    }

    #[tokio::test]
    async fn unreleased_parts_go_missing_once_out() {
        let (out, states) = with_store(|connection| {
            let want = add(connection, &EventBus::default(), input(), "local")?;
            for (n, state, digital) in [
                (1, PartState::Unreleased, "2021-11-23"),
                (2, PartState::Unreleased, "2099-01-01"),
                (3, PartState::Available, "2021-11-23"),
            ] {
                let part = bare_part(format!("part_{n:017}"), want.title.id.to_string());
                let release_dates = ReleaseDates {
                    digital: Some(digital.into()),
                    ..ReleaseDates::default()
                };
                write_part(
                    connection,
                    &PartRecord::new(Part {
                        state,
                        release_dates,
                        ..part
                    }),
                )?;
            }
            let out = mark_out(connection, TODAY)?;
            let states: Vec<PartState> = parts(connection, &want.title.id)?
                .iter()
                .map(|p| p.state)
                .collect();
            Ok((out, states))
        })
        .await;
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(states.contains(&PartState::Missing), "{states:?}");
        assert!(states.contains(&PartState::Unreleased), "{states:?}");
        assert!(states.contains(&PartState::Available), "{states:?}");
    }

    /// 6.10.
    #[tokio::test]
    async fn an_undated_episode_goes_missing_once_a_later_one_is_out() {
        let states = with_store(|connection| {
            let want = add(
                connection,
                &EventBus::default(),
                show(Scope::default()),
                "local",
            )?;
            for (number, state, air) in [
                (1, PartState::Available, Some("2026-12-01")),
                (2, PartState::Unreleased, None),
                (3, PartState::Unreleased, Some("2026-12-08")),
                (4, PartState::Unreleased, None),
                (5, PartState::Unreleased, Some("2026-12-11")),
            ] {
                let id = format!("part_{number:017}");
                let part = bare_part(id, want.title.id.to_string());
                write_part(
                    connection,
                    &PartRecord::new(Part {
                        state,
                        season: Some(1),
                        number: Some(number),
                        release_dates: ReleaseDates {
                            air: air.map(str::to_owned),
                            ..ReleaseDates::default()
                        },
                        ..part
                    }),
                )?;
            }
            mark_out(connection, TODAY)?;
            Ok(parts(connection, &want.title.id)?
                .iter()
                .filter(|p| p.season.is_some())
                .map(|p| (p.number, p.state))
                .collect::<Vec<_>>())
        })
        .await;
        use PartState::{Available, Missing, Unreleased};
        let numbered = |n, state| (Some(n), state);
        assert_eq!(
            states,
            [
                numbered(1, Available),
                numbered(2, Missing),
                numbered(3, Missing),
                numbered(4, Unreleased),
                numbered(5, Unreleased),
            ],
            "E4 waits for E5, which airs tonight"
        );
    }

    /// 6.10 when the Part is added, so the search on add asks for it.
    #[tokio::test]
    async fn an_undated_episode_before_an_aired_one_is_added_missing() {
        let states = with_store(|connection| {
            let want = add(connection, &EventBus::default(), input(), "local")?;
            let listed: Vec<PartMetadata> = [Some("2026-12-01"), None, Some("2026-12-08")]
                .into_iter()
                .zip(1..)
                .map(|(air, number)| PartMetadata {
                    season: Some(1),
                    number: Some(number),
                    release_dates: ReleaseDates {
                        air: air.map(str::to_owned),
                        ..ReleaseDates::default()
                    },
                    ..PartMetadata::default()
                })
                .collect();
            let mut states = Vec::new();
            for metadata in &listed {
                let scope = Scope::default();
                let id = add_part(
                    connection,
                    &want.title.id,
                    &scope,
                    metadata,
                    &listed,
                    None,
                    Announced::Before,
                    TODAY,
                )?;
                states.push(part(connection, &id)?.state);
            }
            Ok(states)
        })
        .await;
        assert_eq!(states, [PartState::Missing; 3]);
    }

    #[tokio::test]
    async fn a_titles_downloads_come_in_episode_order_not_the_clients() {
        let order = with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(Scope::default()), "local")?;
            match_title(
                connection,
                &bus,
                &want.id,
                &show_metadata(),
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let title_id = want.title.id;
            // Parts by season and number: S01E01, S01E02, S02E01, S03E01.
            let ids: Vec<PartId> = parts(connection, &title_id)?
                .into_iter()
                .map(|part| part.id)
                .collect();
            let packs = [("a", &ids[3..4]), ("c", &ids[0..2]), ("b", &ids[2..3])];
            for (hash, part_ids) in packs {
                for id in part_ids {
                    set_part_state(connection, id, PartState::Downloading)?;
                }
                set_download(
                    connection,
                    &serde_json::from_value(serde_json::json!({
                        "client_download_id": hash, "part_ids": part_ids, "state": "downloading",
                        "progress": 0.25, "bytes": 1000, "bytes_done": 250,
                        "bytes_per_second": null, "seconds_left": null, "message": null,
                        "reported_at": "2026-12-12T00:00:00Z"
                    }))?,
                )?;
            }
            let mut by_title = downloads(connection, std::slice::from_ref(&title_id))?;
            Ok(by_title
                .remove(&title_id)
                .unwrap_or_default()
                .into_iter()
                .map(|download| {
                    (
                        download.client_download_id.to_string(),
                        download.part_ids.len(),
                    )
                })
                .collect::<Vec<_>>())
        })
        .await;
        assert_eq!(order, [("c".into(), 2), ("b".into(), 1), ("a".into(), 1)]);
    }

    /// A held episode's upgrade reads stopping from the cancel on, through the client's
    /// next figures, until the Want is asked again.
    #[tokio::test]
    async fn a_canceled_wants_upgrade_reads_stopping_until_asked_again() {
        with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(Scope::default()), "local")?;
            match_title(
                connection,
                &bus,
                &want.id,
                &show_metadata(),
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let s1e1 = parts(connection, &want.title.id)?[0].id.clone();
            place(connection, &s1e1)?;
            let running = ("running", "fetch");
            let title_id = &want.title.id;
            insert_job(
                connection,
                title_id,
                &[&s1e1],
                Some("upgrade"),
                running,
                TODAY,
                false,
            )?;
            let progress = |fraction: f64| {
                serde_json::from_value(serde_json::json!({
                    "client_download_id": "upgrade", "part_ids": [s1e1], "state": "downloading",
                    "progress": fraction, "bytes": 1000, "bytes_done": null,
                    "bytes_per_second": null, "seconds_left": null, "message": null,
                    "reported_at": "2026-12-12T00:00:00Z"
                }))
            };
            let stopping = |connection: &Connection| -> Result<Option<bool>, StoreError> {
                let ids = std::slice::from_ref(&s1e1);
                Ok(download_of(connection, ids)?.map(|progress| progress.stopping))
            };
            set_download(connection, &progress(0.25)?)?;
            assert_eq!(stopping(connection)?, Some(false), "upgrading");

            cancel(connection, &bus, &want.id, "local")?;
            assert_eq!(stopping(connection)?, Some(true), "canceled");
            set_download(connection, &progress(0.5)?)?;
            assert_eq!(
                stopping(connection)?,
                Some(true),
                "the client's next figures"
            );

            add(connection, &bus, show(chosen(&[1], false)), "local")?;
            assert_eq!(stopping(connection)?, Some(false), "asked again");
            Ok(())
        })
        .await;
    }

    /// Progress whose Job ended without settling its Part goes at a cancel. Marked
    /// stopping, nothing would ever clear it.
    #[tokio::test]
    async fn a_cancel_drops_progress_no_running_job_holds() {
        let served = with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(Scope::default()), "local")?;
            match_title(
                connection,
                &bus,
                &want.id,
                &show_metadata(),
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let title_id = want.title.id;
            let fetching = parts(connection, &title_id)?[0].id.clone();
            set_part_state(connection, &fetching, PartState::Downloading)?;
            let ended = ("failed", "fetch");
            insert_job(
                connection,
                &title_id,
                &[&fetching],
                Some("ended"),
                ended,
                TODAY,
                false,
            )?;
            set_download(
                connection,
                &serde_json::from_value(serde_json::json!({
                    "client_download_id": "ended", "part_ids": [fetching], "state": "downloading",
                    "progress": 0.5, "bytes": 1000, "bytes_done": null,
                    "bytes_per_second": null, "seconds_left": null, "message": null,
                    "reported_at": "2026-12-12T00:00:00Z"
                }))?,
            )?;
            let ids = std::slice::from_ref(&fetching);
            assert!(download_of(connection, ids)?.is_some(), "kept");

            cancel(connection, &bus, &want.id, "local")?;
            let mut by_title = downloads(connection, std::slice::from_ref(&title_id))?;
            Ok(by_title.remove(&title_id).unwrap_or_default())
        })
        .await;
        assert_eq!(served, []);
    }

    #[tokio::test]
    async fn a_pack_with_its_first_episode_skipped_serves_the_held_ones_figures() {
        let served = with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, show(Scope::default()), "local")?;
            match_title(
                connection,
                &bus,
                &want.id,
                &show_metadata(),
                None,
                TODAY,
                date::now_seconds(),
                &adopts_nothing(),
                None,
            )?;
            let title_id = want.title.id;
            let ids: Vec<PartId> = parts(connection, &title_id)?
                .into_iter()
                .take(2)
                .map(|part| part.id)
                .collect();
            let progress = |fraction: f64| {
                serde_json::from_value(serde_json::json!({
                    "client_download_id": "pack", "part_ids": ids, "state": "downloading",
                    "progress": fraction, "bytes": 1000, "bytes_done": null,
                    "bytes_per_second": null, "seconds_left": null, "message": null,
                    "reported_at": "2026-12-12T00:00:00Z"
                }))
            };
            for id in &ids {
                set_part_state(connection, id, PartState::Downloading)?;
            }
            let (held, running) = (Some("pack"), ("running", "fetch"));
            insert_job(
                connection,
                &title_id,
                &[&ids[0], &ids[1]],
                held,
                running,
                TODAY,
                false,
            )?;
            set_download(connection, &progress(0.25)?)?;
            set_part_state(connection, &ids[0], PartState::Skipped)?;
            set_download(connection, &progress(0.75)?)?;
            let mut by_title = downloads(connection, std::slice::from_ref(&title_id))?;
            Ok(by_title.remove(&title_id).unwrap_or_default())
        })
        .await;
        assert_eq!(served.len(), 1, "{served:?}");
        assert_eq!(
            (
                served[0].progress,
                served[0].stopping,
                served[0].part_ids.len()
            ),
            (0.75, false, 2)
        );
    }

    #[tokio::test]
    async fn a_title_with_its_tags_parts_want_and_warning_survives_a_restart() {
        type Stored = (
            TitleRecord,
            Vec<PartRecord>,
            WantRecord,
            Vec<bowerbird_core::Warning>,
        );
        let read = |connection: &mut Connection, want_id: &WantId| -> Result<Stored, _> {
            let want = read_want(connection, want_id)?;
            Ok((
                read_title(connection, &want.title_id)?,
                part_records(
                    connection,
                    "title_id = ?1 ORDER BY id",
                    [want.title_id.as_str()],
                )?,
                want,
                warning::list(connection)?,
            ))
        };
        let dir = tempfile::tempdir().unwrap();
        let written = testing::store(&dir)
            .call(move |connection| {
                let bus = EventBus::default();
                let want = add(connection, &bus, show(Scope::default()), "local")?;
                match_title(
                    connection,
                    &bus,
                    &want.id,
                    &show_metadata(),
                    None,
                    TODAY,
                    date::now_seconds(),
                    &adopts_nothing(),
                    None,
                )?;
                let title_id = &want.title.id;
                tag::set(
                    connection,
                    title_id,
                    &Tag::new("dystopia").unwrap(),
                    TagOrigin::Added,
                )?;
                tag::set(
                    connection,
                    title_id,
                    &Tag::new("show").unwrap(),
                    TagOrigin::Removed,
                )?;
                let ids: Vec<PartId> = parts(connection, title_id)?
                    .into_iter()
                    .map(|part| part.id)
                    .collect();
                set_searched(connection, &ids[..1], 1_797_120_000)?;
                keep_unlisted(connection, &ids[1])?;
                set_part_state(connection, &ids[2], PartState::Downloading)?;
                set_download(
                    connection,
                    &serde_json::from_value(serde_json::json!({
                        "client_download_id": "abc", "part_ids": [ids[2]], "state": "downloading",
                        "progress": 0.25, "bytes": 1000, "bytes_done": 250,
                        "bytes_per_second": null, "seconds_left": null, "message": null,
                        "reported_at": "2026-12-12T00:00:00Z"
                    }))?,
                )?;
                warning::raise(
                    connection,
                    &warning::NewWarning {
                        want_id: Some(want.id.clone()),
                        part_ids: ids[..1].to_vec(),
                        paths: vec!["Severance/S01E01.mkv".into()],
                        ..warning::NewWarning::new(
                            WarningKind::StillWanted,
                            warning::Subject::Title(title_id.clone()),
                            "Severance: 1 episode out 180+ days, nothing found".into(),
                        )
                    },
                )?;
                read(connection, &want.id)
            })
            .await
            .unwrap();
        let want_id = written.2.id.clone();
        let reread = testing::store(&dir)
            .call(move |connection| read(connection, &want_id))
            .await
            .unwrap();
        assert_eq!(reread, written);
        let (title, parts, _, warnings) = reread;
        assert_eq!(title.tags[&Tag::new("dystopia").unwrap()], TagOrigin::Added);
        assert_eq!(title.tags[&Tag::new("show").unwrap()], TagOrigin::Removed);
        assert!(!title.title().tags.contains(&Tag::new("show").unwrap()));
        assert_eq!(parts.len(), 4);
        assert!(parts[0].searched_at.is_some() && parts[1].unlisted_kept);
        assert!(parts[2].download.is_some());
        assert_eq!(warnings.len(), 1);
    }

    /// Each UNIQUE and FOREIGN KEY these tables had before they were documents.
    #[tokio::test]
    async fn the_store_refuses_what_it_refused_before() {
        let refusals = with_store(|connection| {
            let bus = EventBus::default();
            let want = add(connection, &bus, input(), "local")?;
            let title_id = want.title.id.clone();
            let part_id = film_part(connection, &title_id)?;
            let other_title = bare_title(TitleId::generate().to_string(), Kind::Film, "Heat");
            let refused = |sql: &str, params: &[&dyn ToSql]| {
                connection
                    .execute(sql, params)
                    .map_err(|error| error.to_string())
                    .unwrap_err()
            };
            let unknown_title = TitleId::generate();
            let unknown_want = WantId::generate();
            let mut second = WantRecord::new(title_id.clone(), &Scope::default(), None);
            let refusals = vec![
                (
                    "a second want for the title",
                    write_want(connection, &second)
                        .map_err(|error| error.to_string())
                        .unwrap_err(),
                ),
                ("a want for no title", {
                    second.title_id = unknown_title.clone();
                    write_want(connection, &second)
                        .map_err(|error| error.to_string())
                        .unwrap_err()
                }),
                (
                    "a part of no title",
                    write_part(
                        connection,
                        &PartRecord::new(Part {
                            title_id: unknown_title.clone(),
                            ..bare_part(PartId::generate().to_string(), title_id.to_string())
                        }),
                    )
                    .map_err(|error| error.to_string())
                    .unwrap_err(),
                ),
                (
                    "a warning about no title",
                    refused(
                        "INSERT INTO warning (id, title_id, body) VALUES (?1, ?2, '{}')",
                        &[&bowerbird_core::id::WarningId::generate(), &unknown_title],
                    ),
                ),
                (
                    "a warning about no want",
                    refused(
                        "INSERT INTO warning (id, want_id, body) VALUES (?1, ?2, '{}')",
                        &[&bowerbird_core::id::WarningId::generate(), &unknown_want],
                    ),
                ),
                (
                    "a body that is not JSON",
                    refused(
                        "INSERT INTO title (id, body) VALUES (?1, 'not json')",
                        &[&TitleId::generate()],
                    ),
                ),
                (
                    "deleting a title with a part and a want",
                    refused("DELETE FROM title WHERE id = ?1", &[&title_id]),
                ),
                ("deleting a part a media file holds", {
                    connection.execute(
                        "INSERT INTO media_file (id, part_id, media_path_id, path, body)
                             VALUES ('a', ?1, 'films', 'Dune.mkv', '{}')",
                        [&part_id],
                    )?;
                    refused("DELETE FROM part WHERE id = ?1", &[&part_id])
                }),
            ];
            // A Title nothing names goes, its watch data with it (a merge deletes one); a Want
            // takes its Warnings with it.
            write_title(connection, &other_title)?;
            connection.execute(
                "INSERT INTO watched (title_id, body) VALUES (?1, '{\"parts\":1}')",
                [&other_title.id],
            )?;
            connection.execute("DELETE FROM title WHERE id = ?1", [&other_title.id])?;
            assert!(read_title_if_any(connection, &other_title.id)?.is_none());
            warning::raise(
                connection,
                &warning::NewWarning {
                    want_id: Some(want.id.clone()),
                    ..warning::NewWarning::new(
                        WarningKind::StillWanted,
                        warning::Subject::Title(title_id.clone()),
                        "Dune out 180+ days, nothing found".into(),
                    )
                },
            )?;
            connection.execute("DELETE FROM want WHERE id = ?1", [&want.id])?;
            assert!(warning::list(connection)?.is_empty(), "the cascade went");
            Ok(refusals)
        })
        .await;
        let expected = [
            "UNIQUE constraint failed: want.title_id",
            "FOREIGN KEY constraint failed",
            "FOREIGN KEY constraint failed",
            "FOREIGN KEY constraint failed",
            "FOREIGN KEY constraint failed",
            "CHECK constraint failed",
            "FOREIGN KEY constraint failed",
            "FOREIGN KEY constraint failed",
        ];
        assert_eq!(refusals.len(), expected.len());
        for ((what, error), expected) in refusals.iter().zip(expected) {
            assert!(error.contains(expected), "{what}: {error}");
        }
    }

    /// A Title and a Part as the frozen store wrote them read with no Episode orders
    /// and no episode id.
    #[test]
    fn a_title_and_a_part_stored_before_episode_ids_read() {
        let title: TitleRecord = record::decode(
            "title",
            "title_0VdiXxKILCbPcajs5",
            r#"{"id":"title_0VdiXxKILCbPcajs5","kind":"film","name":"Paper Lanterns","year":2016,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"status":null,"profile_id":null,"never_upgrade":false,"picked_media_path_id":null,"follow":false,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{"2010s":"classifier","film":"classifier"}}"#,
        )
        .unwrap();
        assert!(title.orders.is_empty());
        let part: PartRecord = record::decode(
            "part",
            "part_0VdiXxKH7oSf2u4qy",
            r#"{"id":"part_0VdiXxKH7oSf2u4qy","title_id":"title_0VdiXxKH7oSf2u4qx","state":"available","season":null,"number":null,"name":null,"release_dates":{"cinema":null,"digital":null,"physical":null,"air":null},"absolute":null,"searched_at":null,"running_minutes":null,"download":null,"unlisted_kept":false}"#,
        )
        .unwrap();
        assert_eq!(part.part.tvdb_id, None);
    }

    /// A show and an episode as an older build stored them from Skyhook, which is gone,
    /// still read with their ids, absolute number, genre and rating.
    #[test]
    fn a_show_stored_from_skyhook_reads() {
        let title: TitleRecord = record::decode(
            "title",
            "title_0VdiXxKILCbPcajs6",
            r#"{"id":"title_0VdiXxKILCbPcajs6","kind":"show","name":"Harbor Lights","year":2019,"ids":{"tmdb_id":null,"imdb_id":"tt9000001","tvdb_id":900001},"poster":null,"aliases":[],"show_type":"scripted","status":"continuing","profile_id":"any","never_upgrade":false,"picked_media_path_id":null,"follow":false,"removed_at":null,"needs_pick":false,"metadata_at":"2026-12-01T00:00:00Z","tags":{},"genre":"Drama","rating":7.8}"#,
        )
        .unwrap();
        let served = title.title();
        assert_eq!(served.ids.tvdb_id, Some(900001));
        assert_eq!(served.genre.as_deref(), Some("Drama"));
        assert_eq!(served.rating.map(Rating::tenths), Some(78));
        let part: PartRecord = record::decode(
            "part",
            "part_0VdiXxKH7oSf2u4qz",
            r#"{"id":"part_0VdiXxKH7oSf2u4qz","title_id":"title_0VdiXxKILCbPcajs6","state":"missing","season":1,"number":3,"name":"Episode 1x3","release_dates":{"cinema":null,"digital":null,"physical":null,"air":"2019-01-17"},"absolute":3,"tvdb_id":9100013,"searched_at":null,"running_minutes":45,"download":null,"unlisted_kept":false}"#,
        )
        .unwrap();
        assert_eq!(
            (part.part.absolute, part.part.tvdb_id),
            (Some(3), Some(9100013))
        );
    }

    /// A Title an older build stored reads Locked, is served as
    /// `locked`, and is stored again under the key it was read from; so is an Event's Title.
    #[test]
    fn an_old_stored_title_reads_locked() {
        let stored = r#"{"id":"title_0VdiXxKILCbPcajs5","kind":"film","name":"Paper Lanterns","year":2016,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"poster":null,"aliases":[],"show_type":null,"status":null,"profile_id":"hd","never_upgrade":true,"never_upgrade_chosen":true,"picked_media_path_id":null,"follow":false,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{}}"#;
        let record: TitleRecord =
            record::decode("title", "title_0VdiXxKILCbPcajs5", stored).unwrap();
        assert!(record.locked && record.locked_chosen);
        let served = serde_json::to_value(record.title()).unwrap();
        assert_eq!(
            (served["locked"].clone(), served.get("never_upgrade")),
            (serde_json::json!(true), None)
        );
        let again = serde_json::to_value(&record).unwrap();
        assert_eq!(
            (again["never_upgrade"].clone(), again.get("locked")),
            (serde_json::json!(true), None)
        );
        // An Event holds the served Title.
        let mut old = served.clone();
        old.as_object_mut().unwrap().remove("locked");
        old["never_upgrade"] = serde_json::json!(true);
        let logged: Title = serde_json::from_value(old).unwrap();
        assert!(logged.locked);
    }
}

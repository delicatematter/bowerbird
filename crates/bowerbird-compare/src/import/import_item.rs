//! One film or show from Radarr or Sonarr brought into the Library: its Title, the files
//! it holds under a Media path, its Tags, and a Want or Profile for what it monitors.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use bowerbird_core::confined;
use bowerbird_core::id::{IndexerId, MediaPathId, ProfileId, TitleId, WantId};
use bowerbird_core::store::StoreError;
use bowerbird_core::store::event_log;
use bowerbird_core::title::name_and_year;
use bowerbird_core::{
    Event, ExternalIds, FileNumbering, Kind, Library, LibraryPath, LoggedEvent, PartNumber,
    PartState, Scope, Tag, TagOrigin, Title, WantState, date,
};
use bowerbird_library::{FileRead, adopt_known, media_file};
use bowerbird_wants::{cleanup, tag, want};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

use crate::import::import_source::ImportSource;
use crate::import::monitored::{SourceFile, SourceItem, Told};

/// What a run did, or has done so far.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ImportCounts {
    pub films: u32,
    pub shows: u32,
    /// Films and shows brought in so far.
    pub done: u32,
    pub titles_added: u32,
    pub wants_added: u32,
    pub locked: u32,
    pub files_adopted: u32,
    /// Already in the library.
    pub files_known: u32,
    /// On another title, or other episodes, than the source names, as a scan guessed them:
    /// moved there.
    pub files_moved: u32,
    /// Under no media path: counted, never moved.
    pub files_outside: u32,
    /// Recorded by the source, not on disk.
    pub files_not_found: u32,
    /// Under a media path that may not be mounted: held, so nothing is wanted for them.
    pub files_absent: u32,
    pub tags_added: u32,
    /// Films and shows left out, by reason.
    pub skipped_by: BTreeMap<SkipReason, u32>,
}

impl ImportCounts {
    /// Counts what a source lists.
    pub(crate) fn list(&mut self, source: ImportSource, titles: usize) {
        let titles = u32::try_from(titles).unwrap_or(u32::MAX);
        match source {
            ImportSource::Radarr => self.films += titles,
            ImportSource::Sonarr => self.shows += titles,
        }
    }

    pub fn add(&mut self, other: &Self) {
        self.titles_added += other.titles_added;
        self.wants_added += other.wants_added;
        self.locked += other.locked;
        self.files_adopted += other.files_adopted;
        self.files_known += other.files_known;
        self.files_moved += other.files_moved;
        self.files_outside += other.files_outside;
        self.files_not_found += other.files_not_found;
        self.files_absent += other.files_absent;
        self.tags_added += other.tags_added;
        for (reason, n) in &other.skipped_by {
            *self.skipped_by.entry(*reason).or_default() += n;
        }
    }
}

bowerbird_core::text_enum! {
    /// Why a run left a film or show out.
    #[derive(PartialOrd, Ord)]
    pub enum SkipReason ("skip reason") {
        /// No TMDB, TVDB or IMDb id.
        NoIds = "no_ids",
        /// Removed from the Library here.
        Removed = "removed",
        /// Nothing to want, and its files lie under no Media path or on one not mounted.
        FilesElsewhere = "files_elsewhere",
        /// Not monitored, and no file of it here.
        Unmonitored = "unmonitored",
        /// Monitored with nothing to ask for: a show with no season, episode or new season.
        NothingWanted = "nothing_wanted",
        /// A show that has ended, monitored for no episode it has, and no file of it here.
        Ended = "ended",
        /// Monitored, but set Locked here: no Want. The Title still takes the
        /// item's files and tags.
        Locked = "locked",
    }
}

/// A film or show a run left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct SkippedItem {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    pub reason: SkipReason,
}

/// What [`import_item`] did with one item.
#[derive(Debug, Default)]
pub struct Brought {
    pub counts: ImportCounts,
    pub skipped: Option<SkipReason>,
    /// The Want it made, if any.
    pub want_added: Option<WantId>,
    /// To publish after commit.
    pub logged: Vec<LoggedEvent>,
}

impl Brought {
    fn skipped(reason: SkipReason) -> Self {
        Self {
            counts: ImportCounts {
                skipped_by: BTreeMap::from([(reason, 1)]),
                ..ImportCounts::default()
            },
            skipped: Some(reason),
            ..Self::default()
        }
    }
}

/// The Library's Media paths, longest path first so a path finds its own Media path.
#[derive(Debug, Clone, Default)]
pub struct MediaPaths(Vec<(MediaPathId, PathBuf)>);

impl MediaPaths {
    pub fn of(library: Option<&Library>) -> Self {
        let mut media_paths: Vec<(MediaPathId, PathBuf)> = library
            .map(|library| {
                let listed = library.media_paths.iter();
                listed
                    .map(|media_path| (media_path.id.clone(), media_path.path.clone()))
                    .collect()
            })
            .unwrap_or_default();
        media_paths.sort_by_key(|(_, path)| std::cmp::Reverse(path.as_os_str().len()));
        Self(media_paths)
    }

    /// The Media paths not loaded, by their folder alone: missing, unreadable, or listing
    /// nothing, as the source names files there. Blocks on file I/O.
    pub fn absent(&self) -> BTreeSet<MediaPathId> {
        let absent =
            (self.0.iter()).filter(|(_, path)| bowerbird_library::absent(path, &[], 1).is_some());
        absent.map(|(id, _)| id.clone()).collect()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &(MediaPathId, PathBuf)> {
        self.0.iter()
    }

    fn leads_outside(&self, id: &MediaPathId, path: &Path) -> bool {
        let root = self.0.iter().find(|(each, _)| each == id);
        root.is_some_and(|(_, root)| confined::leads_outside(root, path))
    }

    /// The Media path holding `path`, and the path inside it. A path with `..` lies under none.
    pub fn locate(&self, path: &Path) -> Option<(MediaPathId, LibraryPath)> {
        self.0.iter().find_map(|(id, media_path)| {
            let inside = path.strip_prefix(media_path).ok()?;
            let mut parts = Vec::new();
            for component in inside.components() {
                match component {
                    Component::Normal(part) => parts.push(part.to_str()?),
                    _ => return None,
                }
            }
            (!parts.is_empty()).then(|| (id.clone(), LibraryPath::new(parts.join("/"))))
        })
    }
}

/// A source's file under a Media path, as found on disk.
#[derive(Debug, Clone)]
pub struct FoundFile {
    pub media_path_id: MediaPathId,
    pub path: LibraryPath,
    pub bytes: u64,
    pub episodes: Vec<PartNumber>,
    /// What its headers say; `None` for a file the Library has a row for already.
    pub read: Option<FileRead>,
    /// See [`SourceFile::imported_at`].
    pub imported_at: Option<i64>,
    /// Nothing for a file of another size: the source has not seen it.
    pub told: Told,
    /// The Tracker of its [`Told::grabbed`]; none when it is none of ours.
    pub tracker: Option<IndexerId>,
}

/// Where each of an item's files is.
#[derive(Debug, Default)]
pub struct Located {
    /// Under a Media path and on disk.
    pub found: Vec<FoundFile>,
    /// Under no Media path, or a symlink leads it out of its own.
    pub outside: Vec<SourceFile>,
    /// Under a Media path that may not be mounted, so held there.
    pub absent: Vec<(MediaPathId, SourceFile)>,
    /// Under a Media path and not on disk.
    pub not_found: u32,
}

impl Located {
    /// The files whose episodes the Want leaves out: held where Bowerbird cannot see them.
    pub fn left_out(&self) -> Vec<SourceFile> {
        let absent = self.absent.iter().map(|(_, file)| file);
        self.outside.iter().chain(absent).cloned().collect()
    }
}

/// Where each of the item's files is; `absent` from [`MediaPaths::absent`]. Reads the
/// disk: call it off the async runtime.
pub fn find_files(
    media_paths: &MediaPaths,
    absent: &BTreeSet<MediaPathId>,
    files: &[SourceFile],
) -> Located {
    let mut located = Located::default();
    for file in files {
        let Some((media_path_id, path)) = media_paths.locate(&file.path) else {
            located.outside.push(file.clone());
            continue;
        };
        if absent.contains(&media_path_id) {
            located.absent.push((media_path_id, file.clone()));
            continue;
        }
        if media_paths.leads_outside(&media_path_id, &file.path) {
            located.outside.push(file.clone());
            continue;
        }
        match std::fs::metadata(&file.path) {
            Ok(meta) if meta.is_file() => located.found.push(FoundFile {
                media_path_id,
                path,
                bytes: meta.len(),
                episodes: file.episodes.clone(),
                read: None,
                imported_at: file.imported_at,
                told: if file.bytes.is_none_or(|bytes| bytes == meta.len()) {
                    file.told.clone()
                } else {
                    Told::default()
                },
                tracker: None,
            }),
            _ => located.not_found += 1,
        }
    }
    located
}

/// The Scope of the item's one Want; `None` when unmonitored, a show with nothing left once
/// the episodes of `left_out` are left out, an ended show asking only for new episodes with
/// no file here, or a film held only where Bowerbird cannot see ([`Located::left_out`]).
/// `held_inside`: some of its files are on disk under a Media path.
pub fn want_scope(item: &SourceItem, left_out: &[SourceFile], held_inside: bool) -> Option<Scope> {
    if !item.monitored {
        return None;
    }
    let Some(show) = &item.show else {
        // A file not found under a mounted Media path is missing, not held.
        return (left_out.is_empty() || held_inside).then(Scope::default);
    };
    let left_out = left_out
        .iter()
        .flat_map(|file| file.episodes.iter().copied());
    let scope = show.scope(&left_out.collect());
    // An ended show's new episodes never come. One holding a file here keeps
    // its Want, which reads done.
    let asks_nothing = show.ended && scope.only_later() && !held_inside;
    (!scope.is_empty() && !asks_nothing).then_some(scope)
}

/// Adds the item's Title and Tags alone, for a run with no Media path yet: [`import_item`] brings
/// in its files and Want later. One with no file that is not monitored would not come in.
pub(crate) fn add_title(
    connection: &Connection,
    item: &SourceItem,
) -> Result<ImportCounts, StoreError> {
    let mut counts = ImportCounts::default();
    if item.ids.is_empty() || (item.files.is_empty() && !item.monitored) {
        return Ok(counts);
    }
    let picked = want::picked_title(connection, item.kind, &item.name, item.year, &item.ids)?;
    // None: removed here.
    if let Some((title_id, created)) = picked {
        counts.titles_added = u32::from(created);
        counts.tags_added = add_tags(connection, &title_id, &item.tags)?;
    }
    Ok(counts)
}

/// Brings one item in, in the caller's transaction; a second run changes nothing but what is
/// new. A Title already holding the files takes the item's ids (see docs/architecture/import.md).
/// A show's Want leaves out the episodes of `left_out` ([`Located::left_out`]).
pub fn import_item(
    connection: &Connection,
    item: &SourceItem,
    files: &[FoundFile],
    left_out: &[SourceFile],
    profile_id: &ProfileId,
    by: Option<&str>,
) -> Result<Brought, StoreError> {
    let ids = &item.ids;
    if ids.is_empty() {
        return Ok(Brought::skipped(SkipReason::NoIds));
    }
    let scope = want_scope(item, left_out, !files.is_empty());
    let monitors = scope.is_some();
    let mut brought = Brought::default();
    let found = want::find(connection, item.kind, &item.name, item.year, ids)?;
    let same =
        |holder: &Title| holder.kind.is_show() == item.kind.is_show() && !holder.ids.conflicts(ids);
    let joined = match &found {
        Some(title) if title.removed => return Ok(Brought::skipped(SkipReason::Removed)),
        Some(_) => None,
        None => {
            let held: Vec<Title> = holders(connection, files)?
                .into_iter()
                .filter(same)
                .collect();
            match held.iter().find(|holder| !holder.removed) {
                Some(holder) => Some(holder.clone()),
                // A scan's Title a person removed has no ids to find it by.
                None if !held.is_empty() => return Ok(Brought::skipped(SkipReason::Removed)),
                None => None,
            }
        }
    };
    let title_id = if let Some(holder) = joined {
        want::take_import(
            connection, &holder.id, item.kind, &item.name, item.year, ids,
        )?;
        // Its failed tries by name would hold back the match its ids now make.
        bowerbird_metadata::clear_attempt(connection, &holder.id)?;
        holder.id
    } else if found.is_some() || monitors || !files.is_empty() {
        let picked = want::picked_title(connection, item.kind, &item.name, item.year, ids)?;
        let Some((title_id, created)) = picked else {
            return Ok(Brought::skipped(SkipReason::Removed));
        };
        brought.counts.titles_added = u32::from(created);
        title_id
    } else if !left_out.is_empty() {
        return Ok(Brought::skipped(SkipReason::FilesElsewhere));
    } else if !item.monitored {
        return Ok(Brought::skipped(SkipReason::Unmonitored));
    } else if item
        .show
        .as_ref()
        .is_some_and(|show| show.ended && show.scope(&BTreeSet::new()).only_later())
    {
        return Ok(Brought::skipped(SkipReason::Ended));
    } else {
        return Ok(Brought::skipped(SkipReason::NothingWanted));
    };
    let was_missing = want::missing_of(connection, &title_id)?;
    let (moved, renumbered) = adopt(connection, item, files, &title_id, &mut brought.counts)?;
    for file in files {
        if let Some(at) = file.imported_at {
            media_file::date_by_source(connection, &file.media_path_id, &file.path, at)?;
        }
        media_file::fill_stated(
            connection,
            &file.media_path_id,
            &file.path,
            &file.told.quality,
        )?;
        if let Some(grabbed) = &file.told.grabbed {
            media_file::fill_grabbed(
                connection,
                &file.media_path_id,
                &file.path,
                &grabbed.release_name,
                file.tracker.as_ref(),
                grabbed.at,
            )?;
        }
    }
    let mut emptied = want::missing_of(connection, &title_id)?;
    emptied.retain(|id| !was_missing.contains(id));
    want::found_missing(connection, &emptied)?;
    brought.counts.tags_added = add_tags(connection, &title_id, &item.tags)?;
    if let Some(media_path_id) = &item.media_path_id {
        want::pick_media_path_unless_picked(connection, &title_id, media_path_id)?;
    }
    let plural = |n: u32| if n == 1 { "file" } else { "files" };
    let mut changes: Vec<String> = moved
        .iter()
        .map(|(from, n)| format!("{n} {} moved here from {}", plural(*n), described(from)))
        .collect();
    if renumbered > 0 {
        changes.push(format!(
            "{renumbered} {} moved to the {} Sonarr names",
            plural(renumbered),
            if renumbered == 1 {
                "episode"
            } else {
                "episodes"
            }
        ));
    }
    for change in changes {
        brought.logged.push(event_log::append(
            connection,
            &Event::TitleFileMatched {
                by: by.map(str::to_owned),
                title: want::title(connection, &title_id)?,
                file: None,
                change: Some(change),
            },
        )?);
    }
    let counts = &brought.counts;
    if counts.files_adopted + counts.files_moved > 0 {
        // A Part these made `available` may finish the Want.
        brought.logged.extend(want::fulfill(connection, &title_id)?);
    }
    let title = want::title(connection, &title_id)?;
    let held = want::of_title(connection, &title_id)?;
    let scope = match scope {
        Some(scope) => Some(cleanup::without_marked(connection, &title_id, &scope)?),
        None => None,
    };
    let Some(scope) = scope.filter(|scope| !scope.is_empty()) else {
        // A Want an earlier run made for an ended show asking nothing stays as it is.
        // Locked stands for good, so only what the source monitors decides it (BEHAVIORS.md
        // 8.20). A Scope left empty by files this run cannot see, or by a season monitored in
        // part, takes the Profile alone.
        if held.is_none() && untouched(&title) && holds_any(connection, &title_id)? {
            want::set_profile_in(connection, &title_id, profile_id)?;
            if !item.monitors_any() && !want::locked_chosen(connection, &title_id)? {
                want::set_locked_in(connection, &title_id, true)?;
                brought.counts.locked = 1;
            }
        }
        return Ok(brought);
    };
    // A Locked with no Profile stands, as a cancel does: a person's, or an older build's
    // import's, which nothing tells apart.
    if title.locked && title.profile_id.is_none() {
        brought.counts.skipped_by = BTreeMap::from([(SkipReason::Locked, 1)]);
        brought.skipped = Some(SkipReason::Locked);
        return Ok(brought);
    }
    match held {
        // A person's cancel stands.
        Some(held) if held.state == WantState::Canceled => {}
        Some(held) => {
            let today = date::today();
            let (widened, logged) = want::widen_imported(connection, &held.id, &scope, &today, by)?;
            let missing = (widened.unskipped.iter())
                .filter(|change| change.to == PartState::Missing)
                .map(|change| &change.part.id);
            want::found_missing(connection, missing)?;
            brought.logged.extend(logged);
        }
        None => {
            let new = want::NewWant {
                kind: item.kind,
                name: item.name.clone(),
                year: item.year,
                ids: ids.clone(),
                scope,
                // A Profile a person chose stands.
                profile_id: title.profile_id.unwrap_or_else(|| profile_id.clone()),
            };
            let (want_id, logged) = want::add_in(
                connection,
                new,
                Some(title_id.clone()),
                &want::Picked::default(),
                // An import never brings a removed Title back (`SkipReason::Removed`): nothing
                // kept to adopt.
                &want::adopts_nothing(),
                by,
            )?;
            want::set_imported(connection, &want_id)?;
            brought.logged.extend(logged);
            brought.counts.wants_added = 1;
            brought.want_added = Some(want_id);
        }
    }
    Ok(brought)
}

/// The Titles holding the files, removed ones included, in the files' order.
fn holders(connection: &Connection, files: &[FoundFile]) -> Result<Vec<Title>, StoreError> {
    let mut ids: Vec<TitleId> = Vec::new();
    for file in files {
        for id in media_file::holding_titles_at(connection, &file.media_path_id, &file.path)? {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids.iter().map(|id| want::title(connection, id)).collect()
}

/// `Name (2009) · tvdb 7`, as a person tells one Title from another.
fn described(title: &Title) -> String {
    let mut said = name_and_year(&title.name, title.year);
    let ExternalIds {
        tmdb_id,
        imdb_id,
        tvdb_id,
    } = &title.ids;
    let ids = [
        tmdb_id.map(|id| format!("tmdb {id}")),
        imdb_id.clone(),
        tvdb_id.map(|id| format!("tvdb {id}")),
    ];
    for id in ids.into_iter().flatten() {
        said.push_str(" · ");
        said.push_str(&id);
    }
    said
}

/// Nobody decided on it: no Profile and not set Locked.
fn untouched(title: &Title) -> bool {
    title.profile_id.is_none() && !title.locked
}

fn holds_any(connection: &Connection, title_id: &TitleId) -> Result<bool, StoreError> {
    let parts = want::parts(connection, title_id)?;
    Ok(parts.iter().any(|part| part.state == PartState::Available))
}

/// Adopts the files the Library has no row for, and moves to the Parts the source names
/// those a scan put on other Parts or another Title. A file a person placed by hand stays.
/// Returns each Title files left, with how many, and how many moved within this one.
fn adopt(
    connection: &Connection,
    item: &SourceItem,
    files: &[FoundFile],
    title_id: &TitleId,
    counts: &mut ImportCounts,
) -> Result<(Vec<(Title, u32)>, u32), StoreError> {
    let mut moved: Vec<(Title, u32)> = Vec::new();
    let mut renumbered = 0;
    for file in files {
        let part_ids = if item.kind.is_show() {
            let mut part_ids = Vec::new();
            for at in &file.episodes {
                let numbering = FileNumbering::Numbered(*at);
                part_ids.push(want::show_part(connection, title_id, &numbering)?);
            }
            part_ids
        } else {
            vec![want::film_part(connection, title_id)?]
        };
        let holders = media_file::titles_at(connection, &file.media_path_id, &file.path)?;
        let others: Vec<TitleId> = holders.into_iter().filter(|id| id != title_id).collect();
        let mut held = media_file::live_at(connection, &file.media_path_id, &file.path)?;
        held.sort();
        let mut named = part_ids.clone();
        named.sort();
        let elsewhere = !held.is_empty() && held != named;
        // A person's word outranks the source's.
        if elsewhere && !media_file::by_hand(connection, &file.media_path_id, &file.path)? {
            let left = media_file::relink(connection, &file.media_path_id, &file.path, &part_ids)?;
            for part_id in left {
                if want::delete_seasonless_guess(connection, &part_id)? {
                    continue;
                }
                let part = want::part(connection, &part_id)?;
                // As when its file goes from disk; the Want's widen below asks again for one
                // in its Scope.
                if part.state == PartState::Available
                    && media_file::live(connection, &part_id)?.is_empty()
                {
                    want::set_part_state(connection, &part_id, PartState::Skipped)?;
                }
            }
            for left in others.iter().chain([title_id]) {
                cleanup::settle(connection, left)?;
            }
            if others.is_empty() {
                renumbered += 1;
            }
            for other in others {
                match moved.iter_mut().find(|(title, _)| title.id == other) {
                    Some((_, n)) => *n += 1,
                    None => moved.push((want::title(connection, &other)?, 1)),
                }
            }
            counts.files_moved += 1;
            continue;
        }
        let adopted = adopt_known(
            connection,
            &file.media_path_id,
            &file.path,
            file.bytes,
            item.kind,
            &part_ids,
            file.read.as_ref(),
        )?;
        if adopted.is_some() {
            counts.files_adopted += 1;
        } else {
            counts.files_known += 1;
        }
    }
    Ok((moved, renumbered))
}

/// The labels that make a Tag and the Title has no row for: one a person removed stays
/// removed.
fn add_tags(
    connection: &Connection,
    title_id: &TitleId,
    labels: &[String],
) -> Result<u32, StoreError> {
    let mut had: BTreeSet<Tag> = tag::list(connection, title_id)?
        .into_iter()
        .filter(|tagged| tagged.shown || tagged.origin == TagOrigin::Removed)
        .map(|tagged| tagged.tag)
        .collect();
    let mut added = 0;
    for tag in labels.iter().filter_map(|label| Tag::new(label)) {
        if !had.insert(tag.clone()) {
            continue;
        }
        tag::set(connection, title_id, &tag, TagOrigin::Added)?;
        added += 1;
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::PartId;
    use bowerbird_core::{ExternalIds, Kind, Numbering};

    use super::*;
    use crate::import::monitored::{EpisodeMonitoring, SeasonMonitoring, ShowMonitoring};

    fn media_paths(paths: &[(&str, &str)]) -> MediaPaths {
        let media_paths: Vec<serde_json::Value> = paths
            .iter()
            .map(|(id, path)| serde_json::json!({"id": id, "path": path}))
            .collect();
        let library: Library =
            serde_json::from_value(serde_json::json!({ "media_paths": media_paths })).unwrap();
        MediaPaths::of(Some(&library))
    }

    #[test]
    fn a_file_linked_from_outside_its_media_path_is_outside() {
        let dir = tempfile::tempdir().unwrap();
        let (films, link) = (dir.path().join("films"), dir.path().join("link"));
        std::fs::create_dir_all(&films).unwrap();
        std::fs::write(films.join("film.mkv"), b"film").unwrap();
        std::fs::write(dir.path().join("outside.mkv"), b"film").unwrap();
        std::os::unix::fs::symlink("../outside.mkv", films.join("out.mkv")).unwrap();
        // The Media path itself may be a link.
        std::os::unix::fs::symlink(&films, &link).unwrap();
        let media_paths = media_paths(&[("films", link.to_str().unwrap())]);
        let files = ["film.mkv", "out.mkv"].map(|name| SourceFile {
            path: link.join(name),
            bytes: None,
            episodes: Vec::new(),
            cutoff_met: None,
            imported_at: None,
            told: Default::default(),
        });
        let located = find_files(&media_paths, &BTreeSet::new(), &files);
        let found: Vec<&str> = located.found.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(found, ["film.mkv"]);
        assert_eq!(located.outside.len(), 1);
        assert_eq!(located.outside[0].path, link.join("out.mkv"));
    }

    #[test]
    fn a_path_finds_the_media_path_holding_it_and_none_outside() {
        let media_paths = media_paths(&[("media", "/srv/media"), ("films", "/srv/media-films")]);
        let at = |path: &str| media_paths.locate(Path::new(path));
        assert_eq!(
            at("/srv/media-films/Up (2009)/Up (2009).mkv"),
            Some((
                MediaPathId::new("films"),
                LibraryPath::new("Up (2009)/Up (2009).mkv")
            ))
        );
        assert_eq!(
            at("/srv/media/Up (2009)/Up.mkv").map(|(id, _)| id),
            Some(MediaPathId::new("media"))
        );
        assert_eq!(at("/movies/Up (2009)/Up.mkv"), None);
        assert_eq!(at("/srv/media/../etc/passwd"), None);
        assert_eq!(at("/srv/media"), None, "the media path itself is no file");
    }

    async fn with_store<T: Send + 'static>(
        f: impl FnOnce(&mut Connection) -> Result<T, StoreError> + Send + 'static,
    ) -> T {
        let dir = tempfile::tempdir().unwrap();
        bowerbird_wants::testing::store(&dir).call(f).await.unwrap()
    }

    fn film(name: &str, tmdb_id: u64, monitored: bool) -> SourceItem {
        SourceItem {
            kind: Kind::Film,
            name: name.into(),
            year: Some(1999),
            ids: ExternalIds {
                tmdb_id: Some(tmdb_id),
                ..ExternalIds::default()
            },
            monitored,
            show: None,
            files: Vec::new(),
            tags: vec!["4K Kids".into()],
            root_folder: None,
            folder: None,
            media_path_id: None,
            quality_profile: None,
        }
    }

    fn found(path: &str, episodes: &[(u32, u32)]) -> FoundFile {
        FoundFile {
            media_path_id: MediaPathId::new("media"),
            path: LibraryPath::new(path),
            bytes: 1000,
            episodes: episodes
                .iter()
                .map(|&(season, number)| PartNumber { season, number })
                .collect(),
            read: Some(FileRead::unread()),
            imported_at: None,
            told: Told::default(),
            tracker: None,
        }
    }

    /// Breaking Bad, every episode of two seasons monitored, S01E01 held.
    fn show() -> SourceItem {
        let seasons = (1..=2)
            .map(|number| SeasonMonitoring {
                number,
                monitored: true,
                episodes: (1..=2)
                    .map(|episode| EpisodeMonitoring {
                        number: episode,
                        monitored: true,
                        has_file: number == 1 && episode == 1,
                    })
                    .collect(),
            })
            .collect();
        SourceItem {
            kind: Kind::Show,
            name: "Breaking Bad".into(),
            year: Some(2008),
            ids: ExternalIds {
                tvdb_id: Some(81189),
                ..ExternalIds::default()
            },
            monitored: true,
            show: Some(ShowMonitoring {
                seasons,
                follow: true,
                ended: false,
            }),
            files: Vec::new(),
            tags: Vec::new(),
            root_folder: None,
            folder: None,
            media_path_id: None,
            quality_profile: None,
        }
    }

    fn run(connection: &mut Connection, items: &[(SourceItem, Vec<FoundFile>)]) -> ImportCounts {
        let mut total = ImportCounts::default();
        for (item, files) in items {
            let transaction = connection.transaction().unwrap();
            let profile_id = ProfileId::new("1080p-compressed");
            let brought =
                import_item(&transaction, item, files, &[], &profile_id, Some("local")).unwrap();
            transaction.commit().unwrap();
            total.add(&brought.counts);
        }
        total
    }

    #[tokio::test]
    async fn the_next_import_fills_what_a_held_files_name_does_not_say() {
        with_store(|connection| {
            use bowerbird_core::{Modifier, Quality, Resolution, Source};
            let remux = Quality {
                source: Some(Source::BluRay),
                resolution: Some(Resolution::P1080),
                modifier: Some(Modifier::Remux),
                ..Quality::default()
            };
            let rows = [
                (
                    "A (1999).mkv",
                    (Some(Source::BluRay), Some(Modifier::Remux)),
                ),
                (
                    "B.1999.1080p.BluRay-GRP.mkv",
                    (Some(Source::BluRay), Some(Modifier::Remux)),
                ),
                ("C.1999.1080p.WEB-DL-GRP.mkv", (Some(Source::WebDl), None)),
                ("Placed by a job.mkv", (None, None)),
            ];
            let items = |read: bool, told: Told| -> Vec<_> {
                (rows.iter().zip(1..))
                    .map(|((path, _), id)| {
                        let mut file = found(path, &[]);
                        file.told = told.clone();
                        file.read = file.read.filter(|_| read);
                        (film(&format!("Film {id}"), id, true), vec![file])
                    })
                    .collect()
            };
            run(connection, &items(true, Told::default()));
            connection.execute(
                "UPDATE media_file SET body = json_set(body, '$.release_name', 'Film.4-GRP')
                 WHERE path LIKE 'Placed%'",
                [],
            )?;
            let told = Told {
                quality: remux,
                grabbed: None,
            };
            run(connection, &items(false, told));
            for (path, expected) in rows {
                let media_path_id = MediaPathId::new("media");
                let held =
                    media_file::live_rows_at(connection, &media_path_id, &LibraryPath::new(path))?;
                let quality = held[0].quality;
                assert_eq!((quality.source, quality.modifier), expected, "{path}");
            }
            Ok(())
        })
        .await;
    }

    #[test]
    fn a_file_of_another_size_takes_nothing_from_the_source() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("film.mkv"), b"film").unwrap();
        let media_paths = media_paths(&[("films", dir.path().to_str().unwrap())]);
        let told = Told {
            quality: bowerbird_core::Quality {
                upscaled: true,
                ..Default::default()
            },
            grabbed: None,
        };
        for (bytes, taken) in [(Some(4), true), (None, true), (Some(5), false)] {
            let file = SourceFile {
                path: dir.path().join("film.mkv"),
                bytes,
                episodes: Vec::new(),
                cutoff_met: None,
                imported_at: None,
                told: told.clone(),
            };
            let located = find_files(&media_paths, &BTreeSet::new(), &[file]);
            assert_eq!(located.found[0].told == told, taken, "{bytes:?}");
        }
    }

    /// An import never brings a removed Title back, so it has no kept files to adopt:
    /// asking for it again is a person's call.
    #[tokio::test]
    async fn an_import_leaves_a_removed_title_removed() {
        with_store(|connection| {
            let item = film("Gull Harbour", 41, true);
            run(connection, &[(item.clone(), Vec::new())]);
            let title = want::find(connection, item.kind, &item.name, item.year, &item.ids)?;
            let title_id = title.unwrap().id;
            want::remove_title(connection, &title_id, "local")?;

            let file = found("Gull Harbour (1999)/Gull Harbour (1999).mkv", &[]);
            let again = run(connection, &[(item, vec![file])]);
            assert_eq!(again.skipped_by, BTreeMap::from([(SkipReason::Removed, 1)]));
            assert!(want::title(connection, &title_id)?.removed);
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn an_import_adds_once_and_a_second_run_changes_nothing() {
        with_store(|connection| {
            let matrix = film("The Matrix", 603, true);
            let gump = film("Forrest Gump", 13, false);
            let up = film("Up", 14160, true);
            let mut idless = film("Home Video", 1, true);
            idless.ids = ExternalIds::default();
            let items = vec![
                (
                    matrix,
                    vec![found("The Matrix (1999)/The Matrix (1999).mkv", &[])],
                ),
                (
                    gump,
                    vec![found("Forrest Gump (1994)/Forrest Gump.mkv", &[])],
                ),
                (up, Vec::new()),
                (idless, Vec::new()),
                (
                    show(),
                    vec![found("Breaking Bad (2008)/Season 01/S01E01.mkv", &[(1, 1)])],
                ),
            ];
            let first = run(connection, &items);
            assert_eq!(
                (
                    first.titles_added,
                    first.files_adopted,
                    first.wants_added,
                    first.locked,
                    first.skipped_by.values().sum::<u32>()
                ),
                (4, 3, 3, 1, 1),
                "{first:?}"
            );
            assert_eq!(first.tags_added, 3, "one tag each for the films: {first:?}");
            let wants = want::list(
                connection,
                None,
                None,
                want::WantSort::State,
                &bowerbird_wants::testing::served(),
                &want::Due::default(),
                0,
                u32::MAX,
                false,
            )?
            .wants;
            let named: Vec<&str> = wants.iter().map(|w| w.want.title.name.as_str()).collect();
            assert_eq!(named, ["The Matrix", "Up", "Breaking Bad"]);
            let matrix = want::find(
                connection,
                Kind::Film,
                "The Matrix",
                Some(1999),
                &ExternalIds::default(),
            )?
            .unwrap();
            assert_eq!(
                matrix.profile_id,
                Some(ProfileId::new("1080p-compressed")),
                "held and monitored: wanted"
            );
            assert!(matrix.tags.iter().any(|tag| tag.as_str() == "4k-kids"));
            let gump = want::find(
                connection,
                Kind::Film,
                "Forrest Gump",
                Some(1999),
                &ExternalIds::default(),
            )?
            .unwrap();
            assert!(gump.locked, "unmonitored and held: Locked");
            assert_eq!(gump.profile_id, matrix.profile_id, "under its profile");

            // A person takes the Tag off and gives The Matrix another Profile.
            tag::set(
                connection,
                &matrix.id,
                &Tag::new("4k-kids").unwrap(),
                TagOrigin::Removed,
            )?;
            want::set_title_in(
                connection,
                &matrix.id,
                &want::TitleChange {
                    profile_id: Some(ProfileId::new("any")),
                    ..want::TitleChange::default()
                },
            )?;
            let again = run(connection, &items);
            assert_eq!(
                again,
                ImportCounts {
                    files_known: 3,
                    skipped_by: BTreeMap::from([(SkipReason::NoIds, 1)]),
                    ..ImportCounts::default()
                },
                "nothing new"
            );
            let matrix = want::title(connection, &matrix.id)?;
            assert_eq!(
                matrix.profile_id,
                Some(ProfileId::new("any")),
                "a person's stands"
            );
            let kept = matrix.tags.iter().any(|tag| tag.as_str() == "4k-kids");
            assert!(!kept, "a removed tag stays removed");
            assert_eq!(
                want::list(
                    connection,
                    None,
                    None,
                    want::WantSort::State,
                    &bowerbird_wants::testing::served(),
                    &want::Due::default(),
                    0,
                    u32::MAX,
                    false,
                )?
                .wants
                .len(),
                3
            );
            Ok(())
        })
        .await;
    }

    const COPPER_STREET: u64 = 70_001;

    /// Sonarr's "Copper Street" (2009), season 1 of two episodes, both held.
    fn copper_street() -> SourceItem {
        let episodes = (1..=2)
            .map(|number| EpisodeMonitoring {
                number,
                monitored: true,
                has_file: true,
            })
            .collect();
        SourceItem {
            kind: Kind::Show,
            name: "Copper Street".into(),
            year: Some(2009),
            ids: ExternalIds {
                tvdb_id: Some(COPPER_STREET),
                ..ExternalIds::default()
            },
            monitored: true,
            show: Some(ShowMonitoring {
                seasons: vec![SeasonMonitoring {
                    number: 1,
                    monitored: true,
                    episodes,
                }],
                follow: false,
                ended: false,
            }),
            files: Vec::new(),
            tags: Vec::new(),
            root_folder: None,
            folder: None,
            media_path_id: None,
            quality_profile: None,
        }
    }

    const EPISODES: [&str; 2] = [
        "Copper Street US/Season 01/Copper.Street.S01E01.mkv",
        "Copper Street US/Season 01/Copper.Street.S01E02.mkv",
    ];

    fn copper_street_files() -> Vec<FoundFile> {
        vec![found(EPISODES[0], &[(1, 1)]), found(EPISODES[1], &[(1, 2)])]
    }

    /// What a scan adopts from the show folder: a Title by the folder's name, with no ids.
    fn scan(connection: &Connection, name: &str, episodes: &[(&str, u32)]) {
        let episodes: Vec<_> = (episodes.iter())
            .map(|&(path, number)| (path, PartNumber { season: 1, number }))
            .collect();
        scan_at(connection, name, &episodes);
    }

    fn scan_at(connection: &Connection, name: &str, episodes: &[(&str, PartNumber)]) {
        let show = media_file::FoundShow {
            folder: LibraryPath::new("Copper Street US"),
            numbering: Numbering::Seasons,
            name: name.into(),
            year: None,
            folder_ids: None,
            episodes: episodes
                .iter()
                .map(|&(path, part)| media_file::FoundEpisode {
                    path: LibraryPath::new(path),
                    bytes: 1000,
                    parts: vec![FileNumbering::Numbered(part)],
                    quality: Default::default(),
                    revision: Default::default(),
                })
                .collect(),
        };
        adopt_show(connection, show);
    }

    /// The Title the show's files name, or a new one, with the files.
    fn adopt_show(connection: &Connection, show: media_file::FoundShow) {
        let id = MediaPathId::new("media");
        let named = media_file::Joins::Named;
        let shows = vec![show.clone()];
        let scanned = media_file::adopt(connection, &id, Vec::new(), shows, named, &[]).unwrap();
        if scanned.found.is_empty() {
            return;
        }
        let (name, no_ids) = (&show.name, ExternalIds::default());
        let title = want::title_for(connection, Kind::Show, name, show.year, &no_ids);
        let (title_id, _) = title.unwrap().unwrap();
        let picked = media_file::Joins::Picked(&title_id);
        media_file::adopt(connection, &id, Vec::new(), vec![show], picked, &[]).unwrap();
    }

    fn titles(connection: &Connection) -> u32 {
        connection
            .query_row("SELECT count(*) FROM title", [], |row| row.get(0))
            .unwrap()
    }

    fn by_tvdb(connection: &Connection, tvdb_id: u64) -> Title {
        let ids = ExternalIds {
            tvdb_id: Some(tvdb_id),
            ..ExternalIds::default()
        };
        want::find(connection, Kind::Show, "-", None, &ids)
            .unwrap()
            .unwrap()
    }

    fn files_of(connection: &Connection, title_id: &TitleId) -> Vec<String> {
        let files = media_file::live_of_title(connection, title_id).unwrap();
        files.into_iter().map(|f| f.path.to_string()).collect()
    }

    #[tokio::test]
    async fn an_import_names_the_title_a_scan_made_for_its_files() {
        with_store(|connection| {
            scan(
                connection,
                "Copper Street US",
                &[(EPISODES[0], 1), (EPISODES[1], 2)],
            );
            let items = [(copper_street(), copper_street_files())];
            let first = run(connection, &items);
            assert_eq!(
                (first.titles_added, first.files_known, first.files_moved),
                (0, 2, 0),
                "{first:?}"
            );
            assert_eq!(titles(connection), 1);
            let title = by_tvdb(connection, COPPER_STREET);
            assert_eq!(
                (title.name.as_str(), title.year),
                ("Copper Street", Some(2009))
            );
            assert_eq!(files_of(connection, &title.id), EPISODES);
            assert_eq!(title.profile_id, Some(ProfileId::new("1080p-compressed")));

            let again = run(connection, &items);
            let unchanged = ImportCounts {
                files_known: 2,
                ..ImportCounts::default()
            };
            assert_eq!(again, unchanged, "a second run changes nothing");
            assert_eq!(want::title(connection, &title.id)?, title);
            Ok(())
        })
        .await;
    }

    /// A film the scan named by its folder, a year off from Radarr's: the scan's Title takes
    /// the ids rather than an empty second Title being made.
    #[tokio::test]
    async fn an_import_names_the_film_a_scan_could_not_match() {
        with_store(|connection| {
            let path = LibraryPath::new("The Lantern Keeper (2011)/Lantern.Keeper.2011.mkv");
            let (scanned, _) = want::title_for(
                connection,
                Kind::Film,
                "The Lantern Keeper",
                Some(2011),
                &ExternalIds::default(),
            )?
            .unwrap();
            let part_id = want::film_part(connection, &scanned)?;
            let media_path_id = MediaPathId::new("media");
            adopt_known(
                connection,
                &media_path_id,
                &path,
                1000,
                Kind::Film,
                &[part_id],
                Some(&FileRead::unread()),
            )?;
            let mut keeper = film("Lantern Keeper", 50_001, true);
            keeper.year = Some(2012);
            let items = [(keeper, vec![found(path.as_str(), &[])])];
            let counts = run(connection, &items);
            assert_eq!(
                (counts.titles_added, counts.files_known),
                (0, 1),
                "{counts:?}"
            );
            let title = want::title(connection, &scanned)?;
            assert_eq!(title.ids.tmdb_id, Some(50_001));
            assert_eq!(
                (title.name.as_str(), title.year),
                ("Lantern Keeper", Some(2012))
            );
            assert_eq!(titles(connection), 1);
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_scan_after_an_import_adds_to_the_imported_title() {
        with_store(|connection| {
            run(connection, &[(copper_street(), copper_street_files())]);
            let third = "Copper Street US/Season 01/Copper.Street.S01E03.mkv";
            scan(
                connection,
                "Copper Street US",
                &[(EPISODES[0], 1), (EPISODES[1], 2), (third, 3)],
            );
            assert_eq!(titles(connection), 1);
            let title = by_tvdb(connection, COPPER_STREET);
            assert_eq!(
                files_of(connection, &title.id),
                [EPISODES[0], EPISODES[1], third]
            );
            Ok(())
        })
        .await;
    }

    /// The scan matched the folder to another show: the import's ids win and the files
    /// move, said in one `title.file_matched`.
    #[tokio::test]
    async fn an_import_moves_files_a_scan_put_on_another_show() {
        with_store(|connection| {
            let wrong_ids = ExternalIds {
                tvdb_id: Some(99),
                ..ExternalIds::default()
            };
            let wrong = want::title_for(
                connection,
                Kind::Show,
                "Copper Street US",
                Some(1987),
                &wrong_ids,
            )?
            .unwrap()
            .0;
            scan(connection, "Copper Street US", &[(EPISODES[0], 1), (EPISODES[1], 2)]);
            assert_eq!(files_of(connection, &wrong), EPISODES, "the scan's wrong match");

            let items = [(copper_street(), copper_street_files())];
            let first = run(connection, &items);
            assert_eq!(
                (first.titles_added, first.files_moved, first.files_known),
                (1, 2, 0),
                "{first:?}"
            );
            let title = by_tvdb(connection, COPPER_STREET);
            assert_eq!(files_of(connection, &title.id), EPISODES);
            assert!(files_of(connection, &wrong).is_empty());
            let parts = want::parts(connection, &wrong)?;
            assert!(parts.iter().all(|part| part.state == PartState::Skipped));
            let changes: Vec<String> = connection
                .prepare("SELECT json_extract(payload, '$.change') FROM event WHERE name = 'title.file_matched'")?
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            assert_eq!(
                changes,
                ["2 files moved here from Copper Street US (1987) · tvdb 99"]
            );

            let again = run(connection, &items);
            let unchanged = ImportCounts {
                files_known: 2,
                ..ImportCounts::default()
            };
            assert_eq!(again, unchanged, "a second run changes nothing");
            Ok(())
        })
        .await;
    }

    /// The scan read a file's name as S01E01 on the right show; Sonarr says it is S01E02 (its
    /// scene numbering). What Sonarr says the file is wins.
    #[tokio::test]
    async fn sonarrs_episode_wins_over_the_scans_on_the_same_show() {
        with_store(|connection| {
            let items = [(copper_street(), Vec::new())];
            run(connection, &items);
            let title = by_tvdb(connection, COPPER_STREET);
            // The scan adopts the file onto the imported Title, read by its name as S01E01.
            let media_path_id = MediaPathId::new("media");
            let show = media_file::FoundShow {
                folder: LibraryPath::new("Copper Street US"),
                numbering: Numbering::Seasons,
                name: "Copper Street".into(),
                year: Some(2009),
                folder_ids: None,
                episodes: vec![media_file::FoundEpisode {
                    path: LibraryPath::new(EPISODES[0]),
                    bytes: 1000,
                    parts: vec![FileNumbering::Numbered(PartNumber {
                        season: 1,
                        number: 1,
                    })],
                    quality: Default::default(),
                    revision: Default::default(),
                }],
            };
            media_file::adopt(
                connection,
                &media_path_id,
                Vec::new(),
                vec![show],
                media_file::Joins::Picked(&title.id),
                &[],
            )
            .unwrap();
            assert_eq!(files_of(connection, &title.id), [EPISODES[0]]);

            // Sonarr says the file is S01E02.
            let items = [(copper_street(), vec![found(EPISODES[0], &[(1, 2)])])];
            let second = run(connection, &items);
            let files = media_file::live_of_title(connection, &title.id)?;
            let parts: Vec<(Option<u32>, Option<u32>)> = files
                .iter()
                .map(|file| {
                    let part = want::part(connection, &file.part_id).unwrap();
                    (part.season, part.number)
                })
                .collect();
            assert_eq!(parts, [(Some(1), Some(2))], "{second:?}");
            assert_eq!(
                changes(connection),
                ["1 file moved to the episode Sonarr names"]
            );
            let first = part_at(connection, &title.id, 1);
            assert_eq!(want::part(connection, &first)?.state, PartState::Skipped);

            let again = run(connection, &items);
            let unchanged = ImportCounts {
                files_known: 1,
                ..ImportCounts::default()
            };
            assert_eq!(again, unchanged, "a second run changes nothing");
            assert_eq!(changes(connection).len(), 1);
            Ok(())
        })
        .await;
    }

    /// The neighboring case: a double episode Sonarr names for E01 only is not given back to E02
    /// by the next scan.
    #[tokio::test]
    async fn a_rescan_keeps_sonarrs_word_on_a_double_episode() {
        with_store(|connection| {
            run(connection, &[(copper_street(), Vec::new())]);
            let title = by_tvdb(connection, COPPER_STREET);
            let double = "Copper Street US/Season 01/Copper.Street.S01E01E02.mkv";
            let scan = |connection: &Connection| {
                let show = media_file::FoundShow {
                    folder: LibraryPath::new("Copper Street US"),
                    numbering: Numbering::Seasons,
                    name: "Copper Street".into(),
                    year: Some(2009),
                    folder_ids: None,
                    episodes: vec![media_file::FoundEpisode {
                        path: LibraryPath::new(double),
                        bytes: 1000,
                        parts: [1, 2]
                            .map(|number| FileNumbering::Numbered(PartNumber { season: 1, number }))
                            .to_vec(),
                        quality: Default::default(),
                        revision: Default::default(),
                    }],
                };
                let media_path_id = MediaPathId::new("media");
                media_file::adopt(
                    connection,
                    &media_path_id,
                    Vec::new(),
                    vec![show],
                    media_file::Joins::Picked(&title.id),
                    &[],
                )
                .unwrap();
            };
            scan(connection);
            assert_eq!(
                held(connection, &title.id),
                [(double.into(), 1), (double.into(), 2)]
            );

            run(
                connection,
                &[(copper_street(), vec![found(double, &[(1, 1)])])],
            );
            scan(connection);
            assert_eq!(held(connection, &title.id), [(double.into(), 1)]);
            let second = part_at(connection, &title.id, 2);
            assert_eq!(want::part(connection, &second)?.state, PartState::Skipped);
            Ok(())
        })
        .await;
    }

    fn changes(connection: &Connection) -> Vec<String> {
        let sql = "SELECT json_extract(payload, '$.change') FROM event \
                   WHERE name = 'title.file_matched' ORDER BY seq";
        let mut statement = connection.prepare(sql).unwrap();
        let rows = statement.query_map([], |row| row.get(0)).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    }

    fn part_at(connection: &Connection, title_id: &TitleId, number: u32) -> PartId {
        let at = FileNumbering::Numbered(PartNumber { season: 1, number });
        want::show_part(connection, title_id, &at).unwrap()
    }

    /// Each file with the season-1 episode its live rows hold.
    fn held(connection: &Connection, title_id: &TitleId) -> Vec<(String, u32)> {
        let files = media_file::live_of_title(connection, title_id).unwrap();
        let mut held: Vec<(String, u32)> = files
            .iter()
            .map(|file| {
                let part = want::part(connection, &file.part_id).unwrap();
                (file.path.to_string(), part.number.unwrap())
            })
            .collect();
        held.sort();
        held
    }

    /// The scan read the names one way, Sonarr's numbering swaps them: each file goes to the
    /// episode Sonarr names, and neither a second import nor a scan after it moves them back.
    #[tokio::test]
    async fn two_files_the_scan_read_swapped_take_sonarrs_episodes() {
        with_store(|connection| {
            run(connection, &[(copper_street(), Vec::new())]);
            let title = by_tvdb(connection, COPPER_STREET);
            ended(connection, &title.id)?;
            scan(
                connection,
                "Copper Street",
                &[(EPISODES[0], 1), (EPISODES[1], 2)],
            );

            let sonarr = vec![found(EPISODES[0], &[(1, 2)]), found(EPISODES[1], &[(1, 1)])];
            let items = [(copper_street(), sonarr)];
            let first = run(connection, &items);
            assert_eq!(first.files_moved, 2, "{first:?}");
            let swapped = [(EPISODES[0].to_owned(), 2), (EPISODES[1].to_owned(), 1)];
            assert_eq!(held(connection, &title.id), swapped);
            assert_eq!(
                changes(connection),
                ["2 files moved to the episodes Sonarr names"]
            );

            let again = run(connection, &items);
            assert_eq!(again.files_known, 2, "{again:?}");
            scan(
                connection,
                "Copper Street",
                &[(EPISODES[0], 1), (EPISODES[1], 2)],
            );
            assert_eq!(
                held(connection, &title.id),
                swapped,
                "a later scan keeps them"
            );
            assert_eq!(changes(connection).len(), 1);
            Ok(())
        })
        .await;
    }

    /// Sonarr monitors only season 1, and the scan read S01E02's file as S02E01: once the file
    /// is on S01E02, the Want is done.
    #[tokio::test]
    async fn a_want_the_move_completes_is_done() {
        with_store(|connection| {
            let mut item = copper_street();
            item.show.as_mut().unwrap().seasons.push(SeasonMonitoring {
                number: 2,
                monitored: false,
                episodes: Vec::new(),
            });
            run(connection, &[(item.clone(), Vec::new())]);
            let title = by_tvdb(connection, COPPER_STREET);
            ended(connection, &title.id)?;
            let at = |season, number| PartNumber { season, number };
            scan_at(
                connection,
                "Copper Street",
                &[(EPISODES[0], at(1, 1)), (EPISODES[1], at(2, 1))],
            );
            assert_eq!(state(connection, &title.id), WantState::Missing);

            run(connection, &[(item, copper_street_files())]);
            assert_eq!(state(connection, &title.id), WantState::Available);
            let fulfilled: u32 = connection.query_row(
                "SELECT count(*) FROM event WHERE name = 'title.completed'",
                [],
                |row| row.get(0),
            )?;
            assert_eq!(fulfilled, 1);
            Ok(())
        })
        .await;
    }

    /// The episode the scan wrongly held, which Sonarr has no file of, reads missing.
    #[tokio::test]
    async fn the_episode_a_scan_wrongly_held_reads_missing() {
        with_store(|connection| {
            let mut item = copper_street();
            item.show.as_mut().unwrap().seasons[0].episodes[0].has_file = false;
            run(connection, &[(item.clone(), Vec::new())]);
            let title = by_tvdb(connection, COPPER_STREET);
            ended(connection, &title.id)?;
            scan(connection, "Copper Street", &[(EPISODES[0], 1)]);

            run(connection, &[(item, vec![found(EPISODES[0], &[(1, 2)])])]);
            let state_of = |number| {
                let part = part_at(connection, &title.id, number);
                want::part(connection, &part).unwrap().state
            };
            assert_eq!(state_of(1), PartState::Missing);
            assert_eq!(state_of(2), PartState::Available);
            Ok(())
        })
        .await;
    }

    const ANIME: [&str; 2] = [
        "Copper Street US/Copper Street - 02.mkv",
        "Copper Street US/Copper Street - 02 v2.mkv",
    ];

    /// A scan of an unmatched show reads each file's bare number as its Absolute number.
    fn scan_anime(connection: &Connection, paths: &[&str]) -> TitleId {
        let show = media_file::FoundShow {
            folder: LibraryPath::new("Copper Street US"),
            numbering: Numbering::Absolute,
            name: "Copper Street US".into(),
            year: None,
            folder_ids: None,
            episodes: paths
                .iter()
                .map(|path| media_file::FoundEpisode {
                    path: LibraryPath::new(*path),
                    bytes: 1000,
                    parts: vec![FileNumbering::Absolute(2)],
                    quality: Default::default(),
                    revision: Default::default(),
                })
                .collect(),
        };
        adopt_show(connection, show);
        let path = LibraryPath::new(paths[0]);
        media_file::titles_at(connection, &MediaPathId::new("media"), &path)
            .unwrap()
            .remove(0)
    }

    /// Each Part of the Title by season, number and state.
    fn parts_of(connection: &Connection, title_id: &TitleId) -> Vec<(Option<u32>, u32, PartState)> {
        let parts = want::parts(connection, title_id).unwrap();
        let mut parts: Vec<_> = parts
            .into_iter()
            .map(|part| (part.season, part.number.unwrap(), part.state))
            .collect();
        parts.sort_by_key(|&(season, number, _)| (season, number));
        parts
    }

    /// Sonarr only monitors S01E02.
    fn second_only() -> SourceItem {
        let mut item = copper_street();
        let show = item.show.as_mut().unwrap();
        show.seasons[0].episodes[0].has_file = false;
        item
    }

    /// A scan put an anime file on a seasonless Part by its bare number; Sonarr names it
    /// S01E02. The seasonless Part, a scan's guess left with nothing, goes: no stray episode
    /// stays after the match.
    #[tokio::test]
    async fn a_move_leaves_no_empty_seasonless_part() {
        with_store(|connection| {
            let title_id = scan_anime(connection, &ANIME[..1]);
            assert_eq!(
                parts_of(connection, &title_id),
                [(None, 2, PartState::Available)]
            );

            let items = [(second_only(), vec![found(ANIME[0], &[(1, 2)])])];
            let first = run(connection, &items);
            assert_eq!(first.files_moved, 1, "{first:?}");
            assert_eq!(
                parts_of(connection, &title_id),
                [(Some(1), 2, PartState::Available)]
            );

            ended(connection, &title_id)?;
            let parts = parts_of(connection, &title_id);
            assert_eq!(
                parts,
                [
                    (Some(1), 1, PartState::Missing),
                    (Some(1), 2, PartState::Available),
                    (Some(2), 1, PartState::Missing),
                ]
            );
            let counts = want::PartCounts::of(
                &want::parts(connection, &title_id)?,
                &std::collections::HashSet::new(),
                None,
                "2026-12-14",
            );
            assert_eq!((counts.parts_out, counts.parts_available), (3, 1));
            assert_eq!(state(connection, &title_id), WantState::Missing);
            Ok(())
        })
        .await;
    }

    /// A seasonless Part holds two files of the same bare number; Sonarr names one. The
    /// Part still holds the other, so it stays, `available`. A scan records only the first,
    /// so the second is a record from before that.
    #[tokio::test]
    async fn a_seasonless_part_that_still_holds_a_file_stays() {
        with_store(|connection| {
            let title_id = scan_anime(connection, &ANIME[..1]);
            let part = want::parts(connection, &title_id)?.remove(0);
            media_file::record(
                connection,
                &media_file::NewMediaFile {
                    part_id: part.id,
                    media_path_id: MediaPathId::new("media"),
                    path: LibraryPath::new(ANIME[1]),
                    bytes: 1000,
                    quality: Default::default(),
                    revision: Default::default(),
                    resolution: Err(bowerbird_core::plugin::Unchecked::Unreadable),
                    unchecked: None,
                    judged_bytes: None,
                    header: Default::default(),
                    tracks: None,
                    piece: None,
                },
            )?;
            let items = [(second_only(), vec![found(ANIME[0], &[(1, 2)])])];
            run(connection, &items);
            assert_eq!(
                parts_of(connection, &title_id),
                [
                    (None, 2, PartState::Available),
                    (Some(1), 2, PartState::Available),
                ]
            );
            assert_eq!(files_of(connection, &title_id), [ANIME[1], ANIME[0]]);
            Ok(())
        })
        .await;
    }

    /// A person said which episode one file is and which show another is: the import
    /// leaves both where they put them.
    #[tokio::test]
    async fn an_import_leaves_a_file_a_person_placed_by_hand() {
        with_store(|connection| {
            run(connection, &[(copper_street(), Vec::new())]);
            let title = by_tvdb(connection, COPPER_STREET);
            let wrong_ids = ExternalIds {
                tvdb_id: Some(99),
                ..ExternalIds::default()
            };
            let other = want::title_for(connection, Kind::Show, "Copper Lane", None, &wrong_ids)?
                .unwrap()
                .0;
            let by_hand = |title_id: &TitleId, path: &str| {
                let new = media_file::NewMediaFile {
                    part_id: part_at(connection, title_id, 1),
                    media_path_id: MediaPathId::new("media"),
                    path: LibraryPath::new(path),
                    bytes: 1000,
                    quality: Default::default(),
                    revision: Default::default(),
                    resolution: Err(bowerbird_core::plugin::Unchecked::Unreadable),
                    unchecked: None,
                    judged_bytes: None,
                    header: Default::default(),
                    tracks: None,
                    piece: None,
                };
                media_file::record_by_hand(connection, &new).unwrap();
            };
            by_hand(&title.id, EPISODES[0]);
            by_hand(&other, EPISODES[1]);

            let sonarr = vec![found(EPISODES[0], &[(1, 2)]), found(EPISODES[1], &[(1, 2)])];
            let counts = run(connection, &[(copper_street(), sonarr)]);
            assert_eq!(
                (counts.files_known, counts.files_moved),
                (2, 0),
                "{counts:?}"
            );
            assert_eq!(held(connection, &title.id), [(EPISODES[0].to_owned(), 1)]);
            assert_eq!(held(connection, &other), [(EPISODES[1].to_owned(), 1)]);
            assert!(changes(connection).is_empty());
            Ok(())
        })
        .await;
    }

    /// Copper Street ended after S01E01, S01E02 and S02E01; the import holds season 1.
    fn ended(connection: &mut Connection, title_id: &TitleId) -> Result<(), StoreError> {
        use bowerbird_core::plugin::{PartMetadata, ReleaseDates, ShowStatus, TitleMetadata};
        let episode = |season, number| PartMetadata {
            season: Some(season),
            number: Some(number),
            release_dates: ReleaseDates {
                air: Some("2010-03-01".into()),
                ..ReleaseDates::default()
            },
            ..PartMetadata::default()
        };
        let metadata = TitleMetadata {
            ids: copper_street().ids,
            parts: vec![episode(1, 1), episode(1, 2), episode(2, 1)],
            status: Some(ShowStatus::Ended),
            ..TitleMetadata::new(Kind::Show, "Copper Street", Some(2009))
        };
        let held = want::of_title(connection, title_id)?.unwrap();
        let bus = bowerbird_core::EventBus::default();
        want::match_title(
            connection,
            &bus,
            &held.id,
            &metadata,
            None,
            "2026-12-14",
            bowerbird_core::date::now_seconds(),
            &want::adopts_nothing(),
            None,
        )?;
        Ok(())
    }

    fn state(connection: &Connection, title_id: &TitleId) -> WantState {
        want::of_title(connection, title_id).unwrap().unwrap().state
    }

    /// A done Want widens to what the source monitors and reopens; a canceled one stays
    /// canceled.
    #[tokio::test]
    async fn an_import_widens_a_done_want_and_leaves_a_canceled_one() {
        with_store(|connection| {
            let mut item = copper_street();
            let show = item.show.as_mut().unwrap();
            show.seasons.push(SeasonMonitoring {
                number: 2,
                monitored: false,
                episodes: vec![EpisodeMonitoring {
                    number: 1,
                    monitored: false,
                    has_file: false,
                }],
            });
            run(connection, &[(item.clone(), copper_street_files())]);
            let title = by_tvdb(connection, COPPER_STREET);
            ended(connection, &title.id)?;
            assert_eq!(state(connection, &title.id), WantState::Available);

            let show = item.show.as_mut().unwrap();
            show.seasons[1].monitored = true;
            show.seasons[1].episodes[0].monitored = true;
            let items = [(item, copper_street_files())];
            let again = run(connection, &items);
            assert_eq!(again.wants_added, 0, "the same want");
            assert_eq!(state(connection, &title.id), WantState::Missing, "reopened");

            let held = want::of_title(connection, &title.id)?.unwrap();
            let bus = bowerbird_core::EventBus::default();
            want::cancel(connection, &bus, &held.id, "local")?;
            run(connection, &items);
            assert_eq!(state(connection, &title.id), WantState::Canceled);
            Ok(())
        })
        .await;
    }

    /// Copper Street as Sonarr's "future episodes only": no episode monitored, new ones are.
    fn new_episodes_only(ended: bool) -> SourceItem {
        let mut item = copper_street();
        let show = item.show.as_mut().unwrap();
        for episode in &mut show.seasons[0].episodes {
            episode.monitored = false;
        }
        show.follow = true;
        show.ended = ended;
        item
    }

    /// No new episode will come, so nothing is asked and nothing is made.
    #[tokio::test]
    async fn an_ended_show_asking_only_new_episodes_with_no_file_is_skipped() {
        with_store(|connection| {
            let item = new_episodes_only(true);
            let counts = run(connection, &[(item.clone(), Vec::new())]);
            assert_eq!(
                (counts.titles_added, counts.wants_added, &counts.skipped_by),
                (0, 0, &BTreeMap::from([(SkipReason::Ended, 1)])),
                "{counts:?}"
            );
            let title = want::find(connection, item.kind, &item.name, item.year, &item.ids)?;
            assert!(title.is_none());
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn an_ended_show_asking_nothing_reads_nothing_wanted() {
        with_store(|connection| {
            let mut item = new_episodes_only(true);
            item.show.as_mut().unwrap().follow = false;
            let counts = run(connection, &[(item, Vec::new())]);
            assert_eq!(
                counts.skipped_by,
                BTreeMap::from([(SkipReason::NothingWanted, 1)])
            );
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn an_ended_show_asking_only_new_episodes_holding_files_reads_done() {
        with_store(|connection| {
            let counts = run(
                connection,
                &[(new_episodes_only(true), copper_street_files())],
            );
            assert_eq!(
                (counts.wants_added, counts.files_adopted),
                (1, 2),
                "{counts:?}"
            );
            let title = by_tvdb(connection, COPPER_STREET);
            ended(connection, &title.id)?;
            assert_eq!(state(connection, &title.id), WantState::Available);
            Ok(())
        })
        .await;
    }

    /// A show still running may return, so its new episodes are asked for.
    #[tokio::test]
    async fn a_running_show_asking_only_new_episodes_with_no_file_is_imported() {
        with_store(|connection| {
            let counts = run(connection, &[(new_episodes_only(false), Vec::new())]);
            assert_eq!(
                (counts.titles_added, counts.wants_added),
                (1, 1),
                "{counts:?}"
            );
            assert!(counts.skipped_by.is_empty());
            Ok(())
        })
        .await;
    }

    /// The Title a scan made for Copper Street's two episodes.
    fn scanned(connection: &Connection) -> Result<TitleId, StoreError> {
        scan(
            connection,
            "Copper Street US",
            &[(EPISODES[0], 1), (EPISODES[1], 2)],
        );
        let media_path_id = MediaPathId::new("media");
        let path = LibraryPath::new(EPISODES[0]);
        Ok(media_file::titles_at(connection, &media_path_id, &path)?.remove(0))
    }

    /// A person set a show a scan adopted Locked; Sonarr monitors it. The
    /// import leaves the person's choice as it is.
    #[tokio::test]
    async fn an_import_keeps_a_persons_locked() {
        with_store(|connection| {
            let title_id = scanned(connection)?;
            let change = want::TitleChange {
                locked: Some(true),
                ..want::TitleChange::default()
            };
            want::set_title_in(connection, &title_id, &change)?;
            let items = [(copper_street(), copper_street_files())];
            let first = run(connection, &items);
            let title = want::title(connection, &title_id)?;
            let held = want::of_title(connection, &title_id)?;
            assert!(
                title.locked && held.is_none(),
                "locked {} profile {:?} want {:?} {first:?}",
                title.locked,
                title.profile_id,
                held.map(|w| w.state)
            );
            assert_eq!(
                (first.wants_added, first.files_known, &first.skipped_by),
                (0, 2, &BTreeMap::from([(SkipReason::Locked, 1)])),
                "{first:?}"
            );
            assert_eq!(title.ids.tvdb_id, Some(COPPER_STREET), "still named");
            let again = run(connection, &items);
            assert_eq!(again.wants_added, 0, "{again:?}");
            assert!(want::title(connection, &title_id)?.locked);
            Ok(())
        })
        .await;
    }

    /// A held film the first import set Locked, which the source then monitors: it is asked
    /// for, and its file stays the one it has.
    #[tokio::test]
    async fn an_import_keeps_its_own_locked_when_the_source_starts_to_monitor() {
        with_store(|connection| {
            let file = || vec![found("Gull Harbour (1999)/Gull Harbour (1999).mkv", &[])];
            let item = film("Gull Harbour", 41, false);
            run(connection, &[(item.clone(), file())]);
            let title = want::find(connection, item.kind, &item.name, item.year, &item.ids)?;
            let title = title.unwrap();
            assert!(title.locked, "unmonitored and held");

            let monitored = film("Gull Harbour", 41, true);
            let again = run(connection, &[(monitored, file())]);
            assert_eq!(
                (again.wants_added, &again.skipped_by),
                (1, &BTreeMap::new()),
                "{again:?}"
            );
            assert!(want::title(connection, &title.id)?.locked);
            Ok(())
        })
        .await;
    }

    /// A scan adopted a show Sonarr monitors and holds whole. An Import runs while its
    /// Media path is not mounted, so nothing is asked for. It must not lock the show: once the Media path is back, the next Import gives it its Want (8.16).
    #[tokio::test]
    async fn an_import_while_unmounted_does_not_set_a_monitored_show_never_to_upgrade() {
        with_store(|connection| {
            scan(
                connection,
                "Copper Street",
                &[(EPISODES[0], 1), (EPISODES[1], 2)],
            );
            let mut item = copper_street();
            item.files = EPISODES
                .iter()
                .zip(1..)
                .map(|(path, number)| SourceFile {
                    path: PathBuf::from("/media").join(path),
                    bytes: None,
                    episodes: vec![PartNumber { season: 1, number }],
                    cutoff_met: None,
                    imported_at: None,
                    told: Default::default(),
                })
                .collect();
            let profile_id = ProfileId::new("1080p-compressed");
            let transaction = connection.transaction()?;
            let absent = import_item(&transaction, &item, &[], &item.files, &profile_id, None)?;
            transaction.commit()?;
            let title = want::find(
                connection,
                Kind::Show,
                "Copper Street",
                Some(2009),
                &item.ids,
            )?
            .expect("the scan's title");
            assert!(!title.locked, "unmounted: {:?}", absent.counts);

            let back = run(connection, &[(item, copper_street_files())]);
            assert!(
                want::of_title(connection, &title.id)?.is_some(),
                "back: {back:?}"
            );
            Ok(())
        })
        .await;
    }

    /// A scan adopted a film Radarr monitors, and its file was deleted before a scan noticed.
    /// The Import finds nothing, but Radarr still wants the film: no Locked.
    #[tokio::test]
    async fn an_import_that_finds_no_file_does_not_set_a_monitored_film_never_to_upgrade() {
        with_store(|connection| {
            let path = "Gull Harbour (1999)/Gull Harbour (1999).mkv";
            let film_found = media_file::FoundFilm {
                path: LibraryPath::new(path),
                bytes: 1000,
                pieces: None,
                film: bowerbird_library::Identified {
                    name: "Gull Harbour".into(),
                    year: 1999,
                    parsed: Default::default(),
                },
                ids: ExternalIds::default(),
                folder_ids: None,
            };
            let media_path_id = MediaPathId::new("media");
            let no_ids = ExternalIds::default();
            let (title_id, _) =
                want::title_for(connection, Kind::Film, "Gull Harbour", Some(1999), &no_ids)?
                    .expect("not removed");
            media_file::adopt(
                connection,
                &media_path_id,
                vec![film_found],
                Vec::new(),
                media_file::Joins::Picked(&title_id),
                &[],
            )?;
            let mut item = film("Gull Harbour", 41, true);
            item.files = vec![SourceFile {
                path: PathBuf::from("/media").join(path),
                bytes: None,
                episodes: Vec::new(),
                cutoff_met: None,
                imported_at: None,
                told: Default::default(),
            }];
            let counts = run(connection, &[(item.clone(), Vec::new())]);
            let title = want::find(connection, item.kind, &item.name, item.year, &item.ids)?
                .expect("the scan's title");
            assert!(!title.locked, "{counts:?}");
            Ok(())
        })
        .await;
    }

    /// 8.20: a held show is Locked only when the source monitors nothing of it. One monitored in
    /// part asks for its whole monitored seasons, and stays unlocked even when it has none.
    #[tokio::test]
    async fn a_held_show_is_locked_only_when_the_source_monitors_nothing_of_it() {
        // Each season's episodes, monitored or not; season 1 is held.
        let cases = [
            ("the show is off", false, [[true; 2]; 2], true, None),
            ("no episode", true, [[false; 2]; 2], true, None),
            ("season 2", true, [[false; 2], [true; 2]], false, Some(2)),
            (
                "one episode",
                true,
                [[true, false], [false; 2]],
                false,
                None,
            ),
        ];
        for (monitors, monitored, seasons, locked, asked) in cases {
            with_store(move |connection| {
                let mut item = copper_street();
                item.monitored = monitored;
                item.show.as_mut().expect("a show").seasons = (1..)
                    .zip(seasons)
                    .map(|(number, episodes)| SeasonMonitoring {
                        number,
                        monitored: episodes.contains(&true),
                        episodes: (1..)
                            .zip(episodes)
                            .map(|(episode, monitored)| EpisodeMonitoring {
                                number: episode,
                                monitored,
                                has_file: number == 1,
                            })
                            .collect(),
                    })
                    .collect();
                run(connection, &[(item, copper_street_files())]);
                let title = by_tvdb(connection, COPPER_STREET);
                assert_eq!(title.locked, locked, "{monitors}");
                assert!(title.profile_id.is_some(), "{monitors}");
                let scope = want::of_title(connection, &title.id)?.map(|want| want.scope);
                let asked = asked.map(|asked| Scope::seasons([asked].into(), false));
                assert_eq!(scope, asked, "{monitors}");
                Ok(())
            })
            .await;
        }
    }

    /// A person gave a show a scan adopted another Profile: the import's Want takes it.
    #[tokio::test]
    async fn an_import_keeps_a_profile_a_person_gave_a_scanned_title() {
        with_store(|connection| {
            let title_id = scanned(connection)?;
            let change = want::TitleChange {
                profile_id: Some(ProfileId::new("any")),
                ..want::TitleChange::default()
            };
            want::set_title_in(connection, &title_id, &change)?;
            let first = run(connection, &[(copper_street(), copper_street_files())]);
            assert_eq!(first.wants_added, 1, "{first:?}");
            let title = want::title(connection, &title_id)?;
            assert_eq!(title.profile_id, Some(ProfileId::new("any")));
            assert!(want::of_title(connection, &title_id)?.is_some());
            Ok(())
        })
        .await;
    }

    /// A person canceled the Want of a show a scan adopted: it stays canceled.
    #[tokio::test]
    async fn an_import_keeps_a_cancel_on_a_scanned_title() {
        with_store(|connection| {
            let title_id = scanned(connection)?;
            let new = want::NewWant {
                kind: Kind::Show,
                name: "Copper Street US".into(),
                year: None,
                ids: ExternalIds::default(),
                scope: Scope::default(),
                profile_id: ProfileId::new("any"),
            };
            let adopts = want::adopts_nothing();
            let (want_id, _) = want::add_in(
                connection,
                new,
                Some(title_id.clone()),
                &want::Picked::default(),
                &adopts,
                None,
            )?;
            let bus = bowerbird_core::EventBus::default();
            want::cancel(connection, &bus, &want_id, "local")?;
            let first = run(connection, &[(copper_street(), copper_street_files())]);
            assert_eq!(first.wants_added, 0, "{first:?}");
            assert_eq!(state(connection, &title_id), WantState::Canceled);
            Ok(())
        })
        .await;
    }

    /// A person took a Tag off a show a scan adopted: the import does not put it back.
    #[tokio::test]
    async fn an_import_keeps_a_tag_removed_from_a_scanned_title() {
        with_store(|connection| {
            let title_id = scanned(connection)?;
            let kids = Tag::new("kids").unwrap();
            tag::set(connection, &title_id, &kids, TagOrigin::Removed)?;
            let mut item = copper_street();
            item.tags = vec!["kids".into(), "drama".into()];
            let first = run(connection, &[(item, copper_street_files())]);
            assert_eq!(first.tags_added, 1, "{first:?}");
            let title = want::title(connection, &title_id)?;
            let tags: Vec<&str> = title.tags.iter().map(Tag::as_str).collect();
            assert!(
                tags.contains(&"drama") && !tags.contains(&"kids"),
                "{tags:?}"
            );
            Ok(())
        })
        .await;
    }

    /// A person removed a show a scan adopted; Sonarr monitors it. The import brings no
    /// second Title for its files and asks for nothing.
    #[tokio::test]
    async fn an_import_leaves_a_removed_scanned_title_removed() {
        with_store(|connection| {
            let title_id = scanned(connection)?;
            want::remove_title(connection, &title_id, "local")?;
            let first = run(connection, &[(copper_street(), copper_street_files())]);
            assert_eq!((first.titles_added, first.wants_added), (0, 0), "{first:?}");
            assert_eq!(titles(connection), 1);
            assert!(want::title(connection, &title_id)?.removed);
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn each_skip_says_why() {
        with_store(|connection| {
            let mut idless = film("Paper Lanterns", 1, true);
            idless.ids = ExternalIds::default();
            let unmonitored = film("Quiet Harbour", 2, false);
            let mut elsewhere = film("Far Shore", 3, true);
            elsewhere.files = vec![SourceFile {
                path: PathBuf::from("/elsewhere/Far Shore.mkv"),
                bytes: None,
                episodes: Vec::new(),
                cutoff_met: None,
                imported_at: None,
                told: Default::default(),
            }];
            // Not on disk under a mounted Media path: missing, not elsewhere.
            let mut gone = film("Low Tide", 4, false);
            gone.files = vec![SourceFile {
                path: PathBuf::from("/srv/media/Low Tide.mkv"),
                bytes: None,
                episodes: Vec::new(),
                cutoff_met: None,
                imported_at: None,
                told: Default::default(),
            }];
            let left_out = elsewhere.files.clone();
            let items = [
                (idless, Vec::new()),
                (unmonitored, Vec::new()),
                (elsewhere, left_out),
                (gone, Vec::new()),
            ];
            let mut counts = ImportCounts::default();
            for (item, left_out) in &items {
                let profile_id = ProfileId::new("1080p-compressed");
                let brought = import_item(connection, item, &[], left_out, &profile_id, None)?;
                counts.add(&brought.counts);
            }
            assert_eq!(
                counts.skipped_by,
                BTreeMap::from([
                    (SkipReason::NoIds, 1),
                    (SkipReason::FilesElsewhere, 1),
                    (SkipReason::Unmonitored, 2),
                ])
            );
            Ok(())
        })
        .await;
    }

    /// One run of `item`, held at `path`, under `1080p-compressed`.
    fn run_held(
        connection: &mut Connection,
        item: &SourceItem,
        path: &str,
    ) -> Result<(Title, ImportCounts), StoreError> {
        let transaction = connection.transaction()?;
        let profile_id = ProfileId::new("1080p-compressed");
        let files = [found(path, &[])];
        let brought = import_item(&transaction, item, &files, &[], &profile_id, None)?;
        transaction.commit()?;
        let title = want::find(connection, item.kind, &item.name, item.year, &item.ids)?;
        Ok((title.expect("imported"), brought.counts))
    }

    const TIDE_MILL: &str = "Tide Mill (1999)/Tide Mill (1999).mkv";

    /// Locked beside a Profile stands at every run, whether an older build's import set it or
    /// a person did; so does a person's off.
    #[tokio::test]
    async fn an_import_changes_no_locked_beside_a_profile() {
        with_store(|connection| {
            let item = film("Tide Mill", 77, true);
            let (title, _) = run_held(connection, &item, TIDE_MILL)?;
            assert!(!title.locked, "comes in unlocked");
            want::set_locked_in(connection, &title.id, true)?;
            let (title, counts) = run_held(connection, &item, TIDE_MILL)?;
            assert!(title.locked, "an older import's: {counts:?}");
            for locked in [true, false] {
                let change = want::TitleChange {
                    locked: Some(locked),
                    ..want::TitleChange::default()
                };
                want::set_title_in(connection, &title.id, &change)?;
                let (title, counts) = run_held(connection, &item, TIDE_MILL)?;
                assert_eq!(title.locked, locked, "a person's: {counts:?}");
                assert_eq!(title.profile_id, Some(ProfileId::new("1080p-compressed")));
            }
            assert_eq!(changes(connection), Vec::<String>::new());
            Ok(())
        })
        .await;
    }

    /// An unmonitored held film the import set Locked; the person turns it
    /// off, and the next import leaves it off.
    #[tokio::test]
    async fn a_persons_off_stands_for_an_unmonitored_held_film() {
        with_store(|connection| {
            let file = || vec![found("Gull Harbour (1999)/Gull Harbour (1999).mkv", &[])];
            let item = film("Gull Harbour", 41, false);
            run(connection, &[(item.clone(), file())]);
            let title = want::find(connection, item.kind, &item.name, item.year, &item.ids)?;
            let title = title.unwrap();
            assert!(title.locked, "unmonitored and held");
            let change = want::TitleChange {
                locked: Some(false),
                ..want::TitleChange::default()
            };
            want::set_title_in(connection, &title.id, &change)?;
            run(connection, &[(item, file())]);
            assert!(!want::title(connection, &title.id)?.locked);
            Ok(())
        })
        .await;
    }
}

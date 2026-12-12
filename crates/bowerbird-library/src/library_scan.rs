use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Instant;

use bowerbird_core::id::RootId;
use bowerbird_core::plugin::Parser;
use bowerbird_core::{
    CallContext, ConfigKind, ErrorKind, Event, EventBus, Kind, Library, NoInput, Operation,
    OperationError, ParsedRelease,
};
use bowerbird_parser::SeriesParser;
use bowerbird_store::{Store, StoreError, event_log};
use regex::Regex;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::episode_matcher::EpisodeMatcher;
use crate::film_matcher::{
    FilmMatcher, Unmatchable, is_disc_file, is_disc_folder, is_video, named_folder, regex,
};
use crate::media_file::{self, Adopted, Adoption, FoundEpisode, FoundFilm, FoundShow, LibraryPath};
use crate::placement_script::PlacementScript;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LibraryScanInput {
    /// Scan only this Root. Default: every Root.
    #[serde(default)]
    pub root_id: Option<RootId>,
    /// Mark files gone even when more are missing than `max_gone_percent`, or a Root is
    /// empty. Check the Roots are mounted first.
    #[serde(default)]
    pub confirm_gone: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct LibraryScanOutput {
    pub roots: BTreeMap<RootId, RootScan>,
}

/// What a scan found in one Root.
#[derive(Debug, Serialize, JsonSchema)]
pub struct RootScan {
    /// One per Part: a multi-episode file is listed once for each episode it holds. A
    /// file marked gone that is back is listed again.
    pub adopted: Vec<Adopted>,
    /// Files already recorded by an earlier scan or placement.
    pub known: u32,
    pub unmatched: Vec<Unmatched>,
    /// Media files missing from disk, now marked gone. A Part left without a file is
    /// `missing` again, unless `skipped`.
    pub gone: Vec<LibraryPath>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Unmatched {
    pub path: LibraryPath,
    pub reason: Unmatchable,
}

pub struct LibraryScan {
    pub(crate) store: Store,
    pub(crate) bus: EventBus,
    pub(crate) placement: PlacementScript,
}

impl Operation for LibraryScan {
    const NAME: &'static str = "library_scan";
    const DESCRIPTION: &'static str = "Adopt the films and episodes already in the \
        Library's Roots: tell film folders from show folders, match each to a Title \
        (creating it if none matches), record its video files as media files and mark their \
        Parts available. An episode's season and number come from its file name or season \
        folder. Never changes files on disk. Safe to rerun; files recorded before are \
        counted as known. Lists what it could not match and why. Recorded files missing from \
        disk are marked gone and their Parts are missing again; it refuses instead, \
        changing nothing in that Root, when the Root is empty or more than max_gone_percent \
        are missing, unless confirm_gone is set.";
    type Input = LibraryScanInput;
    type Output = LibraryScanOutput;

    async fn call(
        &self,
        _: CallContext,
        input: LibraryScanInput,
    ) -> Result<LibraryScanOutput, OperationError> {
        let Some(library) = self.placement.library() else {
            return Err(no_library());
        };
        let roots: Vec<(RootId, PathBuf)> = match &input.root_id {
            Some(id) => {
                let Some(root) = library.root(id) else {
                    return Err(
                        OperationError::new(ErrorKind::NotFound, format!("root {id}")).with_hint(
                            format!(
                                "the Roots are {}",
                                library
                                    .roots
                                    .keys()
                                    .map(RootId::as_str)
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ),
                        ),
                    );
                };
                vec![(id.clone(), root.path.clone())]
            }
            None => library
                .roots
                .iter()
                .map(|(id, root)| (id.clone(), root.path.clone()))
                .collect(),
        };
        let mut scanned = BTreeMap::new();
        for (root_id, path) in roots {
            let scan = self
                .scan_root(&root_id, path, library.max_gone_percent, input.confirm_gone)
                .await
                .map_err(|error| OperationError {
                    message: format!("root {root_id}: {}", error.message),
                    ..error
                })?;
            scanned.insert(root_id, scan);
        }
        Ok(LibraryScanOutput { roots: scanned })
    }
}

/// What every operation that needs the Library answers when there is none.
pub(crate) fn no_library() -> OperationError {
    OperationError::new(ErrorKind::NotFound, "no Library is configured").with_hint(format!(
        "create the {} item {} with config_plan and config_apply; config_list with kind library shows its errors",
        <Library as ConfigKind>::KEY,
        Library::ID
    ))
}

impl LibraryScan {
    async fn scan_root(
        &self,
        root_id: &RootId,
        root: PathBuf,
        max_gone_percent: u8,
        confirm_gone: bool,
    ) -> Result<RootScan, OperationError> {
        let started = Instant::now();
        let id = root_id.clone();
        let recorded = self
            .store
            .call(move |connection| media_file::live_paths(connection, &id))
            .await?;
        let recorded_count = recorded.len();
        // Off the store's lock: only the adoption below holds it. A Root holds anything,
        // so the walk tells film folders from show folders itself.
        let (walked, gone) = tokio::task::spawn_blocking(move || {
            let walked = walk(&root, Kind::ALL)?;
            Ok::<_, WalkError>((walked, missing_from_disk(&root, recorded)))
        })
        .await
        .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))??;
        if !confirm_gone {
            check_gone(gone.len(), recorded_count, walked.empty, max_gone_percent)?;
        }
        let walk_ms = started.elapsed().as_millis();
        let id = root_id.clone();
        let bus = self.bus.clone();
        let unmatched = walked.unmatched;
        let (adoption, unmatched, gone) = self
            .store
            .call(move |connection| {
                let adoption = record_scan(
                    connection,
                    &bus,
                    &id,
                    walked.films,
                    walked.shows,
                    &unmatched,
                    &gone,
                )?;
                Ok((adoption, unmatched, gone))
            })
            .await?;
        tracing::info!(
            root = %root_id,
            adopted = adoption.adopted.len(),
            known = adoption.known,
            unmatched = unmatched.len(),
            gone = gone.len(),
            walk_ms,
            total_ms = started.elapsed().as_millis(),
            "library scan finished"
        );
        Ok(RootScan {
            adopted: adoption.adopted,
            known: adoption.known,
            unmatched,
            gone,
        })
    }
}

/// Only `NotFound` counts: a file the process may not read is still there.
fn missing_from_disk(root: &Path, recorded: Vec<LibraryPath>) -> Vec<LibraryPath> {
    recorded
        .into_iter()
        .filter(|path| {
            fs::metadata(root.join(path.as_str()))
                .is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
        })
        .collect()
}

/// An unmounted Root looks like one whose files were all deleted, so marking files gone
/// stops at an empty root and at more than `max_percent` of the recorded files unless the
/// caller confirms.
fn check_gone(
    gone: usize,
    recorded: usize,
    root_empty: bool,
    max_percent: u8,
) -> Result<(), OperationError> {
    if gone == 0 {
        return Ok(());
    }
    let hint = "check the Root is mounted, then rerun with confirm_gone: true";
    if root_empty {
        return Err(OperationError::new(
            ErrorKind::Unavailable,
            format!("the Root is empty but {recorded} media files are recorded there"),
        )
        .with_hint(hint));
    }
    if gone * 100 > recorded * usize::from(max_percent) {
        return Err(OperationError::new(
            ErrorKind::Conflict,
            format!(
                "{gone} of {recorded} media files are missing from disk, more than \
                 max_gone_percent ({max_percent}%)"
            ),
        )
        .with_hint(hint));
    }
    Ok(())
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct LibraryUnmatchedOutput {
    /// By Root; one never scanned is absent.
    pub roots: BTreeMap<RootId, Vec<Unmatched>>,
}

pub struct LibraryUnmatched {
    pub(crate) store: Store,
}

impl Operation for LibraryUnmatched {
    const NAME: &'static str = "library_unmatched";
    const DESCRIPTION: &'static str = "List what each Root's last library_scan could not \
        match and why.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = LibraryUnmatchedOutput;

    async fn call(
        &self,
        _: CallContext,
        _: NoInput,
    ) -> Result<LibraryUnmatchedOutput, OperationError> {
        let roots = self.store.call(unmatched_by_root).await?;
        Ok(LibraryUnmatchedOutput { roots })
    }
}

fn unmatched_by_root(
    connection: &mut Connection,
) -> Result<BTreeMap<RootId, Vec<Unmatched>>, StoreError> {
    let mut statement = connection
        .prepare("SELECT root_id, path, reason FROM library_unmatched ORDER BY root_id, path")?;
    let rows = statement.query_map([], |row| {
        let reason: String = row.get(2)?;
        let reason = reason.parse::<Unmatchable>().map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(e))
        })?;
        Ok((
            RootId::new(row.get::<_, String>(0)?),
            Unmatched {
                path: LibraryPath::new(row.get::<_, String>(1)?),
                reason,
            },
        ))
    })?;
    let mut roots: BTreeMap<RootId, Vec<Unmatched>> = BTreeMap::new();
    for row in rows {
        let (root_id, unmatched) = row?;
        roots.entry(root_id).or_default().push(unmatched);
    }
    Ok(roots)
}

/// Adopts what the walk found, marks `gone` files gone, replaces the Root's unmatched
/// list and appends the one `library_scanned` Event, in one transaction.
fn record_scan(
    connection: &mut Connection,
    bus: &EventBus,
    root_id: &RootId,
    films: Vec<FoundFilm>,
    shows: Vec<FoundShow>,
    unmatched: &[Unmatched],
    gone: &[LibraryPath],
) -> Result<Adoption, StoreError> {
    let transaction = connection.transaction()?;
    let adoption = media_file::adopt(&transaction, root_id, films, shows)?;
    // After adopting: a file moved within the Root keeps its Part available.
    media_file::mark_gone(&transaction, root_id, gone)?;
    transaction.execute(
        "DELETE FROM library_unmatched WHERE root_id = ?1",
        [root_id.as_str()],
    )?;
    {
        let mut insert = transaction.prepare(
            "INSERT OR IGNORE INTO library_unmatched (root_id, path, reason) VALUES (?1, ?2, ?3)",
        )?;
        for skipped in unmatched {
            insert.execute((
                root_id.as_str(),
                skipped.path.as_str(),
                skipped.reason.as_str(),
            ))?;
        }
    }
    let titles: BTreeSet<_> = adoption
        .adopted
        .iter()
        .map(|a| a.title_id.clone())
        .collect();
    let event = Event::LibraryScanned {
        root_id: root_id.clone(),
        titles: u32::try_from(titles.len()).unwrap_or(u32::MAX),
        adopted: u32::try_from(adoption.adopted.len()).unwrap_or(u32::MAX),
        known: adoption.known,
        unmatched: u32::try_from(unmatched.len()).unwrap_or(u32::MAX),
        gone: u32::try_from(gone.len()).unwrap_or(u32::MAX),
    };
    let logged = event_log::append(&transaction, &event)?;
    transaction.commit()?;
    // After the commit: subscribers must never see an Event the log rolled back.
    bus.publish(logged);
    Ok(adoption)
}

#[derive(Debug, thiserror::Error)]
#[error("reading {}: {source}", path.display())]
struct WalkError {
    path: PathBuf,
    source: io::Error,
}

impl From<WalkError> for OperationError {
    fn from(error: WalkError) -> Self {
        let kind = match error.source.kind() {
            io::ErrorKind::NotFound => ErrorKind::NotFound,
            _ => ErrorKind::Unavailable,
        };
        OperationError::new(kind, error.to_string())
            .with_hint("check the Library's path exists and the process may read it")
    }
}

#[derive(Debug, Default)]
struct Walked {
    films: Vec<FoundFilm>,
    shows: Vec<FoundShow>,
    unmatched: Vec<Unmatched>,
    /// The root holds nothing but dot files.
    empty: bool,
}

impl Walked {
    fn unmatched(&mut self, path: impl Into<String>, reason: Unmatchable) {
        let path = LibraryPath::new(path);
        self.unmatched.push(Unmatched { path, reason });
    }
}

/// `Season 01`, `Season 1`, `S01`, `Specials`: the season a show's subfolder holds.
static SEASON_FOLDER: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)^(?:(?:season|series|s)[ ._-]*(?P<season>\d{1,4})|(?P<specials>specials?))$")
});

/// `S01E02`, `1x02` or an air date: a file names an episode, so its folder is a show's.
static EPISODE_MARK: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)(?:^|[^a-z0-9])(?:s\d{1,4}e\d{1,4}|\d{1,2}x\d{2,3}|(?:19|20)\d\d[-._]\d\d[-._]\d\d)(?:[^0-9]|$)",
    )
});

fn season_folder(name: &str) -> Option<u32> {
    let found = SEASON_FOLDER.captures(name)?;
    if found.name("specials").is_some() {
        return Some(0);
    }
    found["season"].parse().ok()
}

/// One level of film or show folders under the root, plus films loose at the root. The
/// Kinds decide: with films and shows both, a folder holding a season folder or
/// a file named like an episode is a show's. A film folder's subfolders hold extras, as
/// do a show folder's other than its season folders, so they are not entered.
fn walk(root: &Path, kinds: &[Kind]) -> Result<Walked, WalkError> {
    let films = kinds.contains(&Kind::Film);
    let shows: Vec<Kind> = kinds.iter().copied().filter(|k| k.is_show()).collect();
    let top = entries(root).map_err(|source| WalkError {
        path: root.to_owned(),
        source,
    })?;
    let mut walked = Walked {
        empty: top.is_empty(),
        ..Walked::default()
    };
    for entry in top {
        let Some(name) = entry.name.to_str() else {
            walked.unmatched(entry.name.to_string_lossy(), Unmatchable::NotUtf8);
            continue;
        };
        if entry.is_dir {
            let Ok(inside) = entries(&root.join(name)) else {
                walked.unmatched(name, Unmatchable::Unreadable);
                continue;
            };
            if !shows.is_empty() && (!films || looks_like_show(&inside)) {
                show_folder(root, name, inside, &shows, &mut walked);
            } else {
                film_folder(name, inside, &mut walked);
            }
        } else if is_video(Path::new(name)) {
            if !films || (!shows.is_empty() && EPISODE_MARK.is_match(name)) {
                walked.unmatched(name, Unmatchable::NoShowFolder);
                continue;
            }
            match FilmMatcher.identify(None, name) {
                Ok(film) => walked.films.push(FoundFilm {
                    path: LibraryPath::new(name),
                    bytes: entry.bytes,
                    film,
                }),
                Err(reason) => walked.unmatched(name, reason),
            }
        }
    }
    Ok(walked)
}

fn looks_like_show(inside: &[Entry]) -> bool {
    inside.iter().any(|entry| {
        let Some(name) = entry.name.to_str() else {
            return false;
        };
        if entry.is_dir {
            season_folder(name).is_some()
        } else {
            is_video(Path::new(name)) && EPISODE_MARK.is_match(name)
        }
    })
}

fn film_folder(name: &str, entries: Vec<Entry>, walked: &mut Walked) {
    let disc = entries.iter().any(|entry| {
        let Some(entry_name) = entry.name.to_str() else {
            return false;
        };
        if entry.is_dir {
            is_disc_folder(entry_name)
        } else {
            is_disc_file(entry_name)
        }
    });
    let mut videos: Vec<Entry> = entries
        .into_iter()
        .filter(|entry| {
            let path = Path::new(&entry.name);
            !entry.is_dir && is_video(path) && !entry.name.to_str().is_some_and(is_disc_file)
        })
        .collect();
    // Largest first: that one is the film, any other is a second cut or a stray.
    videos.sort_by_key(|entry| std::cmp::Reverse(entry.bytes));
    let mut videos = videos.into_iter();
    let Some(film) = videos.next() else {
        let reason = if disc {
            Unmatchable::DiscFolder
        } else {
            Unmatchable::NoVideo
        };
        walked.unmatched(name, reason);
        return;
    };
    for extra in videos {
        let path = format!("{name}/{}", extra.name.to_string_lossy());
        walked.unmatched(path, Unmatchable::ExtraVideo);
    }
    let Some(file) = film.name.to_str() else {
        let path = format!("{name}/{}", film.name.to_string_lossy());
        walked.unmatched(path, Unmatchable::NotUtf8);
        return;
    };
    let path = format!("{name}/{file}");
    match FilmMatcher.identify(Some(name), file) {
        Ok(identified) => walked.films.push(FoundFilm {
            path: LibraryPath::new(path),
            bytes: film.bytes,
            film: identified,
        }),
        Err(reason) => walked.unmatched(path, reason),
    }
}

/// A video in a show folder as walked, before the Episode matcher names its Parts; one
/// that it names becomes a `FoundEpisode`.
struct EpisodeFile {
    path: String,
    bytes: u64,
    season: Option<u32>,
    parsed: ParsedRelease,
}

/// The folder names the show, as Sonarr chose it: `Show (Year)` or `Show`. Episodes sit
/// in season folders or loose in the show's.
fn show_folder(root: &Path, name: &str, inside: Vec<Entry>, shows: &[Kind], walked: &mut Walked) {
    let mut files = Vec::new();
    let mut add = |folder: &str, entry: Entry, season, walked: &mut Walked| {
        let Some(file) = entry.name.to_str() else {
            let path = format!("{folder}/{}", entry.name.to_string_lossy());
            walked.unmatched(path, Unmatchable::NotUtf8);
            return;
        };
        if entry.is_dir || !is_video(Path::new(file)) {
            return;
        }
        files.push(EpisodeFile {
            path: format!("{folder}/{file}"),
            bytes: entry.bytes,
            season,
            parsed: SeriesParser.parse(file),
        });
    };
    for entry in inside {
        let season = entry
            .is_dir
            .then(|| entry.name.to_str().and_then(season_folder))
            .flatten();
        let Some(season) = season else {
            add(name, entry, None, walked);
            continue;
        };
        let folder = format!("{name}/{}", entry.name.to_string_lossy());
        let Ok(season_files) = entries(&root.join(&folder)) else {
            walked.unmatched(folder, Unmatchable::Unreadable);
            continue;
        };
        for file in season_files {
            add(&folder, file, Some(season), walked);
        }
    }
    if files.is_empty() {
        walked.unmatched(name, Unmatchable::NoVideo);
        return;
    }
    let kind = show_kind(shows, &files);
    // Largest first: of two files for one episode, the larger is the episode.
    files.sort_by_key(|file| std::cmp::Reverse(file.bytes));
    let mut taken = HashSet::new();
    let mut episodes = Vec::new();
    for file in files {
        match EpisodeMatcher.identify(kind, file.season, &file.parsed) {
            Ok(mut parts) => {
                // A multi-episode file still holds the episodes no larger file took.
                parts.retain(|part| !taken.contains(part));
                if parts.is_empty() {
                    walked.unmatched(file.path, Unmatchable::ExtraVideo);
                    continue;
                }
                taken.extend(parts.iter().cloned());
                episodes.push(FoundEpisode {
                    path: LibraryPath::new(file.path),
                    bytes: file.bytes,
                    parts,
                    quality: file.parsed.quality,
                    revision: file.parsed.revision,
                });
            }
            Err(reason) => walked.unmatched(file.path, reason),
        }
    }
    if episodes.is_empty() {
        return;
    }
    episodes.sort_by(|a, b| a.path.cmp(&b.path));
    let (show, year) = match named_folder(name) {
        Some((show, year)) => (show, Some(year)),
        None => (name.trim().to_owned(), None),
    };
    walked.shows.push(FoundShow {
        folder: LibraryPath::new(name),
        kind,
        name: show,
        year,
        episodes,
    });
}

/// Which show Kind a new Title gets: the only one, else what the names say. A
/// wrong guess costs little: the Want and the match set the Kind.
fn show_kind(shows: &[Kind], files: &[EpisodeFile]) -> Kind {
    let holds = |kind| shows.contains(&kind);
    let numbered = |file: &&EpisodeFile| !file.parsed.numbers.is_empty();
    if let [only] = shows {
        return *only;
    }
    let mut unnumbered = files.iter().filter(|file| !numbered(file));
    if holds(Kind::DailyShow) && unnumbered.clone().any(|f| f.parsed.air_date.is_some()) {
        return Kind::DailyShow;
    }
    if holds(Kind::Anime) && unnumbered.any(|f| !f.parsed.absolute_numbers.is_empty()) {
        return Kind::Anime;
    }
    if holds(Kind::Series) {
        return Kind::Series;
    }
    shows.first().copied().unwrap_or(Kind::Series)
}

struct Entry {
    name: std::ffi::OsString,
    is_dir: bool,
    bytes: u64,
}

/// Sorted by name so a report reads in order; dot files are skipped. Follows symlinks.
fn entries(dir: &Path) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.as_encoded_bytes().starts_with(b".") {
            continue;
        }
        // A dangling symlink is not worth failing the folder over.
        let Ok(metadata) = fs::metadata(entry.path()) else {
            continue;
        };
        entries.push(Entry {
            name,
            is_dir: metadata.is_dir(),
            bytes: metadata.len(),
        });
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::FileNumbering;
    use bowerbird_core::id::{ProfileId, TitleId};
    use bowerbird_core::plugin::{PartMetadata, ReleaseDates, TitleMetadata};
    use bowerbird_core::{EventBus, Kind, PartNumber, PartState, Scope};
    use bowerbird_store::StoreSettings;
    use bowerbird_store::want::{self, NewWant};

    use super::*;
    use crate::media_file::MIGRATIONS;

    fn touch(root: &Path, path: &str, bytes: u64) {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::File::create(&path).unwrap().set_len(bytes).unwrap();
    }

    async fn scan(store: &Store, bus: &EventBus, root: &Path) -> (Adoption, Vec<Unmatched>) {
        scan_kinds(store, bus, root, Kind::ALL).await
    }

    async fn scan_kinds(
        store: &Store,
        bus: &EventBus,
        root: &Path,
        kinds: &[Kind],
    ) -> (Adoption, Vec<Unmatched>) {
        let walked = walk(root, kinds).unwrap();
        let root_id = RootId::new("films");
        let bus = bus.clone();
        let unmatched = walked.unmatched;
        let root = root.to_owned();
        store
            .call(move |connection| {
                let recorded = media_file::live_paths(connection, &root_id)?;
                let gone = missing_from_disk(&root, recorded);
                let adoption = record_scan(
                    connection,
                    &bus,
                    &root_id,
                    walked.films,
                    walked.shows,
                    &unmatched,
                    &gone,
                )?;
                Ok((adoption, unmatched))
            })
            .await
            .unwrap()
    }

    async fn listed(store: &Store) -> Vec<String> {
        let roots = store.call(unmatched_by_root).await.unwrap();
        roots
            .get(&RootId::new("films"))
            .into_iter()
            .flatten()
            .map(|u| u.path.as_str().to_owned())
            .collect()
    }

    #[tokio::test]
    async fn adopts_film_folders_and_lists_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("films");
        touch(&root, "Dune (2021)/Dune (2021) [Bluray-1080p].mkv", 2000);
        touch(&root, "Dune (2021)/Dune (2021)-trailer.mkv", 50);
        touch(&root, "Dune (2021)/Dune (2021) [Bluray-1080p].nfo", 1);
        touch(
            &root,
            "Arrival (2016)/Arrival.2016.1080p.BluRay.x264-SPARKS.mkv",
            1500,
        );
        touch(&root, "Arrival (2016)/Sample/arrival-sample.mkv", 10);
        touch(&root, "Heat (1995)/Heat (1995) [Remux-2160p].mkv", 9000);
        touch(&root, "Heat (1995)/Heat (1995) [DVD].avi", 700);
        touch(&root, "Alien (1979) [Bluray-1080p].mkv", 1200);
        touch(&root, "Empty (2020)/Empty (2020).nfo", 1);
        touch(&root, "Home Videos/birthday.mp4", 100);
        touch(&root, "Silver Tide (2009)/Silver Tide (2009).ISO", 2500);
        touch(&root, "Brazil (1985)/VIDEO_TS/VTS_01_1.VOB", 1000);
        touch(&root, "Fight Club (1999)/VIDEO_TS.VOB", 10);
        touch(&root, "Fight Club (1999)/VTS_01_1.VOB", 1000);
        touch(&root, "Fight Club (1999)/vts_01_2.vob", 900);
        touch(&root, ".DS_Store", 1);

        let settings = StoreSettings {
            path: dir.path().join("bowerbird.db"),
        };
        let store = Store::new(settings, &[MIGRATIONS]);
        let wanted = store
            .call(|connection| {
                let input = NewWant {
                    kind: Kind::Film,
                    name: "Dune".into(),
                    year: Some(2021),
                    ids: bowerbird_core::ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("hd"),
                };
                want::add(connection, &EventBus::default(), input)
            })
            .await
            .unwrap();

        let bus = EventBus::default();
        let mut events = bus.subscribe();
        let (adoption, unmatched) = scan(&store, &bus, &root).await;
        let adopted: Vec<(&str, bool)> = adoption
            .adopted
            .iter()
            .map(|a| (a.path.as_str(), a.title_created))
            .collect();
        assert_eq!(
            adopted,
            vec![
                ("Alien (1979) [Bluray-1080p].mkv", true),
                (
                    "Arrival (2016)/Arrival.2016.1080p.BluRay.x264-SPARKS.mkv",
                    true
                ),
                ("Dune (2021)/Dune (2021) [Bluray-1080p].mkv", false),
                ("Heat (1995)/Heat (1995) [Remux-2160p].mkv", true),
                ("Silver Tide (2009)/Silver Tide (2009).ISO", true),
            ]
        );
        assert_eq!(
            adoption.adopted[2].title_id, wanted.title.id,
            "Dune reuses the Want's Title"
        );
        let unmatched: Vec<(&str, Unmatchable)> = unmatched
            .iter()
            .map(|u| (u.path.as_str(), u.reason))
            .collect();
        assert_eq!(
            unmatched,
            vec![
                ("Brazil (1985)", Unmatchable::DiscFolder),
                ("Empty (2020)", Unmatchable::NoVideo),
                ("Fight Club (1999)", Unmatchable::DiscFolder),
                ("Heat (1995)/Heat (1995) [DVD].avi", Unmatchable::ExtraVideo),
                ("Home Videos/birthday.mp4", Unmatchable::NoYear),
            ]
        );

        let title_id = wanted.title.id;
        let parts = store
            .call(move |connection| want::parts(connection, &title_id))
            .await
            .unwrap();
        assert_eq!(parts.len(), 1, "{parts:?}");
        assert_eq!(parts[0].state, PartState::Available);

        let summary = |adopted, known| Event::LibraryScanned {
            root_id: RootId::new("films"),
            titles: adopted,
            adopted,
            known,
            unmatched: 5,
            gone: 0,
        };
        assert_eq!(events.try_recv().unwrap().event, summary(5, 0));

        let (again, _) = scan(&store, &bus, &root).await;
        assert_eq!(again.adopted, Vec::new());
        assert_eq!(again.known, 5);
        assert_eq!(events.try_recv().unwrap().event, summary(0, 5));
        let logged = store
            .call(|connection| {
                event_log::recent(
                    connection,
                    &event_log::Recent {
                        limit: 10,
                        ..Default::default()
                    },
                )
            })
            .await
            .unwrap();
        let scans = logged
            .iter()
            .filter(|e| e.event.name() == "library_scanned");
        assert_eq!(scans.count(), 2, "one Event per scan, in the log too");

        assert_eq!(listed(&store).await.len(), 5);
        fs::remove_dir_all(root.join("Empty (2020)")).unwrap();
        scan(&store, &bus, &root).await;
        assert_eq!(
            listed(&store).await,
            vec![
                "Brazil (1985)",
                "Fight Club (1999)",
                "Heat (1995)/Heat (1995) [DVD].avi",
                "Home Videos/birthday.mp4",
            ],
            "a rescan replaces the Library's list"
        );
    }

    #[tokio::test]
    async fn a_deleted_file_is_gone_and_its_part_missing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("media");
        let dune = "Dune (2021)/Dune (2021) [Bluray-1080p].mkv";
        let heat = "Heat (1995)/Heat (1995) [Bluray-1080p].mkv";
        let double = "Fargo/Season 01/Fargo.S01E01E02.720p.mkv";
        touch(&root, dune, 2000);
        touch(&root, heat, 2000);
        touch(&root, double, 900);
        let settings = StoreSettings {
            path: dir.path().join("bowerbird.db"),
        };
        let store = Store::new(settings, &[MIGRATIONS]);
        let bus = EventBus::default();
        let (adoption, _) = scan(&store, &bus, &root).await;
        let part_of = |path: &str| {
            let adopted = adoption.adopted.iter().filter(|a| a.path.as_str() == path);
            adopted.map(|a| a.part_id.clone()).collect::<Vec<_>>()
        };
        let (dune_part, heat_part, fargo) = (
            part_of(dune)[0].clone(),
            part_of(heat)[0].clone(),
            part_of(double),
        );
        let mut ids = vec![dune_part, heat_part.clone()];
        ids.extend(fargo.iter().cloned());
        let states = |store: &Store| {
            let ids = ids.clone();
            let store = store.clone();
            async move {
                store
                    .call(move |connection| {
                        ids.iter()
                            .map(|id| Ok(want::part(connection, id)?.state))
                            .collect::<Result<Vec<_>, StoreError>>()
                    })
                    .await
            }
        };
        // S01E02 is in the Library a second time, so it keeps a file.
        let single = "Fargo/Season 01/Fargo.S01E02.1080p.mkv";
        touch(&root, single, 1000);
        scan(&store, &bus, &root).await;
        store
            .call(move |connection| {
                let skipped = want::part(connection, &heat_part)?;
                want::set_part_state(connection, &skipped.id, PartState::Skipped)
            })
            .await
            .unwrap();

        let mut events = bus.subscribe();
        for path in [dune, heat, double] {
            fs::remove_file(root.join(path)).unwrap();
        }
        let (adoption, _) = scan(&store, &bus, &root).await;
        assert!(adoption.adopted.is_empty());
        use PartState::{Available, Missing, Skipped};
        assert_eq!(
            states(&store).await.unwrap(),
            [Missing, Skipped, Missing, Available],
            "Dune is missing, Heat stays skipped, S01E02 has its other file"
        );
        let Event::LibraryScanned { gone, known, .. } = events.try_recv().unwrap().event else {
            panic!("not a scan")
        };
        assert_eq!((gone, known), (3, 1));
        let (again, _) = scan(&store, &bus, &root).await;
        assert!(again.adopted.is_empty(), "gone stays gone");
        let Event::LibraryScanned { gone, .. } = events.try_recv().unwrap().event else {
            panic!("not a scan")
        };
        assert_eq!(gone, 0);

        touch(&root, dune, 2000);
        let (back, _) = scan(&store, &bus, &root).await;
        let paths: Vec<&str> = back.adopted.iter().map(|a| a.path.as_str()).collect();
        assert_eq!(paths, [dune], "a file that is back is adopted again");
        assert_eq!(states(&store).await.unwrap()[0], Available);
    }

    #[test]
    fn marking_gone_stops_at_an_empty_root_or_too_many() {
        assert!(check_gone(0, 100, true, 10).is_ok(), "nothing gone");
        assert!(check_gone(10, 100, false, 10).is_ok(), "at the limit");
        let too_many = check_gone(11, 100, false, 10).unwrap_err();
        assert_eq!(too_many.kind, ErrorKind::Conflict);
        assert!(too_many.message.contains("11 of 100"), "{too_many}");
        let empty = check_gone(1, 1, true, 100).unwrap_err();
        assert_eq!(empty.kind, ErrorKind::Unavailable);
        assert!(check_gone(1, 1, false, 100).is_ok());
        assert!(check_gone(1, 1, false, 0).is_err(), "0 asks every time");
    }

    fn numbered(season: u32, number: u32) -> FileNumbering {
        FileNumbering::Numbered(PartNumber { season, number })
    }

    /// Paths as a Sonarr Library holds them, in a Library of every Kind.
    #[test]
    fn reads_show_folders() {
        type Show = (&'static str, Option<u16>, Vec<FileNumbering>);
        let cases: Vec<(&str, Result<Show, Unmatchable>)> = vec![
            (
                "Severance (2022)/Season 01/Severance (2022) - S01E01 - Good News About Hell [WEBDL-2160p].mkv",
                Ok(("Severance", Some(2022), vec![numbered(1, 1)])),
            ),
            (
                "Severance (2022)/Season 1/Severance - S01E02 - Half Loop.mkv",
                Ok(("Severance", Some(2022), vec![numbered(1, 2)])),
            ),
            (
                "Severance (2022)/Specials/Severance - S00E01 - Main Title.mkv",
                Ok(("Severance", Some(2022), vec![numbered(0, 1)])),
            ),
            (
                "Severance (2022)/Season 1/Severance.S01E02.720p.avi",
                Err(Unmatchable::ExtraVideo),
            ),
            (
                "The Office (US)/Season 02/The.Office.US.S02E03E04.720p.mkv",
                Ok((
                    "The Office (US)",
                    None,
                    vec![numbered(2, 3), numbered(2, 4)],
                )),
            ),
            (
                "The Office (US)/Season 00/The Office (US) - S00E05.mkv",
                Ok(("The Office (US)", None, vec![numbered(0, 5)])),
            ),
            // No season folders: the names say it is a show.
            (
                "Fargo/Fargo.S01E02.1080p.BluRay.x264-GROUP.mkv",
                Ok(("Fargo", None, vec![numbered(1, 2)])),
            ),
            (
                "Fargo/Fargo - 2x05 - Fear and Trembling.mkv",
                Ok(("Fargo", None, vec![numbered(2, 5)])),
            ),
            (
                "The Daily Show (1996)/Season 2024/The Daily Show - 2024-03-05 - Guest [WEBDL-720p].mkv",
                Ok((
                    "The Daily Show",
                    Some(1996),
                    vec![FileNumbering::Aired("2024-03-05".into())],
                )),
            ),
            (
                "Frieren (2023)/Season 01/[SubsPlease] Sousou no Frieren - 05 (1080p) [ABCD1234].mkv",
                Ok(("Frieren", Some(2023), vec![FileNumbering::Absolute(5)])),
            ),
            (
                "Frieren (2023)/Season 01/Frieren - S01E06 - 006 - Title [HDTV-1080p].mkv",
                Ok(("Frieren", Some(2023), vec![numbered(1, 6)])),
            ),
            (
                "Lost (2004)/Season 01/Lost Behind the Scenes.mkv",
                Err(Unmatchable::NoEpisode),
            ),
            ("Loose.Show.S01E01.720p.mkv", Err(Unmatchable::NoShowFolder)),
        ];
        let dir = tempfile::tempdir().unwrap();
        for (i, (path, _)) in cases.iter().enumerate() {
            let bytes = if path.ends_with(".avi") {
                10
            } else {
                100 + i as u64
            };
            touch(dir.path(), path, bytes);
        }
        touch(
            dir.path(),
            "Lost (2004)/Season 01/lost.s01e01-sample.mkv",
            1,
        );
        touch(dir.path(), "Empty (2020)/Season 01/notes.nfo", 1);
        touch(dir.path(), "Dune (2021)/Dune (2021).mkv", 100);

        let walked = walk(dir.path(), Kind::ALL).unwrap();
        for (path, expected) in &cases {
            let found = walked.shows.iter().find_map(|show| {
                let episode = show.episodes.iter().find(|e| e.path.as_str() == *path)?;
                Some((show.name.as_str(), show.year, episode.parts.clone()))
            });
            let unmatched = walked.unmatched.iter().find(|u| u.path.as_str() == *path);
            match expected {
                Ok(show) => assert_eq!(found.as_ref(), Some(show), "{path}"),
                Err(reason) => assert_eq!(unmatched.map(|u| u.reason), Some(*reason), "{path}"),
            }
        }
        let kinds: Vec<(&str, Kind)> = walked
            .shows
            .iter()
            .map(|show| (show.name.as_str(), show.kind))
            .collect();
        assert_eq!(
            kinds,
            [
                ("Fargo", Kind::Series),
                ("Frieren", Kind::Anime),
                ("Severance", Kind::Series),
                ("The Daily Show", Kind::DailyShow),
                ("The Office (US)", Kind::Series),
            ]
        );
        let lost = walked
            .unmatched
            .iter()
            .filter(|u| u.path.as_str().starts_with("Lost"));
        assert_eq!(lost.count(), 1, "the sample is skipped");
        assert!(
            walked.unmatched.contains(&Unmatched {
                path: LibraryPath::new("Empty (2020)"),
                reason: Unmatchable::NoVideo,
            }),
            "{:?}",
            walked.unmatched
        );
        assert_eq!(walked.films.len(), 1, "Dune stays a film");
    }

    fn episode(season: u32, number: u32, air: &str) -> PartMetadata {
        PartMetadata {
            season: Some(season),
            number: Some(number),
            name: None,
            release_dates: ReleaseDates {
                air: Some(air.into()),
                ..ReleaseDates::default()
            },
        }
    }

    fn show_want(kind: Kind, name: &str, year: u16) -> NewWant {
        NewWant {
            kind,
            name: name.into(),
            year: Some(year),
            ids: bowerbird_core::ExternalIds::default(),
            scope: Scope::default(),
            profile_id: ProfileId::new("hd"),
        }
    }

    /// The match adds what the scan did not find and keeps every adopted Part, with its
    /// media file, instead of adding a second one.
    #[tokio::test]
    async fn a_match_merges_with_the_episodes_a_scan_adopted() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("shows");
        touch(
            &root,
            "Severance (2022)/Season 01/Severance - S01E01.mkv",
            100,
        );
        touch(
            &root,
            "Severance (2022)/Season 01/Severance - S01E02E03.mkv",
            200,
        );
        touch(
            &root,
            "Frieren (2023)/Season 01/[SubsPlease] Sousou no Frieren - 04 (1080p).mkv",
            100,
        );
        touch(
            &root,
            "The Daily Show/Season 2024/The Daily Show - 2024-03-05.mkv",
            100,
        );
        let settings = StoreSettings {
            path: dir.path().join("bowerbird.db"),
        };
        let store = Store::new(settings, &[MIGRATIONS]);
        let bus = EventBus::default();
        let shows = [Kind::Series, Kind::DailyShow, Kind::Anime];
        let (adoption, unmatched) = scan_kinds(&store, &bus, &root, &shows).await;
        assert_eq!(unmatched, []);
        assert_eq!(
            adoption.adopted.len(),
            5,
            "S01E02E03 is one file for two Parts"
        );

        let day = "2026-12-11";
        let metadata = |kind, name: &str, year, parts| TitleMetadata {
            kind,
            name: name.into(),
            year: Some(year),
            // A match sets the TMDB id: Absolute numbers count only on a matched Title.
            ids: bowerbird_core::ExternalIds {
                tmdb_id: Some(u64::from(year)),
                ..Default::default()
            },
            parts,
            poster: None,
            aliases: Vec::new(),
            original_name: None,
            overview: None,
            status: None,
            facts: Default::default(),
        };
        let severance = metadata(
            Kind::Series,
            "Severance",
            2022,
            (1..=4).map(|n| episode(1, n, "2022-02-18")).collect(),
        );
        // Season 1 has three: absolute 4 is S02E01.
        let frieren = metadata(
            Kind::Anime,
            "Frieren: Beyond Journey's End",
            2023,
            vec![
                episode(0, 1, "2023-09-01"),
                episode(1, 1, "2023-09-29"),
                episode(1, 2, "2023-09-29"),
                episode(1, 3, "2023-10-06"),
                episode(2, 1, "2023-10-13"),
                episode(2, 2, "2023-10-20"),
            ],
        );
        let daily = metadata(
            Kind::DailyShow,
            "The Daily Show",
            1996,
            vec![
                episode(2024, 40, "2024-03-04"),
                episode(2024, 41, "2024-03-05"),
            ],
        );
        let adopted: Vec<TitleId> = adoption
            .adopted
            .iter()
            .map(|a| a.title_id.clone())
            .collect();
        let parts = store
            .call(move |connection| {
                let mut found = Vec::new();
                for (want, metadata) in [
                    (show_want(Kind::Series, "Severance", 2022), severance),
                    (show_want(Kind::Anime, "Frieren", 2023), frieren),
                    (show_want(Kind::DailyShow, "The Daily Show", 1996), daily),
                ] {
                    let want = want::add(connection, &EventBus::default(), want)?;
                    assert!(
                        adopted.contains(&want.title.id),
                        "{} reuses",
                        want.title.name
                    );
                    let bus = EventBus::default();
                    let want = want::match_title(connection, &bus, &want.id, &metadata, day)?;
                    assert_eq!(want.title.kind, metadata.kind);
                    for part in want::parts(connection, &want.title.id)? {
                        let files = media_file::live(connection, &part.id)?;
                        let paths: Vec<String> =
                            files.into_iter().map(|f| f.path.to_string()).collect();
                        found.push((
                            want.title.name.clone(),
                            part.season,
                            part.number,
                            part.state,
                            paths,
                        ));
                    }
                }
                Ok(found)
            })
            .await
            .unwrap();
        let s = |text: &str| text.to_owned();
        let on_disk = |path: &str| vec![path.to_owned()];
        use PartState::{Available, Missing};
        assert_eq!(
            parts,
            vec![
                (
                    s("Severance"),
                    Some(1),
                    Some(1),
                    Available,
                    on_disk("Severance (2022)/Season 01/Severance - S01E01.mkv")
                ),
                (
                    s("Severance"),
                    Some(1),
                    Some(2),
                    Available,
                    on_disk("Severance (2022)/Season 01/Severance - S01E02E03.mkv")
                ),
                (
                    s("Severance"),
                    Some(1),
                    Some(3),
                    Available,
                    on_disk("Severance (2022)/Season 01/Severance - S01E02E03.mkv")
                ),
                (s("Severance"), Some(1), Some(4), Missing, vec![]),
                (
                    s("Frieren: Beyond Journey's End"),
                    Some(0),
                    Some(1),
                    Missing,
                    vec![]
                ),
                (
                    s("Frieren: Beyond Journey's End"),
                    Some(1),
                    Some(1),
                    Missing,
                    vec![]
                ),
                (
                    s("Frieren: Beyond Journey's End"),
                    Some(1),
                    Some(2),
                    Missing,
                    vec![]
                ),
                (
                    s("Frieren: Beyond Journey's End"),
                    Some(1),
                    Some(3),
                    Missing,
                    vec![]
                ),
                (
                    s("Frieren: Beyond Journey's End"),
                    Some(2),
                    Some(1),
                    Available,
                    on_disk(
                        "Frieren (2023)/Season 01/[SubsPlease] Sousou no Frieren - 04 (1080p).mkv"
                    )
                ),
                (
                    s("Frieren: Beyond Journey's End"),
                    Some(2),
                    Some(2),
                    Missing,
                    vec![]
                ),
                (s("The Daily Show"), Some(2024), Some(40), Missing, vec![]),
                (
                    s("The Daily Show"),
                    Some(2024),
                    Some(41),
                    Available,
                    on_disk("The Daily Show/Season 2024/The Daily Show - 2024-03-05.mkv")
                ),
            ]
        );

        // A rescan finds every file known and adds no Part.
        let (again, _) = scan_kinds(&store, &bus, &root, &shows).await;
        assert_eq!((again.adopted.len(), again.known), (0, 4));
        let count = store
            .call(|connection| {
                Ok(connection
                    .query_row("SELECT count(*) FROM part", [], |row| row.get::<_, i64>(0))?)
            })
            .await
            .unwrap();
        assert_eq!(count, 12);

        // A new episode in a matched show's folder joins its Title, though the match
        // renamed it away from the folder's name.
        touch(
            &root,
            "Frieren (2023)/Season 01/[SubsPlease] Sousou no Frieren - 05 (1080p).mkv",
            100,
        );
        let (late, _) = scan_kinds(&store, &bus, &root, &shows).await;
        let [new] = late.adopted.as_slice() else {
            panic!("{:?}", late.adopted);
        };
        assert!(!new.title_created);
        let (name, season, number, state, titles) = store
            .call({
                let (title_id, part_id) = (new.title_id.clone(), new.part_id.clone());
                move |connection| {
                    let part = want::part(connection, &part_id)?;
                    let titles = connection
                        .query_row("SELECT count(*) FROM title", [], |row| row.get::<_, i64>(0))?;
                    Ok((
                        want::title(connection, &title_id)?.name,
                        part.season,
                        part.number,
                        part.state,
                        titles,
                    ))
                }
            })
            .await
            .unwrap();
        assert_eq!(
            (name.as_str(), season, number, state, titles),
            (
                "Frieren: Beyond Journey's End",
                Some(2),
                Some(2),
                Available,
                3
            )
        );
    }
}

//! The folders of a source none of whose files are found here, and where here each may be
//! (BEHAVIORS.md 8.7). Only setup's Import looks for them.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::slice;

use bowerbird_core::id::MediaPathId;
use bowerbird_core::store::StoreError;
use bowerbird_core::{ErrorKind, Library, LibraryPath, OperationError};
use bowerbird_library::media_file;
use bowerbird_wants::want;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

use crate::import::import_item::{FoundFile, MediaPaths, find_files};
use crate::import::import_source::ImportSource;
use crate::import::monitored::{SourceFile, SourceItem};
use crate::import::root_folder::{Place, RootFolders};

/// Films or shows a folder needs before it is asked about, and a suggestion before it is made:
/// one alone may be a coincidence, or a file deleted since.
const TITLES: usize = 2;

/// Folder levels under a Media path searched for a title's own folder.
const LEVELS: usize = 3;

const NO_FOLDER: &str = "no such folder";
const IN_NO_MEDIA_PATH: &str = "in no Media path";
const NOTHING_THERE: &str = "none of the files are in this folder";
const OTHER_SIZES: &str = "most of the files have another size here";
const ANOTHERS: &str = "another film or show has files here";

/// A folder of Radarr's or Sonarr's none of whose files are found here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct UnseenFolder {
    pub source: ImportSource,
    /// As the source gave it.
    pub folder: String,
    /// Films or shows with a file in it.
    pub titles: u32,
    pub files: u32,
    /// The same folder here, once enough of its files prove it; null when none do.
    pub suggested: Option<FolderLooked>,
    /// A folder here import_rescan kept as `draft`.
    pub typed: Option<String>,
    /// Whether that draft leaves its files out.
    pub left_out: bool,
}

/// What a folder here holds of an [`UnseenFolder`]'s files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct FolderLooked {
    pub path: String,
    /// In the same place in it, at the size the source gives.
    pub files_found: u32,
    /// In the same place in it, at another size.
    pub files_differ: u32,
    /// Why it is not taken as the same folder; null when it can be.
    pub refused: Option<String>,
}

/// One source's films or shows, read whole.
#[derive(Debug, Clone)]
pub(crate) struct Read {
    pub source: ImportSource,
    pub root_folders: RootFolders,
    pub items: Vec<SourceItem>,
}

/// An [`UnseenFolder`], with its films or shows by their place in [`Read::items`].
#[derive(Debug, Clone)]
pub(crate) struct Group {
    pub source: ImportSource,
    pub folder: PathBuf,
    items: Vec<usize>,
    suggested: Option<(FolderLooked, Vec<(usize, FoundFile)>)>,
}

/// What a look at the disk for every source's files found.
#[derive(Debug, Clone, Default)]
pub(crate) struct Looked {
    pub groups: Vec<Group>,
    /// Each file found.
    taken: HashSet<(MediaPathId, LibraryPath)>,
}

/// Where a typed folder is, and what it holds of the group's files.
pub(crate) struct Tried {
    pub looked: FolderLooked,
    pub place: Option<Place>,
    files: Vec<(usize, FoundFile)>,
}

impl Group {
    pub fn shown(&self, items: &[SourceItem]) -> UnseenFolder {
        let files = self.items.iter().map(|&at| under(&items[at], &self.folder));
        UnseenFolder {
            source: self.source,
            folder: self.folder.display().to_string(),
            titles: count(self.items.len()),
            files: count(files.map(Iterator::count).sum()),
            suggested: self.suggested.as_ref().map(|(looked, _)| looked.clone()),
            typed: None,
            left_out: false,
        }
    }

    /// Drops a suggestion whose files another Title holds.
    pub fn settle(
        &mut self,
        connection: &Connection,
        items: &[SourceItem],
    ) -> Result<(), StoreError> {
        if let Some((_, files)) = &self.suggested
            && held_by_another(connection, items, files)?
        {
            self.suggested = None;
        }
        Ok(())
    }
}

impl Tried {
    pub fn settle(
        &mut self,
        connection: &Connection,
        items: &[SourceItem],
    ) -> Result<(), StoreError> {
        if self.looked.refused.is_none() && held_by_another(connection, items, &self.files)? {
            self.looked.refused = Some(ANOTHERS.to_owned());
        }
        Ok(())
    }
}

impl Looked {
    /// Every folder none of whose files are found, less those in `aside`, each with where it may
    /// be. Blocks on file I/O.
    pub fn of(
        reads: &[Read],
        aside: &BTreeSet<(ImportSource, PathBuf)>,
        media_paths: &MediaPaths,
    ) -> Self {
        let absent = media_paths.absent();
        let mut looked = Self::default();
        for read in reads {
            let mut seen = Vec::new();
            for item in &read.items {
                let files = read.root_folders.here(item);
                let found = find_files(media_paths, &absent, &files).found;
                seen.push(!found.is_empty());
                let found = found.into_iter().map(|f| (f.media_path_id, f.path));
                looked.taken.extend(found);
            }
            let groups = groups(&read.items, &seen).into_iter();
            let groups = groups.map(|(folder, items)| Group {
                source: read.source,
                folder,
                items,
                suggested: None,
            });
            looked.groups.extend(
                groups.filter(|group| !aside.contains(&(group.source, group.folder.clone()))),
            );
        }
        if looked.groups.is_empty() {
            return looked;
        }
        let folders = folders_here(media_paths, &absent);
        let mut by_name: HashMap<&OsStr, Vec<&Path>> = HashMap::new();
        for folder in &folders {
            if let Some(name) = folder.file_name() {
                by_name.entry(name).or_default().push(folder);
            }
        }
        for group in &mut looked.groups {
            let Some(read) = reads.iter().find(|read| read.source == group.source) else {
                continue;
            };
            let look = |here: &Path| look(&read.items, group, here, media_paths, &absent);
            group.suggested = suggest(&read.items, group, &by_name, look, &looked.taken);
        }
        looked.keep_apart();
        looked
    }

    /// Drops the suggestions that would give one file to two groups.
    fn keep_apart(&mut self) {
        let mut claims: HashMap<(MediaPathId, LibraryPath), usize> = HashMap::new();
        for (_, files) in self.groups.iter().filter_map(|g| g.suggested.as_ref()) {
            for (_, file) in files {
                let at = (file.media_path_id.clone(), file.path.clone());
                *claims.entry(at).or_default() += 1;
            }
        }
        for group in &mut self.groups {
            group.suggested.take_if(|(_, files)| {
                let mut files = files.iter();
                files.any(|(_, f)| claims[&(f.media_path_id.clone(), f.path.clone())] > 1)
            });
        }
    }

    pub fn known(&self, source: ImportSource, folder: &Path) -> Result<&Group, OperationError> {
        let mut groups = self.groups.iter();
        let group = groups.find(|group| group.source == source && group.folder == folder);
        group.ok_or_else(|| {
            let message = format!("folder: {}: not one the import waits for", folder.display());
            OperationError::new(ErrorKind::InvalidInput, message)
                .with_hint("import_get lists them as `unseen`")
        })
    }

    /// What `path` holds of the group's files. Blocks on file I/O.
    pub fn try_at(
        &self,
        items: &[SourceItem],
        group: &Group,
        path: &Path,
        library: Option<&Library>,
    ) -> Tried {
        let refused = |why: &str| Tried {
            looked: FolderLooked {
                path: path.display().to_string(),
                files_found: 0,
                files_differ: 0,
                refused: Some(why.to_owned()),
            },
            place: None,
            files: Vec::new(),
        };
        let Some(place) = place_of(library, path) else {
            return refused(IN_NO_MEDIA_PATH);
        };
        if !path.is_dir() {
            return refused(NO_FOLDER);
        }
        let media_paths = MediaPaths::of(library);
        let found = look(items, group, path, &media_paths, &media_paths.absent());
        let why = if found.same + found.differ == 0 {
            Some(NOTHING_THERE)
        } else if found.differ >= found.same {
            Some(OTHER_SIZES)
        } else {
            found.takes(&self.taken).then_some(ANOTHERS)
        };
        Tried {
            looked: found.shown(path, why),
            place: Some(place),
            files: found.files,
        }
    }

    /// Counts the files a folder just placed brings as found, so no second folder takes them.
    pub fn take(&mut self, tried: &Tried) {
        let files = tried.files.iter();
        self.taken
            .extend(files.map(|(_, f)| (f.media_path_id.clone(), f.path.clone())));
    }
}

/// The highest folder, from a title's root folder down to the one its own folder lies in, that
/// holds files of [`TITLES`] films or shows or more and none that is `seen`.
fn groups(items: &[SourceItem], seen: &[bool]) -> Vec<(PathBuf, Vec<usize>)> {
    let mut above: BTreeMap<PathBuf, (Vec<usize>, bool)> = BTreeMap::new();
    let mut chains: Vec<Vec<PathBuf>> = Vec::new();
    for (at, item) in items.iter().enumerate() {
        let chain = chain(item);
        for folder in &chain {
            let (titles, any_seen) = above.entry(folder.clone()).or_default();
            titles.push(at);
            *any_seen |= seen.get(at).copied().unwrap_or(false);
        }
        chains.push(chain);
    }
    let chosen: BTreeSet<&PathBuf> = chains
        .iter()
        .filter_map(|chain| {
            chain
                .iter()
                .find(|folder| above.get(*folder).is_some_and(|a| !a.1))
        })
        .collect();
    above
        .iter()
        .filter(|(folder, (titles, _))| chosen.contains(folder) && titles.len() >= TITLES)
        .map(|(folder, (titles, _))| (folder.clone(), titles.clone()))
        .collect()
}

/// The folders above the item's own, its root folder first; none when it has no file, or the
/// source gave no folder.
fn chain(item: &SourceItem) -> Vec<PathBuf> {
    let Some(parent) = item.folder.as_deref().and_then(Path::parent) else {
        return Vec::new();
    };
    if parent.parent().is_none() || !item.files.iter().any(|f| f.path.starts_with(parent)) {
        return Vec::new();
    }
    let root = item.root_folder.as_deref();
    let root = root.filter(|root| parent.starts_with(root) && root.parent().is_some());
    let Some(root) = root else {
        return vec![parent.to_owned()];
    };
    let mut chain = vec![root.to_owned()];
    let mut between: Vec<PathBuf> = parent
        .ancestors()
        .take_while(|folder| *folder != root)
        .map(Path::to_owned)
        .collect();
    between.reverse();
    chain.append(&mut between);
    chain
}

/// The item's files in `folder`, each by its path in it.
fn under<'a>(
    item: &'a SourceItem,
    folder: &'a Path,
) -> impl Iterator<Item = (&'a SourceFile, &'a Path)> {
    let files = item.files.iter();
    files.filter_map(move |file| Some((file, file.path.strip_prefix(folder).ok()?)))
}

/// Every folder [`LEVELS`] deep or less in a mounted Media path.
fn folders_here(media_paths: &MediaPaths, absent: &BTreeSet<MediaPathId>) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for (id, root) in media_paths.iter() {
        if absent.contains(id) {
            continue;
        }
        let mut level = vec![root.clone()];
        for _ in 0..LEVELS {
            let read = |dir: &PathBuf| bowerbird_library::folders_in(root, dir).unwrap_or_default();
            level = level.iter().flat_map(read).collect();
            all.extend(level.iter().cloned());
        }
    }
    all
}

#[derive(Debug, Default)]
struct Found {
    same: u32,
    differ: u32,
    /// Films or shows with a file there, every one at its size.
    titles: usize,
    files: Vec<(usize, FoundFile)>,
}

impl Found {
    fn takes(&self, taken: &HashSet<(MediaPathId, LibraryPath)>) -> bool {
        let mut files = self.files.iter();
        files.any(|(_, f)| taken.contains(&(f.media_path_id.clone(), f.path.clone())))
    }

    fn shown(&self, path: &Path, refused: Option<&str>) -> FolderLooked {
        FolderLooked {
            path: path.display().to_string(),
            files_found: self.same,
            files_differ: self.differ,
            refused: refused.map(str::to_owned),
        }
    }
}

/// The group's files at the same places in `here`.
fn look(
    items: &[SourceItem],
    group: &Group,
    here: &Path,
    media_paths: &MediaPaths,
    absent: &BTreeSet<MediaPathId>,
) -> Found {
    let mut found = Found::default();
    for &at in &group.items {
        let (mut same, mut differ) = (0, 0);
        for (file, inside) in under(&items[at], &group.folder) {
            let moved = SourceFile {
                path: here.join(inside),
                ..file.clone()
            };
            let there = find_files(media_paths, absent, slice::from_ref(&moved)).found;
            for one in there {
                if file.bytes == Some(one.bytes) {
                    same += 1;
                } else {
                    differ += 1;
                }
                found.files.push((at, one));
            }
        }
        found.same += same;
        found.differ += differ;
        found.titles += usize::from(same > 0 && differ == 0);
    }
    found
}

/// The one folder here that holds the group's files: those of [`TITLES`] films or shows and of
/// more than half of them, none at another size and none already found as another's. Of two, the
/// one with more files; none when they hold as many.
fn suggest(
    items: &[SourceItem],
    group: &Group,
    by_name: &HashMap<&OsStr, Vec<&Path>>,
    look: impl Fn(&Path) -> Found,
    taken: &HashSet<(MediaPathId, LibraryPath)>,
) -> Option<(FolderLooked, Vec<(usize, FoundFile)>)> {
    let mut hits: BTreeMap<&Path, usize> = BTreeMap::new();
    for &at in &group.items {
        let own = items[at].folder.as_deref();
        let Some(own) = own.and_then(|own| own.strip_prefix(&group.folder).ok()) else {
            continue;
        };
        let named = own.file_name().and_then(|name| by_name.get(name));
        for folder in named.into_iter().flatten() {
            let here = folder.ancestors().nth(own.components().count());
            if let Some(here) = here.filter(|_| folder.ends_with(own)) {
                *hits.entry(here).or_default() += 1;
            }
        }
    }
    let mut proven: Vec<(&Path, Found)> = hits
        .into_iter()
        .filter(|(_, titles)| *titles >= TITLES)
        .map(|(here, _)| (here, look(here)))
        .filter(|(_, found)| {
            found.differ == 0
                && found.titles >= TITLES
                && found.titles * 2 > group.items.len()
                && !found.takes(taken)
        })
        .collect();
    proven.sort_by_key(|(_, found)| std::cmp::Reverse(found.same));
    if let [(_, first), (_, second), ..] = proven.as_slice()
        && first.same == second.same
    {
        return None;
    }
    let (here, found) = proven.into_iter().next()?;
    Some((found.shown(here, None), found.files))
}

/// The Media path `path` is, or lies in, and where in it.
fn place_of(library: Option<&Library>, path: &Path) -> Option<Place> {
    let mut parts = path.components();
    if !path.is_absolute() || parts.any(|part| part == Component::ParentDir) {
        return None;
    }
    let media_paths = library.into_iter().flat_map(|library| &library.media_paths);
    media_paths
        .filter_map(|media_path| {
            let inside = path.strip_prefix(&media_path.path).ok()?;
            Some(Place {
                media_path_id: media_path.id.clone(),
                inside: inside.to_owned(),
            })
        })
        .next()
}

/// Whether a Title with other ids than the item's holds one of its `files`.
fn held_by_another(
    connection: &Connection,
    items: &[SourceItem],
    files: &[(usize, FoundFile)],
) -> Result<bool, StoreError> {
    let mut live: BTreeMap<&MediaPathId, HashSet<LibraryPath>> = BTreeMap::new();
    for (at, file) in files {
        if !live.contains_key(&file.media_path_id) {
            let paths = media_file::live_paths(connection, &file.media_path_id)?;
            live.insert(&file.media_path_id, paths.into_iter().collect());
        }
        let held = live.get(&file.media_path_id);
        if !held.is_some_and(|paths| paths.contains(&file.path)) {
            continue;
        }
        let item = &items[*at];
        for id in media_file::holding_titles_at(connection, &file.media_path_id, &file.path)? {
            let title = want::title(connection, &id)?;
            if title.kind.is_show() != item.kind.is_show() || title.ids.conflicts(&item.ids) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::{ExternalIds, Kind};

    use super::*;

    fn film(root: &str, folder: &str) -> SourceItem {
        SourceItem {
            kind: Kind::Film,
            name: folder.to_owned(),
            year: None,
            ids: ExternalIds::default(),
            monitored: true,
            show: None,
            files: vec![SourceFile {
                path: Path::new(folder).join("film.mkv"),
                bytes: Some(1),
                episodes: Vec::new(),
                cutoff_met: None,
                imported_at: None,
            }],
            tags: Vec::new(),
            root_folder: Some(root.into()),
            folder: Some(folder.into()),
            media_path_id: None,
            quality_profile: None,
        }
    }

    /// A folder is asked about only when nothing in it is seen, as high up as that holds, and
    /// never for one film alone.
    #[test]
    fn a_folder_is_unseen_when_no_file_of_two_titles_in_it_is_found() {
        type Case<'a> = (
            &'a str,
            &'a [(&'a str, &'a str, bool)],
            &'a [(&'a str, usize)],
        );
        let cases: &[Case] = &[
            (
                "a root folder with nothing seen, whatever lies between",
                &[
                    ("/data/movies", "/data/movies/Heat (1995)", false),
                    ("/data/movies", "/data/movies/R/Ronin (1998)", false),
                ],
                &[("/data/movies", 2)],
            ),
            (
                "files gone from a folder that is seen",
                &[
                    ("/data/movies", "/data/movies/Heat (1995)", true),
                    ("/data/movies", "/data/movies/Ronin (1998)", false),
                    ("/data/movies", "/data/movies/Flow (2024)", false),
                ],
                &[],
            ),
            (
                "one folder of a root folder that is seen",
                &[
                    ("/data", "/data/movies/Heat (1995)", true),
                    ("/data", "/data/kids/Flow (2024)", false),
                    ("/data", "/data/kids/Up (2009)", false),
                ],
                &[("/data/kids", 2)],
            ),
            (
                "one film alone",
                &[("/data/movies", "/data/movies/Heat (1995)", false)],
                &[],
            ),
            (
                "two disks",
                &[
                    ("/one", "/one/Heat (1995)", false),
                    ("/one", "/one/Ronin (1998)", false),
                    ("/two", "/two/Flow (2024)", false),
                    ("/two", "/two/Up (2009)", false),
                ],
                &[("/one", 2), ("/two", 2)],
            ),
            (
                "a root folder no longer in Radarr",
                &[
                    ("/gone", "/data/movies/Heat (1995)", false),
                    ("/gone", "/data/movies/Ronin (1998)", false),
                ],
                &[("/data/movies", 2)],
            ),
        ];
        for (case, films, expected) in cases {
            let items: Vec<SourceItem> = films.iter().map(|(r, f, _)| film(r, f)).collect();
            let seen: Vec<bool> = films.iter().map(|(.., seen)| *seen).collect();
            let found: Vec<(PathBuf, usize)> = groups(&items, &seen)
                .into_iter()
                .map(|(folder, titles)| (folder, titles.len()))
                .collect();
            let expected: Vec<(PathBuf, usize)> =
                expected.iter().map(|(f, n)| (f.into(), *n)).collect();
            assert_eq!(found, expected, "{case}");
        }
    }
}

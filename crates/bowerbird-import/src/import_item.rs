//! One film or show from Radarr or Sonarr brought into the Library: its Title, the files
//! it holds under a Media path, its Tags, and a Want or Profile for what it monitors.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use bowerbird_core::id::{MediaPathId, ProfileId, TitleId};
use bowerbird_core::{FileNumbering, Library, PartNumber, PartState, Tag, TagOrigin, Title};
use bowerbird_library::{LibraryPath, adopt_known};
use bowerbird_store::StoreError;
use bowerbird_store::{tag, want};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

use crate::monitored::{SourceFile, SourceItem};

/// What a run did, or has done so far.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ImportCounts {
    pub films: u32,
    pub shows: u32,
    /// Films and shows brought in so far.
    pub done: u32,
    pub titles_added: u32,
    pub wants_added: u32,
    /// Titles given the Profile, with nothing missing, or set never to upgrade.
    pub titles_set: u32,
    pub files_adopted: u32,
    /// Already in the Library.
    pub files_known: u32,
    /// Under no Media path: counted, never moved.
    pub files_outside: u32,
    /// Recorded by the source, not on disk.
    pub files_not_found: u32,
    pub tags_added: u32,
    /// Removed here, without ids, or unmonitored with nothing on disk.
    pub skipped: u32,
}

impl ImportCounts {
    pub fn add(&mut self, other: &Self) {
        self.titles_added += other.titles_added;
        self.wants_added += other.wants_added;
        self.titles_set += other.titles_set;
        self.files_adopted += other.files_adopted;
        self.files_known += other.files_known;
        self.files_outside += other.files_outside;
        self.files_not_found += other.files_not_found;
        self.tags_added += other.tags_added;
        self.skipped += other.skipped;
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
}

/// Where each of the item's files is: under a Media path and on disk, under none, or missing.
/// Reads the disk: call it off the async runtime.
pub fn find_files(
    media_paths: &MediaPaths,
    files: &[SourceFile],
) -> (Vec<FoundFile>, Vec<SourceFile>, u32) {
    let (mut found, mut outside, mut not_found) = (Vec::new(), Vec::new(), 0);
    for file in files {
        let Some((media_path_id, path)) = media_paths.locate(&file.path) else {
            outside.push(file.clone());
            continue;
        };
        match std::fs::metadata(&file.path) {
            Ok(meta) if meta.is_file() => found.push(FoundFile {
                media_path_id,
                path,
                bytes: meta.len(),
                episodes: file.episodes.clone(),
            }),
            _ => not_found += 1,
        }
    }
    (found, outside, not_found)
}

/// Brings one item in, in the caller's transaction, logging nothing. Only adds: a Title
/// with a Want, a Profile or never-upgrade keeps it, and a file the Library has a row for
/// stays as it is, so a second run changes nothing but what is new. A show's Want leaves out
/// the episodes of `outside`, files the source holds under no Media path; a film's Want ignores it.
pub fn import_item(
    connection: &Connection,
    item: &SourceItem,
    files: &[FoundFile],
    outside: &[SourceFile],
    profile_id: &ProfileId,
) -> Result<ImportCounts, StoreError> {
    let mut counts = ImportCounts::default();
    let ids = &item.ids;
    if ids.is_empty() {
        counts.skipped = 1;
        return Ok(counts);
    }
    let asks = item.monitored
        && match &item.show {
            None => !item.has_file,
            Some(show) => show.follow || !show.wanted_parts().is_empty(),
        };
    let title_id = if asks || !files.is_empty() {
        let picked = want::picked_title(connection, item.kind, &item.name, item.year, ids)?;
        let Some((title_id, created)) = picked else {
            counts.skipped = 1;
            return Ok(counts);
        };
        counts.titles_added = u32::from(created);
        title_id
    } else {
        // Nothing to adopt or ask for: only a Title already here has anything to take.
        match want::find(connection, item.kind, &item.name, item.year, ids)? {
            Some(title) if !title.removed => title.id,
            _ => {
                counts.skipped = 1;
                return Ok(counts);
            }
        }
    };
    adopt(connection, item, files, &title_id, &mut counts)?;
    counts.tags_added = add_tags(connection, &title_id, &item.tags)?;
    if let Some(media_path_id) = &item.media_path_id {
        want::pick_media_path_unless_picked(connection, &title_id, media_path_id)?;
    }
    let title = want::title(connection, &title_id)?;
    let open = want::of_title(connection, &title_id)?;
    if open.is_some() {
        return Ok(counts);
    }
    let available = available(connection, &title_id)?;
    if !item.monitored {
        if untouched(&title) && !available.is_empty() {
            let change = want::TitleChange {
                never_upgrade: Some(true),
                ..want::TitleChange::default()
            };
            want::set_title_in(connection, &title_id, &change)?;
            counts.titles_set = 1;
        }
        return Ok(counts);
    }
    let missing = match &item.show {
        // A film's one Part has no season or number.
        None => !item.has_file && available.is_empty(),
        Some(show) => show
            .wanted_parts()
            .iter()
            .any(|part| !available.contains(&Some(*part))),
    };
    if missing {
        let outside_parts = outside
            .iter()
            .flat_map(|file| file.episodes.iter().copied());
        let outside_parts = outside_parts.collect();
        let new = want::NewWant {
            kind: item.kind,
            name: item.name.clone(),
            year: item.year,
            ids: ids.clone(),
            scope: item
                .show
                .as_ref()
                .map(|show| show.scope(&outside_parts))
                .unwrap_or_default(),
            // A Profile a person chose stands.
            profile_id: title
                .profile_id
                .clone()
                .unwrap_or_else(|| profile_id.clone()),
        };
        want::ask_in(connection, new, Some(title_id))?;
        counts.wants_added = 1;
    } else if untouched(&title) {
        let change = want::TitleChange {
            profile_id: Some(profile_id.clone()),
            follow: item.show.as_ref().map(|show| show.follow),
            never_upgrade: None,
        };
        want::set_title_in(connection, &title_id, &change)?;
        counts.titles_set = 1;
    }
    Ok(counts)
}

/// Nobody decided on it: no Profile and not set never to upgrade.
fn untouched(title: &Title) -> bool {
    title.profile_id.is_none() && !title.never_upgrade
}

/// The Title's available Parts; a film's is `None`.
fn available(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<BTreeSet<Option<PartNumber>>, StoreError> {
    let parts = want::parts(connection, title_id)?;
    let available = parts
        .into_iter()
        .filter(|part| part.state == PartState::Available)
        .map(|part| {
            Some(PartNumber {
                season: part.season?,
                number: part.number?,
            })
        });
    Ok(available.collect())
}

fn adopt(
    connection: &Connection,
    item: &SourceItem,
    files: &[FoundFile],
    title_id: &TitleId,
    counts: &mut ImportCounts,
) -> Result<(), StoreError> {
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
        let adopted = adopt_known(
            connection,
            &file.media_path_id,
            &file.path,
            file.bytes,
            item.kind,
            &part_ids,
        )?;
        if adopted.is_some() {
            counts.files_adopted += 1;
        } else {
            counts.files_known += 1;
        }
    }
    Ok(())
}

/// The labels that make a Tag and the Title has no row for: one a person removed stays
/// removed.
fn add_tags(
    connection: &Connection,
    title_id: &TitleId,
    labels: &[String],
) -> Result<u32, StoreError> {
    let had: BTreeSet<String> = tag::list(connection, title_id)?
        .into_iter()
        .map(|tagged| tagged.tag.as_str().to_owned())
        .collect();
    let mut added = 0;
    let new: BTreeSet<Tag> = labels.iter().filter_map(|label| Tag::new(label)).collect();
    for tag in new {
        if had.contains(tag.as_str()) {
            continue;
        }
        tag::set(connection, title_id, &tag, TagOrigin::Added)?;
        added += 1;
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::{ExternalIds, Kind};

    use super::*;
    use crate::monitored::{EpisodeMonitoring, SeasonMonitoring, ShowMonitoring};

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
        assert_eq!(at("/srv/media"), None, "the Media path itself is no file");
    }

    async fn with_store<T: Send + 'static>(
        f: impl FnOnce(&mut Connection) -> Result<T, StoreError> + Send + 'static,
    ) -> T {
        let dir = tempfile::tempdir().unwrap();
        bowerbird_store::testing::store(&dir).call(f).await.unwrap()
    }

    fn film(name: &str, tmdb_id: u64, monitored: bool, file: Option<&str>) -> SourceItem {
        SourceItem {
            kind: Kind::Film,
            name: name.into(),
            year: Some(1999),
            ids: ExternalIds {
                tmdb_id: Some(tmdb_id),
                ..ExternalIds::default()
            },
            monitored,
            has_file: file.is_some(),
            show: None,
            files: Vec::new(),
            tags: vec!["4K Kids".into()],
            root_folder: None,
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
            has_file: false,
            show: Some(ShowMonitoring {
                seasons,
                follow: true,
            }),
            files: Vec::new(),
            tags: Vec::new(),
            root_folder: None,
            media_path_id: None,
            quality_profile: None,
        }
    }

    fn run(connection: &mut Connection, items: &[(SourceItem, Vec<FoundFile>)]) -> ImportCounts {
        let mut total = ImportCounts::default();
        for (item, files) in items {
            let transaction = connection.transaction().unwrap();
            let counts =
                import_item(&transaction, item, files, &[], &ProfileId::new("1080p")).unwrap();
            transaction.commit().unwrap();
            total.add(&counts);
        }
        total
    }

    #[tokio::test]
    async fn an_import_adds_once_and_a_second_run_changes_nothing() {
        with_store(|connection| {
            let matrix = film("The Matrix", 603, true, Some("x"));
            let gump = film("Forrest Gump", 13, false, Some("x"));
            let up = film("Up", 14160, true, None);
            let mut idless = film("Home Video", 1, true, None);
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
                    first.titles_set,
                    first.skipped
                ),
                (4, 3, 2, 2, 1),
                "{first:?}"
            );
            assert_eq!(first.tags_added, 3, "one Tag each for the films: {first:?}");
            let wants = want::list(connection, None, want::WantSort::State, 0, u32::MAX)?.0;
            let named: Vec<&str> = wants.iter().map(|w| w.title.name.as_str()).collect();
            assert_eq!(named, ["Up", "Breaking Bad"]);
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
                Some(ProfileId::new("1080p")),
                "held: upgraded"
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
            assert!(gump.never_upgrade, "unmonitored and held: never upgraded");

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
                    skipped: 1,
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
            assert!(!kept, "a removed Tag stays removed");
            assert_eq!(
                want::list(connection, None, want::WantSort::State, 0, u32::MAX)?
                    .0
                    .len(),
                2
            );
            Ok(())
        })
        .await;
    }
}

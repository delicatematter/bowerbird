//! A source's root folders, each matched to the Media path its Titles are picked for.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[cfg(test)]
use bowerbird_core::Tag;
use bowerbird_core::id::MediaPathId;
use bowerbird_core::store::StoreError;
use bowerbird_core::{ErrorKind, Library, OperationError};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

use crate::import::import_source::ImportSource;
use crate::import::monitored::{SourceFile, SourceItem};

/// The Library's Media paths, and the Media path the input names for a source root folder.
#[derive(Debug, Clone)]
pub struct RootFolders {
    media_paths: BTreeMap<MediaPathId, PathBuf>,
    given: BTreeMap<PathBuf, MediaPathId>,
}

/// One root folder of a source, as `import_check` shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct RootFolderFound {
    /// As the source gave it.
    pub path: String,
    /// Its films or shows.
    pub titles: u32,
    /// The Media path it matches: its Titles are picked for it. None: the placement rules
    /// choose.
    pub media_path_id: Option<MediaPathId>,
}

impl RootFolders {
    /// `given` is the input's `<source>_root_folders`, refused when it names no Media path or
    /// one folder twice (`/a` and `/a/`).
    pub fn of(
        library: Option<&Library>,
        given: BTreeMap<String, MediaPathId>,
        field: &str,
    ) -> Result<Self, OperationError> {
        let refused = |message: String| OperationError::new(ErrorKind::InvalidInput, message);
        let media_paths: BTreeMap<MediaPathId, PathBuf> = library
            .into_iter()
            .flat_map(|library| &library.media_paths)
            .map(|media_path| (media_path.id.clone(), media_path.path.clone()))
            .collect();
        let mut folders = BTreeMap::new();
        for (folder, media_path_id) in given {
            if !media_paths.contains_key(&media_path_id) {
                return Err(refused(format!(
                    "{field}: {folder}: no Media path {media_path_id}"
                )));
            }
            if folders
                .insert(PathBuf::from(&folder), media_path_id)
                .is_some()
            {
                return Err(refused(format!("{field}: {folder}: named twice")));
            }
        }
        Ok(Self {
            media_paths,
            given: folders,
        })
    }

    /// Adds what an earlier run kept for the folders the input does not name; one whose Media
    /// path is gone is passed over.
    pub fn with_kept(&mut self, kept: Vec<(PathBuf, MediaPathId)>) {
        for (folder, media_path_id) in kept {
            if self.media_paths.contains_key(&media_path_id) {
                self.given.entry(folder).or_insert(media_path_id);
            }
        }
    }

    /// Keeps the folders the input named, for the Imports Shadow runs by itself.
    pub fn keep(&self, connection: &Connection, source: ImportSource) -> Result<(), StoreError> {
        for (folder, media_path_id) in &self.given {
            connection.execute(
                "INSERT INTO import_root_folder (source, folder, media_path_id) VALUES (?1, ?2, ?3)
                 ON CONFLICT (source, folder) DO UPDATE SET media_path_id = excluded.media_path_id",
                (
                    source.as_str(),
                    folder.display().to_string(),
                    media_path_id.as_str(),
                ),
            )?;
        }
        Ok(())
    }

    /// The item's files, each at its place in this Bowerbird: one under a root folder that a
    /// person named a Media path for, and found at the same place under that Media path, is
    /// taken to lie there. Any other keeps the source's path. Blocks on file I/O.
    pub fn here(&self, item: &SourceItem) -> Vec<SourceFile> {
        let mounted = item.root_folder.as_deref().and_then(|folder| {
            let media_path = self.media_paths.get(self.given.get(folder)?)?;
            (media_path != folder).then_some((folder, media_path))
        });
        let mut files = item.files.clone();
        let Some((folder, media_path)) = mounted else {
            return files;
        };
        for file in &mut files {
            let under = |path: &PathBuf| file.path.starts_with(path);
            if self.media_paths.values().any(under) {
                continue;
            }
            if let Ok(inside) = file.path.strip_prefix(folder) {
                let here = media_path.join(inside);
                if here.is_file() {
                    file.path = here;
                }
            }
        }
        files
    }

    /// The Media path named for `folder`, else the one at its path (a trailing `/` aside).
    fn media_path(&self, folder: &Path) -> Option<&MediaPathId> {
        self.given.get(folder).or_else(|| {
            self.media_paths
                .iter()
                .find(|(_, path)| *path == folder)
                .map(|(id, _)| id)
        })
    }

    /// Sets the item's Media path to its root folder's.
    pub fn pick_for(&self, item: &mut SourceItem) {
        item.media_path_id = item
            .root_folder
            .as_deref()
            .and_then(|folder| self.media_path(folder))
            .cloned();
    }

    /// Each folder of `folders`, one per Title, with its count and Media path, by path.
    pub fn found<'a>(&self, folders: impl Iterator<Item = &'a Path>) -> Vec<RootFolderFound> {
        let mut counts: BTreeMap<&Path, u32> = BTreeMap::new();
        for folder in folders {
            *counts.entry(folder).or_default() += 1;
        }
        counts
            .into_iter()
            .map(|(folder, titles)| RootFolderFound {
                path: folder.display().to_string(),
                titles,
                media_path_id: self.media_path(folder).cloned(),
            })
            .collect()
    }
}

pub(crate) fn kept(
    connection: &Connection,
    source: ImportSource,
) -> Result<Vec<(PathBuf, MediaPathId)>, StoreError> {
    let mut statement = connection
        .prepare("SELECT folder, media_path_id FROM import_root_folder WHERE source = ?1")?;
    let rows = statement.query_map([source.as_str()], |row| {
        let folder: String = row.get(0)?;
        Ok((
            PathBuf::from(folder),
            MediaPathId::new(row.get::<_, String>(1)?),
        ))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(test)]
pub(crate) mod tests {
    use bowerbird_core::id::ProfileId;
    use bowerbird_core::{ExternalIds, Kind};
    use bowerbird_library::{MediaPathReason, media_path_choice};
    use bowerbird_wants::want;

    use super::*;
    use crate::import::import_item::import_item;

    /// Films at `/movies`, stand-up at `/standup`, and `/comedy` with no rule.
    pub(crate) fn library() -> Library {
        serde_json::from_value(serde_json::json!({
            "media_paths": [
                {"id": "standup", "path": "/standup", "placement": [{"kind": "film", "tags": ["standup"]}]},
                {"id": "movies", "path": "/movies", "placement": [{"kind": "film"}]},
                {"id": "comedy", "path": "/comedy"},
            ],
        }))
        .unwrap()
    }

    pub(crate) fn given(pairs: &[(&str, &str)]) -> BTreeMap<String, MediaPathId> {
        let pairs = pairs.iter();
        pairs
            .map(|(f, id)| (f.to_string(), MediaPathId::new(*id)))
            .collect()
    }

    fn wanted(name: &str, tmdb_id: u64, root_folder: &str) -> SourceItem {
        SourceItem {
            kind: Kind::Film,
            name: name.into(),
            year: Some(2021),
            ids: ExternalIds {
                tmdb_id: Some(tmdb_id),
                ..ExternalIds::default()
            },
            monitored: true,
            show: None,
            files: Vec::new(),
            tags: Vec::new(),
            root_folder: Some(root_folder.into()),
            media_path_id: None,
            quality_profile: None,
        }
    }

    /// Each Title's Media path, why, and whether it has the Tag `standup`, after importing
    /// `items` with `given`.
    async fn imported(
        given: BTreeMap<String, MediaPathId>,
        items: Vec<SourceItem>,
    ) -> Vec<(String, MediaPathReason, bool)> {
        let library = library();
        let folders = RootFolders::of(Some(&library), given, "radarr_root_folders").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_wants::testing::store(&dir);
        let titles = store
            .call(move |connection| {
                let mut titles = Vec::new();
                for mut item in items {
                    folders.pick_for(&mut item);
                    let profile_id = ProfileId::new("1080p-compressed");
                    import_item(connection, &item, &[], &[], &profile_id, Some("local"))?;
                    let ids = &item.ids;
                    let title = want::find(connection, item.kind, &item.name, item.year, ids)?
                        .expect("imported");
                    let placed = want::media_paths_of_title(connection, &title.id)?;
                    titles.push((title, placed));
                }
                Ok(titles)
            })
            .await
            .unwrap();
        let standup = Tag::new("standup").unwrap();
        titles
            .iter()
            .map(|(title, placed)| {
                let choice = media_path_choice::choose(&library, title, placed).unwrap();
                (
                    choice.media_path_id.to_string(),
                    choice.reason,
                    title.tags.contains(&standup),
                )
            })
            .collect()
    }

    #[tokio::test]
    async fn a_film_in_a_root_folder_is_picked_for_its_media_path_and_gains_no_tag() {
        let placed = imported(
            given(&[]),
            vec![
                wanted("Inside", 823754, "/standup/"),
                wanted("Heat", 949, "/movies"),
                wanted("Flow", 823219, "/animation"),
            ],
        )
        .await;
        assert_eq!(
            placed,
            [
                ("standup".into(), MediaPathReason::Picked, false),
                ("movies".into(), MediaPathReason::Picked, false),
                ("movies".into(), MediaPathReason::Rule, false),
            ],
            "/animation has no Media path, so the rules choose"
        );
        let named = imported(
            given(&[("/standup", "comedy")]),
            vec![wanted("Inside", 823754, "/standup/")],
        )
        .await;
        assert_eq!(
            named,
            [("comedy".into(), MediaPathReason::Picked, false)],
            "the input's Media path over the one at /standup"
        );
    }

    /// A Radarr that mounts the same folder at another path: its files are found here. One not
    /// on disk here keeps its path, so it reads outside and is not wanted.
    #[test]
    fn a_file_under_a_named_root_folder_lies_at_the_same_place_here() {
        let dir = tempfile::tempdir().unwrap();
        let at = |id: &str| dir.path().join(id);
        for held in ["films/Heat (1995)/Heat.mkv", "tv/Heat (1995)/Heat.mkv"] {
            let held = dir.path().join(held);
            std::fs::create_dir_all(held.parent().unwrap()).unwrap();
            std::fs::write(held, b"video").unwrap();
        }
        let library: Library = serde_json::from_value(serde_json::json!({"media_paths": [
            {"id": "films", "path": at("films")}, {"id": "tv", "path": at("tv")},
        ]}))
        .unwrap();
        let folders = |given: &[(&str, &str)]| {
            RootFolders::of(Some(&library), self::given(given), "radarr_root_folders").unwrap()
        };
        let here = |folders: &RootFolders, root: &str, path: &Path| {
            let mut item = wanted("Heat", 949, root);
            item.files = vec![SourceFile {
                path: path.into(),
                episodes: Vec::new(),
                cutoff_met: None,
            }];
            folders.here(&item)[0].path.clone()
        };
        let named = folders(&[("/data/movies", "films")]);
        let theirs = Path::new("/data/movies/Heat (1995)/Heat.mkv");
        let ours = at("films").join("Heat (1995)/Heat.mkv");
        assert_eq!(here(&named, "/data/movies", theirs), ours);
        let gone = Path::new("/data/movies/Ronin (1998)/Ronin.mkv");
        assert_eq!(here(&named, "/data/movies", gone), gone);
        assert_eq!(here(&folders(&[]), "/data/movies", theirs), theirs);
        let tv = at("tv");
        let seen = tv.join("Heat (1995)/Heat.mkv");
        let sorted = folders(&[(tv.to_str().unwrap(), "films")]);
        let kept = here(&sorted, tv.to_str().unwrap(), &seen);
        assert_eq!(kept, seen, "at a path both see, nothing is moved");
    }

    #[tokio::test]
    async fn a_later_import_takes_the_media_path_confirmed_for_a_root_folder() {
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_wants::testing::store(&dir);
        let folders = |given: &[(&str, &str)]| {
            RootFolders::of(Some(&library()), self::given(given), "radarr_root_folders").unwrap()
        };
        let first = folders(&[("/data", "movies"), ("/live", "standup")]);
        let kept = store
            .call(move |c| {
                first.keep(c, ImportSource::Radarr)?;
                Ok((
                    kept(c, ImportSource::Radarr)?,
                    kept(c, ImportSource::Sonarr)?,
                ))
            })
            .await
            .unwrap();
        assert!(kept.1.is_empty(), "each source its own");
        let mut later = folders(&[("/live", "comedy")]);
        let gone = (PathBuf::from("/old"), MediaPathId::new("removed"));
        later.with_kept(kept.0.into_iter().chain([gone]).collect());
        let picks = |folder: &str| later.media_path(Path::new(folder)).map(MediaPathId::as_str);
        assert_eq!(picks("/data"), Some("movies"));
        assert_eq!(picks("/live"), Some("comedy"), "the input's wins");
        assert_eq!(picks("/old"), None, "its Media path is gone");
    }

    #[test]
    fn a_root_folder_named_for_no_media_path_is_refused() {
        let refused = RootFolders::of(
            Some(&library()),
            given(&[("/standup", "nope")]),
            "radarr_root_folders",
        )
        .unwrap_err();
        assert_eq!(refused.kind, ErrorKind::InvalidInput);
        assert_eq!(
            refused.message,
            "radarr_root_folders: /standup: no Media path nope"
        );
    }
}

//! A source's root folders, each matched to the Media path its Titles are picked for.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[cfg(test)]
use bowerbird_core::Tag;
use bowerbird_core::id::MediaPathId;
use bowerbird_core::{ErrorKind, Library, OperationError};
use schemars::JsonSchema;
use serde::Serialize;

use crate::import::monitored::SourceItem;

/// The Library's Media paths, and the Media path the input names for a source root folder.
#[derive(Debug)]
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

#[cfg(test)]
pub(crate) mod tests {
    use bowerbird_core::id::ProfileId;
    use bowerbird_core::{ExternalIds, Kind};
    use bowerbird_library::{MediaPathReason, media_path_choice};
    use bowerbird_wants::want;

    use super::*;
    use crate::import::import_item::{Mapped, Upgrades, import_item};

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
                    import_item(
                        connection,
                        &item,
                        &[],
                        &[],
                        Mapped {
                            profile_id: &profile_id,
                            upgrades: Upgrades::On,
                        },
                        Some("local"),
                    )?;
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

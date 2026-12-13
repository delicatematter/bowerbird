//! A source's root folders, each matched to the Media path whose Tag its Titles take.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bowerbird_core::id::MediaPathId;
use bowerbird_core::{ErrorKind, Library, OperationError, Tag};
use schemars::JsonSchema;
use serde::Serialize;

use crate::monitored::SourceItem;

/// The Library's Media paths that hold a Tag, and the Media path the input names for a source root folder.
#[derive(Debug)]
pub struct RootFolders {
    media_paths: BTreeMap<MediaPathId, (PathBuf, Tag)>,
    given: BTreeMap<PathBuf, MediaPathId>,
}

/// One root folder of a source, as `import_check` shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct RootFolderFound {
    /// As the source gave it.
    pub path: String,
    /// Its films or shows.
    pub titles: u32,
    /// The Media path it matches; none and its Titles get no Tag from it.
    pub media_path_id: Option<MediaPathId>,
}

impl RootFolders {
    /// `given` is the input's `<source>_root_folders`, refused when it names no Media path, a Media path
    /// holding no Tag, or one folder twice (`/a` and `/a/`).
    pub fn of(
        library: Option<&Library>,
        given: BTreeMap<String, MediaPathId>,
        field: &str,
    ) -> Result<Self, OperationError> {
        let refused = |message: String| OperationError::new(ErrorKind::InvalidInput, message);
        let listed = library.map(|library| &library.media_paths);
        let media_paths: BTreeMap<MediaPathId, (PathBuf, Tag)> = listed
            .into_iter()
            .flatten()
            .filter_map(|(id, media_path)| {
                Some((
                    id.clone(),
                    (media_path.path.clone(), media_path.holds.clone()?),
                ))
            })
            .collect();
        let mut folders = BTreeMap::new();
        for (folder, media_path_id) in given {
            if !media_paths.contains_key(&media_path_id) {
                let named =
                    listed.is_some_and(|media_paths| media_paths.contains_key(&media_path_id));
                return Err(refused(if named {
                    format!("{field}: {folder}: Media path {media_path_id} holds no Tag")
                } else {
                    format!("{field}: {folder}: no Media path {media_path_id}")
                }));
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

    /// The Media path named for `folder`, else the one at its path (a trailing `/` aside), and the
    /// Tag it holds.
    fn media_path(&self, folder: &Path) -> Option<(&MediaPathId, &Tag)> {
        let named = self
            .given
            .get(folder)
            .and_then(|id| self.media_paths.get_key_value(id));
        let found = named.or_else(|| {
            let mut at = self.media_paths.iter();
            at.find(|(_, (path, _))| path == folder)
        });
        found.map(|(id, (_, tag))| (id, tag))
    }

    /// Adds the Tag the item's root folder's Media path holds to its tags.
    pub fn tag_item(&self, item: &mut SourceItem) {
        let tag = item
            .root_folder
            .as_deref()
            .and_then(|folder| self.media_path(folder));
        item.tags
            .extend(tag.map(|(_, tag)| tag.as_str().to_owned()));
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
                media_path_id: self.media_path(folder).map(|(id, _)| id.clone()),
            })
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use bowerbird_core::id::ProfileId;
    use bowerbird_core::{ExternalIds, Kind};
    use bowerbird_library::{MediaPathReason, TitleMediaPaths, media_path_choice};
    use bowerbird_store::want;

    use super::*;
    use crate::import_item::import_item;

    /// Films at `/movies`, stand-up at `/comedy`, and `/standup` holding nothing.
    pub(crate) fn library() -> Library {
        serde_json::from_value(serde_json::json!({
            "media_paths": {
                "movies": {"path": "/movies", "holds": "film"},
                "comedy": {"path": "/comedy", "holds": "standup"},
                "standup": {"path": "/standup"},
            },
            "default_media_path": "standup",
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
            has_file: false,
            show: None,
            files: Vec::new(),
            tags: Vec::new(),
            root_folder: Some(root_folder.into()),
        }
    }

    #[tokio::test]
    async fn a_titles_root_folder_gives_it_the_tag_its_media_path_holds() {
        let library = library();
        let folders = RootFolders::of(
            Some(&library),
            given(&[("/standup", "comedy")]),
            "radarr_root_folders",
        )
        .unwrap();
        let items = [
            wanted("Inside", 823754, "/standup/"),
            wanted("Heat", 949, "/movies"),
            wanted("Flow", 823219, "/animation"),
        ];
        let dir = tempfile::tempdir().unwrap();
        let store = bowerbird_store::testing::store(&dir);
        let titles = store
            .call(move |connection| {
                let mut titles = Vec::new();
                for mut item in items {
                    folders.tag_item(&mut item);
                    let profile_id = ProfileId::new("1080p");
                    import_item(connection, &item, &[], &[], &profile_id)?;
                    let ids = &item.ids;
                    titles.push(want::find(
                        connection, item.kind, &item.name, item.year, ids,
                    )?);
                }
                Ok(titles)
            })
            .await
            .unwrap();
        let standup = Tag::new("standup").unwrap();
        let placed: Vec<(bool, String, MediaPathReason)> = titles
            .iter()
            .map(|title| {
                let title = title.as_ref().unwrap();
                let choice =
                    media_path_choice::choose(&library, title, &TitleMediaPaths::default());
                let tagged = title.tags.contains(&standup);
                (tagged, choice.media_path_id.to_string(), choice.reason)
            })
            .collect();
        assert_eq!(
            placed,
            [
                (true, "comedy".into(), MediaPathReason::Holds),
                (false, "movies".into(), MediaPathReason::Holds),
                (false, "movies".into(), MediaPathReason::Holds),
            ],
            "the input's Media path over the one at /standup; /animation has none, so no standup Tag"
        );
    }

    #[test]
    fn a_media_path_holding_no_tag_matches_no_folder() {
        let folders = RootFolders::of(Some(&library()), given(&[]), "radarr_root_folders");
        let found = folders.unwrap().found([Path::new("/standup")].into_iter());
        assert_eq!(found[0].media_path_id, None);
        let refused = RootFolders::of(
            Some(&library()),
            given(&[("/animation", "standup")]),
            "radarr_root_folders",
        )
        .unwrap_err();
        assert_eq!(
            refused.message,
            "radarr_root_folders: /animation: Media path standup holds no Tag"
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

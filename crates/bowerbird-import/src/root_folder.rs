//! A source's root folders, each matched to the Root whose Tag its Titles take.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bowerbird_core::id::RootId;
use bowerbird_core::{ErrorKind, Library, OperationError, Tag};
use schemars::JsonSchema;
use serde::Serialize;

use crate::monitored::SourceItem;

/// The Library's Roots that hold a Tag, and the Root the input names for a source root folder.
#[derive(Debug)]
pub struct RootFolders {
    roots: BTreeMap<RootId, (PathBuf, Tag)>,
    given: BTreeMap<PathBuf, RootId>,
}

/// One root folder of a source, as `import_check` shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct RootFolderFound {
    /// As the source gave it.
    pub path: String,
    /// Its films or shows.
    pub titles: u32,
    /// The Root it matches; none and its Titles get no Tag from it.
    pub root_id: Option<RootId>,
}

impl RootFolders {
    /// `given` is the input's `<source>_root_folders`, refused when it names no Root, a Root
    /// holding no Tag, or one folder twice (`/a` and `/a/`).
    pub fn of(
        library: Option<&Library>,
        given: BTreeMap<String, RootId>,
        field: &str,
    ) -> Result<Self, OperationError> {
        let refused = |message: String| OperationError::new(ErrorKind::InvalidInput, message);
        let listed = library.map(|library| &library.roots);
        let roots: BTreeMap<RootId, (PathBuf, Tag)> = listed
            .into_iter()
            .flatten()
            .filter_map(|(id, root)| Some((id.clone(), (root.path.clone(), root.holds.clone()?))))
            .collect();
        let mut folders = BTreeMap::new();
        for (folder, root_id) in given {
            if !roots.contains_key(&root_id) {
                let named = listed.is_some_and(|roots| roots.contains_key(&root_id));
                return Err(refused(if named {
                    format!("{field}: {folder}: Root {root_id} holds no Tag")
                } else {
                    format!("{field}: {folder}: no Root {root_id}")
                }));
            }
            if folders.insert(PathBuf::from(&folder), root_id).is_some() {
                return Err(refused(format!("{field}: {folder}: named twice")));
            }
        }
        Ok(Self {
            roots,
            given: folders,
        })
    }

    /// The Root named for `folder`, else the one at its path (a trailing `/` aside), and the
    /// Tag it holds.
    fn root(&self, folder: &Path) -> Option<(&RootId, &Tag)> {
        let named = self
            .given
            .get(folder)
            .and_then(|id| self.roots.get_key_value(id));
        let found = named.or_else(|| {
            let mut at = self.roots.iter();
            at.find(|(_, (path, _))| path == folder)
        });
        found.map(|(id, (_, tag))| (id, tag))
    }

    /// Adds the Tag the item's root folder's Root holds to its tags.
    pub fn tag_item(&self, item: &mut SourceItem) {
        let tag = item
            .root_folder
            .as_deref()
            .and_then(|folder| self.root(folder));
        item.tags
            .extend(tag.map(|(_, tag)| tag.as_str().to_owned()));
    }

    /// Each folder of `folders`, one per Title, with its count and Root, by path.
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
                root_id: self.root(folder).map(|(id, _)| id.clone()),
            })
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use bowerbird_core::id::ProfileId;
    use bowerbird_core::{ExternalIds, Kind};
    use bowerbird_library::{RootReason, TitleRoots, root_choice};
    use bowerbird_store::want;

    use super::*;
    use crate::import_item::import_item;

    /// Films at `/movies`, stand-up at `/comedy`, and `/standup` holding nothing.
    pub(crate) fn library() -> Library {
        serde_json::from_value(serde_json::json!({
            "roots": {
                "movies": {"path": "/movies", "holds": "film"},
                "comedy": {"path": "/comedy", "holds": "standup"},
                "standup": {"path": "/standup"},
            },
            "default_root": "standup",
        }))
        .unwrap()
    }

    pub(crate) fn given(pairs: &[(&str, &str)]) -> BTreeMap<String, RootId> {
        let pairs = pairs.iter();
        pairs
            .map(|(f, id)| (f.to_string(), RootId::new(*id)))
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
    async fn a_titles_root_folder_gives_it_the_tag_its_root_holds() {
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
        let placed: Vec<(bool, String, RootReason)> = titles
            .iter()
            .map(|title| {
                let title = title.as_ref().unwrap();
                let choice = root_choice::choose(&library, title, &TitleRoots::default());
                let tagged = title.tags.contains(&standup);
                (tagged, choice.root_id.to_string(), choice.reason)
            })
            .collect();
        assert_eq!(
            placed,
            [
                (true, "comedy".into(), RootReason::Holds),
                (false, "movies".into(), RootReason::Holds),
                (false, "movies".into(), RootReason::Holds),
            ],
            "the input's Root over the one at /standup; /animation has none, so no standup Tag"
        );
    }

    #[test]
    fn a_root_holding_no_tag_matches_no_folder() {
        let folders = RootFolders::of(Some(&library()), given(&[]), "radarr_root_folders");
        let found = folders.unwrap().found([Path::new("/standup")].into_iter());
        assert_eq!(found[0].root_id, None);
        let refused = RootFolders::of(
            Some(&library()),
            given(&[("/animation", "standup")]),
            "radarr_root_folders",
        )
        .unwrap_err();
        assert_eq!(
            refused.message,
            "radarr_root_folders: /animation: Root standup holds no Tag"
        );
    }

    #[test]
    fn a_root_folder_named_for_no_root_is_refused() {
        let refused = RootFolders::of(
            Some(&library()),
            given(&[("/standup", "nope")]),
            "radarr_root_folders",
        )
        .unwrap_err();
        assert_eq!(refused.kind, ErrorKind::InvalidInput);
        assert_eq!(
            refused.message,
            "radarr_root_folders: /standup: no Root nope"
        );
    }
}

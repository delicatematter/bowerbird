//! The folder qBittorrent picks for a torrent added without a save path, as its
//! `SessionImpl::suggestedSavePath` and `categorySavePath` do.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// Of `app/preferences`, only these: it holds passwords too.
#[derive(Debug, Deserialize)]
pub(crate) struct Preferences {
    pub(crate) save_path: PathBuf,
    #[serde(default)]
    auto_tmm_enabled: bool,
    #[serde(default)]
    use_category_paths_in_manual_mode: bool,
    #[serde(default)]
    use_subcategories: bool,
}

/// One of `torrents/categories`.
#[derive(Debug, Deserialize)]
pub(crate) struct Category {
    /// Empty when the category has no folder of its own.
    #[serde(rename = "savePath", default)]
    save_path: PathBuf,
}

impl Preferences {
    /// Whether a category's folder counts; else every torrent goes to `save_path`.
    pub(crate) fn by_category(&self) -> bool {
        self.auto_tmm_enabled || self.use_category_paths_in_manual_mode
    }

    /// The category's own folder, a relative one under `save_path`; without one, a folder
    /// named after it, which for a subcategory `a/b` is under `a`'s.
    pub(crate) fn category_folder(
        &self,
        categories: &HashMap<String, Category>,
        name: &str,
    ) -> PathBuf {
        let own = (categories.get(name))
            .map(|category| category.save_path.as_path())
            .filter(|path| !path.as_os_str().is_empty());
        match (own, name.rsplit_once('/')) {
            (Some(own), _) => self.save_path.join(own),
            (None, Some((parent, leaf))) if self.use_subcategories => {
                self.category_folder(categories, parent).join(leaf)
            }
            (None, _) => self.save_path.join(Path::new(name)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_category_without_a_folder_gets_one_named_after_it() {
        let folder = |subcategories: bool, categories: serde_json::Value, name: &str| {
            let preferences: Preferences = serde_json::from_value(json!({
                "save_path": "/downloads", "use_subcategories": subcategories,
            }))
            .unwrap();
            let categories = serde_json::from_value(categories).unwrap();
            preferences.category_folder(&categories, name)
        };
        let unset = json!({"films": {"name": "films", "savePath": ""}});
        let own = json!({"films": {"savePath": "/films"}});
        assert_eq!(
            folder(false, json!({}), "films"),
            Path::new("/downloads/films")
        );
        assert_eq!(folder(false, unset, "films"), Path::new("/downloads/films"));
        assert_eq!(folder(false, own.clone(), "films"), Path::new("/films"));
        let relative = json!({"films": {"savePath": "in"}});
        assert_eq!(folder(false, relative, "films"), Path::new("/downloads/in"));
        assert_eq!(
            folder(true, own.clone(), "films/new"),
            Path::new("/films/new")
        );
        assert_eq!(
            folder(false, own, "films/new"),
            Path::new("/downloads/films/new")
        );
    }
}

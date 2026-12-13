//! Which Media path a Title's files go to: the one already holding them, the one picked, the one
//! holding its narrowest Tag, else the default.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use bowerbird_core::id::MediaPathId;
use bowerbird_core::{KindReceiver, Library, Tag, Title, ValidationError};
use schemars::JsonSchema;
use serde::Serialize;

use crate::own_folders::OwnFolders;

/// Chooses a Media path for a Title from the one Library's Config. Cheap to clone.
#[derive(Clone)]
pub struct MediaPathChooser {
    libraries: KindReceiver<Library>,
    own_folders: OwnFolders,
}

/// Where a Title's files go, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct MediaPathChoice {
    pub media_path_id: MediaPathId,
    /// The Media path's absolute path.
    pub path: PathBuf,
    pub reason: MediaPathReason,
    /// Every Media path that holds one of the Title's Tags, in the order they are chosen: one
    /// holding a narrower Tag before one holding `film` or `show`, then by name. A person
    /// may pick any of them at want_add.
    pub holders: Vec<MediaPathId>,
}

bowerbird_core::text_enum! {
    pub enum MediaPathReason ("media path reason") {
        /// The Title's files are in this Media path, so the rest go there too.
        AlreadyThere = "already_there",
        /// Picked at want_add.
        Picked = "picked",
        /// The Media path holds one of the Title's Tags.
        Holds = "holds",
        /// No Media path holds any of its Tags.
        Default = "default",
    }
}

/// What the store knows of a Title's Media path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TitleMediaPaths {
    /// The Media path its live files are in.
    pub current: Option<MediaPathId>,
    /// The Media path a person picked at want_add.
    pub picked: Option<MediaPathId>,
}

impl MediaPathChooser {
    pub fn new(libraries: KindReceiver<Library>) -> Self {
        Self {
            libraries,
            own_folders: OwnFolders::default(),
        }
    }

    /// The folders no Media path may overlap; none unless given.
    pub fn with_own_folders(self, own_folders: OwnFolders) -> Self {
        Self {
            own_folders,
            ..self
        }
    }

    pub fn own_folders(&self) -> &OwnFolders {
        &self.own_folders
    }

    /// The one Library, as Config holds it now.
    pub fn library(&self) -> Option<Library> {
        Library::of(&self.libraries.borrow()).cloned()
    }

    /// Changes as Config applies them.
    pub fn config(&self) -> &KindReceiver<Library> {
        &self.libraries
    }

    /// The Media path for `title`. `None` without a Library.
    pub fn choose(&self, title: &Title, placed: &TitleMediaPaths) -> Option<MediaPathChoice> {
        Some(choose(&self.library()?, title, placed))
    }
}

/// For `Config::kind_checked`: a Media path overlapping `own_folders` or another Media path is
/// refused at load and save.
pub fn validate_library(
    own_folders: &OwnFolders,
) -> impl Fn(&Library) -> Vec<ValidationError> + Send + Sync + 'static {
    let own_folders = own_folders.clone();
    move |library: &Library| own_folders.validate(library)
}

/// For `Config::kind_checked`: a save refuses a Media path whose folder is missing or unreadable
/// (#818), but only one new or moved since `before`, so an unmounted drive neither keeps the
/// Library from loading nor blocks an edit to the rest. A read-only folder saves: that is a
/// Warning. Blocks on file I/O.
pub fn library_on_save(library: &Library, before: Option<&Library>) -> Vec<ValidationError> {
    library
        .media_paths
        .iter()
        .filter(|(id, media_path)| {
            before
                .and_then(|before| before.media_path(id))
                .is_none_or(|was| was.path != media_path.path)
        })
        .filter_map(|(id, media_path)| {
            let why = unreadable(&media_path.path)?;
            Some(ValidationError::new(format!("media_paths.{id}.path"), why))
        })
        .collect()
}

fn unreadable(path: &Path) -> Option<&'static str> {
    match std::fs::metadata(path) {
        Ok(found) if !found.is_dir() => return Some("not a folder"),
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::PermissionDenied => return Some("cannot be read"),
        Err(_) => return Some("no such folder"),
    }
    std::fs::read_dir(path).err().map(|_| "cannot be read")
}

/// A Title with files in a Media path stays there, so a show never splits across Media paths when its
/// Tags or the Media paths change. A Media path no longer in Config is passed over.
pub fn choose(library: &Library, title: &Title, placed: &TitleMediaPaths) -> MediaPathChoice {
    let holders: Vec<MediaPathId> = held(library)
        .into_iter()
        .filter(|(tag, _)| title.tags.contains(tag))
        .map(|(_, id)| id.clone())
        .collect();
    let known = |id: &Option<MediaPathId>| id.clone().filter(|id| library.media_path(id).is_some());
    let (media_path_id, reason) = if let Some(current) = known(&placed.current) {
        (current, MediaPathReason::AlreadyThere)
    } else if let Some(picked) = known(&placed.picked) {
        (picked, MediaPathReason::Picked)
    } else if let Some(first) = holders.first() {
        (first.clone(), MediaPathReason::Holds)
    } else {
        (library.default_media_path.clone(), MediaPathReason::Default)
    };
    MediaPathChoice {
        path: library
            .media_path(&media_path_id)
            .map(|media_path| media_path.path.clone())
            .unwrap_or_default(),
        media_path_id,
        reason,
        holders,
    }
}

/// Each Tag a Media path holds, with it, in the order `choose` tries them: a narrower Tag
/// before `film` or `show`, then by Media path.
fn held(library: &Library) -> Vec<(&Tag, &MediaPathId)> {
    let mut held: Vec<(&Tag, &MediaPathId)> = library
        .media_paths
        .iter()
        .filter_map(|(id, media_path)| Some((media_path.holds.as_ref()?, id)))
        .collect();
    held.sort_by_key(|(tag, id)| (tag.is_broad(), *id));
    held
}

/// The Tags `title_list`'s `holds` sorts Titles by, in `choose`'s order: those Media paths
/// hold, then `film` and `show` where none does, one of which the Classifier gives every Title.
pub fn holds_order(library: &Library) -> Vec<Tag> {
    let mut order: Vec<Tag> = held(library)
        .into_iter()
        .map(|(tag, _)| tag.clone())
        .collect();
    for broad in Tag::broad() {
        if !order.contains(&broad) {
            order.push(broad);
        }
    }
    order
}

/// The Media paths a person may pick for `title` at want_add, in the order offered:
/// `choice`'s, its other holders, the default, the rest by name. One holding `film` or `show`
/// is left out for a Title without that Tag. Only `choice`'s when the files are already there.
pub fn offered(library: &Library, title: &Title, choice: &MediaPathChoice) -> Vec<MediaPathId> {
    if choice.reason == MediaPathReason::AlreadyThere {
        return vec![choice.media_path_id.clone()];
    }
    let order = std::iter::once(&choice.media_path_id)
        .chain(&choice.holders)
        .chain(std::iter::once(&library.default_media_path))
        .chain(library.media_paths.keys());
    let mut offered: Vec<MediaPathId> = Vec::new();
    for id in order {
        let Some(media_path) = library.media_path(id) else {
            continue;
        };
        let other_kind = media_path
            .holds
            .as_ref()
            .is_some_and(|tag| tag.is_broad() && !title.tags.contains(tag));
        if offered.contains(id) || (other_kind && *id != choice.media_path_id) {
            continue;
        }
        offered.push(id.clone());
    }
    offered
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use bowerbird_core::id::TitleId;
    use bowerbird_core::{Kind, MediaPath, Storage, Tag};

    use super::*;

    /// Three media paths, plus one that holds nothing in particular.
    fn library() -> Library {
        let media_path = |path: &str, holds: Option<&str>| MediaPath {
            path: path.into(),
            storage: Storage::default(),
            holds: holds.and_then(Tag::new),
        };
        Library {
            media_paths: BTreeMap::from([
                (
                    MediaPathId::new("comedy"),
                    media_path("/comedy", Some("comedy")),
                ),
                (MediaPathId::new("misc"), media_path("/misc", None)),
                (
                    MediaPathId::new("movies"),
                    media_path("/movies", Some("film")),
                ),
                (
                    MediaPathId::new("series"),
                    media_path("/series", Some("show")),
                ),
                (
                    MediaPathId::new("standup"),
                    media_path("/standup", Some("standup")),
                ),
            ]),
            default_media_path: MediaPathId::new("misc"),
            naming: Default::default(),
            max_gone_percent: 10,
            auto_adopt: true,
            adopted_profile: None,
            adopted_follow: false,
        }
    }

    fn title(kind: Kind, tags: &[&str]) -> Title {
        Title {
            id: TitleId::generate(),
            kind,
            name: "Inside".into(),
            year: Some(2021),
            ids: Default::default(),
            poster: None,
            aliases: Vec::new(),
            profile_id: None,
            never_upgrade: false,
            follow: false,
            removed: false,
            needs_pick: false,
            tags: tags.iter().filter_map(|tag| Tag::new(tag)).collect(),
            show_type: None,
            status: None,
        }
    }

    #[test]
    fn a_person_is_offered_the_choice_its_holders_the_default_then_the_rest() {
        let offered = |title: &Title, placed: TitleMediaPaths| {
            let library = library();
            let choice = choose(&library, title, &placed);
            let ids = offered(&library, title, &choice);
            ids.iter()
                .map(|id| id.as_str().to_owned())
                .collect::<Vec<_>>()
        };
        let special = title(Kind::Film, &["film", "standup", "comedy"]);
        assert_eq!(
            offered(&special, TitleMediaPaths::default()),
            ["comedy", "standup", "movies", "misc"],
            "no show's Media path for a film"
        );
        let show = title(Kind::Anime, &["anime", "show"]);
        assert_eq!(
            offered(&show, TitleMediaPaths::default()),
            ["series", "misc", "comedy", "standup"]
        );
        let there = TitleMediaPaths {
            current: Some(MediaPathId::new("series")),
            picked: None,
        };
        assert_eq!(
            offered(&special, there),
            ["series"],
            "files already there leave no choice"
        );
    }

    #[test]
    fn a_title_goes_to_the_media_path_that_holds_its_narrowest_tag() {
        let film = title(Kind::Film, &["film", "drama"]);
        let special = title(Kind::Film, &["film", "standup", "comedy"]);
        let show = title(Kind::Anime, &["anime", "show"]);
        let bare = title(Kind::Film, &["documentary"]);
        let placed = |current: Option<&str>, picked: Option<&str>| TitleMediaPaths {
            current: current.map(MediaPathId::new),
            picked: picked.map(MediaPathId::new),
        };
        let cases: &[(&Title, TitleMediaPaths, &str, MediaPathReason, &[&str])] = &[
            (
                &film,
                placed(None, None),
                "movies",
                MediaPathReason::Holds,
                &["movies"],
            ),
            (
                &show,
                placed(None, None),
                "series",
                MediaPathReason::Holds,
                &["series"],
            ),
            // Narrower Tags first, then by name.
            (
                &special,
                placed(None, None),
                "comedy",
                MediaPathReason::Holds,
                &["comedy", "standup", "movies"],
            ),
            (
                &bare,
                placed(None, None),
                "misc",
                MediaPathReason::Default,
                &[],
            ),
            (
                &special,
                placed(None, Some("standup")),
                "standup",
                MediaPathReason::Picked,
                &["comedy", "standup", "movies"],
            ),
            // Files already in a Media path keep the Title there, whatever was picked.
            (
                &film,
                placed(Some("series"), Some("movies")),
                "series",
                MediaPathReason::AlreadyThere,
                &["movies"],
            ),
            // A Media path gone from Config is passed over.
            (
                &film,
                placed(Some("gone"), Some("gone")),
                "movies",
                MediaPathReason::Holds,
                &["movies"],
            ),
        ];
        for (title, placed, media_path, reason, holders) in cases {
            let chosen = choose(&library(), title, placed);
            let ids: Vec<&str> = chosen.holders.iter().map(MediaPathId::as_str).collect();
            assert_eq!(
                (chosen.media_path_id.as_str(), chosen.reason, ids.as_slice()),
                (*media_path, *reason, *holders),
                "{:?} {placed:?}",
                title.tags
            );
            assert_eq!(chosen.path, PathBuf::from(format!("/{media_path}")));
        }
    }
}

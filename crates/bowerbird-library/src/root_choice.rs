//! Which Root a Title's files go to: the one already holding them, the one picked, the one
//! holding its narrowest Tag, else the default.

use std::path::PathBuf;

use bowerbird_core::id::RootId;
use bowerbird_core::{KindReceiver, Library, Title, ValidationError};
use schemars::JsonSchema;
use serde::Serialize;

use crate::own_folders::OwnFolders;

/// Chooses a Root for a Title from the one Library's Config. Cheap to clone.
#[derive(Clone)]
pub struct RootChooser {
    libraries: KindReceiver<Library>,
    own_folders: OwnFolders,
}

/// Where a Title's files go, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct RootChoice {
    pub root_id: RootId,
    /// The Root's absolute path.
    pub path: PathBuf,
    pub reason: RootReason,
    /// Every Root that holds one of the Title's Tags, in the order they are chosen: one
    /// holding a narrower Tag before one holding `film` or `show`, then by name. A person
    /// may pick any of them at want_add.
    pub holders: Vec<RootId>,
}

bowerbird_core::text_enum! {
    pub enum RootReason ("root reason") {
        /// The Title's files are in this Root, so the rest go there too.
        AlreadyThere = "already_there",
        /// Picked at want_add.
        Picked = "picked",
        /// The Root holds one of the Title's Tags.
        Holds = "holds",
        /// No Root holds any of its Tags.
        Default = "default",
    }
}

/// What the store knows of a Title's Root.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TitleRoots {
    /// The Root its live files are in.
    pub current: Option<RootId>,
    /// The Root a person picked at want_add.
    pub picked: Option<RootId>,
}

impl RootChooser {
    pub fn new(libraries: KindReceiver<Library>) -> Self {
        Self {
            libraries,
            own_folders: OwnFolders::default(),
        }
    }

    /// The folders no Root may overlap; none unless given.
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

    /// The Root for `title`. `None` without a Library.
    pub fn choose(&self, title: &Title, placed: &TitleRoots) -> Option<RootChoice> {
        Some(choose(&self.library()?, title, placed))
    }
}

/// For `Config::kind_validated`: a Root overlapping `own_folders` or another Root is
/// refused at load and plan time.
pub fn validate_library(
    own_folders: &OwnFolders,
) -> impl Fn(&Library) -> Vec<ValidationError> + Send + Sync + 'static {
    let own_folders = own_folders.clone();
    move |library: &Library| own_folders.validate(library)
}

/// A Title with files in a Root stays there, so a show never splits across Roots when its
/// Tags or the Roots change. A Root no longer in Config is passed over.
pub fn choose(library: &Library, title: &Title, placed: &TitleRoots) -> RootChoice {
    let mut holders: Vec<(bool, &RootId)> = library
        .roots
        .iter()
        .filter_map(|(id, root)| {
            let tag = root.holds.as_ref().filter(|tag| title.tags.contains(tag))?;
            Some((tag.is_broad(), id))
        })
        .collect();
    holders.sort();
    let holders: Vec<RootId> = holders.into_iter().map(|(_, id)| id.clone()).collect();
    let known = |id: &Option<RootId>| id.clone().filter(|id| library.root(id).is_some());
    let (root_id, reason) = if let Some(current) = known(&placed.current) {
        (current, RootReason::AlreadyThere)
    } else if let Some(picked) = known(&placed.picked) {
        (picked, RootReason::Picked)
    } else if let Some(first) = holders.first() {
        (first.clone(), RootReason::Holds)
    } else {
        (library.default_root.clone(), RootReason::Default)
    };
    RootChoice {
        path: library
            .root(&root_id)
            .map(|root| root.path.clone())
            .unwrap_or_default(),
        root_id,
        reason,
        holders,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use bowerbird_core::id::TitleId;
    use bowerbird_core::{Kind, Root, Storage, Tag};

    use super::*;

    /// Three media paths, plus one that holds nothing in particular.
    fn library() -> Library {
        let root = |path: &str, holds: Option<&str>| Root {
            path: path.into(),
            storage: Storage::default(),
            holds: holds.and_then(Tag::new),
        };
        Library {
            roots: BTreeMap::from([
                (RootId::new("comedy"), root("/comedy", Some("comedy"))),
                (RootId::new("misc"), root("/misc", None)),
                (RootId::new("movies"), root("/movies", Some("film"))),
                (RootId::new("series"), root("/series", Some("show"))),
                (RootId::new("standup"), root("/standup", Some("standup"))),
            ]),
            default_root: RootId::new("misc"),
            naming: Default::default(),
            max_gone_percent: 10,
            auto_import: true,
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
        }
    }

    #[test]
    fn a_title_goes_to_the_root_that_holds_its_narrowest_tag() {
        let film = title(Kind::Film, &["film", "drama"]);
        let special = title(Kind::Film, &["film", "standup", "comedy"]);
        let show = title(Kind::Anime, &["anime", "show"]);
        let bare = title(Kind::Film, &["documentary"]);
        let placed = |current: Option<&str>, picked: Option<&str>| TitleRoots {
            current: current.map(RootId::new),
            picked: picked.map(RootId::new),
        };
        let cases: &[(&Title, TitleRoots, &str, RootReason, &[&str])] = &[
            (
                &film,
                placed(None, None),
                "movies",
                RootReason::Holds,
                &["movies"],
            ),
            (
                &show,
                placed(None, None),
                "series",
                RootReason::Holds,
                &["series"],
            ),
            // Narrower Tags first, then by name.
            (
                &special,
                placed(None, None),
                "comedy",
                RootReason::Holds,
                &["comedy", "standup", "movies"],
            ),
            (&bare, placed(None, None), "misc", RootReason::Default, &[]),
            (
                &special,
                placed(None, Some("standup")),
                "standup",
                RootReason::Picked,
                &["comedy", "standup", "movies"],
            ),
            // Files already in a Root keep the Title there, whatever was picked.
            (
                &film,
                placed(Some("series"), Some("movies")),
                "series",
                RootReason::AlreadyThere,
                &["movies"],
            ),
            // A Root gone from Config is passed over.
            (
                &film,
                placed(Some("gone"), Some("gone")),
                "movies",
                RootReason::Holds,
                &["movies"],
            ),
        ];
        for (title, placed, root, reason, holders) in cases {
            let chosen = choose(&library(), title, placed);
            let ids: Vec<&str> = chosen.holders.iter().map(RootId::as_str).collect();
            assert_eq!(
                (chosen.root_id.as_str(), chosen.reason, ids.as_slice()),
                (*root, *reason, *holders),
                "{:?} {placed:?}",
                title.tags
            );
            assert_eq!(chosen.path, PathBuf::from(format!("/{root}")));
        }
    }
}

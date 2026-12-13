//! Which Media path a Title's files go to: the one already holding them, the one picked, else
//! the first in order with a placement rule the Title matches.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use bowerbird_core::id::MediaPathId;
use bowerbird_core::{KindReceiver, Library, PlacementRule, Tag, Title, ValidationError};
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
    /// The placement rule that chose it; null unless `reason` is `rule`.
    pub rule: Option<PlacementRule>,
    /// Every Media path with a rule the Title matches, in order. A person may pick any of them
    /// at want_add.
    pub matches: Vec<MediaPathId>,
}

bowerbird_core::text_enum! {
    pub enum MediaPathReason ("media path reason") {
        /// The Title's files are in this Media path, so the rest go there too.
        AlreadyThere = "already_there",
        /// Picked at want_add.
        Picked = "picked",
        /// The first Media path with a placement rule the Title matches.
        Rule = "rule",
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
}

/// Why a Title has no Media path: an error naming it, for a caller that cannot place it.
pub fn none_takes(title: &Title) -> String {
    // #955: want_add refuses it and an open Want gets a `no_media_path` Warning.
    format!("no Media path takes {}", title.name)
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
        .filter(|media_path| {
            before
                .and_then(|before| before.media_path(&media_path.id))
                .is_none_or(|was| was.path != media_path.path)
        })
        .filter_map(|media_path| {
            let why = unreadable(&media_path.path)?;
            Some(ValidationError::new(
                format!("media_paths.{}.path", media_path.id),
                why,
            ))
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

/// A Title with files in a Media path stays there, so a show never splits across Media paths
/// when its Tags, the rules or their order change. A Media path no longer in Config is passed
/// over. `None`: no Media path takes the Title.
pub fn choose(
    library: &Library,
    title: &Title,
    placed: &TitleMediaPaths,
) -> Option<MediaPathChoice> {
    let mut ruled = library
        .media_paths
        .iter()
        .filter_map(|media_path| Some((&media_path.id, media_path.rule_for(title)?)));
    let first = ruled.next();
    let matches: Vec<MediaPathId> = first
        .iter()
        .map(|(id, _)| (*id).clone())
        .chain(ruled.map(|(id, _)| id.clone()))
        .collect();
    let known = |id: &Option<MediaPathId>| id.clone().filter(|id| library.media_path(id).is_some());
    let (media_path_id, reason, rule) = if let Some(current) = known(&placed.current) {
        (current, MediaPathReason::AlreadyThere, None)
    } else if let Some(picked) = known(&placed.picked) {
        (picked, MediaPathReason::Picked, None)
    } else {
        let (id, rule) = first?;
        (id.clone(), MediaPathReason::Rule, Some(rule.clone()))
    };
    Some(MediaPathChoice {
        path: library
            .media_path(&media_path_id)
            .map(|media_path| media_path.path.clone())
            .unwrap_or_default(),
        media_path_id,
        reason,
        rule,
        matches,
    })
}

/// The Tags `title_list`'s `holds` sorts Titles by: each rule's first Tag, else its Kind, in
/// order, then `film` and `show`, one of which the Classifier gives every Title. #957 replaces
/// it with one tab per Media path.
pub fn holds_order(library: &Library) -> Vec<Tag> {
    let mut order: Vec<Tag> = Vec::new();
    let ruled = library
        .media_paths
        .iter()
        .flat_map(|media_path| &media_path.placement)
        .filter_map(|rule| match rule.tags.first() {
            Some(tag) => Some(tag.clone()),
            None => Tag::new(rule.kind.as_str()),
        });
    for tag in ruled.chain(Tag::broad()) {
        if !order.contains(&tag) {
            order.push(tag);
        }
    }
    order
}

/// The Media paths a person may pick for `title` at want_add, in the order offered: `choice`'s,
/// its other matches, the rest in order. One whose every rule names the other Kind is left out.
/// Only `choice`'s when the files are already there.
pub fn offered(
    library: &Library,
    title: &Title,
    choice: Option<&MediaPathChoice>,
) -> Vec<MediaPathId> {
    if let Some(choice) = choice
        && choice.reason == MediaPathReason::AlreadyThere
    {
        return vec![choice.media_path_id.clone()];
    }
    let chosen = choice.map(|choice| &choice.media_path_id);
    let order = chosen
        .into_iter()
        .chain(choice.into_iter().flat_map(|choice| &choice.matches))
        .chain(library.media_path_ids());
    let mut offered: Vec<MediaPathId> = Vec::new();
    for id in order {
        let Some(media_path) = library.media_path(id) else {
            continue;
        };
        let other_kind = !media_path.placement.is_empty()
            && media_path
                .placement
                .iter()
                .all(|rule| rule.kind.is_show() != title.kind.is_show());
        if offered.contains(id) || (other_kind && Some(id) != chosen) {
            continue;
        }
        offered.push(id.clone());
    }
    offered
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::TitleId;
    use bowerbird_core::{Kind, Tag};

    use super::*;

    fn rule(kind: Kind, tags: &[&str]) -> PlacementRule {
        PlacementRule {
            kind,
            tags: tags.iter().filter_map(|tag| Tag::new(tag)).collect(),
        }
    }

    /// Four Media paths, plus a catch-all for films.
    fn library() -> Library {
        serde_saphyr::from_str(
            "
media_paths:
  - id: comedy-horror
    path: /comedy-horror
    placement:
      - {kind: film, tags: [comedy, horror]}
  - id: standup
    path: /standup
    placement:
      - {kind: film, tags: [standup]}
      - {kind: film, tags: [comedy, special]}
  - id: anime
    path: /anime
    placement:
      - {kind: show, tags: [anime]}
      - {kind: show, tags: [animation]}
  - id: series
    path: /series
    placement:
      - {kind: show}
  - id: movies
    path: /movies
    placement:
      - {kind: film}
",
        )
        .unwrap()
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

    fn placed(current: Option<&str>, picked: Option<&str>) -> TitleMediaPaths {
        TitleMediaPaths {
            current: current.map(MediaPathId::new),
            picked: picked.map(MediaPathId::new),
        }
    }

    /// Every row of #952's worked cases.
    #[test]
    fn a_title_goes_to_the_first_media_path_with_a_rule_it_matches() {
        use MediaPathReason::{AlreadyThere, Picked, Rule};
        let film = Kind::Film;
        let show = Kind::Show;
        let none = placed(None, None);
        type Case<'a> = (
            &'a str,
            Kind,
            &'a [&'a str],
            TitleMediaPaths,
            &'a str,
            MediaPathReason,
            Option<PlacementRule>,
        );
        let cases: Vec<Case> = vec![
            (
                "a stand-up special",
                film,
                &["film", "standup", "comedy", "2020s"],
                none.clone(),
                "standup",
                Rule,
                Some(rule(film, &["standup"])),
            ),
            (
                "a comedy horror",
                film,
                &["film", "comedy", "horror"],
                none.clone(),
                "comedy-horror",
                Rule,
                Some(rule(film, &["comedy", "horror"])),
            ),
            (
                "a stand-up special tagged horror",
                film,
                &["film", "standup", "comedy", "horror"],
                none.clone(),
                "comedy-horror",
                Rule,
                Some(rule(film, &["comedy", "horror"])),
            ),
            (
                "a comedy special a person tagged special",
                film,
                &["film", "comedy", "special"],
                none.clone(),
                "standup",
                Rule,
                Some(rule(film, &["comedy", "special"])),
            ),
            (
                "an anime",
                show,
                &["show", "anime", "animation", "japanese"],
                none.clone(),
                "anime",
                Rule,
                Some(rule(show, &["anime"])),
            ),
            (
                "a cartoon",
                show,
                &["show", "animation", "kids"],
                none.clone(),
                "anime",
                Rule,
                Some(rule(show, &["animation"])),
            ),
            (
                "a plain show",
                show,
                &["show", "drama"],
                none.clone(),
                "series",
                Rule,
                Some(rule(show, &[])),
            ),
            (
                "a plain film",
                film,
                &["film", "drama"],
                none.clone(),
                "movies",
                Rule,
                Some(rule(film, &[])),
            ),
            (
                "a film with files in movies, later tagged standup",
                film,
                &["film", "standup"],
                placed(Some("movies"), None),
                "movies",
                AlreadyThere,
                None,
            ),
            (
                "a film picked into standup",
                film,
                &["film", "drama"],
                placed(None, Some("standup")),
                "standup",
                Picked,
                None,
            ),
            (
                "files already there beat a pick",
                film,
                &["film"],
                placed(Some("series"), Some("movies")),
                "series",
                AlreadyThere,
                None,
            ),
            (
                "a Media path gone from Config is passed over",
                film,
                &["film"],
                placed(Some("gone"), Some("gone")),
                "movies",
                Rule,
                Some(rule(film, &[])),
            ),
        ];
        for (case, kind, tags, placed, media_path, reason, decided) in cases {
            let chosen = choose(&library(), &title(kind, tags), &placed).expect(case);
            assert_eq!(
                (chosen.media_path_id.as_str(), chosen.reason, chosen.rule),
                (media_path, reason, decided),
                "{case}"
            );
            assert_eq!(
                chosen.path,
                PathBuf::from(format!("/{media_path}")),
                "{case}"
            );
        }
        let both = choose(
            &library(),
            &title(film, &["film", "standup", "comedy", "horror"]),
            &none,
        )
        .expect("taken");
        let ids: Vec<&str> = both.matches.iter().map(MediaPathId::as_str).collect();
        assert_eq!(ids, ["comedy-horror", "standup", "movies"]);
    }

    #[test]
    fn moving_a_media_path_up_changes_the_choice() {
        let special = title(Kind::Film, &["film", "standup", "comedy", "horror"]);
        let mut library = library();
        library.media_paths.swap(0, 1);
        let chosen = choose(&library, &special, &TitleMediaPaths::default()).expect("taken");
        assert_eq!(chosen.media_path_id.as_str(), "standup");
    }

    #[test]
    fn a_title_no_rule_takes_has_no_media_path() {
        let mut library = library();
        library
            .media_paths
            .retain(|media_path| media_path.id.as_str() != "movies");
        let plain = title(Kind::Film, &["film", "drama"]);
        assert_eq!(choose(&library, &plain, &TitleMediaPaths::default()), None);
        let picked = choose(&library, &plain, &placed(None, Some("standup"))).expect("picked");
        assert_eq!(picked.reason, MediaPathReason::Picked);
        assert_eq!(none_takes(&plain), "no Media path takes Inside");
    }

    #[test]
    fn a_person_is_offered_the_choice_its_matches_then_the_rest() {
        let offered = |title: &Title, placed: TitleMediaPaths| {
            let library = library();
            let choice = choose(&library, title, &placed);
            let ids = offered(&library, title, choice.as_ref());
            ids.iter()
                .map(|id| id.as_str().to_owned())
                .collect::<Vec<_>>()
        };
        let special = title(Kind::Film, &["film", "standup", "comedy"]);
        assert_eq!(
            offered(&special, TitleMediaPaths::default()),
            ["standup", "movies", "comedy-horror"],
            "no show's Media path for a film"
        );
        let show = title(Kind::Anime, &["anime", "show"]);
        assert_eq!(
            offered(&show, TitleMediaPaths::default()),
            ["anime", "series"]
        );
        assert_eq!(
            offered(&special, placed(Some("series"), None)),
            ["series"],
            "files already there leave no choice"
        );
    }

    #[test]
    fn the_tabs_follow_the_rules() {
        let order: Vec<String> = holds_order(&library())
            .iter()
            .map(|tag| tag.as_str().to_owned())
            .collect();
        assert_eq!(
            order,
            ["comedy", "standup", "anime", "animation", "show", "film"]
        );
    }
}

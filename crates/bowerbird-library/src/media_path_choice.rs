//! Which Media path a Title's files go to: the one already holding them, the one picked, the
//! first in order that takes its Kind and whose Tags it has, else the last that takes its Kind.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use bowerbird_core::id::MediaPathId;
use bowerbird_core::{Kind, Library, MediaPath, SaveItems, Tag, Title, ValidationError};
pub use bowerbird_titles::want::TitleMediaPaths;
use schemars::JsonSchema;
use serde::Serialize;

use crate::naming_settings::NamingSettings;
use crate::own_folders::OwnFolders;

/// Where a title's files go, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct MediaPathChoice {
    pub media_path_id: MediaPathId,
    /// The media path's absolute path.
    pub path: PathBuf,
    pub reason: MediaPathReason,
    /// The tags that chose it; null unless `reason` is `rule`.
    pub tags: Option<Vec<Tag>>,
    /// Every media path whose tags the title has, in order. A person may pick any of them
    /// at title_create.
    pub matches: Vec<MediaPathId>,
}

bowerbird_core::text_enum! {
    pub enum MediaPathReason ("media path reason") {
        /// The Title's files are in this Media path, so the rest go there too.
        AlreadyThere = "already_there",
        /// Picked at title_create.
        Picked = "picked",
        /// The first Media path that takes the Title's Kind and whose Tags it has.
        Rule = "rule",
        /// No Media path's Tags take the Title: the last Media path that takes its Kind.
        Default = "default",
    }
}

/// Why a Title has no Media path: an error naming it, for a caller that cannot place it.
pub fn none_takes(title: &Title) -> String {
    format!("no media path takes {}", title.name)
}

/// For `Config::kind_checked`: a Media path overlapping `own_folders` or another Media path is
/// refused at load and save.
pub fn validate_library(
    own_folders: &OwnFolders,
) -> impl Fn(&Library, &SaveItems) -> Vec<ValidationError> + Send + Sync + 'static {
    let own_folders = own_folders.clone();
    move |library: &Library, _: &SaveItems| own_folders.validate(library)
}

/// For `Config::kind_checked`: a save refuses a Media path whose folder is missing or unreadable,
/// but only one new or moved since `before`, so an unmounted drive neither keeps the
/// Library from loading nor blocks an edit to the rest. A read-only folder saves: that is a
/// Warning. Blocks on file I/O.
///
/// It refuses one new or changed that takes neither films nor shows, one that takes a Kind with no
/// Tag above the last one that does, and Media paths of which none takes films, or shows. Only a
/// save checks that, so a `library.yaml` without them still loads.
pub fn library_on_save(library: &Library, before: Option<&Library>) -> Vec<ValidationError> {
    let mut errors = unreadable_folders(library, before);
    if library.media_paths.is_empty() {
        errors.push(ValidationError::new(
            "media_paths",
            "at least one media path",
        ));
    } else {
        errors.extend(missing_defaults(library));
    }
    errors.extend(takes_nothing(library, before));
    errors.extend(untagged(library));
    errors
}

fn takes_nothing(library: &Library, before: Option<&Library>) -> Vec<ValidationError> {
    (library.media_paths.iter())
        .filter(|media_path| {
            before.and_then(|before| before.media_path(&media_path.id)) != Some(media_path)
                && !media_path.films
                && !media_path.shows
        })
        .map(|media_path| {
            let field = format!("media_paths.{}.films", media_path.id);
            ValidationError::new(field, "films or shows")
        })
        .collect()
}

/// Such a Media path leaves nothing for those below it.
fn untagged(library: &Library) -> Vec<ValidationError> {
    (library.media_paths.iter())
        .filter(|media_path| media_path.tags.is_empty())
        .filter_map(|media_path| {
            let kind = [Kind::Film, Kind::Show].into_iter().find(|kind| {
                media_path.takes(*kind) && library.default_for(*kind) != Some(&media_path.id)
            })?;
            let why = format!("at least one tag: it is not the last that takes {kind}s");
            Some(ValidationError::new(
                format!("media_paths.{}.tags", media_path.id),
                why,
            ))
        })
        .collect()
}

fn unreadable_folders(library: &Library, before: Option<&Library>) -> Vec<ValidationError> {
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

fn missing_defaults(library: &Library) -> Vec<ValidationError> {
    (library.missing_defaults().into_iter())
        .map(|kind| ValidationError::new("media_paths", format!("no media path takes {kind}s")))
        .collect()
}

/// Why the folder `path` cannot be used, in a refusal's words. Blocks on file I/O.
pub fn unreadable(path: &Path) -> Option<&'static str> {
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
/// over. `None` only while no Media path takes its Kind.
pub fn choose(
    library: &Library,
    title: &Title,
    placed: &TitleMediaPaths,
) -> Option<MediaPathChoice> {
    let mut ruled = library
        .media_paths
        .iter()
        .filter_map(|media_path| Some((&media_path.id, library.tags_for(media_path, title)?)));
    let first = ruled.next();
    let matches: Vec<MediaPathId> = first
        .iter()
        .map(|(id, _)| (*id).clone())
        .chain(ruled.map(|(id, _)| id.clone()))
        .collect();
    let known = |id: &Option<MediaPathId>| id.clone().filter(|id| library.media_path(id).is_some());
    let (media_path_id, reason, tags) = if let Some(current) = known(&placed.current) {
        (current, MediaPathReason::AlreadyThere, None)
    } else if let Some(picked) = known(&placed.picked) {
        (picked, MediaPathReason::Picked, None)
    } else if let Some((id, tags)) = first {
        (id.clone(), MediaPathReason::Rule, Some(tags.to_vec()))
    } else {
        let id = library.default_for(title.kind)?;
        (id.clone(), MediaPathReason::Default, None)
    };
    Some(MediaPathChoice {
        path: library
            .media_path(&media_path_id)
            .map(|media_path| media_path.path.clone())
            .unwrap_or_default(),
        media_path_id,
        reason,
        tags,
        matches,
    })
}

/// Where a new title goes by its kind and tags alone, its files and pick set aside: [`choose`]
/// for it step by step, as Move to's By rules reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ByRules {
    /// Each media path that takes the title's kind, top to bottom. The last is one of them only
    /// by its tags.
    pub steps: Vec<PlacementStep>,
    /// The last media path that takes its kind, for what no tags take; null when none does.
    pub default: Option<PlacementStep>,
    /// Where the title lands and by what; null when none takes it.
    pub lands: Option<Landing>,
    /// The folder a new title gets in the media path that takes it; null when none takes it or
    /// the title has no year.
    pub folder: Option<PathBuf>,
}

/// One media path tried for a title, and what it found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct PlacementStep {
    pub media_path_id: MediaPathId,
    pub verdict: PlacementVerdict,
    /// `takes`: those it matched. `lacks`: its tags the title lacks.
    pub tags: Vec<Tag>,
}

/// The media path that takes a new title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Landing {
    pub media_path_id: MediaPathId,
    pub by: LandsBy,
}

bowerbird_core::text_enum! {
    pub enum LandsBy ("lands by") {
        /// Tags the Title has.
        Tag = "tag",
        /// Its Kind, with no Tags asked for, above the last Media path that takes it.
        Kind = "kind",
        /// The last Media path that takes its Kind.
        Default = "default",
    }
}

bowerbird_core::text_enum! {
    pub enum PlacementVerdict ("placement verdict") {
        /// It takes the Title: by its Tags, or, for the default, as none above did.
        Takes = "takes",
        /// The Title lacks `tags`.
        Lacks = "lacks",
        /// A step above took the Title.
        NotReached = "not_reached",
    }
}

/// [`ByRules`] for `title`, its folder named by `naming`: each Media path's [`Library::tags_for`] in order, then
/// [`Library::default_for`], as [`choose`] reads them.
pub fn by_rules(library: &Library, naming: &NamingSettings, title: &Title) -> ByRules {
    let found = steps(library, title);
    let folder = found.lands.as_ref().and_then(|landing| {
        let folder = crate::naming::new_folder(naming, title).ok()?;
        Some(
            library
                .media_path(&landing.media_path_id)?
                .path
                .join(folder),
        )
    });
    ByRules { folder, ..found }
}

/// Where [`by_rules`] ends.
fn lands(library: &Library, title: &Title) -> Option<Landing> {
    steps(library, title).lands
}

/// [`by_rules`] without its folder.
fn steps(library: &Library, title: &Title) -> ByRules {
    let mut taken: Option<(&MediaPath, &[Tag])> = None;
    let mut steps = Vec::new();
    let fallback = library.default_for(title.kind);
    let of_kind = |media_path: &&MediaPath| {
        media_path.takes(title.kind)
            && !(media_path.tags.is_empty() && fallback == Some(&media_path.id))
    };
    for media_path in library.media_paths.iter().filter(of_kind) {
        let (verdict, tags) = match (taken, library.tags_for(media_path, title)) {
            (Some(_), _) => (PlacementVerdict::NotReached, Vec::new()),
            (None, Some(tags)) => {
                taken = Some((media_path, tags));
                (PlacementVerdict::Takes, tags.to_vec())
            }
            (None, None) => (PlacementVerdict::Lacks, lacking(media_path, title)),
        };
        steps.push(PlacementStep {
            media_path_id: media_path.id.clone(),
            verdict,
            tags,
        });
    }
    let default = fallback.map(|id| PlacementStep {
        media_path_id: id.clone(),
        verdict: if taken.is_some() {
            PlacementVerdict::NotReached
        } else {
            PlacementVerdict::Takes
        },
        tags: Vec::new(),
    });
    let lands = match taken {
        Some((media_path, [])) => Some((media_path, LandsBy::Kind)),
        Some((media_path, _)) => Some((media_path, LandsBy::Tag)),
        None => fallback
            .and_then(|id| library.media_path(id))
            .map(|media_path| (media_path, LandsBy::Default)),
    };
    ByRules {
        steps,
        default,
        lands: lands.map(|(media_path, by)| Landing {
            media_path_id: media_path.id.clone(),
            by,
        }),
        folder: None,
    }
}

/// Where to suggest moving a Title whose files are in `current`: the Media path whose Tags it
/// has, when that is another one. Its Kind's default is no suggestion: files a scan found
/// may be anywhere.
pub fn suggested(
    library: &Library,
    title: &Title,
    current: Option<&MediaPathId>,
) -> Option<MediaPathId> {
    let current = current?;
    let lands = lands(library, title)?;
    (lands.by == LandsBy::Tag && lands.media_path_id != *current).then_some(lands.media_path_id)
}

/// The Tags of `media_path` the Title lacks, each once.
fn lacking(media_path: &MediaPath, title: &Title) -> Vec<Tag> {
    let mut lacks: Vec<Tag> = Vec::new();
    for tag in media_path.tags.iter().flatten() {
        if !title.tags.contains(tag) && !lacks.contains(tag) {
            lacks.push(tag.clone());
        }
    }
    lacks
}

/// The Media path a Title is listed under: the one its files are in, else where [`choose`] puts
/// it. `None` while its files are in a Media path no longer in the Library: they stay in the
/// Library but in no Media path (BEHAVIORS 8.13), as `media_path_list` counts them.
pub fn listed_under(
    library: &Library,
    title: &Title,
    placed: &TitleMediaPaths,
) -> Option<MediaPathId> {
    if placed
        .current
        .as_ref()
        .is_some_and(|current| library.media_path(current).is_none())
    {
        return None;
    }
    choose(library, title, placed).map(|choice| choice.media_path_id)
}

/// The Media paths a person may pick for `title` at title_create, in the order offered: `choice`'s,
/// its other matches, the rest in order. One that takes only the other Kind is left out.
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
        let other_kind = media_path.takes_only(!title.kind.is_show());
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

    use super::*;

    fn tags(tags: &[&str]) -> Vec<Tag> {
        tags.iter().filter_map(|tag| Tag::new(tag)).collect()
    }

    /// Three Media paths that ask for Tags, then the last for shows and the last for films.
    fn library() -> Library {
        serde_saphyr::from_str(
            "
media_paths:
  - {id: comedy-horror, path: /comedy-horror, films: true, tags: [[comedy, horror]]}
  - {id: standup, path: /standup, films: true, tags: [[standup], [comedy, special]]}
  - {id: anime, path: /anime, shows: true, tags: [[anime], [animation]]}
  - {id: series, path: /series, shows: true}
  - {id: movies, path: /movies, films: true}
",
        )
        .unwrap()
    }

    fn title(kind: Kind, tags: &[&str]) -> Title {
        Title {
            id: TitleId::generate(),
            tags: tags.iter().filter_map(|tag| Tag::new(tag)).collect(),
            ..Title::new(kind, "Inside", Some(2021))
        }
    }

    fn placed(current: Option<&str>, picked: Option<&str>) -> TitleMediaPaths {
        TitleMediaPaths {
            current: current.map(MediaPathId::new),
            picked: picked.map(MediaPathId::new),
        }
    }

    /// Worked cases, one per row.
    #[test]
    fn a_title_goes_to_the_first_media_path_whose_tags_it_has() {
        use MediaPathReason::{AlreadyThere, Default, Picked, Rule};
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
            Option<Vec<Tag>>,
        );
        let cases: Vec<Case> = vec![
            (
                "a stand-up special",
                film,
                &["film", "standup", "comedy", "2020s"],
                none.clone(),
                "standup",
                Rule,
                Some(tags(&["standup"])),
            ),
            (
                "a comedy horror",
                film,
                &["film", "comedy", "horror"],
                none.clone(),
                "comedy-horror",
                Rule,
                Some(tags(&["comedy", "horror"])),
            ),
            (
                "a stand-up special tagged horror",
                film,
                &["film", "standup", "comedy", "horror"],
                none.clone(),
                "comedy-horror",
                Rule,
                Some(tags(&["comedy", "horror"])),
            ),
            (
                "a comedy special a person tagged special",
                film,
                &["film", "comedy", "special"],
                none.clone(),
                "standup",
                Rule,
                Some(tags(&["comedy", "special"])),
            ),
            (
                "an anime",
                show,
                &["show", "anime", "animation", "japanese"],
                none.clone(),
                "anime",
                Rule,
                Some(tags(&["anime"])),
            ),
            (
                "a cartoon",
                show,
                &["show", "animation", "kids"],
                none.clone(),
                "anime",
                Rule,
                Some(tags(&["animation"])),
            ),
            (
                "a plain show",
                show,
                &["show", "drama"],
                none.clone(),
                "series",
                Default,
                None,
            ),
            (
                "a plain film",
                film,
                &["film", "drama"],
                none.clone(),
                "movies",
                Default,
                None,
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
                "a media path gone from config is passed over",
                film,
                &["film"],
                placed(Some("gone"), Some("gone")),
                "movies",
                Default,
                None,
            ),
        ];
        for (case, kind, held, placed, media_path, reason, decided) in cases {
            let chosen = choose(&library(), &title(kind, held), &placed).expect(case);
            assert_eq!(
                (chosen.media_path_id.as_str(), chosen.reason, chosen.tags),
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
        assert_eq!(ids, ["comedy-horror", "standup"]);
    }

    #[test]
    fn moving_a_media_path_up_changes_the_choice() {
        let special = title(Kind::Film, &["film", "standup", "comedy", "horror"]);
        let mut library = library();
        library.media_paths.swap(0, 1);
        let chosen = choose(&library, &special, &TitleMediaPaths::default()).expect("taken");
        assert_eq!(chosen.media_path_id.as_str(), "standup");
    }

    /// A last one with Tags takes by them in its turn, then the rest.
    #[test]
    fn the_last_media_path_of_a_kind_takes_what_no_tags_do() {
        let mut library = library();
        library.media_paths.pop();
        let choice = |library: &Library, title: &Title| {
            choose(library, title, &TitleMediaPaths::default())
                .map(|choice| (choice.media_path_id.as_str().to_owned(), choice.reason))
        };
        let standup = |reason| Some(("standup".to_owned(), reason));
        let plain = title(Kind::Film, &["film", "drama"]);
        assert_eq!(choice(&library, &plain), standup(MediaPathReason::Default));
        let special = title(Kind::Film, &["film", "standup"]);
        assert_eq!(choice(&library, &special), standup(MediaPathReason::Rule));

        library.media_paths.retain(|one| !one.takes(Kind::Film));
        assert_eq!(choice(&library, &plain), None, "none takes films");
        let picked = choose(&library, &plain, &placed(None, Some("anime"))).expect("picked");
        assert_eq!(picked.reason, MediaPathReason::Picked);
        assert_eq!(none_takes(&plain), "no media path takes Inside");
    }

    /// As a `library.yaml` written by hand may say, which no save takes.
    #[test]
    fn a_media_path_with_no_tags_above_the_last_of_its_kind_takes_every_title_of_it() {
        let mut library = library();
        library.media_paths.rotate_right(1);
        let special = title(Kind::Film, &["film", "standup"]);
        let chosen = choose(&library, &special, &TitleMediaPaths::default()).expect("taken");
        assert_eq!(
            (chosen.media_path_id.as_str(), chosen.reason),
            ("movies", MediaPathReason::Rule)
        );
        let refused = library_on_save(&library, Some(&library));
        assert!(
            refused
                .iter()
                .any(|error| error.field == "media_paths.movies.tags"),
            "{refused:?}"
        );
    }

    /// By rules lands where a new Title goes, and a card it misses names only the Tags
    /// the Title lacks.
    #[test]
    fn by_rules_lands_where_choose_puts_a_new_title() {
        let library = library();
        let none = TitleMediaPaths::default();
        for (kind, tags, by) in [
            (Kind::Film, &["standup"][..], LandsBy::Tag),
            (Kind::Film, &["comedy", "horror"], LandsBy::Tag),
            (Kind::Film, &["comedy"], LandsBy::Default),
            (Kind::Show, &["anime"], LandsBy::Tag),
            (Kind::Show, &[], LandsBy::Default),
        ] {
            let new = title(kind, tags);
            let traced = by_rules(&library, &NamingSettings::default(), &new);
            let took: Vec<&MediaPathId> = traced
                .steps
                .iter()
                .chain(&traced.default)
                .filter(|step| step.verdict == PlacementVerdict::Takes)
                .map(|step| &step.media_path_id)
                .collect();
            let chosen = choose(&library, &new, &none).expect("taken");
            assert_eq!(took, [&chosen.media_path_id], "{kind} {tags:?}");
            let landing = Landing {
                media_path_id: chosen.media_path_id,
                by,
            };
            assert_eq!(traced.lands, Some(landing), "{kind} {tags:?}");
        }
        let mut tagged = library.clone();
        tagged.media_paths[4].tags = vec![tags(&["film"])];
        let untagged = by_rules(
            &tagged,
            &NamingSettings::default(),
            &title(Kind::Film, &["film"]),
        );
        let ends = untagged
            .steps
            .last()
            .map(|step| step.media_path_id.as_str());
        assert_eq!(ends, Some("movies"), "the last one is a step by its tags");
        assert_eq!(untagged.lands.map(|landing| landing.by), Some(LandsBy::Tag));
        let comedy = by_rules(
            &library,
            &NamingSettings::default(),
            &title(Kind::Film, &["comedy"]),
        );
        let lacks: Vec<(&str, Vec<&str>)> = comedy
            .steps
            .iter()
            .filter(|step| step.verdict == PlacementVerdict::Lacks)
            .map(|step| {
                let tags = step.tags.iter().map(Tag::as_str).collect();
                (step.media_path_id.as_str(), tags)
            })
            .collect();
        assert_eq!(
            lacks,
            [
                ("comedy-horror", vec!["horror"]),
                ("standup", vec!["standup", "special"])
            ]
        );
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
            ["standup", "comedy-horror", "movies"],
            "no show's media path for a film"
        );
        let show = title(Kind::Show, &["anime", "show"]);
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
}

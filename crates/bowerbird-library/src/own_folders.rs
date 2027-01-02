//! Bowerbird's own folders, which no Media path may overlap, and Media paths that overlap each other.
//! A scan of a Media path holding one would adopt its files, and clearing a folder holding a
//! Media path would delete Library files. The download client's save path is held to the
//! same rule. See docs/architecture/file-safety.md.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use bowerbird_core::id::MediaPathId;
use bowerbird_core::{FieldCause, Library, ValidationError};

/// Where Bowerbird writes and removes files of its own, each by name.
#[derive(Debug, Clone, Default)]
pub struct OwnFolders {
    folders: Vec<OwnFolder>,
}

#[derive(Debug, Clone)]
struct OwnFolder {
    name: &'static str,
    path: PathBuf,
    /// The config folder: a Media path inside it, beside the others, is fine. Bowerbird changes only
    /// files of its own right in it, each by name.
    may_hold_media_paths: bool,
}

impl OwnFolders {
    /// The config folder: no Media path may hold it.
    pub fn config(path: impl Into<PathBuf>) -> Self {
        Self {
            folders: vec![OwnFolder {
                name: "the config folder",
                path: path.into(),
                may_hold_media_paths: true,
            }],
        }
    }

    /// A folder (or file) Bowerbird writes and removes in: no Media path may hold it or lie in it.
    pub fn with(mut self, name: &'static str, path: impl Into<PathBuf>) -> Self {
        self.folders.push(OwnFolder {
            name,
            path: path.into(),
            may_hold_media_paths: false,
        });
        self
    }

    /// Where each is, links followed. Blocks on file I/O.
    pub(crate) fn resolved_paths(&self) -> BTreeSet<PathBuf> {
        (self.folders.iter())
            .map(|folder| Resolved::new(&folder.path).path)
            .collect()
    }

    /// Why each Media path that may not be used may not, as the disk is now, naming the clash:
    /// a Warning's words. Blocks on file I/O.
    pub fn overlaps(&self, library: &Library) -> BTreeMap<MediaPathId, String> {
        (self.clashes(library).into_iter())
            .map(|(id, clash)| (id, clash.named))
            .collect()
    }

    /// For `Config::kind_validated`: an overlapping Media path is refused at load and save,
    /// saying what its path takes.
    pub fn validate(&self, library: &Library) -> Vec<ValidationError> {
        (self.clashes(library).into_iter())
            .map(|(id, clash)| {
                let error = ValidationError::new(format!("media_paths.{id}.path"), clash.takes);
                match clash.with {
                    Some(media_path_id) => error.because(FieldCause::Overlaps { media_path_id }),
                    None => error,
                }
            })
            .collect()
    }

    /// What a Media path at `path` would clash with, as its field takes it: one of Bowerbird's
    /// own folders, or a Media path other than `except`, the one being moved. Blocks on file I/O.
    pub fn refusal(
        &self,
        library: &Library,
        path: &Path,
        except: Option<&MediaPathId>,
    ) -> Option<String> {
        let typed = Resolved::new(path);
        for folder in &self.folders {
            let own = Resolved::new(&folder.path);
            if let Some(overlap) = Overlap::of(&typed, &own, folder.may_hold_media_paths) {
                return Some(overlap.takes(&format!("{} ({})", folder.name, own.path.display())));
            }
        }
        resolved(library)
            .into_iter()
            .filter(|(id, _)| except != Some(*id))
            .find_map(|(id, other)| {
                Overlap::between(&typed, &other)
                    .map(|overlap| overlap.takes(&format!("media path {id}")))
            })
    }

    /// Each Media path's first clash. Blocks on file I/O.
    fn clashes(&self, library: &Library) -> BTreeMap<MediaPathId, Clash> {
        let folders: Vec<(&OwnFolder, Resolved)> = self
            .folders
            .iter()
            .map(|folder| (folder, Resolved::new(&folder.path)))
            .collect();
        let media_paths = resolved(library);
        let mut found = BTreeMap::new();
        for (id, media_path) in &media_paths {
            for (folder, own) in &folders {
                let Some(overlap) = Overlap::of(media_path, own, folder.may_hold_media_paths)
                else {
                    continue;
                };
                // Never a Media path's path: what was typed may be a secret (invariant 6).
                let folder = format!("{} ({})", folder.name, own.path.display());
                let clash = Clash {
                    named: format!("Media path {id} {} {folder}", overlap.words()),
                    takes: overlap.takes(&folder),
                    with: None,
                };
                found.entry((*id).clone()).or_insert(clash);
            }
        }
        for (i, (id, media_path)) in media_paths.iter().enumerate() {
            for (other_id, other) in &media_paths[i + 1..] {
                let Some(overlap) = Overlap::between(media_path, other) else {
                    continue;
                };
                let named = match overlap {
                    Overlap::Holds => format!("Media path {other_id} is inside media path {id}"),
                    _ => format!("Media path {id} {} media path {other_id}", overlap.words()),
                };
                let ours = Clash {
                    named: named.clone(),
                    takes: overlap.takes(&format!("media path {other_id}")),
                    with: Some((*other_id).clone()),
                };
                let theirs = Clash {
                    named,
                    takes: overlap.turned().takes(&format!("media path {id}")),
                    with: Some((*id).clone()),
                };
                found.entry((*id).clone()).or_insert(ours);
                found.entry((*other_id).clone()).or_insert(theirs);
            }
        }
        found
    }
}

/// A Media path's clash, in a Warning's words and in its refused field's.
struct Clash {
    named: String,
    takes: String,
    /// The other Media path; none for one of Bowerbird's own folders.
    with: Option<MediaPathId>,
}

/// How a Media path stands to a folder it overlaps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlap {
    Same,
    Holds,
    Inside,
}

impl Overlap {
    fn of(media_path: &Resolved, folder: &Resolved, may_hold_media_paths: bool) -> Option<Self> {
        let holds = folder.within(media_path);
        let inside = !may_hold_media_paths && media_path.within(folder);
        match (holds, inside) {
            (true, true) => Some(Self::Same),
            (true, false) => Some(Self::Holds),
            (false, true) => Some(Self::Inside),
            (false, false) => None,
        }
    }

    /// How `media_path` stands to `other`, another Media path.
    fn between(media_path: &Resolved, other: &Resolved) -> Option<Self> {
        match (media_path.within(other), other.within(media_path)) {
            (true, true) => Some(Self::Same),
            (true, false) => Some(Self::Inside),
            (false, true) => Some(Self::Holds),
            (false, false) => None,
        }
    }

    /// The Media path to the folder, as a refusal says it.
    pub fn words(self) -> &'static str {
        match self {
            Self::Same => "is the same folder as",
            Self::Holds => "holds",
            Self::Inside => "is inside",
        }
    }

    /// The folder to the Media path.
    pub fn turned(self) -> Self {
        match self {
            Self::Holds => Self::Inside,
            Self::Inside => Self::Holds,
            Self::Same => Self::Same,
        }
    }

    /// What a refused folder's field takes, given `other` in the way:
    /// "A folder that does not hold the config folder (/config)".
    pub fn takes(self, other: &str) -> String {
        let apart = match self {
            Self::Holds => "that does not hold",
            Self::Inside => "outside",
            Self::Same => "apart from",
        };
        format!("A folder {apart} {other}")
    }
}

/// Each Media path that holds the download client's save path (`folder`, as Bowerbird sees
/// it) or lies inside it: the own folders' rule. Blocks on file I/O.
pub fn save_path_overlaps(library: &Library, folder: &Path) -> BTreeMap<MediaPathId, Overlap> {
    let folder = Resolved::new(folder);
    resolved(library)
        .into_iter()
        .filter_map(|(id, media_path)| {
            Overlap::of(&media_path, &folder, false).map(|overlap| (id.clone(), overlap))
        })
        .collect()
}

/// A Media path's `download_folder`, as a reason names it.
pub fn download_folder_of(id: &MediaPathId) -> String {
    format!("the download folder of media path {id}")
}

/// What to do when the client's save path and a Media path overlap.
const DOWNLOADS_APART: &str = "Give downloads their own folder.";

/// A refused field's words, `other` being the save path or the Media path in the way.
pub fn save_path_refusal(overlap: Overlap, other: &str) -> String {
    let stands = match overlap {
        Overlap::Same => "is",
        Overlap::Holds | Overlap::Inside => overlap.words(),
    };
    format!("This folder {stands} {other}. {DOWNLOADS_APART}")
}

/// The `save_path_overlap` Warning's reason: "Media path films (/films) holds the
/// download folder (/films/incoming): …".
pub fn save_path_warning(media_path: &str, overlap: Overlap, save_path: &str) -> String {
    format!(
        "{media_path} {} {save_path}. {DOWNLOADS_APART}",
        overlap.words()
    )
}

/// The refusal a Media path at `path` gets for `folder`, where downloads are saved, before it is
/// one. `name`: whose folder it is. Blocks on file I/O.
pub fn save_path_in_the_way(path: &Path, folder: &Path, name: &str) -> Option<String> {
    let folder = Resolved::new(folder);
    Overlap::of(&Resolved::new(path), &folder, false)
        .map(|overlap| save_path_refusal(overlap, &format!("{name} ({})", folder.path.display())))
}

/// The refusal a download folder (`folder`, as Bowerbird sees it) gets for the first Media path
/// it overlaps. Blocks on file I/O.
pub fn media_path_in_the_way(library: &Library, folder: &Path) -> Option<String> {
    let (id, overlap) = save_path_overlaps(library, folder).pop_first()?;
    let path = &library.media_path(&id)?.path;
    let media_path = format!("media path {id} ({})", path.display());
    Some(save_path_refusal(overlap.turned(), &media_path))
}

fn resolved(library: &Library) -> Vec<(&MediaPathId, Resolved)> {
    library
        .media_paths
        .iter()
        .map(|media_path| (&media_path.id, Resolved::new(&media_path.path)))
        .collect()
}

/// A path with symlinks resolved as far as it exists; the rest kept as given.
#[derive(Debug)]
struct Resolved {
    path: PathBuf,
    /// Whether all of `path` exists.
    exists: bool,
}

impl Resolved {
    fn new(path: &Path) -> Self {
        let mut existing = path.to_path_buf();
        let mut missing: Vec<OsString> = Vec::new();
        let base = loop {
            match fs::canonicalize(&existing) {
                Ok(resolved) => break Some(resolved),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    match existing.file_name() {
                        Some(name) => missing.push(name.to_owned()),
                        None => break None,
                    }
                    if !existing.pop() {
                        break None;
                    }
                }
                Err(_) => break None,
            }
        };
        let Some(mut resolved) = base else {
            return Self {
                path: path.to_path_buf(),
                exists: false,
            };
        };
        let exists = missing.is_empty();
        for name in missing.iter().rev() {
            resolved.push(name);
        }
        Self {
            path: resolved,
            exists,
        }
    }

    /// Whether `self` is `outer` or lies inside it, as the filesystem sees them: by device
    /// and inode where `outer` exists, so another spelling on a case-insensitive
    /// filesystem or a bind mount counts; else by name, ignoring ASCII case to err toward
    /// refusing.
    fn within(&self, outer: &Resolved) -> bool {
        if outer.exists
            && let Some(target) = identity(&outer.path)
        {
            return self
                .path
                .ancestors()
                .any(|ancestor| identity(ancestor) == Some(target));
        }
        let mut inner = self.path.components();
        outer.path.components().all(|component| {
            inner.next().is_some_and(|mine| {
                mine.as_os_str()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&component.as_os_str().to_string_lossy())
            })
        })
    }
}

fn identity(path: &Path) -> Option<(u64, u64)> {
    fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "tests set up and remove their own files"
)]
mod tests {
    use std::os::unix::fs::symlink;

    use bowerbird_core::MediaPath;

    use super::*;

    fn library(media_paths: &[(&str, PathBuf)]) -> Library {
        Library {
            media_paths: media_paths
                .iter()
                .map(|(id, path)| MediaPath {
                    id: MediaPathId::new(*id),
                    path: path.clone(),
                    download_folder: None,
                    films: false,
                    shows: false,
                    tags: Vec::new(),
                })
                .collect(),
        }
    }

    fn own(data: &Path) -> OwnFolders {
        OwnFolders::config(data)
            .with("the secrets folder", data.join("secrets"))
            .with("the cache folder", data.join("cache"))
            .with("the database", data.join("bowerbird.db"))
    }

    /// Each pair, with every own folder there or not yet: refused, naming the own folder's
    /// path resolved; a Media path beside them, inside the config folder, is fine.
    #[test]
    fn a_media_path_overlapping_an_own_folder_or_another_media_path_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(temp.path()).unwrap();
        let data = base.join("data");
        fs::create_dir_all(data.join("secrets")).unwrap();
        fs::create_dir_all(base.join("pool/films")).unwrap();
        let own = own(&data);
        let refused = |media_paths: &[(&str, PathBuf)]| own.overlaps(&library(media_paths));

        let fine = refused(&[
            ("films", base.join("pool/films")),
            ("shows", data.join("shows")),
        ]);
        assert!(fine.is_empty(), "{fine:?}");

        let cases = [
            (
                data.join("secrets"),
                "is the same folder as the secrets folder",
            ),
            (data.join("secrets/x"), "is inside the secrets folder"),
            (data.join("cache/a"), "is inside the cache folder"),
            (data.clone(), "holds the config folder"),
            (base.clone(), "holds the config folder"),
            (PathBuf::from("/"), "holds the config folder"),
        ];
        for (path, why) in cases {
            let found = refused(&[("films", path.clone())]);
            let message = &found[&MediaPathId::new("films")];
            assert!(message.contains(why), "{}: {message}", path.display());
        }

        let nested = refused(&[
            ("all", base.join("pool")),
            ("films", base.join("pool/films")),
        ]);
        assert_eq!(nested.len(), 2, "{nested:?}");
        assert!(
            nested[&MediaPathId::new("all")].contains("Media path films"),
            "{nested:?}"
        );
        let twice = refused(&[
            ("a", base.join("pool/films")),
            ("b", base.join("pool/films/")),
        ]);
        assert!(
            twice[&MediaPathId::new("a")].contains("same folder"),
            "{twice:?}"
        );
        let validated = own.validate(&library(&[("films", data.join("cache"))]));
        assert_eq!(validated[0].field, "media_paths.films.path");
    }

    /// The folder check says, before Add, what a Media path at a typed folder would overlap,
    /// from the typed folder's side; the Media path being moved is not counted.
    #[test]
    fn a_typed_folder_is_refused_for_the_overlap_it_would_make() {
        let temp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(temp.path()).unwrap();
        let data = base.join("data");
        fs::create_dir_all(base.join("pool/films")).unwrap();
        let own = own(&data);
        let library = library(&[("films", base.join("pool/films"))]);
        let refusal = |path: PathBuf, except: Option<&str>| {
            own.refusal(&library, &path, except.map(MediaPathId::new).as_ref())
        };

        assert_eq!(
            refusal(base.join("pool"), None).as_deref(),
            Some("A folder that does not hold media path films")
        );
        assert_eq!(
            refusal(base.join("pool/films/hd"), None).as_deref(),
            Some("A folder outside media path films")
        );
        assert_eq!(
            refusal(base.join("pool/films"), None).as_deref(),
            Some("A folder apart from media path films")
        );
        assert_eq!(refusal(base.join("pool/films"), Some("films")), None);
        assert_eq!(refusal(base.join("pool/films/hd"), Some("films")), None);
        assert_eq!(refusal(base.join("pool/shows"), None), None);
        let cache = format!("the cache folder ({})", data.join("cache").display());
        assert_eq!(
            refusal(data.join("cache/a"), None),
            Some(format!("A folder outside {cache}"))
        );
        assert_eq!(
            refusal(data.join("shows"), None),
            None,
            "inside the config folder is fine"
        );
    }

    /// A refused Media path says what its path takes, as the save path's refusal does;
    /// the Warning still names the clash.
    #[test]
    fn a_refused_media_path_says_what_its_path_takes() {
        let temp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(temp.path()).unwrap();
        let data = base.join("data");
        fs::create_dir_all(base.join("pool/films")).unwrap();
        let own = own(&data);
        let takes = |media_paths: &[(&str, PathBuf)]| -> Vec<(String, String)> {
            (own.validate(&library(media_paths)).into_iter())
                .map(|error| (error.field, error.message))
                .collect()
        };
        let path = |id: &str| format!("media_paths.{id}.path");

        let config = format!("the config folder ({})", data.display());
        assert_eq!(
            takes(&[("films", base.clone())]),
            [(
                path("films"),
                format!("A folder that does not hold {config}")
            )]
        );
        let cache = format!("the cache folder ({})", data.join("cache").display());
        assert_eq!(
            takes(&[("films", data.join("cache/a"))]),
            [(path("films"), format!("A folder outside {cache}"))]
        );
        assert_eq!(
            takes(&[("films", data.join("cache"))]),
            [(path("films"), format!("A folder apart from {cache}"))]
        );
        assert_eq!(
            takes(&[
                ("all", base.join("pool")),
                ("films", base.join("pool/films")),
            ]),
            [
                (
                    path("all"),
                    "A folder that does not hold media path films".into()
                ),
                (path("films"), "A folder outside media path all".into()),
            ]
        );
        assert_eq!(
            takes(&[
                ("a", base.join("pool/films")),
                ("b", base.join("pool/films/")),
            ]),
            [
                (path("a"), "A folder apart from media path b".into()),
                (path("b"), "A folder apart from media path a".into()),
            ]
        );
        let causes = |media_paths: &[(&str, PathBuf)]| -> Vec<Option<FieldCause>> {
            (own.validate(&library(media_paths)).into_iter())
                .map(|error| error.cause)
                .collect()
        };
        let with = |id: &str| {
            Some(FieldCause::Overlaps {
                media_path_id: MediaPathId::new(id),
            })
        };
        assert_eq!(causes(&[("films", base.clone())]), [None], "its own folder");
        assert_eq!(
            causes(&[
                ("all", base.join("pool")),
                ("films", base.join("pool/films")),
            ]),
            [with("films"), with("all")],
            "each names the other"
        );
        let warned = own.overlaps(&library(&[("films", base.clone())]));
        assert_eq!(
            warned[&MediaPathId::new("films")],
            format!("Media path films holds {config}")
        );
    }

    /// A symlink is resolved: the message names where it leads, and a link that changes
    /// later is caught the next time.
    #[test]
    fn a_symlink_is_followed_now_and_later() {
        let temp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(temp.path()).unwrap();
        let data = base.join("data");
        fs::create_dir_all(data.join("secrets")).unwrap();
        fs::create_dir_all(base.join("pool/films")).unwrap();
        let link = base.join("films");
        symlink(base.join("pool/films"), &link).unwrap();
        let own = own(&data);
        let media_paths = library(&[("films", link.clone())]);
        assert!(own.overlaps(&media_paths).is_empty());

        fs::remove_file(&link).unwrap();
        symlink(data.join("secrets"), &link).unwrap();
        let found = own.overlaps(&media_paths);
        let message = &found[&MediaPathId::new("films")];
        assert!(
            message.contains(&data.join("secrets").display().to_string()),
            "{message}"
        );
    }

    /// The save path is compared as the disk resolves it: through a symlink into a
    /// Media path, or not made yet below one, it is held; beside it, it is not.
    #[test]
    fn a_save_path_reached_through_a_symlink_or_not_made_yet_is_held() {
        let temp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(temp.path()).unwrap();
        fs::create_dir_all(base.join("pool/films/incoming")).unwrap();
        fs::create_dir_all(base.join("pool/downloads")).unwrap();
        let link = base.join("incoming");
        symlink(base.join("pool/films/incoming"), &link).unwrap();
        let films = library(&[("films", base.join("pool/films"))]);
        let held = |folder: &Path| {
            let found = save_path_overlaps(&films, folder);
            found.get(&MediaPathId::new("films")).copied()
        };

        assert_eq!(held(&link), Some(Overlap::Holds));
        assert_eq!(
            held(&base.join("pool/films/later/torrents")),
            Some(Overlap::Holds)
        );
        assert_eq!(held(&base.join("pool/films")), Some(Overlap::Same));
        assert_eq!(held(&base.join("pool")), Some(Overlap::Inside));
        assert_eq!(held(&base.join("pool/downloads")), None);
    }

    /// Where the filesystem ignores case, another spelling of an own folder is that folder.
    #[test]
    fn another_spelling_on_a_case_insensitive_filesystem_counts() {
        let temp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(temp.path()).unwrap();
        let data = base.join("data");
        fs::create_dir_all(data.join("secrets")).unwrap();
        let other = data.join("SECRETS");
        let insensitive = fs::metadata(&other).is_ok();
        let found = own(&data).overlaps(&library(&[("films", other.join("x"))]));
        assert_eq!(found.is_empty(), !insensitive, "{found:?}");
        // Not there yet: refused by name either way.
        let found = own(&data).overlaps(&library(&[("films", data.join("Cache/x"))]));
        assert!(!found.is_empty());
    }
}

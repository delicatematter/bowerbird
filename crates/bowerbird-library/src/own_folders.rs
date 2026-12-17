//! Bowerbird's own folders, which no Media path may overlap, and Media paths that overlap each other.
//! A scan of a Media path holding one would adopt its files, and clearing a folder holding a
//! Media path would delete Library files. The download client's save path is held to the
//! same rule. See docs/architecture/file-safety.md.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use bowerbird_core::id::MediaPathId;
use bowerbird_core::{Library, ValidationError};

/// Where Bowerbird writes and removes files of its own, each by name.
#[derive(Debug, Clone, Default)]
pub struct OwnFolders {
    folders: Vec<OwnFolder>,
}

#[derive(Debug, Clone)]
struct OwnFolder {
    name: &'static str,
    path: PathBuf,
    /// The state folder only holds the others: a Media path inside it, beside them, is fine.
    may_hold_media_paths: bool,
}

impl OwnFolders {
    /// The state folder: no Media path may hold it.
    pub fn state(path: impl Into<PathBuf>) -> Self {
        Self {
            folders: vec![OwnFolder {
                name: "the state folder",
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

    /// Why each Media path that may not be used may not, as the disk is now. Blocks on file I/O.
    pub fn overlaps(&self, library: &Library) -> BTreeMap<MediaPathId, String> {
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
                let why = format!(
                    "Media path {id} {} {} ({})",
                    overlap.words(),
                    folder.name,
                    own.path.display()
                );
                found.entry((*id).clone()).or_insert(why);
            }
        }
        for (i, (id, media_path)) in media_paths.iter().enumerate() {
            for (other_id, other) in &media_paths[i + 1..] {
                let why = match (media_path.within(other), other.within(media_path)) {
                    (true, true) => {
                        format!("Media path {id} is the same folder as Media path {other_id}")
                    }
                    (true, false) => format!("Media path {id} is inside Media path {other_id}"),
                    (false, true) => format!("Media path {other_id} is inside Media path {id}"),
                    (false, false) => continue,
                };
                found.entry((*id).clone()).or_insert_with(|| why.clone());
                found.entry((*other_id).clone()).or_insert(why);
            }
        }
        found
    }

    /// For `Config::kind_validated`: an overlapping Media path is refused at load and save.
    pub fn validate(&self, library: &Library) -> Vec<ValidationError> {
        self.overlaps(library)
            .into_iter()
            .map(|(id, why)| ValidationError::new(format!("media_paths.{id}.path"), why))
            .collect()
    }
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

    /// What a refused folder's field takes (#2435), given `other` in the way:
    /// "A folder that does not hold the save path (/films/incoming)".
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

    use bowerbird_core::{MediaPath, Storage};

    use super::*;

    fn library(media_paths: &[(&str, PathBuf)]) -> Library {
        Library {
            media_paths: media_paths
                .iter()
                .map(|(id, path)| MediaPath {
                    id: MediaPathId::new(*id),
                    path: path.clone(),
                    storage: Storage::default(),
                    placement: Vec::new(),
                })
                .collect(),
            max_gone: bowerbird_core::Percent::whole(10),
            auto_adopt: true,
            adopted_profile: None,
            adopted_follow: false,
            default_for_films: None,
            default_for_shows: None,
        }
    }

    fn own(data: &Path) -> OwnFolders {
        OwnFolders::state(data)
            .with("the Config folder", data.join("config"))
            .with("the secrets folder", data.join("secrets"))
            .with("the cache folder", data.join("cache"))
            .with("the database", data.join("bowerbird.db"))
    }

    /// Each pair, with every own folder there or not yet: refused, naming the own folder's
    /// path resolved; a Media path beside them, inside the state folder, is fine.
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
            (data.join("config/films"), "is inside the Config folder"),
            (data.join("cache/a"), "is inside the cache folder"),
            (data.clone(), "holds the state folder"),
            (base.clone(), "holds the state folder"),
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

    /// #2206: the save path is compared as the disk resolves it: through a symlink into a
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

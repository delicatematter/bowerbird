//! Bowerbird's own folders, which no Media path may overlap, and Media paths that overlap each other.
//! A scan of a Media path holding a Workspace would adopt its files, and clearing a folder
//! holding a Media path would delete Library files. See docs/architecture/file-safety.md.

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
        let media_paths: Vec<(&MediaPathId, Resolved)> = library
            .media_paths
            .iter()
            .map(|(id, media_path)| (id, Resolved::new(&media_path.path)))
            .collect();
        let mut found = BTreeMap::new();
        for (id, media_path) in &media_paths {
            let media_path_names = || format!("Media path {id} ({})", media_path.path.display());
            for (folder, own) in &folders {
                let own_names = format!("{} ({})", folder.name, own.path.display());
                let holds = own.within(media_path);
                let inside = !folder.may_hold_media_paths && media_path.within(own);
                let why = match (holds, inside) {
                    (true, true) => {
                        format!("{} is the same folder as {own_names}", media_path_names())
                    }
                    (true, false) => format!("{} holds {own_names}", media_path_names()),
                    (false, true) => format!("{} is inside {own_names}", media_path_names()),
                    (false, false) => continue,
                };
                found.entry((*id).clone()).or_insert(why);
            }
        }
        for (i, (id, media_path)) in media_paths.iter().enumerate() {
            for (other_id, other) in &media_paths[i + 1..] {
                let names = |id: &MediaPathId, media_path: &Resolved| {
                    format!("Media path {id} ({})", media_path.path.display())
                };
                let why = match (media_path.within(other), other.within(media_path)) {
                    (true, true) => {
                        format!(
                            "{} is the same folder as {}",
                            names(id, media_path),
                            names(other_id, other)
                        )
                    }
                    (true, false) => {
                        format!(
                            "{} is inside {}",
                            names(id, media_path),
                            names(other_id, other)
                        )
                    }
                    (false, true) => {
                        format!(
                            "{} is inside {}",
                            names(other_id, other),
                            names(id, media_path)
                        )
                    }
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
    /// filesystem or a bind mount counts; else by name, ignoring ASCII case to err towards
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
                .map(|(id, path)| {
                    (
                        MediaPathId::new(*id),
                        MediaPath {
                            path: path.clone(),
                            storage: Storage::default(),
                            holds: None,
                        },
                    )
                })
                .collect(),
            default_media_path: MediaPathId::new(media_paths[0].0),
            naming: Default::default(),
            max_gone_percent: 10,
            auto_adopt: true,
            adopted_profile: None,
            adopted_follow: false,
        }
    }

    fn own(data: &Path) -> OwnFolders {
        OwnFolders::state(data)
            .with("the Config folder", data.join("config"))
            .with("engine.workspace_dir", data.join("workspaces"))
            .with("cache", data.join("cache"))
            .with("database", data.join("bowerbird.db"))
    }

    /// Each pair, with every own folder there or not yet: refused, naming both paths
    /// resolved; a Media path beside them, inside the state folder, is fine.
    #[test]
    fn a_media_path_overlapping_an_own_folder_or_another_media_path_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(temp.path()).unwrap();
        let data = base.join("data");
        fs::create_dir_all(data.join("workspaces")).unwrap();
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
                data.join("workspaces"),
                "is the same folder as engine.workspace_dir",
            ),
            (data.join("workspaces/x"), "is inside engine.workspace_dir"),
            (data.join("config/films"), "is inside the Config folder"),
            (data.join("cache/a"), "is inside cache"),
            (data.clone(), "holds the state folder"),
            (base.clone(), "holds the state folder"),
        ];
        for (path, why) in cases {
            let found = refused(&[("films", path.clone())]);
            let message = &found[&MediaPathId::new("films")];
            assert!(message.contains(why), "{}: {message}", path.display());
            assert!(message.contains(&path.display().to_string()), "{message}");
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
        fs::create_dir_all(data.join("workspaces")).unwrap();
        fs::create_dir_all(base.join("pool/films")).unwrap();
        let link = base.join("films");
        symlink(base.join("pool/films"), &link).unwrap();
        let own = own(&data);
        let media_paths = library(&[("films", link.clone())]);
        assert!(own.overlaps(&media_paths).is_empty());

        fs::remove_file(&link).unwrap();
        symlink(data.join("workspaces"), &link).unwrap();
        let found = own.overlaps(&media_paths);
        let message = &found[&MediaPathId::new("films")];
        assert!(
            message.contains(&data.join("workspaces").display().to_string()),
            "{message}"
        );
    }

    /// Where the filesystem ignores case, another spelling of an own folder is that folder.
    #[test]
    fn another_spelling_on_a_case_insensitive_filesystem_counts() {
        let temp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(temp.path()).unwrap();
        let data = base.join("data");
        fs::create_dir_all(data.join("workspaces")).unwrap();
        let other = data.join("WORKSPACES");
        let insensitive = fs::metadata(&other).is_ok();
        let found = own(&data).overlaps(&library(&[("films", other.join("x"))]));
        assert_eq!(found.is_empty(), !insensitive, "{found:?}");
        // Not there yet: refused by name either way.
        let found = own(&data).overlaps(&library(&[("films", data.join("Cache/x"))]));
        assert!(!found.is_empty());
    }
}

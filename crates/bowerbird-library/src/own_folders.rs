//! Bowerbird's own folders, which no Root may overlap, and Roots that overlap each other.
//! A scan of a Root holding a Workspace would adopt its files, and clearing a folder
//! holding a Root would delete Library files. See docs/architecture/file-safety.md.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use bowerbird_core::id::RootId;
use bowerbird_core::{Library, ValidationError};

/// Where Bowerbird writes and removes files of its own, by the setting that names each.
#[derive(Debug, Clone, Default)]
pub struct OwnFolders {
    folders: Vec<OwnFolder>,
}

#[derive(Debug, Clone)]
struct OwnFolder {
    setting: &'static str,
    path: PathBuf,
    /// The Data dir only holds the others: a Root inside it, beside them, is fine.
    may_hold_roots: bool,
}

impl OwnFolders {
    /// `paths.data_dir`: no Root may hold it.
    pub fn data_dir(path: impl Into<PathBuf>) -> Self {
        Self {
            folders: vec![OwnFolder {
                setting: "paths.data_dir",
                path: path.into(),
                may_hold_roots: true,
            }],
        }
    }

    /// A folder (or file) Bowerbird writes and removes in: no Root may hold it or lie in it.
    pub fn with(mut self, setting: &'static str, path: impl Into<PathBuf>) -> Self {
        self.folders.push(OwnFolder {
            setting,
            path: path.into(),
            may_hold_roots: false,
        });
        self
    }

    /// Why each Root that may not be used may not, as the disk is now. Blocks on file I/O.
    pub fn overlaps(&self, library: &Library) -> BTreeMap<RootId, String> {
        let folders: Vec<(&OwnFolder, Resolved)> = self
            .folders
            .iter()
            .map(|folder| (folder, Resolved::new(&folder.path)))
            .collect();
        let roots: Vec<(&RootId, Resolved)> = library
            .roots
            .iter()
            .map(|(id, root)| (id, Resolved::new(&root.path)))
            .collect();
        let mut found = BTreeMap::new();
        for (id, root) in &roots {
            let root_names = || format!("Root {id} ({})", root.path.display());
            for (folder, own) in &folders {
                let own_names = format!("{} ({})", folder.setting, own.path.display());
                let holds = own.within(root);
                let inside = !folder.may_hold_roots && root.within(own);
                let why = match (holds, inside) {
                    (true, true) => format!("{} is the same folder as {own_names}", root_names()),
                    (true, false) => format!("{} holds {own_names}", root_names()),
                    (false, true) => format!("{} is inside {own_names}", root_names()),
                    (false, false) => continue,
                };
                found.entry((*id).clone()).or_insert(why);
            }
        }
        for (i, (id, root)) in roots.iter().enumerate() {
            for (other_id, other) in &roots[i + 1..] {
                let names =
                    |id: &RootId, root: &Resolved| format!("Root {id} ({})", root.path.display());
                let why = match (root.within(other), other.within(root)) {
                    (true, true) => {
                        format!(
                            "{} is the same folder as {}",
                            names(id, root),
                            names(other_id, other)
                        )
                    }
                    (true, false) => {
                        format!("{} is inside {}", names(id, root), names(other_id, other))
                    }
                    (false, true) => {
                        format!("{} is inside {}", names(other_id, other), names(id, root))
                    }
                    (false, false) => continue,
                };
                found.entry((*id).clone()).or_insert_with(|| why.clone());
                found.entry((*other_id).clone()).or_insert(why);
            }
        }
        found
    }

    /// For `Config::kind_validated`: an overlapping Root is refused at load and plan.
    pub fn validate(&self, library: &Library) -> Vec<ValidationError> {
        self.overlaps(library)
            .into_iter()
            .map(|(id, why)| ValidationError::new(format!("roots.{id}.path"), why))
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

    use bowerbird_core::{Root, Storage};

    use super::*;

    fn library(roots: &[(&str, PathBuf)]) -> Library {
        Library {
            roots: roots
                .iter()
                .map(|(id, path)| {
                    (
                        RootId::new(*id),
                        Root {
                            path: path.clone(),
                            storage: Storage::default(),
                        },
                    )
                })
                .collect(),
            default_root: RootId::new(roots[0].0),
            placement_script: String::new(),
            naming: Default::default(),
            max_gone_percent: 10,
            scan_interval_hours: 6.0,
            auto_import: true,
            adopted_profile: None,
            adopted_follow: false,
        }
    }

    fn own(data: &Path) -> OwnFolders {
        OwnFolders::data_dir(data)
            .with("config.dir", data.join("config"))
            .with("engine.workspace_dir", data.join("workspaces"))
            .with("backups.dir", data.join("backups"))
            .with("cache.dir", data.join("cache"))
            .with("store.path", data.join("bowerbird.db"))
    }

    /// Each pair, with every own folder there or not yet: refused, naming both paths
    /// resolved; a Root beside them, inside the Data dir, is fine.
    #[test]
    fn a_root_overlapping_an_own_folder_or_another_root_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(temp.path()).unwrap();
        let data = base.join("data");
        fs::create_dir_all(data.join("workspaces")).unwrap();
        fs::create_dir_all(base.join("pool/films")).unwrap();
        let own = own(&data);
        let refused = |roots: &[(&str, PathBuf)]| own.overlaps(&library(roots));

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
            (data.join("config/films"), "is inside config.dir"),
            (data.join("backups"), "is the same folder as backups.dir"),
            (data.join("cache/a"), "is inside cache.dir"),
            (data.clone(), "holds paths.data_dir"),
            (base.clone(), "holds paths.data_dir"),
        ];
        for (path, why) in cases {
            let found = refused(&[("films", path.clone())]);
            let message = &found[&RootId::new("films")];
            assert!(message.contains(why), "{}: {message}", path.display());
            assert!(message.contains(&path.display().to_string()), "{message}");
        }

        let nested = refused(&[
            ("all", base.join("pool")),
            ("films", base.join("pool/films")),
        ]);
        assert_eq!(nested.len(), 2, "{nested:?}");
        assert!(
            nested[&RootId::new("all")].contains("Root films"),
            "{nested:?}"
        );
        let twice = refused(&[
            ("a", base.join("pool/films")),
            ("b", base.join("pool/films/")),
        ]);
        assert!(
            twice[&RootId::new("a")].contains("same folder"),
            "{twice:?}"
        );
        let validated = own.validate(&library(&[("films", data.join("cache"))]));
        assert_eq!(validated[0].field, "roots.films.path");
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
        let roots = library(&[("films", link.clone())]);
        assert!(own.overlaps(&roots).is_empty());

        fs::remove_file(&link).unwrap();
        symlink(data.join("workspaces"), &link).unwrap();
        let found = own.overlaps(&roots);
        let message = &found[&RootId::new("films")];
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

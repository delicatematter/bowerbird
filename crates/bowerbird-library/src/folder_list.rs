//! `folder_list`: the folders on this server, to pick a Media path's folder or a file from.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use bowerbird_core::{
    CallContext, ErrorKind, Limit, MediaPath, Offset, Operation, OperationError, Page,
    duration_words,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::library_config::LibraryConfig;
use crate::own_folders::OwnFolders;

/// How long one folder may take: a network share that is gone can hold a read forever.
const ANSWERS_WITHIN: Duration = Duration::from_secs(10);

/// The system's own folders at the top, which hold no media: a container's runtime adds some to
/// every image. A file can be in some of them, such as `/etc`.
const SYSTEM_FOLDERS: [&str; 13] = [
    "bin", "boot", "dev", "etc", "lib", "lib32", "lib64", "libx32", "proc", "run", "sbin", "sys",
    "usr",
];

/// The kernel's own, which hold no file to pick either.
const KERNEL_FOLDERS: [&str; 3] = ["dev", "proc", "sys"];

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FolderListInput {
    /// As Bowerbird sees it; `/` is the top.
    pub path: PathBuf,
    /// Name the files in it too, to pick one.
    #[serde(default)]
    pub files: bool,
    #[serde(default)]
    pub offset: Offset,
    #[serde(default)]
    pub limit: Limit,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FolderListOutput {
    /// The folder listed.
    pub path: PathBuf,
    /// Why the folder there cannot be listed, such as no permission; `items` is then empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// With `files`: how many of all the names are folders'. They come first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folders: Option<usize>,
    /// The names of the folders in it, by name, then with `files` those of the files.
    #[serde(flatten)]
    pub page: Page<String>,
}

pub struct FolderList {
    pub library_config: LibraryConfig,
}

impl Operation for FolderList {
    const NAME: &'static str = "folder_list";
    const AS_WRITTEN: bool = true;
    const DESCRIPTION: &'static str = "The folders in a folder on Bowerbird's server, to find \
        one for a media path. Names none of Bowerbird's own folders, and at `/` none of the \
        system's. With `files`, also the files Bowerbird may read; it reads none.";
    const READ_ONLY: bool = true;
    type Input = FolderListInput;
    type Output = FolderListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: FolderListInput,
    ) -> Result<FolderListOutput, OperationError> {
        // As the pages name a folder: no `/` at its end, which `components` leaves out.
        let path: PathBuf = input.path.components().collect();
        // A `..` would make the folder above it another one than its path says.
        if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("path: an absolute path, like {}", MediaPath::EXAMPLE),
            ));
        }
        let (read, until) = (path.clone(), Instant::now() + ANSWERS_WITHIN);
        let own = self.library_config.own_folders().clone();
        let reading = bowerbird_core::blocking(move || names_in(&read, input.files, &own, until));
        let names = match tokio::time::timeout(ANSWERS_WITHIN, reading).await {
            Ok(read) => read?,
            Err(_) => Err(too_slow()),
        };
        let (names, error) = match names {
            Ok(names) => (names, None),
            Err(error) => match error.kind() {
                io::ErrorKind::NotFound => {
                    return Err(OperationError::new(ErrorKind::NotFound, "no folder there"));
                }
                io::ErrorKind::NotADirectory => {
                    return Err(OperationError::new(
                        ErrorKind::InvalidInput,
                        "path: a file, not a folder",
                    ));
                }
                io::ErrorKind::PermissionDenied => (
                    Names::default(),
                    Some("no permission to read this folder".to_owned()),
                ),
                _ => (Names::default(), Some(error.to_string())),
            },
        };
        Ok(FolderListOutput {
            path,
            error,
            folders: input.files.then_some(names.folders.len()),
            page: Page::of(
                names.folders.into_iter().chain(names.files).collect(),
                input.offset,
                input.limit,
            ),
        })
    }
}

fn too_slow() -> io::Error {
    io::Error::new(
        io::ErrorKind::TimedOut,
        format!("no answer in {}", duration_words(ANSWERS_WITHIN)),
    )
}

#[derive(Debug, Default)]
struct Names {
    folders: Vec<String>,
    files: Vec<String>,
}

/// The names in `path`, a link's by what it leads to, sorted without regard to capitals: folders less
/// Bowerbird's `own` and, at the top, the system's, and with `files` those Bowerbird may read. It
/// gives up at `until`.
fn names_in(path: &Path, files: bool, own: &OwnFolders, until: Instant) -> io::Result<Names> {
    let mut names = Names::default();
    let top = path.parent().is_none();
    let hidden: &[&str] = if files {
        &KERNEL_FOLDERS
    } else {
        &SYSTEM_FOLDERS
    };
    let entries = path.read_dir()?;
    let (at, own) = (fs::canonicalize(path)?, own.resolved_paths());
    for entry in entries {
        if Instant::now() >= until {
            return Err(too_slow());
        }
        let entry = entry?;
        let kind = entry.file_type()?;
        // Only a link is looked at itself: its target says what it leads to.
        let (kind, leads_to) = if kind.is_symlink() {
            let (Ok(target), Ok(leads_to)) =
                (entry.path().metadata(), fs::canonicalize(entry.path()))
            else {
                continue;
            };
            (target.file_type(), leads_to)
        } else {
            (kind, at.join(entry.file_name()))
        };
        // A name that is no text could not be saved in a setting.
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if kind.is_dir() {
            if !own.contains(&leads_to) && !(top && hidden.contains(&name.as_str())) {
                names.folders.push(name);
            }
        } else if files
            && kind.is_file()
            && !own.iter().any(|own| leads_to.starts_with(own))
            && may_read(&leads_to)
        {
            names.files.push(name);
        }
    }
    for names in [&mut names.folders, &mut names.files] {
        names.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
    }
    Ok(names)
}

/// Asks the system, and opens nothing.
fn may_read(file: &Path) -> bool {
    rustix::fs::access(file, rustix::fs::Access::READ_OK).is_ok()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::sync::Arc;

    use bowerbird_core::Caller;
    use bowerbird_core::id::UserId;
    use serde_json::{Value, json};
    use tokio::sync::watch;

    use super::*;

    async fn list(input: Value) -> Result<Value, OperationError> {
        list_beside(OwnFolders::default(), input).await
    }

    async fn list_beside(own: OwnFolders, input: Value) -> Result<Value, OperationError> {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        let input = serde_json::from_value(input).unwrap();
        let library_config =
            LibraryConfig::new(watch::channel(Arc::default()).1).with_own_folders(own);
        let output = FolderList { library_config }.call(context, input).await?;
        Ok(serde_json::to_value(output).unwrap())
    }

    #[tokio::test]
    async fn folder_list_names_only_the_folders_a_page_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        for folder in ["shows", "Films", "anime/inside"] {
            fs::create_dir_all(dir.path().join(folder)).unwrap();
        }
        fs::write(dir.path().join("notes.txt"), "a file").unwrap();
        symlink(dir.path().join("shows"), dir.path().join("linked")).unwrap();
        symlink(dir.path().join("notes.txt"), dir.path().join("to-a-file")).unwrap();
        symlink(dir.path().join("gone"), dir.path().join("to-nothing")).unwrap();

        // A `/` at the end names the same folder.
        let slashed = format!("{}/", dir.path().display());
        let first = list(json!({"path": slashed, "limit": 3})).await.unwrap();
        assert_eq!(first["path"], json!(dir.path()), "{first}");
        assert_eq!(first["items"], json!(["anime", "Films", "linked"]));
        assert_eq!(
            (&first["total"], &first["next_offset"]),
            (&json!(4), &json!(3))
        );
        let last = list(json!({"path": dir.path(), "offset": 3}))
            .await
            .unwrap();
        assert_eq!(last["items"], json!(["shows"]));
        assert_eq!(last["next_offset"], Value::Null);
    }

    #[tokio::test]
    async fn with_files_the_files_bowerbird_may_read_come_after_the_folders() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        for folder in ["live", "state/config"] {
            fs::create_dir_all(at(folder)).unwrap();
        }
        for file in ["privkey.pem", "Chain.pem", "locked.pem", "state/own.db"] {
            fs::write(at(file), "a file").unwrap();
        }
        symlink(at("Chain.pem"), at("cert.pem")).unwrap();
        symlink(at("state/own.db"), at("to-own.db")).unwrap();
        symlink(at("gone"), at("to-nothing")).unwrap();
        fs::set_permissions(at("locked.pem"), fs::Permissions::from_mode(0o000)).unwrap();
        // Root reads it all the same.
        let root = fs::File::open(at("locked.pem")).is_ok();
        let own = OwnFolders::state(at("state"));

        let input = json!({"path": dir.path(), "files": true});
        let listed = list_beside(own.clone(), input).await.unwrap();

        let mut names = vec!["live", "cert.pem", "Chain.pem", "locked.pem", "privkey.pem"];
        names.retain(|name| root || *name != "locked.pem");
        assert_eq!(listed["items"], json!(names), "{listed}");
        assert_eq!(listed["folders"], 1, "{listed}");
        let paged = json!({"path": dir.path(), "files": true, "offset": 1, "limit": 1});
        let paged = list_beside(own.clone(), paged).await.unwrap();
        assert_eq!(paged["items"], json!(["cert.pem"]), "{paged}");
        assert_eq!(paged["folders"], 1, "of all, on every page");
        let inside = json!({"path": at("state"), "files": true});
        let inside = list_beside(own, inside).await.unwrap();
        assert_eq!(inside["items"], json!(["config"]), "none of its own files");

        let top = list(json!({"path": "/", "files": true})).await.unwrap();
        let top = top["items"].as_array().unwrap();
        assert!(
            top.contains(&json!("etc")) && !top.contains(&json!("dev")),
            "{top:?}"
        );
    }

    /// `/dev` and `/etc` are on every system the tests run on.
    #[tokio::test]
    async fn the_top_leaves_out_the_systems_own_folders() {
        let dir = tempfile::tempdir().unwrap();
        for folder in ["dev", "etc"] {
            assert!(Path::new("/").join(folder).is_dir(), "/{folder}");
            fs::create_dir(dir.path().join(folder)).unwrap();
        }
        let top = list(json!({"path": "/"})).await.unwrap();
        let names: Vec<&str> = (top["items"].as_array().unwrap().iter())
            .filter_map(Value::as_str)
            .collect();
        assert!(names.contains(&"tmp"), "{top}");
        assert!(!names.contains(&"dev") && !names.contains(&"etc"), "{top}");

        let below = list(json!({"path": dir.path()})).await.unwrap();
        assert_eq!(below["items"], json!(["dev", "etc"]), "only at the top");
    }

    #[tokio::test]
    async fn bowerbirds_own_folders_are_left_out_wherever_they_are() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        for folder in [
            "cache",
            "elsewhere",
            "films/cache",
            "state/config",
            "state/shows",
        ] {
            fs::create_dir_all(at(folder)).unwrap();
        }
        symlink(at("elsewhere"), at("secrets")).unwrap();
        symlink(at("state"), at("to-state")).unwrap();
        let own = OwnFolders::state(at("state"))
            .with("the cache folder", at("cache"))
            .with("the secrets folder", at("secrets"))
            .with("the key folder", at("not-made-yet"))
            .with("the config folder", at("state/config"));
        for (case, path, items) in [
            ("links to one too", dir.path().into(), json!(["films"])),
            ("only the name is the same", at("films"), json!(["cache"])),
            ("what stands beside them", at("state"), json!(["shows"])),
        ] {
            let listed = list_beside(own.clone(), json!({"path": path})).await;
            assert_eq!(listed.unwrap()["items"], items, "{case}");
        }
    }

    #[tokio::test]
    async fn folder_list_refuses_what_is_no_folder() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("film.mkv");
        fs::write(&file, "").unwrap();
        for (case, path, kind) in [
            (
                "nothing there",
                dir.path().join("gone"),
                ErrorKind::NotFound,
            ),
            ("a file", file, ErrorKind::InvalidInput),
            ("no absolute path", "media".into(), ErrorKind::InvalidInput),
            ("a way up", dir.path().join(".."), ErrorKind::InvalidInput),
        ] {
            let refused = list(json!({"path": path})).await.unwrap_err();
            assert_eq!(refused.kind, kind, "{case}: {refused:?}");
        }
    }

    #[tokio::test]
    async fn folder_list_says_why_a_folder_cannot_be_listed() {
        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("locked");
        fs::create_dir_all(locked.join("inside")).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        // Root reads it all the same.
        let root = locked.read_dir().is_ok();
        let listed = list(json!({"path": locked})).await;
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        let listed = listed.unwrap();
        if !root {
            assert_eq!(listed["items"], json!([]), "{listed}");
            assert!(listed["error"].is_string(), "{listed}");
        }

        let late = names_in(dir.path(), false, &OwnFolders::default(), Instant::now()).unwrap_err();
        assert_eq!(
            late.kind(),
            io::ErrorKind::TimedOut,
            "a folder too slow to read"
        );
    }
}

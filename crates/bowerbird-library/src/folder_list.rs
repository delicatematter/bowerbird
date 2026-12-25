//! `folder_list`: the folders on this server, to pick a Media path's folder from.

use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use bowerbird_core::{
    CallContext, ErrorKind, Limit, MediaPath, Offset, Operation, OperationError, Page,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How long one folder may take: a network share that is gone can hold a read forever.
const ANSWERS_WITHIN: Duration = Duration::from_secs(10);

/// The system's own folders at the top, which hold no media: a container's runtime adds some to
/// every image.
const SYSTEM_FOLDERS: [&str; 13] = [
    "bin", "boot", "dev", "etc", "lib", "lib32", "lib64", "libx32", "proc", "run", "sbin", "sys",
    "usr",
];

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FolderListInput {
    /// As Bowerbird sees it; `/` is the top.
    pub path: PathBuf,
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
    /// The names of the folders in it, by name.
    #[serde(flatten)]
    pub page: Page<String>,
}

pub struct FolderList;

impl Operation for FolderList {
    const NAME: &'static str = "folder_list";
    const DESCRIPTION: &'static str = "The folders in a folder on Bowerbird's server, to find \
        one for a Media path. Names no files, and at `/` none of the system's own folders.";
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
        let reading = tokio::task::spawn_blocking(move || folders_in(&read, until));
        let folders = match tokio::time::timeout(ANSWERS_WITHIN, reading).await {
            Ok(read) => {
                read.map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?
            }
            Err(_) => Err(too_slow()),
        };
        let (folders, error) = match folders {
            Ok(folders) => (folders, None),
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
                    Vec::new(),
                    Some("no permission to read this folder".to_owned()),
                ),
                _ => (Vec::new(), Some(error.to_string())),
            },
        };
        Ok(FolderListOutput {
            path,
            error,
            page: Page::of(folders, input.offset, input.limit),
        })
    }
}

fn too_slow() -> io::Error {
    let within = ANSWERS_WITHIN.as_secs();
    io::Error::new(
        io::ErrorKind::TimedOut,
        format!("no answer within {within} secs"),
    )
}

/// The names of the folders in `path`, links to folders too, sorted without regard to capitals, less
/// the system's own at the top. It gives up at `until`.
fn folders_in(path: &Path, until: Instant) -> io::Result<Vec<String>> {
    let mut folders = Vec::new();
    let top = path.parent().is_none();
    for entry in path.read_dir()? {
        if Instant::now() >= until {
            return Err(too_slow());
        }
        let entry = entry?;
        let kind = entry.file_type()?;
        // Only a link is looked at itself: its target says if it leads to a folder.
        if !kind.is_dir() && !(kind.is_symlink() && entry.path().is_dir()) {
            continue;
        }
        // A name that is no text could not be saved as a Media path's.
        if let Ok(name) = entry.file_name().into_string()
            && !(top && SYSTEM_FOLDERS.contains(&name.as_str()))
        {
            folders.push(name);
        }
    }
    folders.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
    Ok(folders)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    use bowerbird_core::Caller;
    use bowerbird_core::id::UserId;
    use serde_json::{Value, json};

    use super::*;

    async fn list(input: Value) -> Result<Value, OperationError> {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        let input = serde_json::from_value(input).unwrap();
        let output = FolderList.call(context, input).await?;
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

        let late = folders_in(dir.path(), Instant::now()).unwrap_err();
        assert_eq!(
            late.kind(),
            io::ErrorKind::TimedOut,
            "a folder too slow to read"
        );
    }
}

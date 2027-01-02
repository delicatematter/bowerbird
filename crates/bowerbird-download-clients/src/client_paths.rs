//! The folders and files a download client names, as Bowerbird sees them: the same mapping and
//! the same checks for every client.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use bowerbird_core::path_mapping::OtherSide;
use bowerbird_core::plugin::{ClientState, DownloadFile, DownloadFiles, SourcePath};
use bowerbird_core::{ErrorKind, OperationError, ValidationError, path_mapping};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Why a download folder cannot be used.
pub const NOT_MAPPED: &str = "No path mapping gives this folder to the download client";

const CLIENT_EXAMPLE: &str = "/downloads";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["path_in_client", "path_in_bowerbird"]))]
pub struct PathMapping {
    /// A path as the download client shows it, like `/downloads`.
    #[schemars(example = CLIENT_EXAMPLE)]
    pub path_in_client: PathBuf,
    /// That path as Bowerbird sees it, like `/data/torrents`.
    #[schemars(example = "/data/downloads")]
    pub path_in_bowerbird: PathBuf,
}

/// `local`, a folder as Bowerbird sees it, as the client does; `None` when no path of the
/// client's is that folder here, and when relative.
pub fn theirs(mappings: &[PathMapping], local: &Path) -> Option<PathBuf> {
    local.is_absolute().then_some(())?;
    (mappings.iter())
        .filter_map(|mapping| {
            path_mapping::map_prefix(&mapping.path_in_bowerbird, &mapping.path_in_client, local)
        })
        .chain([local.to_owned()])
        .find(|path| map_path(mappings, path) == local)
}

/// Unchanged when no mapping matches; the first match wins.
fn map_path(mappings: &[PathMapping], path: &Path) -> PathBuf {
    mappings
        .iter()
        .find_map(|mapping| {
            path_mapping::map_prefix(&mapping.path_in_client, &mapping.path_in_bowerbird, path)
        })
        .unwrap_or_else(|| path.to_owned())
}

/// What is wrong with the `path_mappings` of the client whose settings are `section`.
pub(crate) fn refused(section: &str, mappings: &[PathMapping]) -> Vec<ValidationError> {
    let sides = (mappings.iter()).map(|one| {
        (
            one.path_in_bowerbird.as_path(),
            one.path_in_client.as_path(),
        )
    });
    let client = OtherSide {
        key: "path_in_client",
        example: CLIENT_EXAMPLE,
        on_windows: true,
    };
    path_mapping::refused(&format!("{section}.path_mappings"), sides, &client)
}

/// One client's path mappings, with the names its errors use.
#[derive(Clone, Copy)]
pub(crate) struct ClientPaths<'a> {
    /// The program, like `qBittorrent`.
    pub client: &'static str,
    /// Its settings section, like `qbittorrent`.
    pub section: &'static str,
    pub mappings: &'a [PathMapping],
}

impl ClientPaths<'_> {
    pub fn map(&self, path: &Path) -> PathBuf {
        map_path(self.mappings, path)
    }

    /// `folder`, one of the client's, as Bowerbird sees it.
    pub fn here(&self, folder: &Path) -> Result<PathBuf, OperationError> {
        let local = self.map(folder);
        if local.is_absolute() {
            return Ok(local);
        }
        Err(OperationError::new(
            ErrorKind::InvalidInput,
            format!(
                "{} saves in {}, which no path mapping makes a folder here",
                self.client,
                folder.display()
            ),
        ))
    }

    /// `folder` as the client sees it. With no mapping the Release is not at fault, so it waits
    /// for a person to fix that.
    pub fn theirs(&self, folder: &Path) -> Result<PathBuf, OperationError> {
        theirs(self.mappings, folder).ok_or_else(|| {
            OperationError::new(ErrorKind::Unavailable, NOT_MAPPED)
                .with_hint(format!(
                    "correct {}.path_mappings or the media path's download_folder",
                    self.section
                ))
                .client_state(ClientState::Error)
        })
    }

    /// Every place the files `named` may be at, under each of `roots`, folders of the client's:
    /// as the client sees it, and as Bowerbird does, since the client can have two paths to one
    /// folder. Two torrents with a place in common use the same file.
    pub fn places<'a>(
        &self,
        roots: &[&Path],
        named: impl IntoIterator<Item = &'a str>,
    ) -> HashSet<PathBuf> {
        (named.into_iter())
            .flat_map(|name| roots.iter().map(move |root| root.join(name)))
            .flat_map(|path| [self.map(&path), path])
            .collect()
    }

    /// The files `named` with their sizes under `root`, a folder of the client's. Refused when
    /// one leads out of it.
    pub async fn files(
        &self,
        root: &Path,
        named: Vec<(String, u64)>,
    ) -> Result<DownloadFiles, OperationError> {
        let (client, root) = (self.client, self.map(root));
        bowerbird_core::blocking(move || {
            let files = named
                .into_iter()
                .map(|(name, bytes)| {
                    let path = content_path(&root, &name)
                        .filter(|path| !SourcePath::in_download(&root, path).leads_outside())
                        .ok_or_else(|| leads_out(client, &name))?;
                    Ok(DownloadFile { path, bytes })
                })
                .collect::<Result<Vec<_>, OperationError>>()?;
            Ok(DownloadFiles {
                save_path: root,
                files,
            })
        })
        .await?
    }
}

/// A file `name` the client reports, under `root`. `None` for a name that is absolute or holds
/// `..`: it would point outside the Download, where its files are deleted or placed from.
fn content_path(root: &Path, name: &str) -> Option<PathBuf> {
    let relative = Path::new(name);
    let normal = relative
        .components()
        .all(|component| matches!(component, Component::Normal(_)));
    (normal && !name.is_empty()).then(|| root.join(relative))
}

/// Internal, not Unavailable as an answer Bowerbird cannot read is: this stops the Job instead
/// of retrying a name that will never change.
fn leads_out(client: &str, name: &str) -> OperationError {
    OperationError::new(
        ErrorKind::Internal,
        format!("{client} file name {name:?} leads outside its download"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mapping(client: &str, local: &str) -> PathMapping {
        PathMapping {
            path_in_client: client.into(),
            path_in_bowerbird: local.into(),
        }
    }

    #[test]
    fn maps_by_whole_components_and_first_match_wins() {
        let mappings = [
            mapping("/downloads/films", "/media/films"),
            mapping("/downloads", "/data/torrents"),
        ];
        let map = |p: &str| map_path(&mappings, Path::new(p));
        assert_eq!(
            map("/downloads/films/a.mkv"),
            Path::new("/media/films/a.mkv")
        );
        assert_eq!(
            map("/downloads/b/b.mkv"),
            Path::new("/data/torrents/b/b.mkv")
        );
        assert_eq!(map("/downloadsX/c.mkv"), Path::new("/downloadsX/c.mkv"));
    }

    /// Only a path that reads back as the same folder here.
    #[test]
    fn a_folder_here_goes_to_the_client_only_as_a_path_that_reads_back() {
        let mappings = [
            mapping("/downloads/films", "/media/films"),
            mapping("/downloads", "/data/torrents"),
        ];
        for (here, expected) in [
            ("/data/torrents/tv", Some("/downloads/tv")),
            ("/media/films", Some("/downloads/films")),
            ("/other", Some("/other")),
            ("/downloads/tv", None),
            ("films", None),
        ] {
            let found = theirs(&mappings, Path::new(here));
            assert_eq!(found.as_deref(), expected.map(Path::new), "{here}");
        }
    }

    #[test]
    fn a_file_name_leading_outside_the_download_is_refused() {
        let root = Path::new("/downloads");
        assert_eq!(
            content_path(root, "Film (2020)/Film.mkv").as_deref(),
            Some(Path::new("/downloads/Film (2020)/Film.mkv"))
        );
        for name in [
            "../library/Film.mkv",
            "Film/../../x",
            "/library/Film.mkv",
            "",
        ] {
            assert!(content_path(root, name).is_none(), "{name}");
        }
    }

    #[test]
    fn a_symlink_leading_out_of_the_download_is_refused() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let (saved, root) = (dir.path().join("saved"), dir.path().join("root"));
        std::fs::create_dir_all(saved.join("Film/Sub")).unwrap();
        std::fs::create_dir_all(saved.join("Other")).unwrap();
        for file in ["Film/film.mkv", "Film/Sub/a.mkv", "Other/other.mkv"] {
            std::fs::write(saved.join(file), b"video").unwrap();
        }
        std::fs::write(dir.path().join("private"), b"private").unwrap();
        // The save path itself may be a link.
        symlink(&saved, &root).unwrap();
        symlink(dir.path().join("private"), saved.join("Film/out.mkv")).unwrap();
        symlink("../Other/other.mkv", saved.join("Film/other.mkv")).unwrap();
        symlink(dir.path(), saved.join("Film/up")).unwrap();
        symlink("Sub/a.mkv", saved.join("Film/within.mkv")).unwrap();
        symlink(dir.path().join("private"), saved.join("single.mkv")).unwrap();
        symlink("Other", saved.join("Linked")).unwrap();
        for (name, out) in [
            ("Film/film.mkv", false),
            ("Film/within.mkv", false),
            ("Film/not there yet.mkv", false),
            ("Film/out.mkv", true),
            ("Film/other.mkv", true),
            ("Film/up/private", true),
            ("single.mkv", true),
            ("Linked/other.mkv", true),
        ] {
            let source = SourcePath::in_download(&root, root.join(name));
            assert_eq!(source.leads_outside(), out, "{name}");
        }
    }
}

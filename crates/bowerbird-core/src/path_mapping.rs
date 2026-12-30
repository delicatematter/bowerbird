use std::path::{Component, Path, PathBuf};

use crate::{MediaPath, ValidationError};

/// `path` with its prefix `from` swapped for `to`, by whole components; `None` when it is
/// not under `from`. `from` itself gives `to` with no trailing separator.
pub fn map_prefix(from: &Path, to: &Path, path: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(from).ok()?;
    Some(if rest.as_os_str().is_empty() {
        to.to_owned()
    } else {
        to.join(rest)
    })
}

/// The other program's side of a mapping, for [`refused`].
pub struct OtherSide {
    /// Its field, like `path_in_plex`.
    pub key: &'static str,
    /// What its empty field shows.
    pub example: &'static str,
    /// Whether the program may run on Windows, where `D:\\torrents` is absolute.
    pub on_windows: bool,
}

/// What is wrong with the `path_mappings` at `at`, given as `(Bowerbird's, the other
/// program's)` pairs: each side is an absolute path without `..`.
pub fn refused<'a>(
    at: &str,
    mappings: impl Iterator<Item = (&'a Path, &'a Path)>,
    other: &OtherSide,
) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    for (index, (local, theirs)) in mappings.enumerate() {
        let windows = other.on_windows && is_windows(theirs);
        for (path, absolute, key, example) in [
            (
                local,
                local.is_absolute(),
                "path_in_bowerbird",
                MediaPath::EXAMPLE,
            ),
            (
                theirs,
                theirs.is_absolute() || windows,
                other.key,
                other.example,
            ),
        ] {
            let up = path.components().any(|part| part == Component::ParentDir)
                || (path.to_string_lossy().split(['/', '\\'])).any(|part| part == "..");
            if !absolute || up {
                errors.push(ValidationError::new(
                    format!("{at}.{index}.{key}"),
                    format!("an absolute path, like {example}"),
                ));
            }
        }
    }
    errors
}

/// `C:\\…`, `C:/…` or `\\\\server\\…`.
pub fn is_windows(path: &Path) -> bool {
    let path = path.as_os_str().as_encoded_bytes();
    path.starts_with(b"\\\\")
        || matches!(path, [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_side_of_a_mapping_is_an_absolute_path_without_dots() {
        let refused = |on_windows: bool, local: &str, theirs: &str| -> Vec<String> {
            let other = OtherSide {
                key: "path_in_client",
                example: "/downloads",
                on_windows,
            };
            let pair = (Path::new(local), Path::new(theirs));
            (refused("path_mappings", [pair].into_iter(), &other).into_iter())
                .map(|error| error.field)
                .collect()
        };
        const HERE: &str = "path_mappings.0.path_in_bowerbird";
        const THERE: &str = "path_mappings.0.path_in_client";
        for (on_windows, local, theirs, wrong) in [
            (true, "/data", "/downloads", vec![]),
            (true, "/data/a..b", "/", vec![]),
            (true, "/data", r"D:\torrents", vec![]),
            (true, "/data", r"\\nas\torrents", vec![]),
            (false, "/data", r"D:\torrents", vec![THERE]),
            (true, r"D:\data", "/downloads", vec![HERE]),
            (true, "data", "downloads", vec![HERE, THERE]),
            (true, "", "/downloads", vec![HERE]),
            (true, "/x/../../", "/downloads/..", vec![HERE, THERE]),
            (true, "/data", r"D:\torrents\..\x", vec![THERE]),
        ] {
            assert_eq!(
                refused(on_windows, local, theirs),
                wrong,
                "{local} {theirs}"
            );
        }
    }

    #[test]
    fn swaps_whole_components() {
        let map = |p: &str| {
            map_prefix(Path::new("/pool"), Path::new("/data"), Path::new(p))
                .map(|path| path.to_string_lossy().into_owned())
        };
        assert_eq!(
            map("/pool/films/a.mkv").as_deref(),
            Some("/data/films/a.mkv")
        );
        assert_eq!(map("/pool").as_deref(), Some("/data"));
        assert_eq!(map("/poolside/x"), None);
    }
}

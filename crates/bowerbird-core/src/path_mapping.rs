use std::path::{Path, PathBuf};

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

#[cfg(test)]
mod tests {
    use super::*;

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

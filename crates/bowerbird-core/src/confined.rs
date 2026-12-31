//! Deleting, renaming and linking inside a folder of Bowerbird's own: an Unpack folder, a
//! cache, the Config folder, a probe's file, a placing file or the signing key. Also a Download's
//! files, which rTorrent does not delete. Library files go through `bowerbird_library::guard`
//! instead. See docs/architecture/file-safety.md.
#![allow(
    clippy::disallowed_methods,
    reason = "the one place outside the library guard that removes and renames"
)]

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Component, Path, PathBuf};

/// The owner reads and writes; no one else does either.
pub(crate) const PRIVATE: u32 = 0o600;

/// Removes the file `path`, which must sit inside `dir` once symlinks and `..` are
/// resolved. A symlink is removed, not what it points at. Missing is not an error.
pub fn remove_file(dir: &Path, path: &Path) -> io::Result<()> {
    let removed = inside(dir, path).and_then(fs::remove_file);
    match removed {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Removes the folder `path` and then those above it, up to `dir`, which stays: each only while
/// nothing is in it. Every one must sit strictly inside `dir`.
pub fn remove_empty_dirs(dir: &Path, path: &Path) {
    for folder in path.ancestors() {
        // `remove_dir` fails while anything is in it, and on a symlink.
        match inside(dir, folder).and_then(fs::remove_dir) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return,
            _ => {}
        }
    }
}

/// Removes the folder `path` with everything in it; `path` must sit strictly inside
/// `dir`. `remove_dir_all` never follows a symlink inside it; one at `path` itself is
/// removed as a link. Missing is not an error.
pub fn remove_dir_all(dir: &Path, path: &Path) -> io::Result<()> {
    let removed = inside(dir, path).and_then(|path| match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(&path),
        Ok(_) => fs::remove_file(&path),
        Err(error) => Err(error),
    });
    match removed {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Creates `path` empty, or empties it, readable and writable by its owner alone. On a mount
/// that refuses a mode it has the one the mount gives.
pub fn create_private(path: &Path) -> io::Result<File> {
    create_private_with(path, File::set_permissions)
}

fn create_private_with(
    path: &Path,
    set_mode: impl Fn(&File, fs::Permissions) -> io::Result<()>,
) -> io::Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(PRIVATE)
        .open(path)?;
    // `mode` holds only for a file it creates: a crash can leave one from an older build.
    if let Err(error) = set_mode(&file, fs::Permissions::from_mode(PRIVATE)) {
        tracing::debug!(path = %path.display(), %error, "setting a private file's mode");
    }
    Ok(file)
}

/// Renames `from` onto `to`, both inside `dir`, replacing a file at `to` atomically.
pub fn rename(dir: &Path, from: &Path, to: &Path) -> io::Result<()> {
    let from = inside(dir, from)?;
    let to = inside(dir, to)?;
    fs::rename(from, to)
}

/// `path` with its folder resolved, when it lies strictly below `dir` resolved: a symlink
/// or `..` cannot lead out, and `dir` itself is never the target. The last component is
/// kept as it is, so a symlink there names the link.
pub fn inside(dir: &Path, path: &Path) -> io::Result<PathBuf> {
    let outside = || {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} is not inside {}", path.display(), dir.display()),
        )
    };
    let (Some(parent), Some(Component::Normal(name))) =
        (path.parent(), path.components().next_back())
    else {
        return Err(outside());
    };
    let dir = fs::canonicalize(dir)?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let resolved = fs::canonicalize(parent)?.join(name);
    if !resolved.starts_with(&dir) || resolved == dir {
        return Err(outside());
    }
    Ok(resolved)
}

/// Whether `path`, every symlink and `..` resolved, lies outside `root`, itself resolved: a
/// root may be a symlink a person set up. False when nothing is at `path`.
pub fn leads_outside(root: &Path, path: &Path) -> bool {
    let Ok(resolved) = fs::canonicalize(path) else {
        return false;
    };
    !fs::canonicalize(root).is_ok_and(|root| resolved.starts_with(root))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn a_path_leads_outside_only_past_its_resolved_root() {
        let dir = tempfile::tempdir().unwrap();
        let (own, root) = (dir.path().join("own"), dir.path().join("root"));
        fs::create_dir_all(own.join("job")).unwrap();
        fs::create_dir_all(dir.path().join("own too")).unwrap();
        for file in ["own/film.mkv", "outside.mkv", "own too/film.mkv"] {
            fs::write(dir.path().join(file), b"film").unwrap();
        }
        symlink(&own, &root).unwrap();
        symlink("../film.mkv", own.join("job/in.mkv")).unwrap();
        symlink("../outside.mkv", own.join("out.mkv")).unwrap();
        symlink("../own too", own.join("beside")).unwrap();
        for (path, outside) in [
            ("film.mkv", false),
            ("job/in.mkv", false),
            ("job/../film.mkv", false),
            ("not there", false),
            ("out.mkv", true),
            ("../outside.mkv", true),
            ("beside/film.mkv", true),
        ] {
            assert_eq!(leads_outside(&root, &root.join(path)), outside, "{path}");
        }
    }

    #[test]
    fn nothing_outside_the_folder_is_touched() {
        let temp = tempfile::tempdir().unwrap();
        let own = temp.path().join("own");
        let other = temp.path().join("other");
        fs::create_dir_all(own.join("job")).unwrap();
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("film.mkv"), b"film").unwrap();
        fs::write(own.join("job/copy.mkv"), b"copy").unwrap();
        symlink(&other, own.join("job/link")).unwrap();
        symlink(&other, own.join("escape")).unwrap();

        let refused = [
            own.join("../other/film.mkv"),
            own.join("escape/film.mkv"),
            own.clone(),
            own.join("job/.."),
            other.join("film.mkv"),
        ];
        for path in &refused {
            assert!(remove_file(&own, path).is_err(), "{}", path.display());
            assert!(remove_dir_all(&own, path).is_err(), "{}", path.display());
        }
        assert!(other.join("film.mkv").is_file(), "a file outside went");

        // A symlink inside is removed as a link; what it points at stays.
        remove_dir_all(&own, &own.join("job")).unwrap();
        remove_file(&own, &own.join("escape")).unwrap();
        assert!(!own.join("job").exists() && !own.join("escape").exists());
        assert!(other.join("film.mkv").is_file(), "followed a symlink out");
        assert!(own.is_dir(), "the folder itself went");
    }

    #[test]
    fn only_folders_with_nothing_in_them_go_and_never_the_root() {
        let temp = tempfile::tempdir().unwrap();
        let (own, other) = (temp.path().join("own"), temp.path().join("other"));
        fs::create_dir_all(own.join("full/a/b")).unwrap();
        fs::create_dir_all(own.join("bare/a")).unwrap();
        fs::create_dir_all(&other).unwrap();
        fs::write(own.join("full/film.mkv"), b"film").unwrap();
        symlink(&other, own.join("link")).unwrap();
        // One gone already does not keep those above it.
        for path in ["full/a/b", "bare/a/b", "link", "../other"] {
            remove_empty_dirs(&own, &own.join(path));
        }
        assert!(!own.join("full/a").exists() && own.join("full/film.mkv").is_file());
        assert!(!own.join("bare").exists());
        assert!(own.join("link").exists() && other.is_dir());
        fs::remove_dir_all(own.join("full")).unwrap();
        fs::remove_file(own.join("link")).unwrap();
        remove_empty_dirs(&own, &own);
        assert!(own.is_dir(), "the root itself went");
    }

    #[test]
    fn a_folder_reached_through_a_symlink_is_still_confined() {
        let temp = tempfile::tempdir().unwrap();
        let real = temp.path().join("real");
        fs::create_dir_all(&real).unwrap();
        let alias = temp.path().join("alias");
        symlink(&real, &alias).unwrap();
        fs::write(real.join("a"), b"a").unwrap();
        remove_file(&alias, &alias.join("a")).unwrap();
        assert!(!real.join("a").exists());
    }

    #[test]
    fn a_private_file_is_its_owners_alone_even_over_an_open_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a");
        fs::write(&path, b"longer than what follows").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        create_private(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    /// Settings are saved through it, so a start would fail.
    #[test]
    fn a_private_file_is_made_on_a_mount_that_refuses_modes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a");
        let refused = |_: &File, _| Err(io::ErrorKind::PermissionDenied.into());
        let mut file = create_private_with(&path, refused).unwrap();
        io::Write::write_all(&mut file, b"kept").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"kept");
    }
}

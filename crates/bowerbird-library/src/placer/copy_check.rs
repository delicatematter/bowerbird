//! Whether a file placed from a download folder into a Media path takes its space twice, found
//! by placing one.

use std::io;
use std::path::Path;

use bowerbird_core::confined;
use bowerbird_core::id::JobId;
use bowerbird_core::plugin::{DestinationPath, PlacedAs, PlacementMethod, SourcePath};

use super::filesystem::zfs_pool_of;
use super::placement::{Placement, PlacementError, probe_path, trial_file, write_temp};

const BYTES: usize = 1 << 20;

/// Writes a file in `from`, writes it into `into` as a Download's file is, and removes both.
pub fn check(from: &Path, into: &Path) -> Result<PlacedAs, PlacementError> {
    check_on(from, into, zfs_pool_of, write_temp)
}

/// [`check`], with `zfs_pool` and `attempt` as [`Placement::write_by`] takes them.
fn check_on(
    from: &Path,
    into: &Path,
    zfs_pool: impl Fn(&Path) -> Option<String>,
    attempt: impl Fn(PlacementMethod, &Path, &Path) -> io::Result<()>,
) -> Result<PlacedAs, PlacementError> {
    let io_error = |path: &Path| {
        let path = path.to_path_buf();
        move |source| PlacementError::Io { path, source }
    };
    let source = trial_file(from, &vec![1; BYTES]).map_err(io_error(from))?;
    let placement = Placement {
        source: SourcePath::in_folder(from, &source),
        destination: DestinationPath::new(probe_path(into)),
        job: JobId::generate(),
        methods: PlacementMethod::ORDER.to_vec(),
    };
    let placed = placement.write_by(zfs_pool, attempt);
    if let Some(placing) = placement.destination.placing_path(&placement.job) {
        let _ = confined::remove_file(into, &placing);
    }
    let _ = confined::remove_file(from, &source);
    Ok(placed?.placed_as)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests")]
mod tests {
    use std::fs;

    use super::*;
    use PlacementMethod::{BlockShare, Copy, Hardlink, Reflink};

    #[test]
    fn a_check_answers_with_what_its_file_was_placed_as() {
        for (case, works, pools, expected) in [
            ("a hard link", Hardlink, None, PlacedAs::HardLink),
            ("a clone", Reflink, None, PlacedAs::Shared),
            ("the kernel's copy", BlockShare, None, PlacedAs::Copy),
            ("one pool", BlockShare, Some(["a", "a"]), PlacedAs::Shared),
            ("two pools", BlockShare, Some(["a", "b"]), PlacedAs::Copy),
            ("a plain copy", Copy, None, PlacedAs::Copy),
        ] {
            let (from, into) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            let pool = |path: &Path| Some(pools?[usize::from(path == into.path())].to_owned());
            let placed = check_on(from.path(), into.path(), pool, |method, source, temp| {
                // Each method after `works` would work too.
                let order = PlacementMethod::ORDER;
                let at = |m| order.iter().position(|one| *one == m);
                if at(method) < at(works) {
                    return Err(io::ErrorKind::CrossesDevices.into());
                }
                fs::write(temp, fs::read(source)?)
            });
            assert_eq!(placed.unwrap(), expected, "{case}");
            for folder in [&from, &into] {
                let left = fs::read_dir(folder.path()).unwrap().count();
                assert_eq!(left, 0, "{case}: left behind");
            }
        }
    }

    #[test]
    fn a_folder_that_is_not_there_has_no_answer() {
        let (from, into) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let gone = into.path().join("gone");
        assert!(check(from.path(), &gone).is_err());
        assert!(!gone.exists(), "not made");
        assert_eq!(fs::read_dir(from.path()).unwrap().count(), 0);
    }
}

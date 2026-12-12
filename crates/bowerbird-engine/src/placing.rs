//! Removing a placing file a crash left; the table is `bowerbird_store::placing`. See
//! docs/architecture/file-safety.md.

use std::io;
use std::path::Path;

use bowerbird_core::confined;
use bowerbird_core::id::JobId;
use bowerbird_core::plugin::is_placing_name;

/// Removes `temp` if its name is `job`'s placing file. Missing is done; a folder, or a
/// name not of that shape, is refused and left.
pub(crate) fn remove(job: &JobId, temp: &Path) -> io::Result<()> {
    let refused = |why: &str| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} {why}; left in place", temp.display()),
        )
    };
    let (Some(folder), Some(name)) = (temp.parent(), temp.file_name()) else {
        return Err(refused("has no folder"));
    };
    if !is_placing_name(name, job) {
        return Err(refused("is not a placing file of its Job"));
    }
    match std::fs::symlink_metadata(temp) {
        Ok(metadata) if metadata.is_dir() => Err(refused("is a folder")),
        Ok(_) => confined::remove_file(folder, temp),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

//! Why this process may not write a folder, in words a person can act on.

use std::os::unix::fs::MetadataExt as _;
use std::path::Path;

use rustix::process::{getegid, geteuid};

/// The user and group this process runs as, as `chown` takes them: `1000:1000`.
pub fn runs_as() -> String {
    format!("{}:{}", geteuid().as_raw(), getegid().as_raw())
}

/// Whether the folder's owner is the user this process runs as: its mode keeps it out then.
pub fn is_ours(folder: &Path) -> bool {
    std::fs::metadata(folder).is_ok_and(|found| found.uid() == geteuid().as_raw())
}

/// Who owns a folder the kernel refused to write, beside whom this process runs as.
pub fn denied(folder: &Path) -> String {
    let runs_as = runs_as();
    match std::fs::metadata(folder) {
        Ok(found) => format!(
            "it belongs to {}:{}, and Bowerbird runs as {runs_as}",
            found.uid(),
            found.gid()
        ),
        Err(_) => format!("Bowerbird runs as {runs_as}"),
    }
}

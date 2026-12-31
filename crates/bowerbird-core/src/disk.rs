//! Waiting until the disk has written a file.

use std::fs::File;
use std::io;

/// Waits until the disk has written the file or folder, by the strongest sync it offers.
pub fn sync(file: &File) -> io::Result<()> {
    if !cfg!(target_vendor = "apple") {
        return file.sync_all();
    }
    // On a Mac `sync_all` also empties the drive's own cache, and `fsync` does not.
    sync_by(
        || Ok(rustix::io::retry_on_intr(|| rustix::fs::fsync(file))?),
        || file.sync_all(),
    )
}

/// `plain` comes first, so its answer is about this file and never hidden by `full`. A mount may
/// refuse `full`, as SMB does, each in its own way: then `plain` is the most it gives. An I/O
/// error is no refusal, but a disk that failed.
fn sync_by(
    plain: impl FnOnce() -> io::Result<()>,
    full: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    plain()?;
    match full() {
        Err(error) if error.raw_os_error() == Some(rustix::io::Errno::IO.raw_os_error()) => {
            Err(error)
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use rustix::io::Errno;

    use super::*;

    #[test]
    fn a_mount_that_refuses_the_full_sync_is_asked_for_the_plain_one() {
        for (name, plain, full, written) in [
            ("both", None, None, true),
            ("no full sync, SMB", None, Some(Errno::NOTSUP), true),
            (
                "no full sync, said otherwise",
                None,
                Some(Errno::INVAL),
                true,
            ),
            ("the disk fails the full sync", None, Some(Errno::IO), false),
            ("full at the plain sync", Some(Errno::NOSPC), None, false),
            (
                "no sync at all",
                Some(Errno::NOTSUP),
                Some(Errno::NOTSUP),
                false,
            ),
        ] {
            let answer = |errno: Option<Errno>| errno.map_or(Ok(()), |errno| Err(errno.into()));
            let synced = sync_by(|| answer(plain), || answer(full));
            assert_eq!(synced.is_ok(), written, "{name}: {synced:?}");
        }
    }
}

use std::io;
use std::path::Path;

use bowerbird_core::id::JobId;

use super::placement::rename_noreplace;

/// The filesystem under `path`, or under its nearest existing ancestor: a destination
/// usually does not exist yet.
pub fn filesystem(path: &Path) -> String {
    let Some(existing) = path.ancestors().find(|p| p.exists()) else {
        return "unknown".to_owned();
    };
    name(existing)
}

#[cfg(target_os = "linux")]
fn name(path: &Path) -> String {
    let Ok(stat) = rustix::fs::statfs(path) else {
        return "unknown".to_owned();
    };
    #[allow(
        clippy::useless_conversion,
        reason = "f_type is a different integer type per architecture"
    )]
    let Ok(magic) = u64::try_from(stat.f_type) else {
        return "unknown".to_owned();
    };
    let known = match magic {
        0x2fc1_2fc1 => "zfs",
        0x9123_683e => "btrfs",
        0x5846_5342 => "xfs",
        0xef53 => "ext4",
        0x0102_1994 => "tmpfs",
        0x794c_7630 => "overlay",
        0x6969 => "nfs",
        0xff53_4d42 | 0xfe53_4d42 => "smb",
        0x6573_5546 => "fuse",
        _ => return format!("unknown ({magic:#x})"),
    };
    known.to_owned()
}

#[cfg(not(target_os = "linux"))]
fn name(_: &Path) -> String {
    "unknown".to_owned()
}

/// A device id as mountinfo writes it, `major:minor`.
#[cfg(any(target_os = "linux", test))]
pub type Device = (u32, u32);

/// The ZFS pool of the mount with this device id in `mountinfo`: the first part of its
/// dataset name. `None` when it is not ZFS or not listed. Every dataset has its own device
/// id, so the id alone cannot tell two datasets of one pool from two pools.
#[cfg(any(target_os = "linux", test))]
pub fn zfs_pool(mountinfo: &str, device: Device) -> Option<&str> {
    // mountinfo escapes spaces in fields as `\040`, and pool names cannot hold one.
    mountinfo.lines().find_map(|line| {
        let (fields, after) = line.split_once(" - ")?;
        let (major, minor) = fields.split(' ').nth(2)?.split_once(':')?;
        if (major.parse().ok()?, minor.parse().ok()?) != device {
            return None;
        }
        let mut after = after.split(' ');
        if after.next()? != "zfs" {
            return None;
        }
        after.next()?.split('/').next()
    })
}

/// [`zfs_pool`] for the file or directory at `path`, from this process's mount table.
#[cfg(target_os = "linux")]
pub fn zfs_pool_of(path: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let dev = std::fs::metadata(path).ok()?.dev();
    let mountinfo = std::fs::read_to_string("/proc/self/mountinfo").ok()?;
    let device = (rustix::fs::major(dev), rustix::fs::minor(dev));
    zfs_pool(&mountinfo, device).map(str::to_owned)
}

#[cfg(not(target_os = "linux"))]
pub fn zfs_pool_of(_: &Path) -> Option<String> {
    None
}

/// Whether a rename can go from `a` to `b`, two folders that are there. The system answers: it is
/// asked to rename a name that does not exist, which changes nothing. Some disks, as those Docker
/// shares on a Mac, refuse only a real one, so a move copies a file whose rename is refused.
pub fn renames_between(a: &Path, b: &Path) -> io::Result<bool> {
    std::fs::metadata(a)?;
    std::fs::metadata(b)?;
    let name = format!(".bowerbird-rename-{}", JobId::generate());
    Ok(!rename_noreplace(&a.join(&name), &b.join(&name))
        .is_err_and(|error| error.kind() == io::ErrorKind::CrossesDevices))
}

/// Finishes the deletes made so far on the disk under `dir`, so that its free space counts them:
/// btrfs alone gives the room back only at its next commit, up to 35 s later. An error is no
/// reason to stop: on a full disk it is an earlier write that failed.
#[cfg(target_os = "linux")]
pub fn settle(dir: &Path) {
    if name(dir) == "btrfs"
        && let Err(error) = std::fs::File::open(dir).and_then(|dir| Ok(rustix::fs::syncfs(dir)?))
    {
        tracing::warn!(dir = %dir.display(), %error, "settling a disk before its free space is read");
    }
}

#[cfg(not(target_os = "linux"))]
pub fn settle(_: &Path) {}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn the_system_says_where_a_rename_can_go_and_nothing_is_written() {
        let folder = tempfile::TempDir::new().unwrap();
        let (a, b) = (folder.path().join("a"), folder.path().join("b"));
        std::fs::create_dir(&a).unwrap();
        std::fs::create_dir(&b).unwrap();
        assert!(renames_between(&a, &b).unwrap());
        let gone = folder.path().join("gone");
        assert!(renames_between(&a, &gone).is_err());
        assert!(renames_between(&gone, &a).is_err());
        #[cfg(target_os = "linux")]
        {
            let other = tempfile::TempDir::new_in("/dev/shm").unwrap();
            assert!(!renames_between(&a, other.path()).unwrap());
            assert_eq!(std::fs::read_dir(other.path()).unwrap().count(), 0);
        }
        for dir in [&a, &b] {
            assert_eq!(std::fs::read_dir(dir).unwrap().count(), 0);
        }
    }

    // Hand-written in /proc/self/mountinfo's format.
    pub(crate) const MOUNTINFO: &str = "\
22 1 0:21 / / rw,relatime shared:1 - ext4 /dev/sda1 rw
40 22 0:50 / /srv/downloads rw,noatime shared:20 - zfs pool/downloads rw,xattr,posixacl,casesensitive
41 22 0:51 / /srv/films rw,noatime shared:21 - zfs vault/media/films rw,xattr,posixacl,casesensitive
42 22 0:52 / /vault rw,noatime shared:22 - zfs vault rw,xattr,posixacl,casesensitive
43 22 0:53 / /tmp rw,nosuid,nodev - tmpfs tmpfs rw";

    #[test]
    fn the_pool_is_the_first_part_of_the_dataset_name() {
        assert_eq!(zfs_pool(MOUNTINFO, (0, 50)), Some("pool"));
        assert_eq!(zfs_pool(MOUNTINFO, (0, 51)), Some("vault"));
        // A pool's root dataset has no `/`.
        assert_eq!(zfs_pool(MOUNTINFO, (0, 52)), Some("vault"));
    }

    #[test]
    fn not_zfs_or_not_listed_has_no_pool() {
        assert_eq!(zfs_pool(MOUNTINFO, (0, 21)), None);
        assert_eq!(zfs_pool(MOUNTINFO, (0, 53)), None);
        assert_eq!(zfs_pool(MOUNTINFO, (0, 99)), None);
        assert_eq!(zfs_pool("", (0, 50)), None);
    }
}

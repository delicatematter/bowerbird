use std::path::Path;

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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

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

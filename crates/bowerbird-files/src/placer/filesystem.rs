use std::io;
use std::path::Path;
use std::time::Duration;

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

/// Whether a rename moves a file between `a` and `b`: one disk, reached through one mount. Linux
/// refuses a rename between two mounts of one filesystem too. True where the kernel names no
/// mount (before 5.8): a move copies a file whose rename is refused after all.
pub fn renames_between(a: &Path, b: &Path) -> io::Result<bool> {
    let apart = mount_of(a).zip(mount_of(b)).is_some_and(|(a, b)| a != b);
    Ok(same_device(a, b)? && !apart && shares_room(a, b))
}

/// Whether `a` and `b` draw on the same free space: one ZFS pool, or [`one_disk`].
pub fn shares_room(a: &Path, b: &Path) -> bool {
    match (zfs_pool_of(a), zfs_pool_of(b)) {
        (None, None) => one_disk(a, b, blocks_of),
        (a, b) => a == b,
    }
}

/// The blocks of a filesystem, as `statvfs` gives them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Blocks {
    pub total: u64,
    pub free: u64,
}

fn blocks_of(path: &Path) -> Option<Blocks> {
    let stat = rustix::fs::statvfs(path).ok()?;
    Some(Blocks {
        total: stat.f_blocks,
        free: stat.f_bfree,
    })
}

/// How many times two folders are compared before they count as two disks, and the pause
/// between. A burst of writes changes the free space for longer than reads in a row take.
const LOOKS: usize = 10;
const PAUSE: Duration = Duration::from_millis(1);

/// Whether `a` and `b` are on one disk: one device number, and the same `blocks`. The number
/// alone does not tell: Docker on a Mac shares every disk of it under one. A disk that is
/// written to changes from one read to the next, so `b` is read between two reads of `a`, and
/// one look that differs decides nothing. False where it cannot tell, as for two full disks: a
/// download that waits costs less than a file deleted on the wrong disk. Blocks.
pub fn one_disk(a: &Path, b: &Path, blocks: impl Fn(&Path) -> Option<Blocks>) -> bool {
    if !same_device(a, b).unwrap_or(false) {
        return false;
    }
    for look in 0..LOOKS {
        if look > 0 {
            std::thread::sleep(PAUSE);
        }
        let (Some(before), Some(there), Some(after)) = (blocks(a), blocks(b), blocks(a)) else {
            return false;
        };
        if there.total != before.total {
            return false;
        }
        if there == before || there == after {
            return there.free > 0;
        }
    }
    false
}

fn same_device(a: &Path, b: &Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    Ok(std::fs::metadata(a)?.dev() == std::fs::metadata(b)?.dev())
}

/// The id of the mount `path` is reached through.
#[cfg(target_os = "linux")]
fn mount_of(path: &Path) -> Option<u64> {
    use rustix::fs::{AtFlags, CWD, StatxFlags, statx};
    let stat = statx(CWD, path, AtFlags::empty(), StatxFlags::MNT_ID).ok()?;
    (stat.stx_mask & StatxFlags::MNT_ID.bits() != 0).then_some(stat.stx_mnt_id)
}

#[cfg(not(target_os = "linux"))]
fn mount_of(_: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;

    use super::*;

    /// [`one_disk`] of two folders with one device number, each giving its reads one after
    /// another, and the last again and again.
    fn told(a: &[Option<(u64, u64)>], b: &[Option<(u64, u64)>]) -> bool {
        let folder = tempfile::TempDir::new().unwrap();
        let paths = ["a", "b"].map(|name| folder.path().join(name));
        for path in &paths {
            std::fs::create_dir(path).unwrap();
        }
        let reads = RefCell::new([a.to_vec(), b.to_vec()]);
        one_disk(&paths[0], &paths[1], |path| {
            let reads = &mut reads.borrow_mut()[usize::from(path == paths[1])];
            let last = reads.len() == 1;
            let read = if last { reads[0] } else { reads.remove(0) };
            read.map(|(total, free)| Blocks { total, free })
        })
    }

    #[test]
    fn two_disks_of_one_device_number_are_told_apart() {
        let at = |free| Some((100, free));
        for (name, a, b, one) in [
            ("one disk", vec![at(40)], vec![at(40)], true),
            ("two sizes", vec![at(40)], vec![Some((900, 40))], false),
            ("one size, two rooms", vec![at(40)], vec![at(41)], false),
            (
                "one disk, written before b is read",
                vec![at(40), at(38), at(36)],
                vec![at(38), at(90)],
                true,
            ),
            (
                "one disk, written after b is read",
                vec![at(40), at(38), at(36)],
                vec![at(40), at(90)],
                true,
            ),
            (
                "one disk, written all the while",
                vec![at(40), at(38), at(36), at(34)],
                vec![at(39), at(36)],
                true,
            ),
            (
                "two disks, one written for a while",
                vec![at(40), at(38), at(37), at(37)],
                vec![at(90)],
                false,
            ),
            (
                "two disks, one written without end",
                (0..50).map(|n| at(90 - n)).collect(),
                vec![at(99)],
                false,
            ),
            (
                "one disk, written and freed again while b is read",
                vec![at(40)],
                vec![at(39), at(40)],
                true,
            ),
            (
                "one disk, a long burst of writes",
                vec![at(40)],
                [vec![at(39); LOOKS - 1], vec![at(40)]].concat(),
                true,
            ),
            ("both full", vec![at(0)], vec![at(0)], false),
            ("a not read", vec![None], vec![at(40)], false),
            ("b not read", vec![at(40)], vec![None], false),
            ("a not read again", vec![at(40), None], vec![at(40)], false),
        ] {
            assert_eq!(told(&a, &b), one, "{name}");
        }
    }

    /// The real reads: two folders here share their room, and a rename goes between them. Other
    /// tests write to this disk, so a single "two disks" is no fault. A hundred of them are.
    #[test]
    fn two_folders_of_one_disk_are_one_disk() {
        let folder = tempfile::TempDir::new().unwrap();
        let (a, b) = (folder.path().join("a"), folder.path().join("b"));
        std::fs::create_dir(&a).unwrap();
        std::fs::create_dir(&b).unwrap();
        assert!((0..100).any(|_| shares_room(&a, &b)));
        assert!((0..100).any(|_| renames_between(&a, &b).unwrap()));
        assert!(renames_between(&a, &folder.path().join("gone")).is_err());
        assert!(!shares_room(&a, &folder.path().join("gone")));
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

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

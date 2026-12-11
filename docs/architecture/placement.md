# Placement

### Assume copy-on-write storage
**Chose:** build for block sharing on ZFS by default; each Library and the Workspace pick a filesystem preset (`zfs`, `btrfs`, `xfs`, `plain`) or an explicit method list.
**Over:** a lowest-common-denominator default of hardlink then copy, as Sonarr and Radarr have.
**Because:** ZFS is the first target. Block sharing gives an independent Library file and Workspace at no space cost, so Processors and tag edits never touch the seeding file. The cost falls on ext4 and other plain filesystems: they must set `plain`, which hardlinks a Library file (it is then the seeding file; a Workspace never hardlinks, engine.md) or copies (double the space, and every Workspace is a full copy). Left on `zfs`, `block_share` there is a kernel copy that succeeds and silently doubles the space.
**Revisit if:** plain filesystems become a common deployment; then detect the filesystem instead of assuming.

### `block_share` on ZFS, `reflink` on btrfs and XFS
**Chose:** the `zfs` preset uses `copy_file_range` in record-aligned rounds; `btrfs` and `xfs` use `FICLONE`.
**Over:** one method for every filesystem.
**Because:** `FICLONE` fails between ZFS datasets with `EXDEV` (foundations.md), and `copy_file_range` falls back to a copy without saying so. On btrfs and XFS `FICLONE` shares every block or fails, so a fallback is visible in `fell_back`.
**Revisit if:** ZFS clones across datasets with `FICLONE`.

### Block sharing before hardlink
**Chose:** in every preset that shares blocks, the sharing method comes before `hardlink`, then `copy`.
**Over:** hardlink first, as Sonarr and Radarr do.
**Because:** a hardlinked Library file is the seeding file: a Processor or a tag edit changes both. A block-shared copy is independent and costs no space on ZFS.
**Revisit if:** block sharing turns out slow or unreliable on server's pools.

### Report the method tried, not proof of sharing
**Chose:** `block_share` means `copy_file_range` succeeded; `place_file` adds the elapsed time and the filesystem under each path.
**Over:** checking the pool's clone counters per placement.
**Because:** the filesystem decides whether to share and says nothing; ext4 copies in the kernel. Counters are pool-wide, so only a controlled trial reads them meaningfully.
**Revisit if:** a filesystem exposes per-file sharing cheaply.

### `copy` is a read/write loop
**Chose:** our own loop.
**Over:** `std::fs::copy` or `std::io::copy`.
**Because:** on Linux both call `copy_file_range` with their own round size, which would make `copy` an unaligned block-sharing attempt and leave no real copy to compare against.
**Revisit if:** std offers a copy that never calls `copy_file_range`.

### `place_file` is local only
**Chose:** refuse any Caller but `Local`.
**Over:** exposing it like other operations.
**Because:** it writes any path the process can, and HTTP auth is still a placeholder (#14).
**Revisit if:** the Placer needs a remote trigger after #14.

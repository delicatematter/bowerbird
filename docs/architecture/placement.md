# Placement

### The Placement script is a switch body, not an entry function
**Chose:** Config `placement_script` holds the body (`if tags.contains("standup") { "standup" } else if ...`); Bowerbird wraps it in `fn place(facts)` with `tags`, `kind`, `year` and `title` as variables, on the first line so error positions match.
**Over:** making the person write `fn place(title) { ... }`, as Rules do.
**Because:** a person should read the rule in a minute (issue #180). The host's one-entry-function contract (script.md) still holds. Rhai reserves `default`, so the default Root is what evaluating to nothing gives.
**Revisit if:** the script needs helper functions.

### No match is quiet; a failure warns and still places
**Chose:** the script naming nothing sends a Title to the default Root silently; an error, a limit, a non-string or an unknown Root also sends it there, with a warning in the log and Event `placement_defaulted`.
**Over:** warning on no match too, or failing the placement.
**Because:** falling through to the default is the switch's `else` (INVARIANTS.md 3), not a fault. A bad script must never cost a download, but someone has to hear about it. A Title with no year has `year` as unit, so `year < 2000` throws and defaults it; guard with `year != ()`.
**Revisit if:** people want to know about every default placement.

### A Title stays in the Root it is in
**Chose:** a Title with a live file in a Root gets its next files there, whatever the script says now.
**Over:** running the script for every file.
**Because:** a Tag edited later would otherwise split a show across Roots, and Bowerbird never moves what exists (INVARIANTS.md 13).
**Revisit if:** people want a re-placement operation that moves a Title.

### Probe each Root; Config wins
**Chose:** `serve` places a 64 KiB file in each Root once by every method, at startup, after a Root's path changes, and every ten minutes while it fails or the Root is read-only (a read-only mount found by `statvfs` without writing, else the one write that fails; logged once); what worked is recorded (`root_storage`, shown by `root_list`) and used unless the Root's `storage` names a preset or methods. The Workspace is not probed and keeps `zfs` unless set.
**Over:** assuming ZFS everywhere, which left ext4 doing silent kernel copies; asking `statfs` alone.
**Because:** trying is the most truthful test and needs no libc: `FICLONE` and hardlink either work or fail. What it cannot tell: whether `copy_file_range` shared blocks or copied them (only ZFS's pool counters say), so `block_share` is kept only where `statfs` names ZFS, and the filesystem name only on Linux; whether block cloning is enabled on the pool; and whether a method works from the Download's dataset, since the probe stays inside the Root. A method that fails from there falls back at placement (`fell_back`).
**Revisit if:** a filesystem exposes per-file sharing cheaply, or Workspaces on plain filesystems become common.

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

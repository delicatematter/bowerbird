# Placement

### Block sharing before hardlink
**Chose:** try `block_share`, then `hardlink`, then `copy`.
**Over:** hardlink first, as Sonarr and Radarr do.
**Because:** a hardlinked Library file is the seeding file: a Processor or a tag edit changes both. A block-shared copy is independent and costs no space on ZFS.
**Revisit if:** block sharing turns out slow or unreliable on server's pools.

### Report the method tried, not proof of sharing
**Chose:** `block_share` means `copy_file_range` succeeded; `place_file` adds the elapsed time.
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

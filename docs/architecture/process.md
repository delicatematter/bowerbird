# Process

### RAR through rar-reader
**Chose:** `rar-reader` (BSD-2, a safe-Rust port of libarchive's RAR readers, no dependencies) for RAR 2.9 to 5, stored and compressed, multi-volume in both namings; `zip` with only pure-Rust deflate for zip.
**Over:** the unRAR C++ library (`unrar`, `unrar_sys`); `rars` (Apache-2.0, every RAR version and decryption, but about 200k lines with `unsafe`, self-described as an experiment).
**Because:** hard rule 1 rules out a C++ build on musl, and the unRAR licence is not one deny.toml allows. Archives come from the internet, so `forbid(unsafe)`, decode limits and libarchive lineage weigh more than adoption; at 8k lines it can be vendored if abandoned.
**Revisit if:** real release archives fail in it; `rars` is the drop-in fallback.

### What is refused, and why
**Chose:** these refuse the Release with a reason naming the archive and member: encrypted archives (no password to give), 7z, a missing volume, a checksum mismatch, and any RAR feature rar-reader does not read (`rar_reason` words them).
**Over:** needs_help, or a second unpacker for the rare formats.
**Because:** scene video sets are stored RAR, which every reader handles; the rest is close to absent from video releases, and a password-protected "release" is the common spam pattern. Another Release is the fix, not a person.
**Revisit if:** refusals of one kind show up for Releases people want.

### Read archives where they seed, extract only videos
**Chose:** Unpack reads the volumes in the Download (`Processor::takes`) and writes only video members and nested archives into the Unpack folder ([engine.md](engine.md#unpack-into-the-media-path-then-move)); one nested level. Free space there is checked against the headers' sizes plus 1 GiB before anything is written; too little is a failure for a person, not a refusal.
**Over:** copying the volumes and extracting beside them.
**Because:** a copy doubles the Download for files nobody places. A full Media path is the host's problem; another Release would not fit either.
**Revisit if:** subtitles inside archives are wanted.

### Verify in the engine, through a Container reader
**Chose:** after matching and before placing any file, the engine reads each matched video's headers through `Plugins.container_reader`. A sample (shorter than 20 minutes for a film, 3 for an episode), a missing duration or video track, or an unreadable Matroska, MP4 or AVI refuses the Release. The container's resolution replaces the claimed one on the media file, refusing only when the file then meets no Level of the Profile, measured over the running time the container gives.
**Over:** a Verify Processor; TMDB's runtime as the yardstick; decoding frames.
**Because:** Verify needs the Kind, the Profile and the matched file, which a Processor does not see, and a Processor would apply to every Download. A floor by Kind catches samples without new metadata. Headers prove the container, not every frame; RAR checksums and torrent piece hashes cover truncation, and frames would need a decoder hard rule 1 forbids.
**Revisit if:** a placed file plays wrong despite passing, or films shorter than the floor are wanted.

### A container Bowerbird does not read is refused by default
**Chose:** a video in any other container (a disc image or folder, MPEG-TS or M2TS, WMV, FLV) is refused as `unchecked`; `engine.place_unchecked` places it with only its size held to the Profile's Levels, and marks the media file `unchecked`.
**Over:** placing it unread; a reader for every container.
**Because:** #159 5.4: nothing enters the Library unchecked. Such Releases are rare and another is the usual fix; the setting is for people whose sources carry little else.
**Revisit if:** refusals by `unchecked` show up for Releases people want.

### Matroska and MP4 headers through our own bounded readers
**Chose:** `matroska.rs` and `mp4.rs` read only the elements and boxes behind `Container`, a fixed number of levels deep, skipping the rest by seeking; every size is checked against its parent and the file before anything is allocated, and one file may cost at most 16 MiB read and 10,000 headers. A panic in `spawn_blocking` (its `JoinError`) is still an `unreadable` file: the one exception to rust.md's "never `catch_unwind`".
**Over:** the `matroska` and `re_mp4` crates; patching them upstream.
**Because:** both allocated from sizes in the file and `matroska` recursed without a limit, so a 30-byte file aborted the process at every Verify and scan (#853); an abort is not a panic, so no guard catches it.
**Revisit if:** a real file's headers need more than the budget, or a fact outside `Container` is wanted.

### A Processor or Verify refusal is a Refusal
**Chose:** a `rejected` step result, then the Refusal path: the Release is recorded as refused and the Job searches again at once.
**Over:** `needs_help` on the first one.
**Because:** the fix is another Release; the Refusal keeps the next search off this one, and `engine.max_failures` bounds the retries.
**Revisit if:** a Processor fails for a reason another Release would share (a missing tool), which should go `needs_help` instead.

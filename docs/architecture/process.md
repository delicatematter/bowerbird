# Process

Process opens a finished download: it unpacks archives and checks every video before one may enter the library. A check that is too loose places a sample, half a film or another film, and may delete the good file it replaces. One that is too strict refuses good releases, and a file held in the library can be fetched again for nothing. Read this before you change the unpacker, a header reader, a check after download or a warning about a held file. The cases a person would notice are listed in [the wrong file](../wrong-file.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/process-dark.svg">
  <img src="../diagrams/process-light.svg" alt="What a finished download goes through. Archives are unpacked, and the videos are matched to the wanted film or episodes. Each matched video is then checked in order: it is whole and not one disc, its own name fits, its headers can be read, it is long enough and meets a level, its audio is in a language taken, it is better than the held file, and its sound and length fit a replacement. A failed check refuses the release and the next one is tried. A video that passes all is placed. A file that cannot be opened, or a disk without room, fails for a person and refuses nothing.">
</picture>

The first check that fails decides. In a season pack, a video no better than the held one is only left out and the others are still placed; any other failed check refuses the whole release. The job then searches again and takes the next one. A fault of the host, such as a permission or a full disk, is a failure for a person, since another release would hit it too.

## Unpacking

### RAR through rars
**Chose:** `rars` (Apache-2.0, Rust only) for every RAR version, stored and compressed, multi-volume in both namings. `zip` with only pure-Rust deflate for zip. rars is pinned to an exact version and built with no features, so its writer, repair, decryption and threads are left out. `rar_limits` sets each limit on reading, since rars has none by default:

| Limit | Value |
|---|---|
| headers | four for each file of `security.max_archive_entries`, in all archives of a download together, and 16 more for each volume; 64 MiB of them in a volume |
| dictionary | 256 MiB |
| working memory | 512 MiB |
| RAR 3's small programs | never run |

**Over:** `rar-reader` (BSD-2, 8,000 lines without `unsafe`, but one release and almost no users); the unRAR C++ library (`unrar`, `unrar_sys`); reading stored sets only.
**Because:** rars has more users and regular releases, and it reads every RAR version. Hard rule 1 rules out a C++ build on musl, and the unRAR license is not one deny.toml allows. Most video sets are stored, but compressed ones exist, so a stored-only reader would refuse good releases. The price is size: about 200,000 lines, with `unsafe` in its SIMD code.
**Revisit if:** real release archives fail in it, or it is abandoned.

### A RAR set is read in one pass
**Chose:** a thread reads the set from start to end and sends the wanted members' bytes over a small channel. It stops after the last one.
**Over:** a pass for each member; holding a member in memory.
**Because:** rars reads a member split over volumes only as part of its whole set, into writers it owns. A pass for each episode would read a season's set once per episode, and a video does not fit in memory. The channel also tells a failed read from a failed write, which rars reports alike.
**Revisit if:** rars can read one member of a volume set as a stream.

### Read archives where they seed, extract only videos
**Chose:** Unpack reads the volumes in the download (`Processor::takes`). It writes only video members and nested archives, one level deep, into the [unpack folder](engine.md#unpack-into-the-media-path-then-move). It writes until the disk says it is full, and syncs each file so a late answer is heard. A full disk (`Processed::NoRoom`) refuses nothing: what was written is removed, and the download is kept and unpacked [once there is room](placement.md#room-is-checked-before-a-download-and-followed-by-the-media-path-loop).
**Over:** copying the volumes and extracting beside them; reading the free space first.
**Because:** some mounts give no free space or a wrong one, so a check there stops an unpack that fits. A copy doubles the download for files nobody places. A full media path is the host's problem; another release would not fit either.
**Revisit if:** subtitles inside archives are wanted.

### What is refused, and why
**Chose:** these leave an archive unread, with a reason naming the archive and member (`rar_reason` words them):
- it is encrypted, since there is no password to give;
- it is 7z;
- a volume is missing, or a checksum does not match;
- it uses a RAR feature or size rars does not read within our limits.

**Over:** a second unpacker for the rare formats.
**Because:** scene video sets are nearly all stored and not encrypted, and a "release" with a password is the common spam pattern. Another release is the fix, not a person.
**Revisit if:** refusals of one kind show up for releases people want.

### A program in an archive ends the run
**Chose:** an archive whose list has a program answers `HoldsProgram`, with `security.refuse_programs.enabled` on. That comes before every check that leaves an archive unread, since an unread archive beside a good video refuses nothing. What follows is in [downloads.md](downloads.md#a-program-refuses-a-torrent-and-ends-its-seeding).
**Over:** leaving the archive unread.
**Because:** the refusal must hold also when another archive has the video.

### An archive's own claims are checked
**Chose:** Bowerbird checks these itself, for RAR and zip alike. An archive is left unread when:
- its headers claim more than `security.max_unpacked_size` of its size, 200% by default, counted over both nesting levels; 16 MiB is always allowed. In a RAR every member counts, since the one pass over the set decodes them all;
- it would bring the files and folders of all archives in the download past `security.max_archive_entries`, 10,000 by default, counted over both nesting levels. A file in a RAR counts once, however many volumes it spans, and a folder counts once, listed or not. A zip64 states its count in its end record, which is read before the crate opens it;
- a member is longer or shorter than its header says;
- a member's name cannot be a file below the unpack folder;
- a path in it is more than 16 folders deep. A small archive could otherwise make thousands of folders with a few long names, and removing a folder holds one open file for each level.

**Chose:** the first two are settings, since a good release past one is then a setting to change and not a new build. The rest has no setting: no good archive needs it.
**Over:** the archive crates' own limits, which differ in what they check; a failure for a person.
**Because:** archives come from the internet, and a claim must not fill the disk or stop a want. Video barely compresses, so 200% is far from any real release. Each file listed takes memory for as long as its archive is open. A season pack of 24 episodes in 100 volumes each lists 24, so 10,000 is far from any real release. These are the archive's fault, so the next release is tried.
**Revisit if:** a good release is refused for its size or its number of files.

### An archive refuses only when it may hold a wanted video
**Chose:** Unpack leaves an archive it cannot read unread and keeps nothing of it. After matching, the engine refuses the release for it only when one of these is true:
- a wanted part found no video;
- the archive is at least a tenth the size of the smallest video found. A set's size is all its volumes in the download.

Otherwise the job places the rest, and its `processor` step lists what it left alone.
**Over:** refusing for any archive that fails; telling a subtitle archive by its name or folder.
**Because:** scene releases ship a `Subs` archive beside the video set, and a damaged one refused a good release. Only the matcher knows which parts got a video, so the decision waits for it. A subtitle archive is under a hundredth of its video; a video, or a piece of one, is far more than a tenth. A bigger archive may hold a better video than a loose one, and the matcher takes the largest.
**Revisit if:** a release is refused for an archive that holds no video, or a film is placed from a loose file while its real video sat in a damaged archive.

## Checking a downloaded video

### Verify in the engine, through a container reader
**Chose:** after matching and before placing any file, the engine reads each matched video's headers through `Plugins.container_reader`.
- **Readable:** a missing duration or video track, or a Matroska, MP4, AVI or MPEG-TS that will not parse, refuses the release. So does an empty or cut-short file.
- **Long enough:** a film whose metadata source gives the running time of every part must run at least half of it. Without one the floor is 20 minutes. An episode always has a 3-minute floor ([why](#too-short-only-with-no-doubt-in-it-and-a-warning-when-it-is)).
- **Good enough:** the container's resolution replaces the claimed one, and the file must meet a level of the profile, measured over the container's running time.

**Over:** a verify processor; an upper bound on length; the file's own bytes in the level check; decoding frames.
**Because:**
- Verify needs the kind, the profile and the matched file, which a processor does not see, and a processor would apply to every download.
- Half catches samples and extras without refusing cuts or recaps a few minutes off. Extended cuts and double episodes run long, so no length is too long here.
- A known running time replaces the sample floor, so a film whose metadata lists a few minutes lets a sample through.
- The level check measures `decide`'s share of the release's bytes. A sample left out makes the file's own bytes a few percent smaller, enough to fall out of a narrow size range.
- Headers prove the container, not every frame, and catch a file shorter than its container says. Frames would need a decoder, which hard rule 1 forbids.

**Revisit if:** a placed file plays wrong despite passing, or real releases are refused as under half their running time.

### A video named for another episode or show is refused
**Chose:** a matched show video whose name gives both a show and an episode is refused as `wrong_video` when the show is not the title or the episode is none of the parts. It is one rule for a lone video and for each file of a season pack.
- A name without both is taken. So is a name that gives what the release's name gave.
- A name that abbreviates the title's name or an alias is the title. It may be read whole, or after a one-word group before the first `-` (`grp-shw.s01e03`).

**Over:** refusing any name that does not parse to the part; trusting the lone video whatever its name; skipping the show check for a pack's files, which their numbers matched.
**Because:**
- A single-episode download often names only the show or hides its name, and those are right. A name that cleanly says another episode is a mislabeled torrent.
- The release's own name passed `decide` for these parts, so a file agreeing with it is no new doubt.
- Scene names abbreviate shows, and one abbreviated name refused a whole pack. A file naming a clearly other show is still a mixed-up pack, whatever its number.
- Scene rips put the group first inside the archive, and a pack can hold another group's episodes. So any one-word prefix is dropped, not only the release's group; what follows must still be the title.

**Revisit if:** right files are refused for abbreviations this does not cover (`svu` for Law & Order: Special Victims Unit); a file of another show passes because its name abbreviates the title's; or a show with a hyphen passes because its second half is the title (`loud-meadow` for Meadow).

### A video heard only in languages not taken is refused
**Chose:** a video is refused as `wrong_language` when every audio track states a language Bowerbird names (`language::heard`) and none is taken. A pack refuses whole, and the download seeds out as for a sample. The check is skipped for a pick, and for a title whose own language is not known while `original` is taken.
**Over:** a list of dubbing groups; refusing a video with any track in a language not taken; judging a video with an unstated track by the tracks that do state one.
**Because:** what the file says is checked, not the release's name, and a list of groups never ends. An unstated track may be the one that counts, as `heard` already rules for a held file. With no known own language, any heard language may be the original.
**Revisit if:** right videos are refused because a muxer left out the Matroska `Language` element (read as English, 8.36) on a track in another language.

### A replacement far from both the held file and the listed time is another work
**Chose:** two checks run after the quality check and skip a pick. They refuse the release as `wrong_language` does.
- `other_length`, under `matching.refuse_replacement_of_other_length`: the video runs more than 40% off the held file of the same parts, the longer over the shorter, and also more than 40% off their listed time. With no listed time the held file decides.
- `no_audio`: no audio track, or only commentary tracks. Headers that list no video track stated no tracks, so they decide nothing about audio.

**Over:** the held file alone, which locks in a broken one (a 20-minute file held for a two-hour film); the listed time alone, which refuses an extended cut; keeping the replaced file for recovery.
**Because:** extended cuts run up to about 35% over (Kingdom of Heaven's Director's Cut), and a wrong film is often further off, so 40% parts the two.
**Revisit if:** a right replacement is refused as `other_length`, or a wrong film within 40% of the held one is placed.

### Which checks get a `matching` switch
**Chose:** a check has a switch only when a person may want what it refuses.

| Has a switch | Always on |
|---|---|
| a name unrelated to the title beside its id | matching a name, year and id to the title |
| a name in another language | extras |
| one disc of a set | a video named as another episode |
| a film under half its listed time (`refuse_film_under_half_length`); off keeps the 20-minute floor | no audio, or only in languages not taken |
| a replacement of another length | samples, unreadable archives, no video at all |

**Over:** a switch for every refusal after download.
**Because:** nobody wants another episode, a silent film, a language they did not ask for, or extras in a film's place. The sample check picks which file of a download is the film; with it off the largest video still wins, so a switch changes nothing worth having. A download with no readable video has nothing to place either way. Programs are refused [by the file list](downloads.md#a-file-list-that-is-no-releases-refuses-it), before the download.
**Revisit if:** people need one of the always-on checks off.

### A container Bowerbird does not read is refused by default
**Chose:** a video in any other container (a disc image or folder, WMV, FLV) is refused as `unchecked`. `storage.allow_unchecked_files` places it with only its size held to the profile's levels, and marks the media file `unchecked`.
**Over:** placing it unread; a reader for every container.
**Because:** nothing enters the library unchecked (BEHAVIORS.md 5.4). Such releases are rare and another is the usual fix. The setting is for people whose sources carry little else.
**Revisit if:** refusals by `unchecked` show up for releases people want.

### A processor or `verify` refusal is a refusal
**Chose:** a `rejected` step result, then the refusal path: the release is recorded as refused and the job searches again at once.
**Over:** ending the job on the first one.
**Because:** the fix is another release, and the refusal keeps the next search off this one. Retries have no limit.
**Revisit if:** a processor fails for a reason another release would share, such as a missing tool; that should refuse nothing.

## Files already in the library

What a scan does with each fault is in [library.md](library.md#a-file-the-scan-could-not-read-says-why-in-unchecked).

### Too short only with no doubt in it, and a warning when it is
**Chose:** `Incomplete` is one rule for `verify` and the scan. The container says more bytes should be there, or a film runs under half the minutes the metadata source lists for every part it holds. With no listed time, and for any episode, only the container decides.
- An episode keeps the sample floor.
- An empty video out of an unpack refuses the release at `process`, as a failed unpack.
- A refusal raises a `file_incomplete` warning, and so does such a file a scan finds. The scan's makes a part a want covers `missing`. The file goes only when `place` retires it for the new one.

**Over:** a shortfall that grows with the listing; a separate check for each place; deleting the short file at once; judging an episode by its listing.
**Because:** an extended edition can be far longer than the cut listed, and a missing intro shortens an episode a lot, so only under half is beyond doubt. Deleting first would leave nothing while a search may find nothing. TheTVDB lists the show's usual time on its episodes, so a show of 7-minute shorts reads 15 per episode. The store cannot tell that from an episode's own time, and a wrong episode is caught by its name.
**Revisit if:** a source marks which episode times are the episode's own.

### A held film half again its listed time only warns
**Chose:** `Longer`: a held film 50% or more over the minutes listed for its parts raises a `file_longer` warning, at placement and at every scan, from the stored running time. The file stays, holds its part, and nothing is searched. The warning takes no answer; Change match is the fix.
**Over:** a lower line; judging episodes; searching or replacing the file.
**Because:** Kingdom of Heaven's Director's Cut runs about a third over its listing, and a wrong film often runs further. A right film can also run far over a wrong listing, so the file is left. An episode's listing may be the show's usual.
**Revisit if:** dismissing the warnings for real long cuts becomes a chore: Once Upon a Time in America's 251-minute cut runs 81% over its 139 listed.

### An unreadable library file is incomplete; an unreadable download is only refused
**Chose:** a scan counts a held file whose container will not parse as `Incomplete` (`of_held`), with its warning and a want's search. Verify refuses such a download with no warning.
**Over:** one rule for both; no warning for a held one.
**Because:** a refused download has a next release, so nobody needs telling. A held file has none: without the warning it reads In library while no player can open it. The scan reads it again each time, so a reader fixed later closes the warning.
**Revisit if:** a file players open reads unreadable to the header reader.

### A file shorter than its container says is cut short
**Chose:** the size the container declares (Matroska's Segment, MP4's top-level boxes, AVI's first RIFF) is compared with the file's. A larger one is `cut_short`, with the declared size kept on the media file; 0 bytes is `empty`. A transport stream declares no size, so it is never cut short. A cut file's color is still read and kept: a Matroska SeekHead past its end, or an entry in it for tags, is skipped.
**Over:** reading what the cut file still holds and storing its header; leaving it `unreadable`; dropping its color too.
**Because:** most files that will not read are empty or unfinished downloads, and that is what a person needs to see. A cut file's header gives the whole film's length, which would hide the cut. Its color is written at its start and is true of the part that is there.
**Revisit if:** a muxer writes a Segment or box size larger than a whole file, which would read healthy files as cut short.

### Library doctor reads the checks a scan already makes
**Chose:** a finding is computed when `title_list` reads a page. Only Ignore (`finding_ignored`) and Replace (`replace_asked`) are stored, each a set of media file rows.

| Finding | From |
|---|---|
| `short`, `unreadable` | `Incomplete` |
| `long` | `Longer` |
| `no_audio` | the stored tracks, by the `no_audio` rule (BEHAVIORS.md 5.40) |
| `duplicate` | a `not_merged` warning |

**Over:** a stored finding per file; a rule of its own; `CannotOpen` as `unreadable`; episodes judged by their listed time.
**Because:**
- A stored finding would go stale between scans, and a second rule would disagree with warnings and `verify`.
- A file that cannot be opened is a mount or permission fault, not a wrong file.
- Two titles never share an external id (`find_title`), so the only duplicate the store knows is the pair a `not_merged` keeps apart.
- Replace reuses Want it again. A `replace_asked` file reads Incomplete to `part_incomplete`, so it passes Locked and the margin, and the held file is kept until a new one passes every check.

**Revisit if:** a person needs a finding Bowerbird has no check for.

### Want it again on an incomplete file leaves its warning open
**Chose:** `want` on a scan's `file_incomplete` makes or widens a want for its parts alone and makes them `missing`. The warning stays open under that want, and the placement closes it. Canceling the want leaves it open with no want, offering `want` again. It takes `want` only while a part is held unwanted. A job's part with only an incomplete file is not held, so Locked does not stop its job.
**Over:** closing it on the answer, as other answers do; turning Locked off for the title.
**Because:** the broken file stays until the new one is placed, so the next scan would raise the warning again. Locked guards files worth keeping, and only a person's ask for that one file overrides it.
**Revisit if:** a person needs to set an incomplete file aside without a fetch.

## Reading headers

Every reader is our own, reads a fixed amount, and never decodes a frame.

### Matroska and MP4 headers through our own bounded readers
**Chose:** `matroska.rs` and `mp4.rs` read only the elements and boxes behind `Container`, a fixed number of levels deep, and seek over the rest. Every size is checked against its parent and the file before anything is allocated. One file may cost at most 16 MB read and 10,000 headers. A panic in `spawn_blocking` (its `JoinError`) is still an `unreadable` file: the one exception to rust.md's "never `catch_unwind`".
**Over:** the `matroska` and `re_mp4` crates; patching them upstream.
**Because:** both allocated from sizes in the file, and `matroska` recursed without a limit. So a 30-byte file aborted the process at every `verify` and scan, and an abort is not a panic, so no guard catches it.
**Revisit if:** a real file's headers need more than that, or a fact outside `Container` is wanted.

### MPEG-TS and M2TS by our own reader of the tables and sequence header
**Chose:** `mpeg_ts.rs` reads the first 8 MiB and last 1 MiB:
- the PAT and PMT for the video stream;
- its first sequence header for the picture (`sequence_header.rs`: MPEG-2, VC-1, H.264, HEVC);
- the first and last clock for the duration.

Up to 40 places of 2 MiB are sampled, and the steady runs between jumps added up, only in two cases:
- the duration cannot be right: the last clock is below the first, or the file runs slower than 1 Mbit/s;
- it looks too short: more than twice the bytes a second of both the head's and the tail's own clocks. Then the longer of the two readings stands.

**Over:** a crate (the ones that read transport streams parse every packet); a helper program, which invariant 5 rules out; sampling every file.
**Because:**
- Samples cost up to 80 MiB, so a file with a straight clock pays nothing for them.
- A duration read too long hides a short file, and one read too short judges a complete file Incomplete. The bytes a second show the second kind, because a restarted clock packs every clip's bytes into one clip's time. Factor 2 matches the half-the-listed-time line.
- Samples on a straight clock tend to read shorter, since a slow stretch looks like a jump, so the longer reading stands. A file of uneven pace, or below 1 Mbit/s, pays for the samples and reads the same.

**Revisit if:** a real stream reads a wrong length or no picture.

### HDR signals from a stream's first frame, unit by unit
**Chose:** `first_frame.rs` reads each unit's length and type and seeks over slices.

| Codec | Read from the first frame |
|---|---|
| HEVC, H.264 | sequence header, SEI, Dolby Vision RPU |
| AV1 | sequence header and metadata OBUs |
| VP9 | its profile |

| Container | Where the first frame is |
|---|---|
| Matroska | the first video block of the first Cluster, up to 64 elements in |
| MP4 | the first sample that `stsz` and `stco`/`co64` place |
| MPEG-TS | every unit of the head's 4 MiB of stream |

- What a frame may add or overrule is in BEHAVIORS.md 8.36.
- The configuration record's sequence header wins over the frame's. A record with none (a 23-byte `hvcC`, a 7-byte `avcC`) leaves the frame's.
- A frame that shows nothing, or does not parse, changes nothing.

**Over:** reading the whole frame; trusting the alternative transfer whatever it says; letting a frame with no HDR10+ or RPU overrule the name.
**Because:** the RPU comes after the slices, and a 4K frame is megabytes. The headers cost 0.5 to 13 KB and the first frame 76 to 2,460 bytes more, mostly an encoder's settings message; MPEG-TS reads nothing more. Only the first frame is read, so a signal absent there may still come later.
**Revisit if:** a real first video block sits past 64 Cluster elements, or a fragmented MP4 (no `stco` sample) carries a signal only in its frames.

### A silent 10-bit stream read through its first frame is not HDR
**Chose:** a stream reads not HDR (`Color::silent`) when its container, sequence header and first frame are all read and state no transfer, no Dolby Vision and no HDR10+. A name's HDR word still stands over it. A stream whose first frame was not read stays not known.
**Over:** keeping every silent 10-bit stream not known.
**Because:** a player shows such a stream as SDR. Read as not known, Prefer HDR could never better it. HDR10 and Dolby Vision state themselves in the headers or the first frame. HDR10+ metadata that appears only in a later frame is the one miss, and the name's word covers it.
**Revisit if:** a real HDR stream states its HDR only after the first frame and its name has no HDR word.

### Audio facts from the first frame, by sync word
**Chose:** `audio_frame.rs` reads the first block (Matroska), first sample (MP4) or first 64 KiB of the head (MPEG-TS) of each AC-3, E-AC-3, DTS and TrueHD track. DTS's kind is the extension substream's components by sync word. DTS:X is the X sync word at a 4-byte step after the lossless component's, as ffmpeg finds it.
**Over:** parsing each asset descriptor through its coding-component mask; decoding XLL band data to find the X mark where ffmpeg does.
**Because:** the descriptor's mask sits behind dynamic metadata of variable layout. Sync words are 32 bits, so a false match in 64 KiB of random bytes is about one in ten thousand. An extension substream with no component found reads `dts_hd`, kind not known.
**Revisit if:** a real track's first frame sits past the read: a Matroska block or MP4 sample that is not first, or past 64 KiB in MPEG-TS.

### A track fact is what the headers state, Matroska's schema defaults included
**Chose:**
- An absent Matroska `Language`, `FlagDefault`, `FlagForced` or `Channels` reads as the schema's default: English, default, not forced, 1. `und` reads not known.
- MP4's frame rate comes only from a single `stts` run.
- A held file's languages come from its audio tracks only when every track states one Bowerbird names.

**Over:** treating an absent element as not known; averaging `stts`; mixing stated and named languages.
**Because:** mkvmerge leaves out an element equal to its default, so an English track often has no `Language`; ffprobe reads it the same way. An `stts` of alternating 672 and 656 at a 16000 timescale averages to 24.096, not 23.976. One unnamed track could be the language that counts.
**Revisit if:** a muxer is found that leaves out `Language` on a track that is not English.

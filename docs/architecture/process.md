# Process

### RAR through rars
**Chose:** `rars` (Apache-2.0, Rust only) for every RAR version, stored and compressed, multi-volume in both namings; `zip` with only pure-Rust deflate for zip. rars is pinned to an exact version and built with no features, so its writer, repair, decryption and threads are left out. `rar_limits` sets each limit on reading, since rars has none by default: headers, dictionary, working memory and output. The small programs a RAR 3 archive can carry never run.
**Over:** `rar-reader` (BSD-2, 8,000 lines without `unsafe`, but one release and almost no users), used until December 2026; the unRAR C++ library (`unrar`, `unrar_sys`); reading stored sets only.
**Because:** rars has more users and regular releases, and it reads every RAR version. Hard rule 1 rules out a C++ build on musl, and the unRAR license is not one deny.toml allows. Most video sets are stored, but compressed ones exist, so a stored-only reader would refuse good Releases. The price is size: about 200,000 lines, with `unsafe` in its SIMD code.
**Revisit if:** real release archives fail in it, or it is abandoned.

### A RAR set is read in one pass
**Chose:** a thread reads the set from start to end and sends the wanted members' bytes over a small channel. It stops after the last one.
**Over:** a pass for each member; holding a member in memory.
**Because:** rars reads a member split over volumes only as part of its whole set, into writers it owns. A pass for each episode would read a season's set once per episode, and a video does not fit in memory. The channel also tells a failed read from a failed write, which rars reports alike.
**Revisit if:** rars can read one member of a volume set as a stream.

### What is refused, and why
**Chose:** these leave an archive unread, with a reason naming the archive and member: encrypted archives (no password to give), 7z, a missing volume, a checksum mismatch, and any RAR feature or size rars does not read within our limits (`rar_reason` words them). An unread archive refuses the Release only when it may hold a wanted video (next section).
**Over:** needs_help, or a second unpacker for the rare formats.
**Because:** scene video sets are nearly all stored and not encrypted, and a password-protected "release" is the common spam pattern. Another Release is the fix, not a person.
**Revisit if:** refusals of one kind show up for Releases people want.

### An archive's own claims are checked
**Chose:** an archive is left unread when its headers claim more than ten times its size (`MAX_GROWTH`; 16 MiB is always allowed), counted over both nesting levels; when a member is longer or shorter than its header says; or when a member's name cannot be a file below the Unpack folder. Bowerbird checks these itself, for RAR and zip alike.
**Over:** the archive crates' own limits; a failure for a person.
**Because:** archives come from the internet, and a claim must not fill the disk or stop a Want. Video barely compresses, so ten times is far from any real Release. These are the archive's fault, so the next Release is tried. The crates differ in what they check.
**Revisit if:** a good Release is refused for its size.

### Read archives where they seed, extract only videos
**Chose:** Unpack reads the volumes in the Download (`Processor::takes`) and writes only video members and nested archives into the Unpack folder ([engine.md](engine.md#unpack-into-the-media-path-then-move)); one nested level. Free space there is checked against the headers' sizes plus as much again, up to 1 GiB, before anything is written; with nothing to write there is no check. Too little is a failure for a person, not a refusal.
**Over:** copying the volumes and extracting beside them.
**Because:** a copy doubles the Download for files nobody places. A full Media path is the host's problem; another Release would not fit either.
**Revisit if:** subtitles inside archives are wanted.

### An archive refuses only when it may hold a wanted video
**Chose:** Unpack leaves an archive it cannot read unread and keeps nothing of it. After matching, the engine refuses the Release for it only when a wanted Part found no video, or the archive is at least a tenth the size of the smallest video found. Otherwise the Job places the rest and its `processor` step lists what it left alone. A set's size is all its volumes in the Download.
**Over:** refusing for any archive that fails; telling a subtitle archive by its name or folder.
**Because:** scene Releases ship a `Subs` archive beside the video set, and a damaged one refused a good Release (#1463). Only the Matcher knows which Parts got a video, so the call waits for it. A subtitle archive is under a hundredth of its video; a video, or a piece of one, is far more than a tenth. A bigger archive may hold a better video than a loose one, and the Matcher takes the largest.
**Revisit if:** a Release is refused for an archive that holds no video, or a film is placed from a loose file while its real video sat in a damaged archive.

### Verify in the engine, through a Container reader
**Chose:** after matching and before placing any file, the engine reads each matched video's headers through `Plugins.container_reader`. A missing duration or video track, or an unreadable Matroska, MP4, AVI or MPEG-TS refuses the Release, as does an empty or cut-short one. A film whose metadata source gives the running time of every Part must run at least half of it; otherwise the floor is 20 minutes for a film. An episode always keeps the 3-minute floor, because its listed time may be the show's usual ([why](#too-short-only-with-no-doubt-in-it-and-a-warning-when-it-is)). The container's resolution replaces the claimed one, and the file must meet a Level of the Profile, measured over the running time the container gives.
**Over:** a Verify Processor; an upper bound on length; the file's own bytes in the Level check; decoding frames.
**Because:** Verify needs the Kind, the Profile and the matched file, which a Processor does not see, and a Processor would apply to every Download. Half catches samples and extras without refusing cuts or recaps a few minutes off; extended cuts and double episodes run long, so no length is too long. A film's known running time replaces the sample floor, so a film whose metadata lists a few minutes lets a sample through. The Level check measures Decide's share of the Release's bytes, as Decide did: a sample left out drops the file's own bytes a few percent, enough to fall out of a narrow band (#873). Headers prove the container, not every frame, and catch a file shorter than its container says; frames would need a decoder hard rule 1 forbids.
**Revisit if:** a placed file plays wrong despite passing, or real Releases are refused as under half their running time.

### A video named for another episode or show is refused
**Chose:** a matched show video whose name gives both a show and an episode is refused as `wrong_video` when the show is not the Title or the episode is none of the Parts, unless the name gives what the Release's name gave. A name without both is taken. A name that abbreviates the Title's name or an alias is the Title, read whole or past a one-word group before the first `-` (`grp-shw.s01e03`, #1460); one rule for a lone video and each file of a season pack (#1040).
**Over:** refusing any name that does not parse to the Part; trusting the lone video whatever its name; skipping the show check for a pack's files, which their numbers matched.
**Because:** a single-episode Download often names only the show or hides its name, and those are right. A name that cleanly says another episode is a mislabeled torrent. The Release's own name passed Decide for these Parts, so a file agreeing with it is no new doubt. Scene names abbreviate shows, and one abbreviated name refused a whole pack; a file naming a clearly other show is still a mixed-up pack, number match or not. Scene rips name the video inside the archive group first, and a pack can hold another group's episodes, so any one-word prefix is dropped, not only the Release's group; what follows must still be the Title.
**Revisit if:** right files are refused for abbreviations this does not cover (`svu` for Law & Order: Special Victims Unit), or a file of another show passes because its name abbreviates the Title's, or a hyphenated show passes because its second half is the Title (`loud-meadow` for Meadow).

### A video heard only in languages not taken is refused
**Chose:** a video is refused as `wrong_language` when every audio track states a language Bowerbird names (`language::heard`) and none is taken (#2566). This is Verify's path, so a pack refuses whole and the Download seeds out as for a sample. It is skipped for a pick, and for a Title whose own language is not known while `original` is taken.
**Over:** a list of dubbing groups; refusing a video with any track in a language not taken; judging a video with an unstated track by the tracks that do state one.
**Because:** a product decision. An unstated track may be the one that counts, as `heard` already rules for a held file. With no known own language, any heard language may be the original.
**Revisit if:** right videos are refused because a muxer left out the Matroska `Language` element (read as English, 8.36) on a track in another language.

### A replacement far from both the held file and the listed time is another work
**Chose:** under `matching.refuse_replacement_of_other_length`, a video is refused as `other_length` when it runs more than 40% off the held file of the same Parts, the longer over the shorter, and also more than 40% off their listed time; with no listed time the held file decides. One with no audio track or only commentary tracks is refused as `no_audio`. Both run after the quality check, skip a pick, and refuse the Release as `wrong_language` does (#2915).
**Over:** the held file alone, which locks in a broken held file (a short file held for a long film); the listed time alone, which refuses an extended cut (251 minutes held for 139 listed); keeping the replaced file for recovery, which costs disk.
**Because:** an upgrade can replace a special with a much longer film, 59% apart. Extended cuts run up to about 35% over (Kingdom of Heaven's Director's Cut 35%). In our tests, both rules gave every case right and refused no held file. Headers that list no video track stated no tracks, so they decide nothing about audio.
**Revisit if:** a right replacement is refused as `other_length`, or a wrong film within 40% of the held one is placed.

### Which checks get a `matching` switch
**Chose:** a switch for the name checks, one disc, a film under half its listed time and replacement length (#2917). `matching.refuse_film_under_half_length` off keeps the 20-minute sample floor. Primary matching, extras, a video named as another episode, audio, audio language, samples, unreadable archives and a download with no video have none.
**Over:** a switch for every refusal after download.
**Because:** a product decision. Nobody wants another episode, a silent film, a language they did not ask for, or extras in its place. Samples and extra files pick which file of a download is the film; with that off the largest video still wins, so a switch changes nothing worth having. A download with no readable video has nothing to place either way. There is no executable check: only videos are placed, so an executable is never taken.
**Revisit if:** the project asks to switch off one of those.

### A container Bowerbird does not read is refused by default
**Chose:** a video in any other container (a disc image or folder, WMV, FLV) is refused as `unchecked`; `storage.allow_unchecked_files` places it with only its size held to the Profile's Levels, and marks the media file `unchecked`.
**Over:** placing it unread; a reader for every container.
**Because:** BEHAVIORS.md 5.4: nothing enters the Library unchecked. Such Releases are rare and another is the usual fix; the setting is for people whose sources carry little else.
**Revisit if:** refusals by `unchecked` show up for Releases people want.

### Matroska and MP4 headers through our own bounded readers
**Chose:** `matroska.rs` and `mp4.rs` read only the elements and boxes behind `Container`, a fixed number of levels deep, skipping the rest by seeking; every size is checked against its parent and the file before anything is allocated, and one file may cost at most 16 MiB read and 10,000 headers. A panic in `spawn_blocking` (its `JoinError`) is still an `unreadable` file: the one exception to rust.md's "never `catch_unwind`".
**Over:** the `matroska` and `re_mp4` crates; patching them upstream.
**Because:** both allocated from sizes in the file and `matroska` recursed without a limit, so a 30-byte file aborted the process at every Verify and scan (#853); an abort is not a panic, so no guard catches it.
**Revisit if:** a real file's headers need more than the budget, or a fact outside `Container` is wanted.

### MPEG-TS and M2TS by our own reader of the tables and sequence header
**Chose:** `mpeg_ts.rs` reads the PAT and PMT for the video stream, its first sequence header (`sequence_header.rs`: MPEG-2, VC-1, H.264, HEVC) for the picture, and the first and last clock for the duration, from the first 8 MiB and last 1 MiB (#1037). Only when that reading cannot be right (last clock below the first, or slower than 1 Mbit/s over the file) or looks too short (more than twice the bytes a second of both the head's and the tail's own clocks) are up to 40 places of 2 MiB sampled, and the steady runs between jumps added up (#2827, #2829). On the too-short sign the longer of the two readings stands.
**Over:** a crate (none in the tree reads transport streams; the ones that do parse every packet); a helper program, which invariant 5 rules out; sampling every file.
**Because:** bounded by fixed reads, and the picture is all a scan and Verify need. Samples cost up to 80 MiB, so a straight clock pays nothing for them; a too-long reading hides a short file. A too-short one judges a complete file Incomplete; pace catches it because a restart packs every clip's bytes into one clip's time. Factor 2 matches the half-the-listed-time line. Samples on a straight clock tend to read shorter (a slow stretch looks like a jump), so the longer reading stands; a file of uneven pace, or below 1 Mbit/s, pays the samples and reads the same.
**Revisit if:** a real stream reads a wrong length or no picture.

### HDR signals from a stream's first frame, unit by unit
**Chose:** `first_frame.rs` reads the first frame's sequence header, SEI and Dolby Vision RPU (HEVC, H.264), sequence header and metadata OBUs (AV1), and VP9's profile: in Matroska, the first video block of the first Cluster (up to 64 elements in); in MP4, the first sample that `stsz` and `stco`/`co64` place; in MPEG-TS, every unit of the head's 4 MiB of stream. It reads each unit's length and type and seeks over slices. The alternative transfer wins only when it says HLG or PQ. The configuration record's sequence header wins over the frame's; a record with none (a 23-byte `hvcC`, a 7-byte `avcC`) leaves the frame's. A frame that shows nothing, or does not parse, changes nothing (#2410, #2494).
**Over:** reading the whole frame; trusting the alternative transfer whatever it says; letting a frame with no HDR10+ or RPU overrule the name.
**Because:** the RPU comes after the slices, and a 4K frame is megabytes. On local sample files, the headers cost 0.5 to 13 KB, and the first frame 76 to 2,460 bytes more, mostly an encoder's settings message. MPEG-TS reads nothing more. On #2494's real heads, the whole read is 0.5 to 3 KB a file: the first frame's sequence header adds about 60 bytes, an H.264 encoder's settings message up to 800. Only the first frame is read, so a signal absent there may still come later.
**Revisit if:** a real first video block sits past 64 Cluster elements, or a fragmented MP4 (no `stco` sample) carries a signal only in its frames.

### A silent 10-bit stream read through its first frame is not HDR
**Chose:** a stream whose container, sequence header and first frame are all read and state no transfer, no Dolby Vision and no HDR10+ reads not HDR (`Color::silent`), and a name's HDR word still stands over it. A stream whose first frame was not read stays not known (#2625).
**Over:** keeping every silent 10-bit stream not known (#2408's own caution, no project ruling).
**Because:** a player shows such a stream as SDR, and such streams read not known, so Prefer HDR could never better them. HDR10 and Dolby Vision state themselves in the headers or the first frame; HDR10+ metadata appearing only in a later frame is the one miss, and the name's word covers it.
**Revisit if:** a real HDR stream states its HDR only after the first frame and its name has no HDR word.

### Audio facts from the first frame, by sync word
**Chose:** `audio_frame.rs` reads the first block (Matroska), first sample (MP4) or first 64 KiB of the head (MPEG-TS) of each AC-3, E-AC-3, DTS and TrueHD track. DTS's kind is the extension substream's components by sync word; DTS:X is the X sync word at a 4-byte step after the lossless component's, as ffmpeg finds it (#2625).
**Over:** parsing each asset descriptor through its coding-component mask, and decoding XLL band data to find the X mark where ffmpeg does.
**Because:** the descriptor's mask sits behind dynamic metadata of variable layout; sync words are 32 bits, so a false match in 64 KiB of random bytes is about one in ten thousand, and an extension substream with no component found reads `dts_hd`, kind not known.
**Revisit if:** a real track's first frame sits past the read (a Matroska block or MP4 sample not first, or past 64 KiB in MPEG-TS).

### A file shorter than its container says is cut short
**Chose:** compare the size the container declares (Matroska's Segment, MP4's top-level boxes, AVI's first RIFF) with the file's; larger is `cut_short`, with the declared size kept on the media file, and 0 bytes is `empty`. A transport stream declares no size, so it is never cut short. A cut file's color is still read and kept: a Matroska SeekHead entry for Tags or a SeekHead past its end is skipped (#2494).
**Over:** reading what the cut file still holds and storing its Header; leaving it `unreadable`; dropping its color too.
**Because:** most unreadable files are empty or unfinished downloads (12%, 36%, 66% of their size); that is what the operator needs to see. A cut file's Header gives the whole film's length, which would hide the cut. Its color is written at its start and is true of the part that is there.
**Revisit if:** a muxer writes a Segment or box size larger than a whole file, which would read healthy files as cut short.

### Too short only with no doubt in it, and a Warning when it is
**Chose:** `Incomplete`, one rule for Verify and the scan: the container says more bytes should be there, or a film runs under half the minutes the Metadata source lists for every Part it holds; with no listed time, and for any episode, only the container decides. An episode keeps the sample floor. An empty video out of an unpack refuses the Release at Process as a failed unpack. A refusal, or such a file a scan finds, raises a `file_incomplete` Warning; a scan's makes a Part a Want covers `missing`, and the file goes only when Place retires it for the new one.
**Over:** a shortfall that scales with the listing; a separate check for each place; deleting the short file at once; judging an episode by its listing where the source gives the episode's own time.
**Because:** an extended edition doubles a film and a missing intro cuts an episode by a fifth, so only under half is beyond doubt. A file of 0 bytes is a failed unpack, not a cut. Deleting first would leave nothing while a search may find nothing. TheTVDB lists the show's usual time on its episodes, so a show of 7-minute shorts reads 15 per episode; the store cannot tell that from an episode's own time, and a wrong episode is caught by its name.
**Revisit if:** a source marks which episode times are the episode's own.

### A held film half again its listed time only warns
**Chose:** `Longer`: a held film 50% or more over the minutes listed for its Parts raises a `file_longer` Warning, at placement and at every scan from the stored running time. The file stays, holds its Part, and nothing is searched; it takes no answer, Change match being the fix (#2910).
**Over:** a lower line; judging episodes; searching or replacing the file.
**Because:** Kingdom of Heaven's Director's Cut runs 35% over its listing, while a wrong film often runs much further over. An episode's listing may be the show's usual, as for short files. A right film can also run far over a wrong listing, so the file is left, with a warning.
**Revisit if:** dismissing the Warnings for real long cuts becomes a chore: Once Upon a Time in America's 251-minute cut already runs 81% over its 139 listed.

### An unreadable Library file is incomplete; an unreadable download is only refused
**Chose:** a scan counts a held file whose container will not parse as `Incomplete` (`of_held`), with its Warning and a Want's search; Verify refuses such a download with no Warning (#1865).
**Over:** one rule for both, or no Warning for a held one.
**Because:** a refused download has a next Release, so nobody needs telling. A held file has none: without the Warning it reads In Library while no player can open it. The scan reads it again each time, so a reader fixed later closes the Warning.
**Revisit if:** a file players open reads unreadable to the header reader.

### Library Doctor reads the checks a scan already makes
**Chose:** a Finding is computed when `title_list` reads a page: `Incomplete` gives `short` and `unreadable`, `Longer` gives `long`, the stored tracks give `no_audio` (5.43's rule), a `not_merged` Warning gives `duplicate`. Only Ignore (`finding_ignored`) and Replace (`replace_asked`) are stored, each a set of media file rows (#2928).
**Over:** a stored finding per file; a rule of its own; `CannotOpen` as `unreadable`; episodes judged by their listed time.
**Because:** a stored finding would go stale between scans, and a second rule would disagree with Warnings and Verify. A file that cannot be opened is a mount or permission fault, not a wrong file. The store cannot tell an episode's own time from the show's usual. Two Titles never share an external id (`find_title`), so the only duplicate the store knows is the pair a `not_merged` keeps apart. Replace reuses Want it again: a `replace_asked` file reads Incomplete to `part_incomplete`, so it passes Locked and the margin, and the held file is kept until a new one passes every check.
**Revisit if:** a person needs a finding Bowerbird has no check for.

### Want it again on an incomplete file leaves its Warning open
**Chose:** `want` on a scan's `file_incomplete` makes or widens a Want for its Parts alone and makes them `missing`. The Warning stays open under that Want, and the placement closes it. Canceling the Want leaves it open with no Want, offering `want` again (#2273). It takes `want` only while a Part is held unwanted. A Job's Part with only an incomplete file is not held, so Locked does not stop its Job (#2251).
**Over:** closing it on the answer, as other answers do; turning locked off for the Title.
**Because:** the broken file stays until the new one is placed, so the next scan would raise the Warning again. Locked guards files worth keeping, and only a person's ask for that one file overrides it.
**Revisit if:** a person needs to set an incomplete file aside without a fetch.

### A Processor or Verify refusal is a Refusal
**Chose:** a `rejected` step result, then the Refusal path: the Release is recorded as refused and the Job searches again at once.
**Over:** `needs_help` on the first one.
**Because:** the fix is another Release; the Refusal keeps the next search off this one. Retries have no limit (#1055).
**Revisit if:** a Processor fails for a reason another Release would share (a missing tool), which should go `needs_help` instead.

### A track fact is what the headers state, Matroska's schema defaults included
**Chose:** An absent Matroska `Language`, `FlagDefault`, `FlagForced` or `Channels` reads as the schema's default (English, default, not forced, 1). `und` reads not known. MP4's frame rate only from a single `stts` run. A held file's languages come from its audio tracks only when every track states one Bowerbird names.
**Over:** Treating an absent element as not known; averaging `stts`; mixing stated and named languages.
**Because:** mkvmerge leaves out an element equal to its default, so an English track often has no `Language`; ffprobe reads it the same way. An `stts` of alternating 672 and 656 at a 16000 timescale averages to 24.096, not 23.976. One unnamed track could be the language that counts.
**Revisit if:** A muxer is found that leaves out `Language` on a track that is not English.

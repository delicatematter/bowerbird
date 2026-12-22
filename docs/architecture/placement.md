# Placement

### Ordered Media paths with placement rules
**Chose:** `media_paths` is a list, top first, and each Media path has `placement` rules: a Kind (`film` or `show`) and Tags that must all be present. A new Title goes to the first Media path with a rule it matches; none matches, its Kind's default takes it. The person adding a Want may pick any Media path (`title.picked_media_path_id`), as may an Import's root folder. An old `library.yaml` with `holds` or `default_media_path` is rewritten once at start (#952).
**Over:** one `holds` Tag per Media path, narrowest first, then a default; a Rhai Placement script; a `media_path_order` key beside a map of Media paths.
**Because:** `holds` was hard to read. A rule with no "not", no "any of" and no priority reads at a glance; a second rule is "or", and order is the only priority. The list's own order is what a person sees in the file; a second key repeating the ids could disagree with it.
**Revisit if:** a placement needs a condition a Kind and Tags cannot say, such as a year.

### A Title stays in the Media path it is in
**Chose:** a Title with a live file in a Media path gets its next files there, whatever its Tags, the rules, their order or a pick say now.
**Over:** choosing again for every file.
**Because:** a Tag edited later would otherwise split a show across Media paths, and Bowerbird moves what exists only when a person asks with Move to (BEHAVIORS.md 8.11, 8.33).
**Revisit if:** people want a rule edit to re-place Titles.

### A Title no rule takes goes to its Kind's default
**Chose:** the Library names a default Media path for films (`default_for_films`) and one for shows (`default_for_shows`); one may be both. A Title with no files in a Media path, no pick and no rule it matches goes to its Kind's default (reason `default`). A save with Media paths and without both is refused, so a default cannot be removed while it is one (#2127).
**Over:** refusing the Title and warning, as before (#955); sending it to the last Media path; filling the defaults at load from the first `{kind: film}` and `{kind: show}` rules.
**Because:** every Title is a film or a show, so two defaults leave none without a place, and the person picked each one, so nothing lands where nobody asked. Filling them at load would be a guess.
**Revisit if:** a Kind is added beyond film and show.

### What takes everything is the Default
**Chose:** a placement rule with no Tag makes its Media path its Kind's Default and is dropped, and Media paths with a rule come before those without (`Library::settle`, on every load and save). The first such rule wins over the Default named, since it took those Titles before.
**Over:** a warning word on a Media path nothing can reach; a rewrite of the file at start.
**Because:** a Media path added below one with `{kind: show}` took nothing. A product decision.

### A Library without both defaults places as before
**Chose:** a `library.yaml` written before the defaults still loads, with no rewrite. Until both name a listed Media path, a Title no rule takes is unplaceable as before the defaults (#955), and a `media_path_defaults` Hard error names the missing ones. Only a save requires them (`library_on_save`).
**Over:** refusing to load such a Library; filling the defaults at start.
**Because:** a Library that fails to load drops every Media path at once, and a rewrite at start would guess (#2127).
**Revisit if:** no instance written before #2127 is left.

### The saved kind places, else Plain
**Chose:** a Media path's `storage.filesystem` decides its Placement methods; unset is `plain` (#2946). `serve` still writes a 64 KiB file in each Media path at startup, after its path changes, and every ten minutes while it fails or is read-only, but only to find a read-only mount (`statvfs` first, else the write that fails). Probe in the editor reads `statfs` without writing (`FolderCheck::filesystem`, Shadow too) and `FilesystemPreset::of_filesystem` maps it; Save is what keeps it.
**Over:** using what the probe found when Config was silent (before #2946), which made placement depend on a write nobody saw; defaulting to ZFS, which left ext4 doing silent kernel copies.
**Because:** a person sees and saves the kind that decides placement. Cost: an instance that never saved a kind loses block sharing on ZFS until Probe and Save on each Media path. `statfs` names the filesystem only on Linux; elsewhere Probe reads Unsure.
**Revisit if:** a filesystem exposes per-file sharing cheaply.

### A typed folder is checked by the real probe
**Chose:** `media_path_check` runs the Media path probe on a folder not saved yet and records nothing; in Shadow it only looks for the folder and names its filesystem.
**Over:** a check that only reads, by `statfs` and permissions.
**Because:** a folder that cannot take a write reads Read-only before it is saved, and only writing a file tells a read-only mount from a writable one. The method shown comes from the saved kind, not this probe (#2946). The probe removes its files.
**Revisit if:** writing into a folder a person only typed, during setup, is ever unwelcome.

### Refuse placement into a read-only Media path before fetching
**Chose:** the Probe's `read_only` decides: `want_add` and a `file_gone`'s `want` refuse, and the worker starts no Job for, a Title whose Media path choice is read-only (#523, #773). A Probe that finds the Media path read-only raises its `read_only` Warning unless one is open or a person kept it; `keep` is marked on the probe row (`kept`), a Probe error carries it, and a Probe that writes there closes the Warning and clears it (#776, #799).
**Over:** refusing at placement, after the Download; a Warning per Want; raising it when a Job or a search is refused, which made the Warnings depend on which Title pages someone had opened.
**Because:** a Download that cannot be placed only costs ratio and disk. Filtering after pacing would let an unplaceable Title head the backlog search's queue and spend every search. A Warning is raised by the state it describes, never by a read. A stored `keep` lets a Library kept read-only on purpose answer once, though the Probe retries every ten minutes and at each start; raising only on the change to read-only lost it to a Probe error between two read-only ones, and never raised one for a Media path already read-only when that rule came in.
**Revisit if:** a narrower Tag the Classifier adds at match sends an accepted Title to a read-only Media path often enough to matter; the worker leaves it out, but `want_add` said yes.

### `block_share` on ZFS, `reflink` on btrfs and XFS
**Chose:** the `zfs` preset uses `copy_file_range` in record-aligned rounds; `btrfs` and `xfs` use `FICLONE`.
**Over:** one method for every filesystem.
**Because:** `FICLONE` fails between ZFS datasets with `EXDEV`, and `copy_file_range` falls back to a copy without saying so. ZFS shares blocks only when a round starts on a record boundary and covers whole records, so rounds are the whole file or a multiple of 1 GiB: rounds of 2 GiB − 4 KiB, measured on ZFS 2.4.5, silently made full copies (3 GiB: 1968 ms copied against 15 ms shared). On btrfs and XFS `FICLONE` shares every block or fails, so a fallback is visible in `fell_back`.
**Revisit if:** ZFS clones across datasets with `FICLONE`.

### Block sharing before hardlink
**Chose:** in every preset that shares blocks, the sharing method comes before `hardlink`, then `copy`.
**Over:** hardlink first, as Sonarr and Radarr do.
**Because:** a hardlinked Library file is the seeding file: a Processor or a tag edit changes both. A block-shared copy is independent and costs no space on ZFS.
**Revisit if:** block sharing turns out slow or unreliable on ZFS.

### Report the method tried, not proof of sharing
**Chose:** `block_share` means `copy_file_range` succeeded. Between two ZFS pools it is never tried: it falls back with the two pool names, and the next method places the file (#1048).
**Over:** checking the pool's clone counters per placement; comparing device ids alone.
**Because:** the filesystem decides whether to share and says nothing; ext4 copies in the kernel. Counters are pool-wide, so only a controlled trial reads them meaningfully. Across two pools ZFS cannot clone, but the call still succeeds as a kernel copy, slower than `copy`. Every dataset has its own device id, so ids cannot tell two datasets of one pool, which share, from two pools.
**Revisit if:** a filesystem exposes per-file sharing cheaply.

### `copy` is a read/write loop over the data, keeping holes
**Chose:** our own loop, reading only the ranges `SEEK_DATA`/`SEEK_HOLE` name and setting the length, so a sparse source stays sparse (#425); where the filesystem refuses those seeks (`EINVAL`, `ENOTSUP`), every byte.
**Over:** `std::fs::copy` or `std::io::copy`.
**Because:** on Linux both call `copy_file_range` with their own round size, which would make `copy` an unaligned block-sharing attempt and leave no real copy to compare against. Copied byte for byte, a 30 GB sparse file took 30 GB of the Library's disk (#412). The copy stops at the source's length when placement began: a finished download does not grow.
**Revisit if:** std offers a copy that never calls `copy_file_range`.

### A Download in numbered pieces places every piece or none
**Chose:** Place runs the scan's numbered-set rule (library.md) on the Download's video file names. When those form no set, it runs the rule on each folder and file name together, so `CD1/film.avi` and `CD2/film.avi` are pieces too (#1492). A set certain by its pieces' read lengths is verified as one video, its running times summed against the film's, and every piece is placed as ` - cd<n>` or ` - part<n>` after the film's name (#1462). A set that is not certain is refused. When a piece fails to place, none is recorded: the Part stays missing, and a `placer` step names the pieces left on disk.
**Over:** the largest video as the film; a setting to choose; deleting the pieces already placed.
**Because:** one disc of two often runs over half the film, so Verify passed half a film and the Want read done. The word kept in the name is the one that joined the set, so the next scan joins the same files under the same rule. Refusing an uncertain set lets the next Release be tried; placing its largest piece would mark a half film or the wrong film done. Recording half a film would retire the whole one it replaces; deleting the placed half would add a delete path into the Library for a rare failure.
**Revisit if:** sets whose pieces differ in both folder and file name (`CD1/a.avi`, `CD2/b.avi`) show up.

### An episode in numbered pieces is refused
**Chose:** the episode Matcher runs the same numbered-set rule on the videos that name one episode. Place refuses a set it finds (`no_video`), and the whole Release with it (#1493).
**Over:** the largest piece as the episode; joining an episode's pieces like a film's.
**Because:** one piece of two often runs over half the episode, so Verify passed it and the episode read available with half of it. The Library never joins an episode's pieces. Refusing lets the next Release be tried.
**Revisit if:** episodes in pieces turn up often enough that people miss them.

### One disc alone is refused
**Chose:** a lone video whose name carries a disc mark (`cd`, `disc` or `dvd` and a number) is refused as `no_video` (#1540). A film's folder counts too (`CD2/film.avi`); an episode's does not. `part`, `disk`, `dvd5` and `dvd9` are not disc marks. It is placed when its container runs at least three quarters of the listed running time (#1677). With no listed time or no readable length, it is refused.
**Over:** placing it and leaving Verify to judge; reading the Release name; the file's size against the Release's.
**Because:** one disc of two often runs over half, so Verify passed half a film. A wrong refusal only tries the next Release; a wrong place marks the Want done. Two-disc editions put the whole film on `Disc 1` and a bonus on `Disc 2`, and the running time tells the two apart. Three quarters leaves room for a shorter cut than the one listed, and a disc of two rarely runs that long. A bonus disc can be any size, so the file's share of the Release proves nothing. A box set's `Disc 1` folder holds whole episodes. Film titles use `part`. `/mnt/disk2` is a mount point. DVD5 and DVD9 name a disc's size.
**Revisit if:** a disc of two that runs over three quarters of the film turns up, or a whole film in a disc folder is refused for a short cut.

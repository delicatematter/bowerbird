# Placement

Placement decides which Media path a finished download goes to, how its bytes get there, and when it may not go at all. A mistake splits a show over two disks, copies data that could have been shared, or marks half a film as held. Read this before you change placement rules, a Placement method or how numbered pieces are placed. What keeps a placement from replacing the wrong file is in [file-safety.md](file-safety.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/placement-dark.svg">
  <img src="../diagrams/placement-light.svg" alt="Where and how a file is placed. The Media path is the one the Title already has files in, else the one a person picked, else the first with a matching rule, else the default for films or for shows. A read-only Media path is refused before anything is downloaded. After the download, a set of numbered pieces that is not certain, or one disc alone, is refused. Then the methods of the saved filesystem are tried in order: ZFS shares blocks, btrfs and XFS reflink, and all fall back to a hardlink, then a copy.">
</picture>

The Media path is chosen first, before any download, so a Title that cannot be placed never costs one. The way the bytes move is chosen last, from the filesystem saved for that Media path. In between, a download in pieces must prove it is one whole film.

## Which Media path

### Ordered Media paths with placement rules
**Chose:** `media_paths` is a list, top first. Each Media path has `placement` rules: a Kind (`film` or `show`) and Tags that must all be present. A new Title goes to the first Media path with a rule it matches. When none matches, its Kind's default takes it. The person adding a Want may pick any Media path (`title.picked_media_path_id`), as may an Import's root folder. An old `library.yaml` with `holds` or `default_media_path` is rewritten once at start.
**Over:** one `holds` Tag per Media path, narrowest first, then a default; a Rhai Placement script; a `media_path_order` key beside a map of Media paths.
**Because:** a rule with no "not", no "any of" and no priority reads at a glance. A second rule is "or", and order is the only priority. The list's own order is what a person sees in the file; a second key repeating the ids could disagree with it.
**Revisit if:** a placement needs a condition a Kind and Tags cannot say, such as a year.

### A Title stays in the Media path it is in
**Chose:** a Title with a live file in a Media path gets its next files there, whatever its Tags, the rules, their order or a pick say now.
**Over:** choosing again for every file.
**Because:** a Tag edited later would otherwise split a show across Media paths. Bowerbird moves what exists only when a person asks with Move to (BEHAVIORS.md 8.11, 8.33).
**Revisit if:** people want a rule edit to place Titles again.

### A Title no rule takes goes to its Kind's default
**Chose:** the Library names a default Media path for films (`default_for_films`) and one for shows (`default_for_shows`); one may be both. A Title with no files in a Media path, no pick and no rule it matches goes there (reason `default`). A save with Media paths and without both is refused, so a default cannot be removed while it is one.
**Over:** refusing the Title and warning; sending it to the last Media path; filling the defaults at load from the first `{kind: film}` and `{kind: show}` rules.
**Because:** every Title is a film or a show, so two defaults leave none without a place. A person picked each one, so nothing lands where nobody asked. Filling them at load would be a guess.
**Revisit if:** a Kind is added beyond film and show.

### What takes everything is the default
**Chose:** a placement rule with no Tag makes its Media path its Kind's default, and the rule is dropped. Media paths with a rule come before those without. The first such rule wins over the default named, since it took those Titles before. `Library::settle` does this on every load and save, once both defaults name a listed Media path.
**Over:** a warning on a Media path nothing can reach; a rewrite of the file at start.
**Because:** a Media path added below one with `{kind: show}` took nothing. The default now always comes last.

### A Library without both defaults places as before
**Chose:** a `library.yaml` written before the defaults still loads, with no rewrite. Until both name a listed Media path, a Title no rule takes cannot be placed, and a `media_path_defaults` Hard error names the missing ones. Only a save requires them (`library_on_save`).
**Over:** refusing to load such a Library; filling the defaults at start.
**Because:** a Library that fails to load drops every Media path at once, and a rewrite at start would guess.
**Revisit if:** no install from before the two defaults is left.

### Refuse placement into a read-only Media path before fetching
**Chose:** the Probe's `read_only` decides. For a Title whose Media path is read-only, `title_create` and a `file_gone`'s `want` refuse, and the worker starts no Job.
- A Probe that finds the Media path read-only raises its `read_only` Warning, unless one is open or a person kept it.
- `keep` is marked on the probe row (`kept`), and a Probe error carries it. A Probe that writes there closes the Warning and clears it.

**Over:** refusing at placement, after the Download; a Warning per Want; raising it when a Job or a search is refused, which made Warnings depend on which pages someone had opened.
**Because:**
- A Download that cannot be placed only costs ratio and disk.
- Filtered after pacing, such a Title would stay first in line and spend every search.
- A stored `keep` lets a Library kept read-only on purpose answer once, though the Probe tries again every ten minutes and at each start. Raising only on the change to read-only lost the Warning to a Probe error between two read-only ones.

**Revisit if:** a narrower Tag the Classifier adds at match often sends an accepted Title to a read-only Media path; the worker leaves it out, but `title_create` said yes.

## How the bytes get there

| Saved filesystem | Methods, in order |
|---|---|
| `zfs` | `block_share`, `hardlink`, `copy` |
| `btrfs`, `xfs` | `reflink`, `hardlink`, `copy` |
| `plain` (ext4 and the rest; used when nothing is saved) | `hardlink`, `copy` |

### The saved kind places, else Plain
**Chose:** a Media path's `storage.filesystem` decides its Placement methods; unset is `plain`.
- `serve` still writes a 64 KiB file in each Media path at startup, after its path changes, and every ten minutes while it fails or is read-only. That is only to find a read-only mount: `statvfs` first, else the write that fails.
- The editor probes a folder with no saved kind by itself, from the same `media_path_check` that says the folder is there, and setup fills in what each root folder's check found (`filesystem-probe.ts`). It reads `statfs` without writing, in Shadow too (`FolderCheck::filesystem`), and `FilesystemPreset::of_filesystem` maps it. Saving is what keeps it.

**Over:** using what the probe found when Config was silent, which made placement depend on a write nobody saw; defaulting to ZFS, which left ext4 doing silent kernel copies.
**Because:** a person sees and saves the kind that decides placement. The cost: an install that never saved a kind loses block sharing on ZFS until each Media path is opened and saved. `statfs` names the filesystem only on Linux; elsewhere a probe reads Unsure.
**Revisit if:** a filesystem shows cheaply whether one file's blocks are shared.

### A typed folder is checked by the real probe
**Chose:** `media_path_check` runs the Media path probe on a folder not saved yet and records nothing. In Shadow it only looks for the folder and names its filesystem.
**Over:** a check that only reads, by `statfs` and permissions.
**Because:** only writing a file tells a read-only mount from a writable one, so a folder that takes no write reads Read-only before it is saved. The method shown comes from the saved kind, not this probe. The probe removes its files.
**Revisit if:** writing into a folder a person only typed, during setup, is ever unwelcome.

### Browse lists any folder the process can read
**Chose:** `folder_list` names the folders in one folder, a page at a time, anywhere on the server. It names no files, and one read ends after 10 s.
**Over:** only some folders, such as those under `/media`; a limit on how many entries are read.
**Because:** a Media path may be anywhere, and a signed-in person or a Token may already save any folder as one. A local folder of 50,000 entries took 34 ms, while a network share that is gone may never answer, so the bound is time.
**Revisit if:** accounts get different rights.

### A refused hardlink is found by making one
**Chose:** `media_path_check` with `hardlink` writes a trial file in the Media path, then links one from the folder the download client saves in, then a file the client finished. Each has a throwaway name and is removed. During setup it runs in Shadow too. A placement that copied sets `Placed::copied_because`, which raises the one `hardlink_refused` Warning.
**Over:** comparing user ids, groups and modes; only a finished file, which a new client does not have.
**Because:** Linux's `protected_hardlinks` refuses a link to a file this user neither owns nor may write, and the kernel's answer also covers ACLs and mapped ids. The refusal is `EPERM`, which a filesystem without hardlinks gives too, so a file of Bowerbird's own is linked beside it to tell them apart. `EXDEV` is another mount, even of the same filesystem. Each cause has its own fix, `LinkRefusal::fix`.
- Bowerbird owns the trial file, so only a finished file shows an `Owner` refusal. With none yet, the Warning after the first copy says it.
- The client's folder need not be writable for anything else, so when it is not, the finished file is tried alone.

### `block_share` on ZFS, `reflink` on btrfs and XFS
**Chose:** the `zfs` preset uses `copy_file_range` in rounds that follow ZFS's records; `btrfs` and `xfs` use `FICLONE`.
**Over:** one method for every filesystem.
**Because:** `FICLONE` fails between ZFS datasets with `EXDEV`, and `copy_file_range` falls back to a copy without saying so.
- ZFS shares blocks only when a round starts on a record boundary and covers whole records. So a round is the whole file or a multiple of 1 GiB.
- Rounds of 2 GiB − 4 KiB, measured on ZFS 2.4.5, silently made full copies: a 3 GiB file took 1968 ms copied against 15 ms shared.
- On btrfs and XFS `FICLONE` shares every block or fails, so a fallback shows in `fell_back`.

**Revisit if:** ZFS clones across datasets with `FICLONE`.

### Block sharing before hardlink
**Chose:** in every preset that shares blocks, the sharing method comes before `hardlink`, then `copy`.
**Over:** hardlink first, as Sonarr and Radarr do.
**Because:** a hardlinked Library file is the seeding file, so a Processor or a tag edit changes both. A block-shared copy is independent and costs no space on ZFS.
**Revisit if:** block sharing turns out slow or unreliable on ZFS.

### Report the method tried, not proof of sharing
**Chose:** `block_share` means `copy_file_range` succeeded. Between two ZFS pools it is never tried: it falls back with the two pool names, and the next method places the file.
**Over:** checking the pool's clone counters per placement; comparing device ids alone.
**Because:** the filesystem decides whether to share and says nothing; ext4 copies in the kernel. Counters cover the whole pool, so they mean something only in a controlled test. Across two pools ZFS cannot clone, but the call still succeeds as a kernel copy, slower than `copy`. Every dataset has its own device id, so ids cannot tell two datasets of one pool, which share, from two pools.
**Revisit if:** a filesystem shows cheaply whether one file's blocks are shared.

### `copy` is a read/write loop over the data, keeping holes
**Chose:** our own loop. It reads only the ranges `SEEK_DATA` and `SEEK_HOLE` name and sets the length, so a sparse source stays sparse. Where the filesystem refuses those seeks (`EINVAL`, `ENOTSUP`), it copies every byte. It stops at the source's length when placement began, since a finished download does not grow.
**Over:** `std::fs::copy` or `std::io::copy`.
**Because:** on Linux both call `copy_file_range` with their own round size. That would make `copy` an unaligned try at block sharing and leave no real copy to fall back on. Copied byte for byte, a 30 GB sparse file takes 30 GB of disk.
**Revisit if:** std offers a copy that never calls `copy_file_range`.

## Films and episodes in pieces

### A Download in numbered pieces places every piece or none
**Chose:** Place runs the [scan's numbered-set rule](library.md#a-film-in-numbered-pieces-is-one-film-with-several-files-only-when-certain) on the Download's video file names. When those form no set, it runs the rule on each folder and file name together, so `CD1/film.avi` and `CD2/film.avi` are pieces too.
- A set certain by its pieces' lengths is verified as one video, its running times summed against the film's. Every piece is placed as ` - cd<n>` or ` - part<n>` after the film's name.
- A set that is not certain is refused.
- When a piece fails to place, none is recorded. The Part stays missing, and a `placer` step names the pieces left on disk.

**Over:** the largest video as the film; a setting to choose; deleting the pieces already placed.
**Because:** one disc of two often runs over half the film, so Verify passed half a film and the Want read done. The word kept in the name is the one that joined the set, so the next scan joins the same files under the same rule. Refusing an uncertain set lets the next Release be tried; its largest piece could be half a film or the wrong film. Recording half a film would retire the whole one it replaces. Deleting the placed half would add a delete path into the Library for a rare failure.
**Revisit if:** sets whose pieces differ in both folder and file name (`CD1/a.avi`, `CD2/b.avi`) show up.

### An episode in numbered pieces is refused
**Chose:** the episode Matcher runs the same rule on the videos that name one episode. Place refuses a set it finds (`no_video`), and the whole Release with it.
**Over:** the largest piece as the episode; joining an episode's pieces like a film's.
**Because:** one piece of two often runs over half the episode, so the episode would read available with half of it. The Library never joins an episode's pieces, and refusing lets the next Release be tried.
**Revisit if:** episodes in pieces turn up often enough that people miss them.

### One disc alone is refused
**Chose:** a lone video whose name carries a disc mark (`cd`, `disc` or `dvd` and a number) is refused as `no_video`. It is placed when its container runs at least three quarters of the listed running time. With no listed time or no readable length, it is refused.

| Name | A disc mark? | Why |
|---|---|---|
| a film's folder, `CD2/film.avi` | yes | the folder names the disc |
| an episode's folder, `Disc 1/` | no | a box set's disc holds whole episodes |
| `part` | no | film titles use it |
| `disk` | no | `/mnt/disk2` is a mount point |
| `dvd5`, `dvd9` | no | they name a disc's size |

**Over:** placing it and leaving Verify to judge; reading the Release name; the file's size against the Release's.
**Because:** one disc of two often runs over half, so Verify passed half a film. A wrong refusal only tries the next Release; a wrong place marks the Want done. Some two-disc editions put the whole film on `Disc 1` and a bonus on `Disc 2`, and the running time tells the two apart. Three quarters leaves room for a cut shorter than the one listed, and one disc of two rarely runs that long. A bonus disc can be any size, so the file's share of the Release proves nothing.
**Revisit if:** a disc of two that runs over three quarters of the film turns up, or a whole film in a disc folder is refused for a short cut.

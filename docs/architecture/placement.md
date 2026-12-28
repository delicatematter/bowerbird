# Placement

Placement decides which Media path a finished download goes to, how its bytes get there, and when it may not go at all. A mistake splits a show over two disks, copies data that could have been shared, or marks half a film as held. Read this before you change how a Media path is chosen, a Placement method or how numbered pieces are placed. What keeps a placement from replacing the wrong file is in [file-safety.md](file-safety.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/placement-dark.svg">
  <img src="../diagrams/placement-light.svg" alt="Where and how a file is placed. The Media path is the one the Title already has files in, else the one a person picked, else the first whose Tags match, else the last that takes its Kind. A read-only Media path is refused before anything is downloaded. After the download, a set of numbered pieces that is not certain, or one disc alone, is refused. Then each way of placing it is tried in order: a hardlink, a reflink, a copy by the kernel, a plain copy.">
</picture>

The Media path is chosen first, before any download, so a Title that cannot be placed never costs one. The way the bytes move is chosen last, by trying the cheapest first. In between, a download in pieces must prove it is one whole film.

## Which Media path

### Ordered Media paths
**Chose:** `media_paths` is a list, top first. A new Title goes to the first Media path that takes its Kind and whose Tags match. When none matches, the last that takes its Kind gets it. The person adding a Want may pick any Media path (`title.picked_media_path_id`), as may an Import's root folder.
**Over:** one `holds` Tag per Media path, narrowest first, then a default; a Rhai Placement script; a `media_path_order` key beside a map of Media paths.
**Because:** Tags with no "not" and no priority of their own read at a glance. Order is the only priority. The list's own order is what a person sees in the file; a second key repeating the ids could disagree with it.
**Revisit if:** a placement needs a condition a Kind and Tags cannot say, such as a year.

### A Title stays in the Media path it is in
**Chose:** a Title with a live file in a Media path gets its next files there, whatever its Tags, the Media paths' Tags, their order or a pick say now.
**Over:** choosing again for every file.
**Because:** a Tag edited later would otherwise split a show across Media paths. Bowerbird moves what exists only when a person asks with Move to (BEHAVIORS.md 8.11, 8.33).
**Revisit if:** people want an edit of a Media path to place Titles again.

### A Media path has one list of Tags
**Chose:** a Media path says if it takes films (`films`) and shows (`shows`), and has one list of Tags for both (`tags`). An entry is one Tag, or several a Title must all have; one entry is enough.
**Over:** a list of rules for each Kind.
**Because:** a Tag means the same for a film and a show, and one list reads at a glance. A Media path that wants other Tags for its shows can be two Media paths.
**Revisit if:** people split one folder in two only to give its Kinds different Tags.

### The last Media path that takes a Kind takes the rest of it
**Chose:** a Title with no files in a Media path, no pick and no Tags that match goes to the last Media path that takes its Kind (`Library::default_for`, reason `default`). Any other Media path needs a Tag, and a save without a Media path for each Kind is refused.
**Over:** a setting that names the default for films and one for shows; refusing the Title and warning.
**Because:** order already decides everything else, so one more setting could only contradict it. A Media path with no Tags above the last would leave nothing for those below it.
**Revisit if:** a Kind is added beyond film and show.

### A Library an older build wrote is read into the order
**Chose:** an older `library.yaml` with `holds` or `default_media_path` is rewritten once at start. `rename_old_keys` turns `placement` into `films`, `shows` and the union of its Tags, then puts each named default last and drops `default_for_films` and `default_for_shows`. When their order cannot hold both, the films' default is last for both Kinds. The file changes at the next save. A Kind no Media path takes loads, with a `media_path_defaults` Hard error.
**Over:** a rewrite of the file at start; refusing to load it.
**Because:** a Library that fails to load drops every Media path at once.
**Revisit if:** no install from before this is left.

### Refuse placement into a read-only Media path before fetching
**Chose:** the Probe's `read_only` decides. For a Title whose Media path is read-only, `title_create` and a `file_gone`'s `want` refuse, and the worker starts no Job.
- `title_create` judges the Media path the Title's Kind and Tags pick, not the default: the person's Tags and those the Automations give. While some Media path is read-only it asks the metadata source for what the Automations read and stores it with the Title, so its Want does not read `read_only` until the match.
- A Probe that finds the Media path read-only raises its `read_only` Warning, unless one is open or a person kept it.
- `keep` is marked on the probe row (`kept`), and a Probe error carries it. A Probe that writes there closes the Warning and clears it.

**Over:** refusing at placement, after the Download; a Warning per Want; raising it when a Job or a search is refused, which made Warnings depend on which pages someone had opened.
**Because:**
- A Download that cannot be placed only costs ratio and disk.
- Filtered after pacing, such a Title would stay first in line and spend every search.
- A stored `keep` lets a Library kept read-only on purpose answer once, though the Probe tries again every ten minutes and at each start. Raising only on the change to read-only lost the Warning to a Probe error between two read-only ones.

**Revisit if:** Titles asked for by name alone, or while the metadata source does not answer, are often judged wrong: only the person's Tags are known then.

## How the bytes get there

### The method is found by trying, for each file
**Chose:** one order everywhere, `PlacementMethod::ORDER`: `hardlink`, `reflink` (`FICLONE`), `block_share` (`copy_file_range`), `copy`. The first that works places the file, and `fell_back` keeps why each before it did not.
- A Move to across filesystems uses `PlacementMethod::APART`, the same without `hardlink`. On one filesystem the file is renamed, so a copy is made only where a link cannot reach, and the old name is deleted once the copy is checked.
- `reflink` goes on to the next method on any error but a full disk, since each filesystem refuses in its own way. ZFS answers `EAGAIN` for data not on disk yet, so that one is tried three times, two seconds apart. A `copy` never goes on.
- `serve` still writes a 64 KiB file in each Media path at startup, after its path changes, and every ten minutes while it fails or is read-only. That is only to find a read-only mount: `statvfs` first, else the write that fails.

**Over:** a filesystem saved for each Media path, found by a probe or picked by hand.
**Because:** a refused method costs one system call, and the saved filesystem was wrong as soon as the disk under the path changed, or was never saved.
**Revisit if:** a refused method is ever slow.

### A typed folder is checked by the real probe
**Chose:** `media_path_check` runs the Media path probe on a folder not saved yet and records nothing. It is no read-only tool, because it writes test files. In Shadow it does not probe, and only the copy check writes there.
**Over:** a check that only reads, by `statfs` and permissions.
**Because:** only writing a file tells a read-only mount from a writable one, so a folder that takes no write reads Read-only before it is saved. The probe removes its files.
**Revisit if:** writing into a folder a person only typed, during setup, is ever unwelcome.

### Browse lists any folder the process can read
**Chose:** `folder_list` names the folders in one folder, a page at a time, anywhere on the server. It names no files, and one read ends after 10 s. It leaves out Bowerbird's own folders (`OwnFolders`) and, at the top, the system's, such as `/proc` (`SYSTEM_FOLDERS`).
**Over:** only some folders, such as those under `/media`; a limit on how many entries are read.
**Because:** a Media path may be anywhere, and a signed-in person or a Token may already save any folder as one. A local folder of 50,000 entries took 34 ms, while a network share that is gone may never answer, so the bound is time. No Media path may be one of Bowerbird's own folders. The system's hold no media, and a container's runtime adds some to every image. A folder in one of them can still be typed, and Browse then opens there.
**Revisit if:** accounts get different rights.

### `reflink`, then `block_share`
**Chose:** `FICLONE` first, then `copy_file_range` in rounds that follow ZFS's records.
**Over:** either one alone.
**Because:** `FICLONE` shares every block or fails, but it fails between ZFS datasets with `EXDEV`. `copy_file_range` can share between them, and copies the bytes without saying so when it does not.
- ZFS shares blocks only when a round starts on a record boundary and covers whole records. So a round is the whole file or a multiple of 1 GiB.
- Rounds of 2 GiB − 4 KiB, measured on ZFS 2.4.5, silently made full copies: a 3 GiB file took 1968 ms copied against 15 ms shared.
- On btrfs and XFS `FICLONE` shares every block or fails, so a fallback shows in `fell_back`.

**Revisit if:** ZFS clones across datasets with `FICLONE`.

### Hardlink before block sharing
**Chose:** `hardlink` first, also where blocks could be shared.
**Over:** block sharing first, which leaves two independent files.
**Because:** a link is instant on every filesystem and says for certain that no space was taken. Bowerbird never writes into a placed file, only renames and removes it, so the seeding download stays as it is.
**Revisit if:** Bowerbird writes tags or anything else into a placed file: it would change the seeding file.

### Record what became of the file, not the call that placed it
**Chose:** a job's step names a placed file `hard link`, `shared` or `copy` (`PlacedAs`). A clone is shared. A file `copy_file_range` placed is shared when both folders are on one ZFS pool, by the dataset names in `/proc/self/mountinfo`, and a copy otherwise. A file renamed out of the Unpack folder is `move`.
**Over:** naming the call, which said `block_share` for a full copy; measuring what each placement wrote; comparing device ids.
**Because:** the call succeeds either way, and ext4 between two mounts copies every byte in the kernel. Outside ZFS, a filesystem that can share blocks does so at `FICLONE`. A counter also moves for other programs' writes. Every dataset has its own device id, so ids cannot tell two datasets of one pool from two pools.
- Between two ZFS pools `copy_file_range` is never tried: it falls back with the two pool names, since the call would succeed as a kernel copy, slower than `copy`.
- A pool with block cloning off copies, and still reads shared.

**Revisit if:** another filesystem shares blocks only through `copy_file_range`.

### The copy check places a file of its own
**Chose:** a 1 MiB file goes from the Media path's download folder into it through the placement's own steps, once per pair of folders, and what it is placed as answers.
**Over:** comparing device ids or filesystem names; waiting for the first Download.
**Because:** only a placement finds what two mounts, two datasets or an old kernel refuse.
**Revisit if:** a check of a slow disk is ever unwelcome.

### Room is checked before a Download, and followed by the Media path loop
**Chose:** Fetch compares the Release's size with the free space that running Downloads leave, by what the copy check found: once for a hard link or shared blocks, once on each filesystem for a copy between two, twice for a copy within one. The 30 s Media path loop alone lets a waiting Job go on, and starts a Job for a kept Download whose file fits now. That Job judges the kept Release again and places it from the client.
**Over:** the free space alone, which two Downloads that start together both count; storing what each Download set aside; a Schedule of its own; a retry at every round.
**Because:** a Download that cannot be placed fills the disk further. The free space is read off the worker's round, since a hung mount would hold it, and Fetch gives up on that read after 2 s and starts. A kept Download waits for more than its file's size and more than was free when it did not fit, so a quota the free space does not show starts no Job at every look.
- What a running Download still takes is worked out at each check from its last stored progress and its Title's Media path now: the bytes left in the download folder, and its size again where it is copied, until its Job ends. During a copy the bytes written so far count twice, so a Release may wait one look longer.
- Room to unpack an archive is known only once it is downloaded, so it is checked then.

**Revisit if:** a client that sets aside a Download's whole size at the start keeps Releases waiting.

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

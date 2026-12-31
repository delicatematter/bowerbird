# Placement

Placement decides which media path a finished download goes to, how its bytes get there, and when it may not go at all. A mistake splits a show over two disks, copies data that could have been shared, or marks half a film as held. Read this before you change how a media path is chosen, a placement method or how numbered pieces are placed. What keeps a placement from replacing the wrong file is in [file-safety.md](file-safety.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/placement-dark.svg">
  <img src="../diagrams/placement-light.svg" alt="Where and how a file is placed. The media path is the one the title already has files in, else the one a person picked, else the first whose tags match, else the last that takes its kind. A read-only media path is refused before anything is downloaded. After the download, a set of numbered pieces that is not certain, or one disc alone, is refused. Then each way of placing it is tried in order: a hardlink, a reflink, a copy by the kernel, a plain copy.">
</picture>

The media path is chosen first, before any download, so a title that cannot be placed never costs one. The way the bytes move is chosen last, by trying the cheapest first. In between, a download in pieces must prove it is one whole film.

## Which media path

### Ordered media paths
**Chose:** `media_paths` is a list, top first. A new title goes to the first media path that takes its kind and whose tags match. When none matches, the last that takes its kind gets it. The person adding a want may pick any media path (`title.picked_media_path_id`), as may an import's root folder.
**Over:** one `holds` tag per media path, narrowest first, then a default; a Rhai placement script; a `media_path_order` key beside a map of media paths.
**Because:** tags with no "not" and no priority of their own read at a glance. Order is the only priority. The list's own order is what a person sees in the file; a second key repeating the ids could disagree with it.
**Revisit if:** a placement needs a condition a kind and tags cannot say, such as a year.

### A title stays in the media path it is in
**Chose:** a title with a live file in a media path gets its next files there, whatever its tags, the media paths' tags, their order or a pick say now.
**Over:** choosing again for every file.
**Because:** a tag edited later would otherwise split a show across media paths. Bowerbird moves what exists only when a person asks with Move to (BEHAVIORS.md 8.11, 8.33).
**Revisit if:** people want an edit of a media path to place titles again.

### A media path has one list of tags
**Chose:** a media path says if it takes films (`films`) and shows (`shows`), and has one list of tags for both (`tags`). An entry is one tag, or several a title must all have; one entry is enough.
**Over:** a list of rules for each kind.
**Because:** a tag means the same for a film and a show, and one list reads at a glance. A media path that wants other tags for its shows can be two media paths.
**Revisit if:** people split one folder in two only to give its kinds different tags.

### The last media path that takes a kind takes the rest of it
**Chose:** a title with no files in a media path, no pick and no tags that match goes to the last media path that takes its kind (`Library::default_for`, reason `default`). Any other media path needs a tag, and a save without a media path for each kind is refused.
**Over:** a setting that names the default for films and one for shows; refusing the title and warning.
**Because:** order already decides everything else, so one more setting could only contradict it. A media path with no tags above the last would leave nothing for those below it.
**Revisit if:** a kind is added beyond film and show.

### A library an older build wrote is read into the order
**Chose:** `rename_old_keys` reads an older `library.yaml` into the order at load, and the file changes at the next save. When the order cannot hold both defaults, the films' one is last. A kind no media path takes loads, with a `media_path_defaults` hard error.
**Over:** a rewrite of the file at start; refusing to load it.
**Because:** a library that fails to load drops every media path at once.
**Revisit if:** no install from before this is left.

### Refuse placement into a read-only media path before fetching
**Chose:** the probe's `read_only` decides. For a title whose media path is read-only, `title_create` and a `file_gone`'s `want` refuse, and the worker starts no job.
- `title_create` judges the media path the title's kind and tags pick, not the default: the person's tags and those the automations give. While some media path is read-only it asks the metadata source for what the automations read and stores it with the title, so its want does not read `read_only` until the match.
- A probe that finds the media path read-only raises its `read_only` warning, unless one is open or a person kept it.
- `keep` is marked on the probe row (`kept`), and a probe error carries it. A probe that writes there closes the warning and clears it.

**Over:** refusing at placement, after the download; a warning per want; raising it when a job or a search is refused, which made warnings depend on which pages someone had opened.
**Because:**
- A download that cannot be placed only costs ratio and disk.
- Filtered after pacing, such a title would stay first in line and spend every search.
- A stored `keep` lets a library kept read-only on purpose answer once, though the probe tries again every ten minutes and at each start. Raising only on the change to read-only lost the warning to a probe error between two read-only ones.

**Revisit if:** titles asked for by name alone, or while the metadata source does not answer, are often judged wrong: only the person's tags are known then.

## How the bytes get there

### The method is found by trying, for each file
**Chose:** one order everywhere, `PlacementMethod::ORDER`: `hardlink`, `reflink` (`FICLONE`), `block_share` (`copy_file_range`), `copy`. The first that works places the file, and `fell_back` keeps why each before it did not.
- A Move to across filesystems uses `PlacementMethod::APART`, the same without `hardlink`. On one filesystem and mount the file is renamed, so a copy is made only where a link cannot reach, and the old name is deleted once the copy is checked.
- Every method but `copy` goes on to the next on any error but a full disk, since each filesystem refuses in its own way. ZFS answers a `reflink` of data not on disk yet with `EAGAIN`, so that one is tried three times, two seconds apart. A `copy` never goes on.
- A copy, clone or block share takes the source's mode. An error from that is let pass: some mounts take the bytes and refuse the mode, and no other method would do better.
- `serve` still writes a 64 KiB file in each media path at startup, after its path changes, and every ten minutes while it fails or is read-only. That is only to find a read-only mount, by the write that fails.

**Over:** a filesystem saved for each media path, found by a probe or picked by hand.
**Because:** a refused method costs one system call, and the saved filesystem was wrong as soon as the disk under the path changed, or was never saved.
**Revisit if:** a refused method is ever slow.

### Nothing asks whether two folders are one disk
**Chose:** each question goes to the filesystem, about the folder it concerns.
- A move tries the rename and copies on `EXDEV`. Its plan shows which by renaming a name that does not exist (`renames_between`), which answers `EXDEV` or `ENOENT` and writes nothing.
- A download needs room in each folder it is written to, by that folder's own free space.
- Cleanup deletes only where free space reads low: at the media path and in the file's own folder, since a disk can be mounted between the two. `Placer::settle` (`syncfs`) runs before that read and after each delete, because btrfs gives the room back only at its next commit, 20 to 35 s later.

**Over:** comparing device numbers, sizes and free space, and reading the ZFS pool from the mount table.
**Because:** no such comparison is right everywhere, and Cleanup deletes files by it. Docker on a Mac gives every disk one device number, and two btrfs subvolumes of one disk have two. Two empty disks of one size read as one.
- Two media paths on one disk are not added up. Downloads for both can start together and fill it. A copy that does not fit fails, and the old file stays.
- The plan's rename answers `ENOENT` between two disks of a Mac, two btrfs subvolumes in one mount, and two disks that Docker on a Mac shares in one mount. The dialog then says that nothing is copied, and the move copies.
- Where a file is held by a snapshot or a second hard link, a delete frees nothing. `cleanup.delete_at_most` bounds what goes.

**Revisit if:** a system call names the disk under a folder on every filesystem.

### A typed folder is checked by the real probe
**Chose:** `media_path_check` runs the media path probe on a folder not saved yet and records nothing. It is no read-only tool, because it writes test files. In shadow it does not probe, and only the copy check writes there.
**Over:** a check that only reads, by `statfs` and permissions.
**Because:** only writing a file tells a read-only mount from a writable one, so a folder that takes no write reads Read-only before it is saved. The probe removes its files.
**Revisit if:** writing into a folder a person only typed, during setup, is ever unwelcome.

### Browse lists any folder the process can read
**Chose:** `folder_list` names the folders in one folder, a page at a time, anywhere on the server. One read ends after 10 s. With `files` it also names the files, for the [custom certificate](https.md#the-files-are-picked-never-typed), and leaves out only the kernel's folders at the top, since a certificate can be in `/etc`. It leaves out Bowerbird's own folders (`OwnFolders`) and, at the top, the system's, such as `/proc` (`SYSTEM_FOLDERS`).
**Over:** only some folders, such as those under `/media`; a limit on how many entries are read.
**Because:** a media path may be anywhere, and a signed-in person or a token may already save any folder as one. A local folder of 50,000 entries took 34 ms, while a network share that is gone may never answer, so the bound is time. No media path may be one of Bowerbird's own folders. The system's hold no media, and a container's runtime adds some to every image. A folder in one of them can still be typed, and Browse then opens there.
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
**Chose:** a job's step names a placed file `hard link`, `shared` or `copy` (`PlacedAs`). A clone is shared. A file `copy_file_range` placed is shared when both folders are on one ZFS pool, by the dataset names in `/proc/self/mountinfo`, and a copy otherwise. A file renamed out of the unpack folder is `move`.
**Over:** naming the call, which said `block_share` for a full copy; measuring what each placement wrote; comparing device ids.
**Because:** the call succeeds either way, and ext4 between two mounts copies every byte in the kernel. Outside ZFS, a filesystem that can share blocks does so at `FICLONE`. A counter also moves for other programs' writes. Every dataset has its own device id, so ids cannot tell two datasets of one pool from two pools.
- Between two ZFS pools `copy_file_range` is never tried: it falls back with the two pool names, since the call would succeed as a kernel copy, slower than `copy`.
- A pool with block cloning off copies, and still reads shared.

**Revisit if:** another filesystem shares blocks only through `copy_file_range`.

### The copy check places a file of its own
**Chose:** a 1 MiB file goes from the media path's download folder into it through the placement's own steps, once per pair of folders, and what it is placed as answers.
**Over:** comparing device ids or filesystem names; waiting for the first download.
**Because:** only a placement finds what two mounts, two datasets or an old kernel refuse.
**Revisit if:** a check of a slow disk is ever unwelcome.

### A probe or copy check of a hung disk is given up
**Chose:** the media path loop waits 30 s for each, as for a look at a disk that may sleep, and goes on to the next media path. It asks that disk nothing more until what it gave up on ends (`Engine::on_disk`). The removal of a crash's leftovers first asks whether the disk answers, and is never given up.
**Over:** a task for each media path; recording a failed probe.
**Because:** a call to a hung mount cannot be stopped, so asking again would leave one more stuck thread each round. A probe that ends late removes its own files, while a late removal could take what a job writes by then.

### Room is checked before a download, and followed by the media path loop
**Chose:** Fetch compares the release's size with the free space that running downloads leave, by what the copy check found: once for a hard link or shared blocks, once on each filesystem for a copy between two, twice for a copy within one. The 30 s media path loop alone lets a waiting job go on, and starts a job for a kept download whose file fits now. That job judges the kept release again and places it from the client.
**Over:** the free space alone, which two downloads that start together both count; storing what each download set aside; a schedule of its own; a retry at every round.
**Because:** a download that cannot be placed fills the disk further. A read of the free space is given up after 2 s, and not started again while it hangs (`Statting`), so a hung mount holds up neither the worker's round nor the look at the other media paths. `fetch` then starts the download. A kept download waits for more than its file's size and more than was free when it did not fit, so a quota the free space does not show starts no job at every look.
- What a running download still takes is worked out at each check from its last stored progress and its title's media path now: the bytes left in the download folder, and its size again where it is copied, until its job ends. During a copy the bytes written so far count twice, so a release may wait one look longer.
- What an archive unpacks to is known only once it is downloaded, so a full disk stops the unpack then.

**Revisit if:** a client that sets aside a download's whole size at the start keeps releases waiting.

### `copy` is a read/write loop over the data, keeping holes
**Chose:** our own loop. It reads only the ranges `SEEK_DATA` and `SEEK_HOLE` name and sets the length, so a sparse source stays sparse. Where the filesystem refuses those seeks (`EINVAL`, `ENOTSUP`), it copies every byte. It stops at the source's length when placement began, since a finished download does not grow.
**Over:** `std::fs::copy` or `std::io::copy`.
**Because:** on Linux both call `copy_file_range` with their own round size. That would make `copy` an unaligned try at block sharing and leave no real copy to fall back on. Copied byte for byte, a 30 GB sparse file takes 30 GB of disk.
**Revisit if:** std offers a copy that never calls `copy_file_range`.

## Films and episodes in pieces

### A download in numbered pieces places every piece or none
**Chose:** Place runs the [scan's numbered-set rule](library.md#a-film-in-numbered-pieces-is-one-film-with-several-files-only-when-certain) on the download's video file names. When those form no set, it runs the rule on each folder and file name together, so `CD1/film.avi` and `CD2/film.avi` are pieces too.
- A set certain by its pieces' lengths is verified as one video, its running times summed against the film's. Every piece is placed as ` - cd<n>` or ` - part<n>` after the film's name.
- A set that is not certain is refused.
- When a piece fails to place, none is recorded. The part stays missing, and a `placer` step names the pieces left on disk.

**Over:** the largest video as the film; a setting to choose; deleting the pieces already placed.
**Because:** one disc of two often runs over half the film, so `verify` passed half a film and the want read done. The word kept in the name is the one that joined the set, so the next scan joins the same files under the same rule. Refusing an uncertain set lets the next release be tried; its largest piece could be half a film or the wrong film. Recording half a film would retire the whole one it replaces. Deleting the placed half would add a delete path into the library for a rare failure.
**Revisit if:** sets whose pieces differ in both folder and file name (`CD1/a.avi`, `CD2/b.avi`) show up.

### An episode in numbered pieces is refused
**Chose:** the episode matcher runs the same rule on the videos that name one episode. Place refuses a set it finds (`no_video`), and the whole release with it.
**Over:** the largest piece as the episode; joining an episode's pieces like a film's.
**Because:** the library never joins an episode's pieces, and refusing lets the next release be tried.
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

**Over:** placing it and leaving `verify` to judge; reading the release name; the file's size against the release's.
**Because:** a wrong refusal only tries the next release; a wrong place marks the want done. Some two-disc editions put the whole film on `Disc 1` and a bonus on `Disc 2`, and the running time tells the two apart. Three quarters leaves room for a cut shorter than the one listed, and one disc of two rarely runs that long. A bonus disc can be any size, so the file's share of the release proves nothing.
**Revisit if:** a disc of two that runs over three quarters of the film turns up, or a whole film in a disc folder is refused for a short cut.

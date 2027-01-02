# File safety

A library may have no backup, so a wrong delete is final. This page lists every way Bowerbird deletes, overwrites or renames a file, and what keeps each one to the file it means. Read it before you add or change any code that does one of those, and use it to review such a change: a new way needs an entry here and a test.

It is about touching the wrong path. Placing the wrong film or episode over a right one is [the wrong file](../wrong-file.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/file-safety-dark.svg">
  <img src="../diagrams/file-safety-light.svg" alt="A change to a file takes one of two routes. A media file goes through the guard, which asks if the media path is present and apart from other folders, if the path stays inside it, if it is a plain file, and if no other title holds the same file. Any no keeps the file. Just before the change it checks that it is still the same file, then deletes or replaces it. Bowerbird's own files go through confined, which asks if the path is inside its root and if the name is exactly one Bowerbird gives.">
</picture>

There are two routes. A media file under a media path goes through the `Guard` (`bowerbird_library::guard`). A file Bowerbird made for itself, and one of a download that rTorrent cannot delete, goes through `bowerbird_core::confined`. Nothing else may call the file system's own delete and rename functions.

## What holds for every path

- **One `Guard`.** It is built from the disk just before each use. It refuses a media path that now overlaps another folder, and one that is not loaded, its disk maybe not mounted. A `Cleared` file comes only from `guard::clear` and `guard::overwrite`, which take a `Guard`, so a new delete cannot skip the checks.
- **Clippy refuses the rest.** `clippy.toml` refuses std's and tokio's `remove_file`, `remove_dir`, `remove_dir_all`, `rename`, `copy` and `hard_link`, and rustix's `renameat`, `renameat_with` and `unlinkat`. `crates/bowerbird/tests/source_rules.rs` keeps the `#[allow]`s to tests and to these modules: `guard.rs` in bowerbird-library, `confined.rs` in bowerbird-core, the placer's `placement.rs` in bowerbird-files, and `store/files.rs` and `limit.rs` in bowerbird-relay, which has no library.
- **Media paths stay apart** from Bowerbird's own folders and from each other (`OwnFolders`). Config refuses an overlap at load and at `settings_save`. A scan refuses a media path that has come to overlap since, through a symlink; `media_path_list` gives the reason in `refused`, cause `overlap`.
- **Folders removed** under a media path are only a job's own unpack folder, a move task's own move folder, a title's old folder that Move to left empty, and the empty folders a failed move made at its destination.
- **Folders created** as a media path are only for one that never held a file, and only by the probe, so never in shadow.
- **In shadow** (invariant 7) nothing shadow starts writes into a media path, and Move to is refused. Some writes stay, for work an active run left: placing, retiring and the unpack folder of a download added while active, and the start's removal of a crash's placing files and unpack folders.

## Every path

Each entry says what starts it, the most it can touch, and what holds it to that.

### Placing and replacing

**Retire on upgrade:** `guard::confirm`, then `job::apply` → `guard::clear`, then `guard::delete` after the commit
- **Starts from:** Place of a job whose title has a profile.
- **Can touch:** the file the part held first, with its pieces, and what Bowerbird placed for it. Never a second copy recorded beside it, a video listed beside a held one, nor old pieces put back beside new ones.
- **Held by:** the disk has confirmed the part's new files and each folder down to them ([why](#an-old-file-goes-only-once-the-disk-confirmed-the-new-one)). Then the guard, in `apply`'s transaction, before the row is marked, and the old file must be one [the new file was judged against](#an-upgrade-takes-only-the-files-it-was-judged-against), unchanged since. `delete` checks the [version](#the-same-file-means-the-same-version) and folder again.

**Place under a free name:** `Placer::place` gives its placing file the destination's name
- **Starts from:** Place of every job, where nothing is retired.
- **Can touch:** nothing. A file at the destination fails the step.
- **Held by:** the media path is loaded, asked before the copy and again right before the rename. `guard::overwrite` first: nothing may be there, or only this placement's own file left by a restart, and then nothing is placed. The rename itself [never replaces](#placing-never-replaces-except-the-old-file-under-the-same-name-in-one-rename). A file that came after the check is kept and is a `guard` step.

**Replace under the same name:** `guard::overwrite` → `Overwrite::Retire`, then `guard::replace` in the placer's `retire`
- **Starts from:** Place of a job whose new file takes the name of the parts' own file.
- **Can touch:** that file.
- **Held by:** the guard, as `overwrite` above, and the old file must be one [the new file was judged against](#an-upgrade-takes-only-the-files-it-was-judged-against), unchanged since. Then `replace` waits until the disk has confirmed the new file, checks the version and folder again and renames the whole new file over it.

**Replace a film's pieces under their names:** `Engine::replace_pieces` → `guard::replace_all`
- **Starts from:** Place of a job whose new pieces take the old pieces' names.
- **Can touch:** those pieces.
- **Held by:** the pieces are replaced [all or none](#a-films-pieces-replace-the-old-pieces-all-or-none). Before any is renamed over, the media path is checked loaded once more, the disk confirms every new piece, and every old piece is checked as `replace` does.

### Removing what a person asks to remove

**Remove a title:** `Engine::remove_title` → `guard::clear`, `guard::delete`
- **Starts from:** `title_delete` or a removal task, unless `storage.delete_files_of_removed_titles` is off (on by default).
- **Can touch:** the title's live media files.
- **Held by:**
  - refused in shadow, its plan too;
  - a media path of its files that is not loaded refuses the whole removal, its plan too;
  - then the guard: a refused file stays on disk and is named in `kept`, in the plan too, and the title is removed all the same;
  - an apply without its plan's `deletes_files` is refused, and so is one when deleting changed since. Nothing is removed. A removal task is queued by the same rule.

**Delete a season not wanted:** `Engine::save_title` → `clear_files` → `guard::clear`, `guard::delete`
- **Starts from:** `title_update` naming the season.
- **Can touch:** the live media files of its episodes, except one that also holds an episode of a season that stays.
- **Held by:** refused in shadow, for a season still wanted, and while a media path of its files is not loaded, its plan too. Then the guard: a refused file stays on disk and is named in `kept`.

**Cleanup deletes what is approved:** `Engine::clean_up_unit` → `parts_to_clear` → `guard::clear`, `guard::delete`
- **Starts from:** a `title.clean_up` or `season.clean_up` task, which only `Engine::clean_up` queues, while a media path needs room.
- **Can touch:** the live media files of one approved film or season, except one that also holds an episode of another season.
- **Held by:**
  - the mark, its approval, Keep, the need for room and `cleanup.delete_at_most` are read again in the transaction that lets the files go;
  - nothing goes while a media path of its files is not loaded, a folder of them is read-only, a download of that film or season is moving in, or one of the files is not its recorded size;
  - then the guard: a refused file stays on disk and is counted in the event;
  - a delete cut short by a restart is ended, never made again;
  - in shadow the look queues and writes nothing, and a task queued before is refused.

**Keep this on a duplicate:** `Engine::keep_file` → `doctor::keep` → `guard::clear` for a held file, `guard::clear_unrecorded` for a second video; `guard::delete` after the commit
- **Starts from:** a `file.keep` task. With `storage.delete_files_of_removed_titles` off, the dropped file stays and its path is ignored.
- **Can touch:** the dropped files, which are the other files of the same film or episode.
- **Held by:**
  - refused in shadow while deleting;
  - the task is queued only with its plan's `deletes_files`, and fails, changing nothing, when deleting changed since;
  - the kept file must be on disk, not empty, and not one of the dropped files by device and inode;
  - every dropped held file must be at the kept file's film or episode, of its title or a known duplicate title;
  - a second video must be listed beside it, and is deleted only while no live row holds that file;
  - a refused file refuses the whole keep, changing nothing.

### Downloads and unpacking

**The download client deletes a download with its data:** `Engine::remove_download` → `DownloadClient::remove`
- **Starts from:** a cancel, a refused release (a stalled or failed download too, and one that [holds a program](downloads.md#a-program-refuses-a-torrent-and-ends-its-seeding), complete or not), or a placed one that its tracker's `remove_seeded` removes. `Engine::leave_client` removes one in progress from the client left for another.
- **Can touch:** the download's files, wherever the client saved them.
- **Held by:** Fetch claims only downloads in Bowerbird's category. It asks for `Delete` only when `guard::keep_files` passes, else for `Keep`, and the step says why. In a client left for another it then removes nothing. A finished download there is never removed. On every route it then asks the client if another torrent, in any category, uses one of the files (`DownloadClient::shares_files`): a yes means `Keep`, and so does a failed call. The client's file names may not hold `..` or be absolute. Process places nothing from a download inside a media path.

**The download client gets a torrent over files already there:** `Engine::cross_seed` → `DownloadClient::add_over_files`, `DownloadClient::start`
- **Starts from:** a placed download whose release another tracker has, with that tracker's `cross_seeding.enabled` on.
- **Can touch:** the download's files, if the client wrote to them. A library file can be a hard link to one.
- **Held by:** a partial one goes by the entry below. Else the torrent must list the same names and sizes, in a way no client reads otherwise (`unambiguous_torrent_files`), and its every piece is read from the files first. The client gets it stopped and is told to start only once its own check says 100%. Short of that twice, it is removed with `Keep`. Deluge starts it for the check, so there it may fetch one byte a second until then ([deluge.md](deluge.md)).

**The client downloads into a partial cross-seed's own folder:** `Engine::make_seed_folder` → `Placer::place` with `Hardlink` alone, `DownloadClient::add_over_files`, `DownloadClient::start`
- **Starts from:** the same, with `match` on Partial and files that are not all the same ([Partial cross-seeding](downloads.md#partial-cross-seeding)).
- **Can touch:** the bytes of a held file that lie in an edge piece, a piece that also touches a file not held. This is the one place the client writes into a held file, and a library file can be a hard link to it. A client stopped in the middle of that piece leaves what it wrote. The write changes the modified time of the held file, and of the library file linked to it.
- **Held by:** a torrent with pieces over `security.max_partial_piece_size` is refused, so an edge piece is never larger. Every other piece is read from the held files first, and one wrong piece refuses the torrent. A client that would save it elsewhere is not asked (`DownloadClient::refuses_partial`). The client is pointed at the own folder, which holds links and nothing else, so what it renames or deletes there is a second name. It is started only when its check lacks no more than was counted and every file it names is in that folder. Until then it writes nothing, but for Deluge's one byte a second.

**Bowerbird deletes a partial cross-seed's own folder:** `Engine::clear_seed_folders` → `confined::remove_dir_all`, `confined::remove_empty_dirs`
- **Starts from:** a folder on a job's record (`JobRecord::seed_folders`) whose torrent no job has in the client, looked for each round.
- **Can touch:** `.bowerbird-seed/<info hash>` in the download folder, and `.bowerbird-seed` when that leaves it empty. Where the client moved the files out of it, those the client names, by the entry above with `Delete`. Where that move failed, the empty files the client began at the paths it names (`Leaving::delete_begun` → `confined::remove_file`).
- **Held by:** the folder is recorded before it is made, and only where nothing is there yet. The client removes the torrent with `Keep`, and must no longer list it. The folder stays while another torrent shares a file, the client does not answer, a media path holds it or is not loaded, `.bowerbird-seed` is a link, or another client was chosen. The held files keep their bytes, since each link in it is a second name. Files elsewhere are deleted only when none is a file of the first download, whose paths are on the record too, none is in a media path and no other torrent uses one. An empty one goes only when its name is in the own folder too.

**Bowerbird deletes a download's files for rTorrent:** `RTorrent::remove` → `confined::remove_file`, `confined::remove_empty_dirs`
- **Starts from:** the entry above, with `Delete`, when rTorrent is the client. It deletes no files itself ([rtorrent.md](rtorrent.md)).
- **Can touch:** the files rTorrent names for that torrent, and the folders in the torrent's own folder that have nothing left in them.
- **Held by:** all of the entry above. Then the torrent's label, asked again right before. A path that leaves the download folder, by its name or through a symlink, deletes nothing at all. `confined` checks each file again and removes a symlink as a link. A folder goes only by `remove_dir`, which fails while anything is in it, and never the download folder. Only names go: a hard link in the library keeps the data.

**Remove a download's own folder, left empty:** `Engine::remove_left_folders` → `confined::remove_empty_dirs`
- **Starts from:** a download Bowerbird removed from the client, one that a person removed there, or an add that failed. Tried each round for an hour, since a client answers before it deletes the files.
- **Can touch:** the folder the client saved that download in, when an info hash names it, and nothing above it. After a person removed it, the client no longer says where that was: then the folder named by the download's id in each media path's download folder.
- **Held by:** `remove_dir`, which fails while anything is in it. An add into the folder takes it off the list first.

**Remove a job's unpack folder:** `remove_unpack_folder`, `Engine::remove_unpack_folders` → `confined::remove_dir_all`
- **Starts from:** before a processor runs (what a cut-short run left), the end of `process` and `place`, and the job worker's start.
- **Can touch:** `.bowerbird-unpack-<job id>` at a media path's root.
- **Held by:** `confined`: strictly inside the media path once resolved, and a symlink is removed as a link. Only that exact name, which holds a job id. A media path whose disk does not answer is passed over until the next start, since a removal that ends late could take a running job's folder. Nothing in it is a media file until `place` moves it out.

**Unpack:** `confined::remove_file` of a nested archive, `File::create` of each member
- **Starts from:** the unpack processor.
- **Can touch:** files in the unpack folder.
- **Held by:** member names are checked to stay below the folder. The download's files are only opened for reading.

**Move an unpacked file:** `PlacementMethod::Move`, a rename onto the placing file
- **Starts from:** Place of a file made in the unpack folder, never a download's.
- **Can touch:** that file.
- **Held by:** the engine offers `move` only for a path below the job's unpack folder. No probe has it.

### Move to

**On one filesystem and mount:** `Engine::move_file` → `guard::move_file`
- **Starts from:** a move task, one per file, queued by `title_move` or `task_add`. Never in shadow.
- **Can touch:** that one file, renamed.
- **Held by:**
  - the guard finds both ends;
  - the rename refuses to replace (`RENAME_NOREPLACE`), so hard links and inodes stay. Where the filesystem has no such rename, nothing moves ([why](#move-to-has-no-fallback-where-the-filesystem-has-no-rename-that-refuses-to-replace));
  - the task fails when the destination holds a file it did not put there, or when the file changed since it was queued;
  - queuing is refused when the folder holds another title's file, or when the destination already has that folder name and this move did not fill it.

**Across filesystems or mounts:** the placer copies the file into `.bowerbird-move-<task id>` at the destination's root, then `guard::move_file` out of it
- **Starts from:** a move task, also one planned as a rename that the disk refused with `EXDEV`. The task is stored as a copy first, so a restart copies too and deletes the old file.
- **Can touch:** that move folder. It is removed through `confined` on any failure, a byte that differs, a copy that wrote nothing for 10 minutes, or the start after a crash.
- **Held by:** the copy is read back byte for byte before anything old is touched. Only that exact name, which holds a task id.

**Delete a moved file's old copy:** `guard::confirm`, `guard::clear_copied`, `guard::delete`
- **Starts from:** the end of a copying file task, or that task run again after a restart.
- **Can touch:** the old file.
- **Held by:** the disk has confirmed the new file and each folder down to it ([why](#an-old-file-goes-only-once-the-disk-confirmed-the-new-one)). The old file is still the version recorded when it was queued, and no live row holds it.

**Remove the folders a failed move made:** `guard::move_file`
- **Starts from:** a rename into place that fails, or a folder for it that cannot be made.
- **Can touch:** the folders this call made for the file at the destination, deepest first.
- **Held by:** only a folder whose `create_dir` succeeded in this call is on the list, so one that was there before never is. `remove_dir` removes only an empty folder. The first that is not empty stops it.

**Remove a moved title's emptied folders:** `guard::remove_emptied_folder`
- **Starts from:** the end of each file task, renamed or copied.
- **Can touch:** the moved file's old folders, deepest first.
- **Held by:** `remove_dir` removes only an empty folder. The first that is not empty stops it.

### Bowerbird's temporary files in a media path

**Probe:** `placement::probe`
- **Starts from:** `serve` in active at startup, on a library config change, and every ten minutes while a media path fails or is read-only. Never in shadow.
- **Can touch:** `.bowerbird-probe-<process start>-<n>` in the media path.
- **Held by:** created with `create_new`, removed through `confined`. A crash's leftovers are removed only by that exact shape, and never one of this process's own. On a read-only mount the first write fails.

**A placing file:** `DestinationPath::placing_path`, `.<name>.bowerbird-<job id>`, and `Engine::remove_placing_leftovers`
- **Starts from:** each placement, which first removes one the same job left there. Also the job worker's start, before it places anything, for what a crash left.
- **Can touch:** that file, or the paths in table `placing`.
- **Held by:** `confined` to the file's folder. Only a file, not a folder, whose name is exactly the recorded id's placing name ([why it is recorded first](#a-placing-file-is-named-for-its-job-and-recorded-before-it-is-written)). One on a disk that does not answer stays recorded for the next start.

### Bowerbird's own folders

| Path | Starts from | Can touch | Held by |
|---|---|---|---|
| **Caches:** `FileCache` `put`, `remove`, `sweep`, `clear` | every cached fetch, and the worker's sweep | files in the cache folder | `confined`; only names the cache gives (64 hex digits, `.tmp-`), so a cache set to any other folder deletes nothing there |
| **Config writes:** `write_whole` | a start, `settings_save` | `<config>/<name>.yaml` | nine fixed names; a temporary `.<name>.yaml.tmp`, mode 600, synced, renamed by `confined` |
| **Secrets:** `Secrets::set`, `set_blocking`, `delete` | `settings_save` (it deletes those it leaves unnamed), `secret_remove`, `bowerbird secret`, the signing key's first start | `<config>/secrets/<name>.sealed` | names in `[a-z0-9._-]`; a temporary `.<name>.sealed.<random>.tmp`, `create_new`, mode 600, synced, renamed |
| **The key:** `Secrets::open` | any start with no key, an empty key folder and no `.sealed` file | `<key>/key` | `create_new`, mode 600; never while a secret exists |

## When a disk is not mounted

A media path that is not loaded is a mistake, never a deletion. Until it is back, Bowerbird changes nothing there and downloads nothing new for it. [One rule](#one-rule-read-from-the-disk-says-a-media-path-is-loaded-for-the-scan-the-guard-and-starting-a-download) decides it, and this is what it gives:

| The media path | Is |
|---|---|
| Its folder is missing or does not read | not loaded |
| Its disk gives no answer in 30 seconds, asked before a file is placed or a download starts | not loaded |
| One media file recorded there is on the disk | loaded |
| None of them is, whatever else is in the folder | not loaded |
| None of them is, but a scan finds one under a new name, or a newer file recorded there for the same film or episode | loaded |
| Its folder reads, and nothing is recorded there yet | loaded |
| Some of its files were deleted by hand | loaded: a scan marks them gone |
| All of its files were deleted by hand | not loaded, until a person answers The files are really gone |

**How old an answer may be:**

| Asked | An earlier answer counts for |
|---|---|
| By a scan, before it marks a file gone | nothing: it reads the disk |
| Before a file is copied in | 30 seconds |
| Right before that file takes its final name | nothing: it reads the disk |
| Before a file is deleted, replaced or moved | 30 seconds |
| Before a download starts, for a feed, a search, an upgrade, a person or an agent | 1 hour, so a download can still start within an hour of the last look |

**While it is not loaded:**

- Its files are never written, moved, replaced, deleted or marked gone. Its films and shows stay in the library. Their files read not found, unless the folder is there but does not read.
- A release in a feed is not taken, and its film or show is marked `search_again`. A search a person or an agent asks for answers `not_loaded` and searches nothing. A request reads Not loaded.
- A download already running finishes and waits in the client. It keeps seeding, and is neither failed nor refused.
- One warning, Media path not loaded, names the path. It is raised by whichever first finds the disk gone: Bowerbird's start, a scan, placing a file or starting a download. It offers The files are really gone when the folder reads, else Scan.
- The other media paths work as usual.

**When the disk is back:**

1. A scan finds a recorded file: when Bowerbird starts, when `library_scan` is due (every 6 hours by default), or when a person or an agent asks. Only a scan closes the warning and lets a download start there again.
2. Each download that waited is placed, and files there can be deleted and replaced again.
3. The next `search_again` run searches for each film or show marked. It runs once a day by default, and no sooner than an hour after Bowerbird starts. The mark goes once every tracker asked has answered.

**How often the disk is read for this:**

| When | What is read |
|---|---|
| At a start | in active, one recorded file, and a test that the folder can be written; in shadow, nothing |
| Loaded, and nothing asks | nothing |
| Loaded, and something asks | the recorded file found last; if it is gone, the others until one is found |
| Not loaded | nothing until the next scan, except before a file is placed, deleted, replaced or moved on any media path |
| A scan | the whole media path |

## Deleting the old file

### Retire checks in the transaction, deletes after the commit
**Chose:** `guard::clear` runs in the transaction that records the new file, before the old row is marked. The file is deleted once that commits, before the store's lock is let go, and only if its version and resolved folder are unchanged.
**Over:** deleting inside the transaction.
**Because:** a crash after the commit leaves the old file on disk with its row replaced, so at least one file is always there. The next scan adopts it as a new file beside the upgrade's, as it does a file the guard keeps because another row of the title shares it. A crash before the commit runs `place` again, which finds its own file at the destination.
**Revisit if:** old files are seen left behind in practice.

### An upgrade takes only the files it was judged against
**Chose:** Place keeps the id and version of each file the parts hold (`guard::JudgedFiles`), in the read that gives what the new file is judged by. A row whose file is not its recorded size is left out: the record tells of other bytes. Only those files are deleted or replaced. Another one under its own name leaves its part and is listed beside the new file, as a second copy is. One under the new file's name fails the step.
**Over:** deleting every other live file of the part; stopping scans while a file is placed; judging again before the delete.
**Because:** a copy takes minutes, and a scan meanwhile takes in what a person put there: a 1080p download then deleted a person's 2160p film. A row left live would be deleted by the next upgrade, which weighs only the newest.
**Revisit if:** people are seen to settle the same duplicates again and again.

### The same file means the same version
**Chose:** what may be deleted or replaced is known by device, inode, size and modified time (`guard::Version`). Which rows and folders are one file stays with device and inode (`guard::Identity`).
**Over:** the inode alone; a hash.
**Because:** `cp` over a file keeps its inode, and so did a new file on ext4 right after the old one was deleted. A folder's size and time change with what is in it. A hash reads the whole film.
**Revisit if:** a filesystem is seen to change a file's modified time by itself: each upgrade there keeps both files.

### An old file goes only once the disk confirmed the new one
**Chose:** for a move, after a copy is renamed out of its move folder, `guard::confirm` syncs the file and every folder from it up to the media path. Only then is the file recorded in its new place, and the old one deleted. An error keeps the old file, and the task names it. A task run again after a restart confirms too.

An upgrade does the same with each file it placed, or found placed before a restart. A part with an unconfirmed file [keeps both files](#a-refusal-keeps-both-files). So does one whose old file another episode shares: that file would go with the other episode. Where the new file takes the old one's name, `guard::replace` syncs it before the rename, as a hard link of a download may not be written yet. The folder needs no sync there: until it is written, the name holds the old file.

`disk::sync` asks for a plain `fsync`, which must succeed. On a Mac it then asks for the full sync too, which also empties the drive's own cache. A mount that refuses the full one has given all it can; only an I/O error from it counts. A Mac's SMB mount refuses it for every folder, and for files too unless the server offers Time Machine. Linux SMB and NFS mounts, and a Mac's NFS mount, answer every sync.
**Over:** syncing without looking at the answer; a start that looks for a last copy in a move folder before it removes the folder.
**Because:** two disks write at their own times. After a power cut the delete could be on one disk and the rename not on the other. The only copy was then in the move folder, which the start removes. An upgrade's download is most often still there, but its client may have removed it, and the library would have lost the film all the same.
**Revisit if:** a disk that never confirms a folder is seen: each move or upgrade on it keeps the old file.

### The same file is found by inode, among rows of the same name or part
**Chose:** before deleting, every live row whose file name matches, ignoring ASCII case, is stat'ed, and every live row of the same part. One with the same inode of another title refuses the delete; one of the same title keeps the file.
**Over:** comparing paths; stat'ing every row.
**Because:** a path misses a media path inside another, a symlinked folder, and a case-insensitive filesystem, where the old row's name can be the new file. Every row would cost a stat per media file per upgrade. Which spellings are one file is the filesystem's to say: a Mac disk takes `É` and `é` for one name, so a part's rows are compared by inode alone. A hardlink of another part's file under another name is missed, which is harmless: deleting one link keeps the data.
**Revisit if:** two parts are seen to hold one file under names that differ by more than ASCII case.

### A refusal keeps both files
**Chose:** the refused row stays live beside the new one, and a `guard` step says why.
**Over:** skipping the deletion quietly; failing the job.
**Because:** nobody sees a skipped check, and failing would throw away a good placement. Two live rows are what a person sees and settles.
**Revisit if:** refusals are common enough to want an answer on a warning.

### Only a file itself is deleted or replaced
**Chose:** a symlink, a folder or anything not a regular file is refused. So is a path with `..`, or one that resolves outside its media path.
**Over:** removing a symlink as a link.
**Because:** a link in the library is a person's arrangement; Bowerbird did not make it.
**Revisit if:** people keep libraries of links on purpose.

## Removing a title

### The apply of a removal or a Keep this carries what its plan showed
**Chose:** the apply passes back the plan's `deletes_files`. Without it, or when deleting changed since, it refuses and removes nothing. `title_delete` and `task_add` both hold to this.
**Over:** reading the setting again at apply and trusting it; taking an apply that leaves the value out.
**Because:** a setting saved between the two would delete what the person was told stays.
**Revisit if:** a file recorded between plan and apply gets deleted unseen.

### Removing a title deletes its media files and nothing else
**Chose:** subtitles, artwork, `.nfo` files, other videos and the folder stay.
**Over:** deleting the folder, or what sits beside the film by name.
**Because:** Bowerbird places only videos and cannot prove the rest belongs to the film. A person clears a folder in a second, but nobody gets a deleted one back.
**Revisit if:** Bowerbird starts placing subtitles or artwork itself.

## Placing without losing a file

### Placing never replaces, except the old file under the same name, in one rename
**Chose:** a rename that fails on an existing name (`RENAME_NOREPLACE`, macOS `RENAME_EXCL`), else a hard link then an unlink. Where neither works, as on exFAT on macOS, an empty file takes the name first, which fails on an existing one, and the new file is renamed over it while it is still empty. An upgrade under the old file's name writes the placing file, and the guard syncs it, checks the old file's version and renames the new one over it.
**Over:** deleting the old file, then naming the new one; renaming the old one aside first.
**Because:** a rename replaces in one step, so the name holds the old file or the whole new one. A failed copy, sync or rename, or a crash at any point, keeps the old file. Deleting first lost both files when the rename after it failed. A file a person put or rewrote there after the check is another version and is kept. Between the check and the rename a person's file could still be replaced; `guard::delete` has the same short gap, and so has the empty file. A crash between making it and the rename leaves it there: it is kept, and the next placement says the name is taken.
**Revisit if:** that gap matters: an exchange rename (`RENAME_EXCHANGE`, macOS `RENAME_SWAP`), then a check of what came out, closes it.

### Move to has no fallback where the filesystem has no rename that refuses to replace
**Chose:** the task fails with one fixed line (`NO_SAFE_MOVE`), and the file stays whole where it was. The probe tries the same rename on its own file, so a media path's check says it before a move is asked for.
**Over:** the two ways placing has: a hard link then an unlink, or an empty file that takes the name first.
**Because:** a move renames the only copy, and placing has the download to place from again. A crash between a link and its unlink leaves the file in both media paths. A crash after the empty file leaves the name taken in the new one, and a person's file written there at that moment is replaced. A move is a choice and can be made by hand; a placement cannot wait for one.
**Revisit if:** people keep media paths on such disks, as exFAT on macOS, and ask for Move to there.

### A film's pieces replace the old pieces all or none
**Chose:** each new piece under an old piece's name waits under its placing name. Once every piece is placed, every old piece is checked, then each is renamed over. When an old piece is missing or changed, none is renamed and the waiting files are removed.
**Over:** replacing each piece as it is placed; placing into a folder aside and swapping folders.
**Because:** a piece that failed after the first was renamed over left half the new film over half the old one, with no copy of the old first piece. The placing name is recorded before it is written, so a crash's waiting pieces are removed at start like any placing file. The folder holds subtitles and a person's other files, so it is never swapped.
**Revisit if:** a rename after the checks fails in practice: the pieces before it are already replaced.

### A placing file is named for its job and recorded before it is written
**Chose:** `.<name>.bowerbird-<job id>` beside the destination, with its path in table `placing` before a byte is written. The worker removes recorded ones at start, and a job placing again removes its own.
**Over:** the process id in the name, removed when the pid is not this process's.
**Because:** in a container Bowerbird is always pid 1, so a pid proves nothing. A job id is unique to this database, and the record says where to look without walking every media path.
**Revisit if:** two Bowerbird processes ever share one database.

### A leftover at the destination is ours by inode, or by size and its first and last MiB
**Chose:** that check, before anything else at the destination. Such a file is taken as placed, and nothing is copied again.
**Over:** hashing every byte; refusing any file there.
**Because:** a hash reads a whole film for a case only a restart leaves. Refusing would leave a cut-short placement needing help forever.
**Revisit if:** two different files ever match that way.

## Files outside, links and mounts

### A symlink is never followed out of its root
**Chose:** a download's files, a scan, an adopt, an import and library doctor refuse a path that `confined::leads_outside` its root once both are resolved.
- A download's root is its own top folder or file, not the save path. The placer asks again right before each link, copy or move, since a download is listed long before.
- The scan lists such an entry as `leads_outside`. A recorded file behind one is still there, never gone.

**Over:** refusing every symlink; following them all.
**Because:** a root is often a link a person set up, and links inside it are harmless. One leading out would bring in files nobody put there.
**Revisit if:** people keep libraries of links to other disks on purpose.

### A download's files are deleted only when provably outside the library
**Chose:** `Delete` only when every media path and every file resolves here, and no file's resolved folders are a media path's folder by device and inode. Anything else keeps the files. A file hardlinked into the library is deleted all the same. An unfinished file counts under the name the client gives it, `.part` or `.!qB` added. A file not there is passed over when another of the download's is: the client has not begun it. When none is there and the client has not a byte, it is still told `Keep`, but the step names no kept file.
**Over:** comparing resolved paths as text and passing over what does not resolve.
**Because:** an unmapped save path, an unmounted media path or a bind mount made the old check say "not in the library" about library files. A kept download costs disk that a person clears; a hardlink's other link keeps the data.
**Revisit if:** a client names unfinished files another way. Or someone mounts a subfolder of a media path a second time as the downloads folder: its files share no folder inode with the media path, so this check misses it, as `OwnFolders` does.

### Which overlaps are refused
**Chose:**

| Pair | Decision | Why |
|---|---|---|
| A media path and the secrets, cache or key folder, or the database, either inside the other | refused | a scan would adopt their files, and clearing a cache would delete library files |
| A media path that holds the config folder | refused | it holds the config files, and most of the above |
| A media path inside the config folder, beside those folders | allowed | in the config folder itself, Bowerbird changes only files of its own, each by name |
| A media path inside or equal to another media path | refused | the outer one's scan adopts the inner's files a second time, under another path |
| a media path's `download_folder` and a media path, either inside the other | refused at `settings_save` | a person learns at the save, not when a download fails |

- **A download folder before and after the save:** `media_path_check` says it before the save. One already in the files raises a `save_path_overlap` warning. Each download is still refused at `process`.
- **How paths are compared:** after resolving symlinks, by device and inode where the outer folder exists, so another spelling on a case-insensitive filesystem or a bind mount counts. A folder not created yet is compared by name, ignoring ASCII case.

**Over:** checking only at load; comparing paths as text; refusing the save path at load, which would stop a start over a folder the disk moved.
**Because:** config is checked when it changes, but a symlink can be repointed any time, and text misses a case-insensitive spelling of the same folder.
**Revisit if:** people need nested media paths, such as one per kind under a whole-disk media path.

### One rule, read from the disk, says a media path is loaded: for the scan, the guard and starting a download
**Chose:** a media path is loaded when its folder lists and one media file recorded there is on disk (`absent.rs`). With nothing recorded, the folder alone decides. The file found last is tried first, so a healthy media path costs one existence check. The answer (`Looks`) stands 30 seconds, and an hour for starting a download. The placer asks again right before the final name, whatever the last answer was. [When a disk is not mounted](#when-a-disk-is-not-mounted) gives each case.
**Over:** an empty folder as the only sign; a share of files that may be missing; a marker file in the media path; the filesystem's id.
**Because:** one stray file in a bare mount point made the folder read as not empty, and a new file was then written under the mount. A share refuses deletions a person meant. A person may delete a marker file, and a network or union mount gives no steady id. The recorded files are facts Bowerbird already has. Every new media path starts empty and has nothing to lose.
**Revisit if:** a union filesystem loses one branch and its files read gone while another branch still holds one.

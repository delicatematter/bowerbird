# File safety

A library may have no backup. Every way Bowerbird deletes, overwrites or renames a file is below, with what keeps it to the file it means. Clippy refuses the std and tokio `remove_file`, `remove_dir`, `remove_dir_all`, `rename`, `copy` and `hard_link` everywhere else (`clippy.toml`); `crates/bowerbird/tests/guarded_removals.rs` keeps the `#[allow]`s to the modules named here and to tests.

## Every path

| Path | Reached from | Can touch | What confines it | Test |
|---|---|---|---|---|
| Retire on upgrade: `job::apply` → `guard::clear`, then `guard::delete` after the commit | Place of a Job whose Title has a Profile, never in shadow mode | the Part's other live media files | the Guard, in `apply`'s transaction, before the row is marked; `delete` checks the inode and folder again | `engine/tests/file_safety.rs`, all but the last two; `flow.rs` `an_upgrade_beside_a_second_film_leaves_it_and_warns` |
| Placing: `Placer::place` gives its placing file the destination's name by a rename that refuses to replace (`renameat2` `RENAME_NOREPLACE`, macOS `RENAME_EXCL`), else a hard link and an unlink | Place of every Job; `place_file` | nothing: a file at the destination fails the step | `guard::overwrite` first: nothing there, or this placement's own left by a restart (nothing placed); a file that came after the check is kept and is a `guard` Step | `placer` `a_file_already_at_the_destination_is_never_replaced`, `without_a_noreplace_rename_it_links_and_still_never_replaces`, `with_neither_nothing_is_placed`; `a_file_put_at_the_destination_after_the_check_is_kept`, `a_placement_cut_short_finishes_and_a_strangers_file_is_kept` |
| Retire under the same name: `guard::overwrite` → `Overwrite::Retire`, `guard::delete` in the Placer's `retire` | Place of a Job whose new file takes the Parts' own file's name | that file | the Guard, as `overwrite` above, then `delete` checks the inode and folder again; the Parts go `processing` before, and the rows are marked gone if the new file is then not placed | `an_upgrade_under_the_same_name_retires_the_old_file_first`, `an_upgrade_under_the_same_name_finishes_after_a_crash_at_each_point` |
| Removing a Title: `Engine::remove_title` → `guard::clear`, `guard::delete` | `title_remove` with `engine.delete_removed_files` on | the Title's live media files | the Guard; a refused file stays on disk and is named in `kept` (plan too), and the Title is removed all the same | `removing_a_title_deletes_its_videos_and_nothing_else`, `a_file_known_under_two_titles_is_never_deleted` |
| The download client deletes a Download with its data: `Engine::remove_download` → `DownloadClient::remove` | a cancel, a refused Release (a stalled or failed Download too), `downloads.after_placing: remove` and its ratio and days | the Download's files, wherever the client saved them | Fetch claims only Downloads in Bowerbird's category; `Delete` only when the client names the files and none lies in a Root, else `Keep`; Process places nothing from a Download inside a Root | `a_download_saved_inside_the_library_is_neither_placed_nor_deleted`; `stubs_flow` `a_placed_download_is_removed_when_set_to_remove` |
| A Job's Workspace: `remove_workspace` → `confined::remove_dir_all` | the start of Process (what a cut-short run left) and the end of Process and Place | `engine.workspace_dir/<job id>` | `confined`: strictly inside `workspace_dir`, resolved | `core/src/confined.rs` tests |
| Unpack: `confined::remove_file` of a nested archive; `File::create` of each member | the Unpack Processor | files in the Workspace | member names sanitized by the archive readers; a Workspace never hardlinks (`workspace_methods`), so truncating one never reaches a seeding file | `process/src/unpack.rs` tests |
| Probe: `placement::probe` | `serve` at startup, on a Library Config change, every ten minutes while a Root fails or is read-only | `.bowerbird-probe-<pid>-<n>` in the Root | created with `create_new`; removed through `confined`; a crash's leftovers removed only by that exact shape; nothing written on a read-only mount | `placer` `a_probe_leaves_nothing_and_always_copies`, `a_probe_removes_only_its_own_leftovers`; `stubs_flow` `in_shadow_mode_with_no_live_want_nothing_under_a_root_changes` |
| A placement's placing file: `DestinationPath::placing_path`, `.<name>.bowerbird-<job id>` | each Placement, `place_file`'s under a fresh job id; the Placer first removes one of the same Job left there | that file | `confined` to the destination's folder; the name holds the Job's id, unique to this database, and the Job placing now is the only one using it | `placer` `placing_again_replaces_only_its_own_leftover`; `file_safety.rs` `a_restart_removes_what_a_crash_left_while_placing_and_nothing_else` |
| Placing files a crash left: `Engine::remove_placing_leftovers` | the Job worker's start, before it places anything | paths in table `placing` | `confined` to the file's folder; only a file (not a folder) whose name is the recorded id's placing name; the row is written before the file and dropped once it is gone | `a_restart_removes_what_a_crash_left_while_placing_and_nothing_else`, `a_place_file_leftover_is_removed_at_restart` |
| Backups: `Backups::remove`, `write` | `backup_remove`, retention, `backup_create` | folders in `backups.dir` named like a Backup | `confined`; only names `list` returns | `store/src/backup.rs` tests |
| Caches: `FileCache` `put`, `remove`, `sweep`, `clear` | every cached fetch, and the worker's sweep | files in the cache folder | `confined`; only names the cache gives (64 hex digits, `.tmp-`), so a cache set to any other folder deletes nothing there | `cache/src/file_cache.rs` tests |
| Config writes: `write_atomically`, item removal | `config_apply` | `<config>/<kind>/<id>.yaml` | `confined`; ids are validated names | `config/src/config.rs` tests |
| The qBittorrent Stub deleting its payload | stubs only, not the product | the Stub's own files | | |

Every row above assumes Roots stay apart from Bowerbird's own folders and from each other (`OwnFolders`): Config refuses an overlap at load and at `config_plan`, and a scan or placement refuses a Root that has come to overlap since, through a symlink. `root_list` gives the reason in `refused`, cause `overlap`.

Bowerbird removes no folder under a Root, and never calls `remove_dir_all` there. It creates a Root's folder only for a Root that never held a file. Every `stubs_flow` scenario starts with bystander files in each Root, some beside where films go, and checks their bytes when it ends.

### Retire checks in the transaction, deletes after the commit
**Chose:** `guard::clear` runs in the transaction that records the new file, before the old row is marked; the file is deleted once that commits, and only if its inode and resolved folder are unchanged.
**Over:** deleting inside the transaction.
**Because:** a crash after the commit leaves the old file on disk with its row replaced, never neither file. A crash before the commit reruns Place, which finds its own file at the destination.
**Revisit if:** orphaned old files show up in practice; a scan could list replaced rows still on disk.

### The same file is found by inode, among rows of the same name
**Chose:** before deleting, every live row whose file name matches ignoring ASCII case is stat'ed; one with the same inode of another Title refuses, of the same Title keeps the file.
**Over:** comparing paths; stat'ing every row.
**Because:** a path misses a Root inside another Root, a symlinked folder and a case-insensitive filesystem, where the old row's name can be the new file. Every row costs a stat per media file per upgrade. A hardlink under another name is missed, which is harmless: deleting one link keeps the data.
**Revisit if:** non-ASCII names differing only by case turn up.

### A refusal keeps both files and asks a person
**Chose:** the refused row stays live beside the new one, a `guard` Step says why, and the Part goes `needs_help`.
**Over:** skipping the deletion quietly, or failing the Job.
**Because:** a skipped check is invisible, and failing would throw away a good placement. Two live rows are what a person sees and settles.
**Revisit if:** refusals are common enough to want an answer on a Warning.

### Only a file itself is deleted or replaced
**Chose:** a symlink, a folder or anything not a regular file is refused, and so is a path with `..` or one that resolves outside its Root.
**Over:** removing a symlink as a link.
**Because:** a link in the Library is a person's arrangement; Bowerbird did not make it.
**Revisit if:** people keep Libraries of links on purpose.

### Removing a Title deletes its media files and nothing else
**Chose:** subtitles, artwork, `.nfo` files, other videos and the folder stay.
**Over:** deleting the folder, or what sits beside the film by name.
**Because:** Bowerbird places only videos and cannot prove the rest belongs to the film; a person clears a folder in a second, but nobody gets a deleted one back.
**Revisit if:** Bowerbird starts placing subtitles or artwork itself.

### A leftover at the destination is ours by inode, or by size and its first and last MiB
**Chose:** that check, before anything else at the destination; such a file is taken as placed, and nothing is copied again.
**Over:** hashing every byte; refusing any file there.
**Because:** a hash reads a whole film for a case only a restart leaves; refusing would leave a cut-short placement needing help forever.
**Revisit if:** two different files ever match that way.

### Which overlaps are refused
**Chose:**

| Pair | Decision | Why |
|---|---|---|
| A Root and `config.dir`, `engine.workspace_dir`, `backups.dir`, `cache.dir` or `store.path`, either inside the other | refused | a scan would adopt Workspace files, and clearing a Workspace or pruning a backup would delete Library files |
| A Root that holds `paths.data_dir` | refused | it holds all of the above |
| A Root inside `paths.data_dir`, beside those folders | allowed | nothing removes anything in the Data dir itself, only in the folders checked above |
| A Root inside or equal to another Root | refused | the outer Root's scan adopts the inner's files a second time, under another path |
| A Download's save path inside a Root | not checked at load; each Download is refused at Process | `qbittorrent.save_path` is in qBittorrent's paths and a category can override it; the files the client names, mapped, are what can be checked |

Paths are compared after resolving symlinks, by device and inode where the outer folder exists, so another spelling on a case-insensitive filesystem or a bind mount counts; a folder not created yet is compared by name, ignoring ASCII case.
**Over:** checking only at load; comparing paths as text.
**Because:** Config is checked when it changes, but a symlink can be repointed any time; and text misses a case-insensitive spelling of the same folder.
**Revisit if:** a person needs nested Roots, e.g. one Root per Kind under a whole-disk Root.

### A placing file is named for its Job and recorded before it is written
**Chose:** `.<name>.bowerbird-<job id>` beside the destination, its path in table `placing` before a byte is written; the worker removes recorded ones at start, and a Job placing again removes its own.
**Over:** the process id in the name, removed when the pid is not this process's.
**Because:** in a container Bowerbird is always pid 1, so a pid proves nothing; a job id is unique to this database, and the record says where to look without walking every Root.
**Revisit if:** two Bowerbird processes ever share one database.

### Placing never replaces; the old file under the same name goes just before
**Chose:** a rename that fails on an existing name, else a hard link then unlink; neither works, the step fails. An upgrade under the old file's name marks the Parts `processing`, writes the placing file, deletes the old file through the Guard, then names the new one.
**Over:** renaming over the old file; renaming it aside first.
**Because:** a replacing rename deletes whatever came there after the check. The old file goes only once the new one is whole, so a failed copy keeps it. A crash between leaves no file under a live row, but the Part is not `available` and the rerun of Place finds the name free; a crash after the rename finds its own copy and places nothing.
**Revisit if:** a filesystem in use has neither (some FUSE and SMB mounts): an exchange rename (`RENAME_EXCHANGE`) would do it.

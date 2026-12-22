# File safety

A library may have no backup. Every way Bowerbird deletes, overwrites or renames a file is below, with what keeps it to the file it means. Clippy refuses the std and tokio `remove_file`, `remove_dir`, `remove_dir_all`, `rename`, `copy` and `hard_link` everywhere else (`clippy.toml`); `crates/bowerbird/tests/source_rules.rs` keeps the `#[allow]`s to the modules named here and to tests.

This page is about touching the wrong path. Placing the wrong film or episode over a right one is [the wrong file](../wrong-file.md).

## Every path

| Path | Reached from | Can touch | What confines it | Test |
|---|---|---|---|---|
| Retire on upgrade: `job::apply` → `guard::clear`, then `guard::delete` after the commit | Place of a Job whose Title has a Profile | the Part's other live media files; never a video a scan listed beside a held one (#1480), nor old pieces put back beside new ones (#1675) | the Guard, in `apply`'s transaction, before the row is marked; `delete` checks the inode and folder again | `engine/tests/file_safety.rs` `an_upgrade_deletes_the_parts_own_file_and_nothing_beside_it`, `a_media_path_reached_through_a_symlink_is_upgraded_in_place`, `a_file_symlinked_into_the_media_path_is_left_and_the_part_needs_help`, `a_folder_renamed_since_the_scan_loses_nothing`, `a_name_differing_only_by_case_keeps_the_new_file`, `a_video_dropped_beside_a_held_film_survives_its_upgrade`, `a_video_dropped_beside_a_held_episode_survives_its_upgrade`, `old_pieces_put_back_beside_new_pieces_survive_an_upgrade`; `flow.rs` `an_upgrade_beside_a_second_film_leaves_it_and_warns` |
| Placing: `Placer::place` gives its placing file the destination's name, where nothing is retired, by a rename that refuses to replace (`renameat2` `RENAME_NOREPLACE`, macOS `RENAME_EXCL`), else a hard link and an unlink | Place of every Job | nothing: a file at the destination fails the step | `guard::overwrite` first: nothing there, or this placement's own left by a restart (nothing placed); a file that came after the check is kept and is a `guard` Step | `placer` `a_file_already_at_the_destination_is_never_replaced`, `without_a_noreplace_rename_it_links_and_still_never_replaces`, `with_neither_nothing_is_placed`; `a_file_put_at_the_destination_after_the_check_is_kept`, `a_placement_cut_short_finishes_and_a_strangers_file_is_kept`, `nothing_is_placed_in_an_absent_media_path` |
| Replace under the same name: `guard::overwrite` → `Overwrite::Retire`, `guard::replace` in the Placer's `retire` | Place of a Job whose new file takes the Parts' own file's name | that file | the Guard, as `overwrite` above, then `replace` checks the inode and folder again and renames the whole new file over it | `placer` `a_failed_upgrade_under_the_same_name_keeps_the_held_file`; `an_upgrade_under_the_same_name_replaces_the_old_file`, `an_upgrade_under_the_same_name_whose_rename_fails_keeps_the_old_file`, `an_upgrade_under_the_same_name_finishes_after_a_crash_at_each_point` |
| Replace a film's pieces under their names: `Engine::replace_pieces` → `guard::replace_all` | Place of a Job whose new pieces take the old pieces' names | those pieces | each new piece waits under its placing name until every piece is placed; then every old piece is checked as `replace` does before any is renamed over | `pieces.rs` `an_upgrade_in_pieces_under_the_same_names_replaces_both`, `a_piece_that_fails_to_place_leaves_every_old_piece`, `a_piece_changed_since_the_check_leaves_every_old_piece` |
| Removing a Title: `Engine::remove_title` → `guard::clear`, `guard::delete` | `title_remove` or a removal Task, unless `storage.delete_files_of_removed_titles` is off (on by default) | the Title's live media files | refused in Shadow, plan too; an absent Media path of its files refuses the whole removal, plan too (#1084, #1112); then the Guard: a refused file stays on disk and is named in `kept` (plan too), and the Title is removed all the same; an apply carrying its plan's `deletes_files` refuses, removing nothing, when deleting changed since | `removing_a_title_deletes_its_videos_and_nothing_else`, `an_apply_refuses_when_deleting_changed_since_its_plan`, `a_file_known_under_two_titles_is_never_deleted`, `removing_a_title_deletes_nothing_in_a_media_path_that_now_overlaps_an_own_folder`, `removing_a_title_follows_no_symlink_out_of_the_media_path`, `removing_a_title_from_an_absent_media_path_is_refused`, `in_shadow_a_removal_that_deletes_files_is_refused` |
| Deleting a season not wanted: `Engine::save_title` → `clear_files` → `guard::clear`, `guard::delete` | `title_save` naming the season | the live media files of its episodes, but one that also holds an episode of a season that stays | refused in Shadow, for a season still wanted, and while a Media path of its files is absent, plan too; then the Guard: a refused file stays on disk and is named in `kept` | `title_save.rs` `deleting_a_season_deletes_its_files_only_and_keeps_a_file_another_season_shares`, `a_season_still_wanted_is_not_deleted`, `in_shadow_a_save_refuses_a_move_and_a_deletion` |
| Keep this on a duplicate: `Engine::keep_file` → `doctor::keep` → `guard::clear` for a held file, `guard::clear_unrecorded` for a second video; `guard::delete` after the commit | a `file.keep` Task (#3078), unless `storage.delete_files_of_removed_titles` is off: then the dropped file stays and its path is ignored | the dropped files: the other file of the same film or episode | refused in Shadow while deleting; the kept file must be on disk, not empty, and not one of the dropped files by device and inode; every dropped held file must be at the kept file's film or episode, of its Title or a known duplicate Title; a second video must be listed beside it; a refused file refuses the whole keep, changing nothing; a second video is deleted only while no live row holds that file | `library_doctor.rs` `keeping_the_held_film_drops_the_second_video`, `keeping_the_second_video_makes_it_the_films_file`, `keeping_one_side_of_a_not_merged_pair_removes_the_other`, `a_keep_that_could_lose_the_film_is_refused_and_changes_nothing` |
| The download client deletes a Download with its data: `Engine::remove_download` → `DownloadClient::remove` | a cancel, a refused Release (a stalled or failed Download too), a placed one its Tracker's `seeding` removes | the Download's files, wherever the client saved them | Fetch claims only Downloads in Bowerbird's category; `Delete` only when `guard::keep_files` passes, else `Keep` and the step says why; the client's file names may not hold `..` or be absolute; Process places nothing from a Download inside a Media path | `a_download_saved_inside_the_library_is_neither_placed_nor_deleted`, `a_download_whose_files_bowerbird_cannot_see_keeps_them`; `guard` and `qbittorrent` unit tests |
| A Job's Unpack folder: `remove_unpack_folder`, `Engine::remove_unpack_folders` → `confined::remove_dir_all` | before a Processor runs (what a cut-short run left), the end of Process and Place, and the Job worker's start | `.bowerbird-unpack-<job id>` at a Media path's root | `confined`: strictly inside the Media path, resolved, a symlink removed as a link; only that exact name, which holds a Job id; nothing in it is a media file until Place moves it out | `file_safety.rs` `a_failed_unpack_leaves_nothing_behind`, `an_unpack_cut_short_is_cleared_and_the_next_run_places`; `engine.rs` `an_unpack_folder_is_known_by_its_name` |
| Unpack: `confined::remove_file` of a nested archive; `File::create` of each member | the Unpack Processor | files in the Unpack folder | member names sanitized by the archive readers; the Download's files are only opened for reading | `process/src/unpack.rs` tests; `an_unpacked_video_is_moved_into_the_library_and_the_download_is_untouched` |
| Moving an unpacked file: `PlacementMethod::Move`, a rename onto the placing file | Place of a file made in the Unpack folder, never a Download's | that file | the engine offers `move` only for a path below the Job's Unpack folder; no preset or probe has it | `placer` `a_move_is_a_rename_onto_the_destination`; `an_unpacked_video_is_moved_into_the_library_and_the_download_is_untouched` |
| Move to on one filesystem: `Engine::move_file` → `guard::move_file` | a move Task, one per file, queued by `title_move` or `task_add`; never in Shadow | that one file, renamed | the Guard locates both ends; the rename refuses to replace (`RENAME_NOREPLACE`), so links and inodes stay; the Task fails when the destination holds a file it did not put there, or the file's identity changed since it was queued; refused at queuing when the folder holds another Title's file or the destination has the folder name and this move did not fill it | `moving.rs` `a_move_on_one_filesystem_renames_the_folder_and_keeps_its_hard_links`, `a_destination_holding_the_folder_name_refuses_a_move`, `a_folder_holding_another_titles_file_refuses_a_move`; `tasks.rs` `the_third_files_task_failing_leaves_it_whole_and_the_rest_move`; `a_start_that_finds_a_strangers_file_ends_the_move_failed` |
| Move to across filesystems: the Placer copies the file into `.bowerbird-move-<task id>` at the destination root, then `guard::move_file` out of it | a move Task | that staging folder, removed through `confined` on any failure, a byte mismatch, a copy that wrote no byte for 10 minutes, or the start after a crash | the copy is read back byte for byte before anything old is touched; only that exact name, which holds a Task id | `a_copy_that_differs_deletes_nothing_and_removes_the_copy`, `a_copy_cut_short_by_a_restart_deletes_nothing_and_the_title_stays`, `a_restart_during_the_third_files_copy_leaves_it_whole_and_the_move_finishes`, `a_move_whose_copy_moves_no_byte_for_10_minutes_fails_and_then_the_next_runs` |
| Deleting a moved file's old copy: `guard::clear_copied`, `guard::delete` | the end of a copying file Task, or that Task run again after a restart | the old file | it still has the identity recorded when it was queued and no live row holds it | `a_move_to_another_filesystem_copies_checks_and_deletes_the_old_files`, `a_start_after_a_copy_was_renamed_into_place_deletes_the_old_file` |
| Removing a moved Title's emptied folders: `guard::remove_emptied_folder` | the end of each file Task, renamed or copied | the moved file's old folders, deepest first | `remove_dir` removes only an empty folder; the first that is not empty stops it | `a_move_of_five_files_queues_five_tasks_that_run_in_order`, `the_third_files_task_failing_leaves_it_whole_and_the_rest_move` |
| Probe: `placement::probe` | `serve` in Active at startup, on a Library Config change, every ten minutes while a Media path fails or is read-only; never in Shadow | `.bowerbird-probe-<pid>-<n>` in the Media path | created with `create_new`; removed through `confined`; a crash's leftovers removed only by that exact shape; nothing written on a read-only mount | `placer` `a_probe_leaves_nothing_and_always_copies`, `a_probe_removes_only_its_own_leftovers`; `in_shadow_a_read_only_media_path_is_decided_and_nothing_is_written_under_it` |
| A placement's placing file: `DestinationPath::placing_path`, `.<name>.bowerbird-<job id>` | each Placement; the Placer first removes one of the same Job left there | that file | `confined` to the destination's folder; the name holds the Job's id, unique to this database, and the Job placing now is the only one using it | `placer` `placing_again_replaces_only_its_own_leftover`; `file_safety.rs` `a_restart_removes_what_a_crash_left_while_placing_and_nothing_else` |
| Placing files a crash left: `Engine::remove_placing_leftovers` | the Job worker's start, before it places anything | paths in table `placing` | `confined` to the file's folder; only a file (not a folder) whose name is the recorded id's placing name; the row is written before the file and dropped once it is gone | `a_restart_removes_what_a_crash_left_while_placing_and_nothing_else` |
| Caches: `FileCache` `put`, `remove`, `sweep`, `clear` | every cached fetch, and the worker's sweep | files in the cache folder | `confined`; only names the cache gives (64 hex digits, `.tmp-`), so a cache set to any other folder deletes nothing there | `cache/src/file_cache.rs` tests |
| Config writes: `write_atomically`, item removal | `settings_save` | `<config>/<kind>/<id>.yaml` | `confined`; ids are validated names | `config/src/config.rs` tests |
| Secrets: `Secrets::set`, `set_blocking`, `delete` | `settings_save`, `secret_remove`, `bowerbird secret`, the signing key's first start | `<secrets>/<name>.sealed` | names in `[a-z0-9._-]`; a temporary `.<name>.sealed.<random>.tmp`, `create_new`, mode 600, synced, renamed | `bowerbird-secrets` tests |
| The key: `Secrets::open` | any start with no key, an empty key folder and no `.sealed` file | `<key>/key` | `create_new`, mode 600; never while a Secret exists | `tests/start.rs` |

Every row above assumes Media paths stay apart from Bowerbird's own folders and from each other (`OwnFolders`): Config refuses an overlap at load and at `settings_save`, and a scan refuses a Media path that has come to overlap since, through a symlink. `media_path_list` gives the reason in `refused`, cause `overlap`.

Every delete or placement of a media file under a Media path goes through one `Guard`, built from the disk first. It refuses a Media path that now overlaps, and one that is absent, which may be a drive not mounted. A `Cleared` file comes only from `guard::clear` and `guard::overwrite`, which take one, so a new delete site cannot skip the checks (#992).

Bowerbird removes no folder under a Media path but a Job's own Unpack folder, a move Task's own move folder, and an emptied Title folder a Move to left. It creates a Media path's folder only for a Media path that never held a file, and only from the Probe, so never in Shadow.

In Shadow (invariant 7) nothing Shadow starts writes into a Media path; Move to is refused. These writes stay, each for work an Active run left: placing, retiring and the Unpack folder of a download added while Active; the start's removal of a crash's placing files and Unpack folders.

### Retire checks in the transaction, deletes after the commit
**Chose:** `guard::clear` runs in the transaction that records the new file, before the old row is marked; the file is deleted once that commits, before the store's lock is let go, and only if its inode and resolved folder are unchanged.
**Over:** deleting inside the transaction.
**Because:** a crash after the commit leaves the old file on disk with its row replaced, never neither file; the next scan adopts it as a new file beside the upgrade's (#1328). So does a file the guard keeps because another row of the Title shares it. A crash before the commit reruns Place, which finds its own file at the destination.
**Revisit if:** orphaned old files show up in practice.

### The same file is found by inode, among rows of the same name
**Chose:** before deleting, every live row whose file name matches ignoring ASCII case is stat'ed; one with the same inode of another Title refuses, of the same Title keeps the file.
**Over:** comparing paths; stat'ing every row.
**Because:** a path misses a Media path inside another Media path, a symlinked folder and a case-insensitive filesystem, where the old row's name can be the new file. Every row costs a stat per media file per upgrade. A hardlink under another name is missed, which is harmless: deleting one link keeps the data.
**Revisit if:** non-ASCII names differing only by case turn up.

### A refusal keeps both files and asks a person
**Chose:** the refused row stays live beside the new one, a `guard` Step says why, and the Part goes `needs_help`.
**Over:** skipping the deletion quietly, or failing the Job.
**Because:** a skipped check is invisible, and failing would throw away a good placement. Two live rows are what a person sees and settles.
**Revisit if:** refusals are common enough to want an answer on a Warning.

### Only a file itself is deleted or replaced
**Chose:** a symlink, a folder or anything not a regular file is refused, and so is a path with `..` or one that resolves outside its Media path.
**Over:** removing a symlink as a link.
**Because:** a link in the Library is a person's arrangement; Bowerbird did not make it.
**Revisit if:** people keep Libraries of links on purpose.

### A symlink is never followed out of its root
**Chose:** a Download's files, a scan, an adopt, an Import and Library Doctor refuse a path that `confined::leads_outside` its root once both are resolved. A Download's root is its own top folder or file, not the save path; the placer asks again right before each link, copy or move, as a Download is listed long before. The scan lists such an entry as `leads_outside`; a recorded file behind one is still there, never gone.
**Over:** refusing every symlink; following them all.
**Because:** a root is often a link a person set up, and links inside it are harmless, but one leading out would bring in files nobody put there.
**Revisit if:** people keep Libraries of links to other disks on purpose.

### A removal's apply carries what its plan showed
**Chose:** the apply passes back the plan's `deletes_files` and refuses, removing nothing, when deleting changed since.
**Over:** reading the setting again at apply and trusting it.
**Because:** a setting saved between the two would delete what the person was told stays.
**Revisit if:** a file recorded between plan and apply gets deleted unseen.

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

### A Download's files are deleted only when provably outside the Library
**Chose:** `Delete` only when every Media path and every file resolves here and no file's resolved folders are a Media path's folder by device and inode; anything else keeps the files. A file hardlinked into the Library is deleted all the same.
**Over:** comparing resolved paths as text and passing over what does not resolve (#852).
**Because:** a Library may have no backup, and an unmapped save path, an unmounted Media path or a bind mount made the old check say "not in the Library" about Library files. A kept Download costs disk a person clears; a hardlink's other link keeps the data.
**Revisit if:** kept files pile up from Downloads whose files the client lists before writing them; someone mounts a subfolder of a Media path a second time as the downloads folder (its files share no folder inode with the Media path, so the check misses it, as `OwnFolders` does).

### Which overlaps are refused
**Chose:**

| Pair | Decision | Why |
|---|---|---|
| A Media path and the Config, secrets, cache or key folder, or the database, either inside the other | refused | a scan would adopt their files, and clearing a cache would delete Library files |
| A Media path that holds the state folder | refused | it holds most of the above |
| A Media path inside the state folder, beside those folders | allowed | nothing removes anything in the state folder itself, only in the folders checked above |
| A Media path inside or equal to another Media path | refused | the outer Media path's scan adopts the inner's files a second time, under another path |
| `qbittorrent.save_path`, through `path_mappings`, and a Media path, either inside the other | refused at `settings_save`; `media_path_check` says it before the save; one already in the files raises a `save_path_overlap` Warning; each Download is still refused at Process | a person learns at the save, not when a download needs help (#2206). With no save path set, qBittorrent is asked for its own (#3255); while it does not answer, the form says so and the files the client names stay the last check |

Paths are compared after resolving symlinks, by device and inode where the outer folder exists, so another spelling on a case-insensitive filesystem or a bind mount counts; a folder not created yet is compared by name, ignoring ASCII case.
**Over:** checking only at load; comparing paths as text; refusing the save path at load, which would stop a start over a folder the disk moved.
**Because:** Config is checked when it changes, but a symlink can be repointed any time; and text misses a case-insensitive spelling of the same folder.
**Revisit if:** a person needs nested Media paths, e.g. one Media path per Kind under a whole-disk Media path.

### One rule, read from the disk, says a Media path is absent: for the scan, the Guard and removal
**Chose:** `absent`, asked each time a scan runs and each time a Guard is built: the folder does not exist, does not list, or lists only hidden names and entries whose metadata does not read (a dangling symlink) while media files are recorded there. Empty with nothing recorded is present.
**Over:** the Guard refusing only while the scan's `empty` refusal is kept; each caller reading the folder its own way, where the Guard counted a dangling symlink as content.
**Because:** a drive that drops between scans would get its first placement written into the bare mount point, and that file then hides the empty folder from the next scan too. A bare mount point can hold hidden names and symlinks into the drive that is not mounted. An empty Media path with nothing recorded has nothing to lose, and every new one starts that way.
**Revisit if:** a person keeps a Media path empty on purpose while files are recorded there; `library_scan` with `confirm_gone` clears that today.

### A placing file is named for its Job and recorded before it is written
**Chose:** `.<name>.bowerbird-<job id>` beside the destination, its path in table `placing` before a byte is written; the worker removes recorded ones at start, and a Job placing again removes its own.
**Over:** the process id in the name, removed when the pid is not this process's.
**Because:** in a container Bowerbird is always pid 1, so a pid proves nothing; a job id is unique to this database, and the record says where to look without walking every Media path.
**Revisit if:** two Bowerbird processes ever share one database.

### Placing never replaces, except the old file under the same name, in one rename
**Chose:** a rename that fails on an existing name, else a hard link then unlink; neither works, the step fails. An upgrade under the old file's name writes and syncs the placing file, then the Guard checks the old file's inode and renames the new one over it.
**Over:** deleting the old file, then naming the new one (#991); renaming the old one aside first.
**Because:** a rename replaces in one step, so the name holds the old file or the whole new one: a failed copy, sync or rename, or a crash at any point, keeps the old file. Deleting first lost both files when the rename after it failed. A file a person put there after the check is a different inode and is kept. Between the inode check and the rename a person's file could still be replaced, the same window `guard::delete` has.
**Revisit if:** that window matters: an exchange rename (`RENAME_EXCHANGE`, macOS `RENAME_SWAP`) then a check of what came out closes it; or a filesystem in use has no noreplace rename and no hard links (some FUSE and SMB mounts).

### A film's pieces replace the old pieces all or none
**Chose:** each new piece under an old piece's name is placed under its placing name and waits. Once every piece is placed, every old piece is checked, then each is renamed over (#1675). A missing or changed old piece renames none; the waiting files are removed.
**Over:** replacing each piece as it is placed; placing into a folder aside and swapping folders.
**Because:** a piece that failed after the first was renamed over left half the new film over half the old one, with no copy of the old first piece. The placing name is recorded before it is written, so a crash's waiting pieces are removed at start like any placing file. The folder holds subtitles and a person's other files, so it is never swapped.
**Revisit if:** a rename after the checks fails in practice: the pieces before it are already replaced.

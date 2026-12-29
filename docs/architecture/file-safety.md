# File safety

A library may have no backup, so a wrong delete is final. This page lists every way Bowerbird deletes, overwrites or renames a file, and what keeps each one to the file it means. Read it before you add or change any code that does one of those, and use it to review such a change: a new way needs an entry here and a test.

It is about touching the wrong path. Placing the wrong film or episode over a right one is [the wrong file](../wrong-file.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/file-safety-dark.svg">
  <img src="../diagrams/file-safety-light.svg" alt="A change to a file takes one of two routes. A media file goes through the Guard, which asks if the Media path is present and apart from other folders, if the path stays inside it, if it is a plain file, and if no other Title holds the same file. Any no keeps the file. Just before the change it checks that it is still the same file, then deletes or replaces it. Bowerbird's own files go through confined, which asks if the path is inside its root and if the name is exactly one Bowerbird gives.">
</picture>

There are two routes. A media file under a Media path goes through the `Guard` (`bowerbird_library::guard`). A file Bowerbird made for itself, and one of a Download that rTorrent cannot delete, goes through `bowerbird_core::confined`. Nothing else may call the file system's own delete and rename functions.

## What holds for every path

- **One `Guard`.** It is built from the disk just before each use. It refuses a Media path that now overlaps another folder, and one that is not loaded, its disk maybe not mounted. A `Cleared` file comes only from `guard::clear` and `guard::overwrite`, which take a `Guard`, so a new delete cannot skip the checks.
- **Clippy refuses the rest.** `clippy.toml` refuses std's and tokio's `remove_file`, `remove_dir`, `remove_dir_all`, `rename`, `copy` and `hard_link`, and rustix's `renameat`, `renameat_with` and `unlinkat`. `crates/bowerbird/tests/source_rules.rs` keeps the `#[allow]`s to tests and to these modules: `guard.rs` in bowerbird-library, `confined.rs` in bowerbird-core, the Placer's `placement.rs` in bowerbird-files, and `store/files.rs` and `limit.rs` in bowerbird-relay, which has no Library.
- **Media paths stay apart** from Bowerbird's own folders and from each other (`OwnFolders`). Config refuses an overlap at load and at `settings_save`. A scan refuses a Media path that has come to overlap since, through a symlink; `media_path_list` gives the reason in `refused`, cause `overlap`.
- **Folders removed** under a Media path are only a Job's own Unpack folder, a move Task's own move folder, a Title's old folder that Move to left empty, and the empty folders a failed move made at its destination.
- **Folders created** as a Media path are only for one that never held a file, and only by the Probe, so never in Shadow.
- **In Shadow** (invariant 7) nothing Shadow starts writes into a Media path, and Move to is refused. Some writes stay, for work an Active run left: placing, retiring and the Unpack folder of a download added while Active, and the start's removal of a crash's placing files and Unpack folders.

## Every path

Each entry says what starts it, the most it can touch, and what holds it to that. A test with no file named is in `crates/bowerbird-engine/tests/file_safety.rs`. Other short names:

| Short name | File |
|---|---|
| `placer` | `crates/bowerbird-files/src/placer/placement.rs` |
| `flow.rs`, `pieces.rs`, `tasks.rs`, `cleaning_up.rs`, `title_update.rs`, `library_doctor.rs`, `shadow_read_only.rs`, `unmounted_disk.rs`, `tests/moving.rs` | `crates/bowerbird-engine/tests/` |
| `src/moving.rs`, `src/engine.rs` | `crates/bowerbird-engine/src/` |

### Placing and replacing

**Retire on upgrade:** `job::apply` → `guard::clear`, then `guard::delete` after the commit
- **Starts from:** Place of a Job whose Title has a Profile.
- **Can touch:** the file the Part held first, with its pieces, and what Bowerbird placed for it. Never a second copy an older build recorded, a video listed beside a held one, nor old pieces put back beside new ones.
- **Held by:** the Guard, in `apply`'s transaction, before the row is marked. `delete` checks the inode and folder again.
- **Tests:**
  - `an_upgrade_deletes_the_parts_own_file_and_nothing_beside_it`
  - `a_media_path_reached_through_a_symlink_is_upgraded_in_place`
  - `a_file_symlinked_into_the_media_path_is_never_deleted`
  - `a_folder_renamed_since_the_scan_loses_nothing`
  - `a_name_differing_only_by_case_keeps_the_new_file`
  - `a_video_dropped_beside_a_held_file_survives_its_upgrade`
  - `a_second_copy_a_person_names_is_listed_and_survives_the_upgrade`
  - `a_second_copy_recorded_by_an_older_build_is_never_deleted_by_an_upgrade`
  - `old_pieces_put_back_beside_new_pieces_survive_an_upgrade`
  - `flow.rs`: `an_upgrade_beside_a_second_film_leaves_it_and_warns`

**Place under a free name:** `Placer::place` gives its placing file the destination's name
- **Starts from:** Place of every Job, where nothing is retired.
- **Can touch:** nothing. A file at the destination fails the step.
- **Held by:** the Media path is loaded, asked before the copy and again right before the rename. `guard::overwrite` first: nothing may be there, or only this placement's own file left by a restart, and then nothing is placed. The rename itself [never replaces](#placing-never-replaces-except-the-old-file-under-the-same-name-in-one-rename). A file that came after the check is kept and is a `guard` Step.
- **Tests:**
  - `placer`: `a_file_already_at_the_destination_is_never_replaced`, `without_a_noreplace_rename_it_links_and_still_never_replaces`, `with_neither_it_is_placed_and_still_never_replaces`
  - `a_file_put_at_the_destination_after_the_check_is_kept`
  - `a_placement_cut_short_finishes_and_a_strangers_file_is_kept`
  - `unmounted_disk.rs`: `a_finished_download_waits_for_the_disk_and_is_placed_once_it_is_back`, `a_disk_that_goes_while_a_file_is_placed_gives_it_no_final_name`

**Replace under the same name:** `guard::overwrite` → `Overwrite::Retire`, then `guard::replace` in the Placer's `retire`
- **Starts from:** Place of a Job whose new file takes the name of the Parts' own file.
- **Can touch:** that file.
- **Held by:** the Guard, as `overwrite` above. Then `replace` checks the inode and folder again and renames the whole new file over it.
- **Tests:**
  - `placer`: `a_failed_upgrade_under_the_same_name_keeps_the_held_file`
  - `an_upgrade_under_the_same_name_replaces_the_old_file_in_one_rename_or_keeps_it`
  - `an_upgrade_under_the_same_name_finishes_after_a_crash_at_each_point`

**Replace a film's pieces under their names:** `Engine::replace_pieces` → `guard::replace_all`
- **Starts from:** Place of a Job whose new pieces take the old pieces' names.
- **Can touch:** those pieces.
- **Held by:** the pieces are replaced [all or none](#a-films-pieces-replace-the-old-pieces-all-or-none). Before any is renamed over, the Media path is checked loaded once more, and every old piece as `replace` does.
- **Tests:** `pieces.rs`: `an_upgrade_in_pieces_under_the_same_names_replaces_both_or_neither`

### Removing what a person asks to remove

**Remove a Title:** `Engine::remove_title` → `guard::clear`, `guard::delete`
- **Starts from:** `title_delete` or a removal Task, unless `storage.delete_files_of_removed_titles` is off (on by default).
- **Can touch:** the Title's live media files.
- **Held by:**
  - refused in Shadow, its plan too;
  - a Media path of its files that is not loaded refuses the whole removal, its plan too;
  - then the Guard: a refused file stays on disk and is named in `kept`, in the plan too, and the Title is removed all the same;
  - an apply carrying its plan's `deletes_files` refuses, removing nothing, when deleting changed since.
- **Tests:**
  - `removing_a_title_deletes_only_its_videos_and_only_when_set_to`
  - `an_apply_refuses_when_deleting_changed_since_its_plan`
  - `a_file_known_under_two_titles_is_never_deleted`
  - `nothing_changes_in_a_media_path_that_now_overlaps_an_own_folder`
  - `nothing_outside_the_media_path_is_written_or_deleted`
  - `an_absent_media_path_takes_no_removal_that_deletes`
  - `shadow_read_only.rs`: `in_shadow_only_a_removal_that_deletes_files_is_refused`

**Delete a season not wanted:** `Engine::save_title` → `clear_files` → `guard::clear`, `guard::delete`
- **Starts from:** `title_update` naming the season.
- **Can touch:** the live media files of its episodes, except one that also holds an episode of a season that stays.
- **Held by:** refused in Shadow, for a season still wanted, and while a Media path of its files is not loaded, its plan too. Then the Guard: a refused file stays on disk and is named in `kept`.
- **Tests:** `title_update.rs`: `deleting_a_season_deletes_its_files_only_and_keeps_a_file_another_season_shares`, `a_refused_save_changes_nothing`, `in_shadow_a_save_refuses_a_move_and_a_deletion`

**Cleanup deletes what is approved:** `Engine::clean_up_unit` → `parts_to_clear` → `guard::clear`, `guard::delete`
- **Starts from:** a `title.clean_up` or `season.clean_up` Task, which only `Engine::clean_up` queues, while a Media path needs room.
- **Can touch:** the live media files of one approved film or season, except one that also holds an episode of another season.
- **Held by:**
  - the mark, its approval, Keep, the need for room and `cleanup.delete_at_most` are read again in the transaction that lets the files go;
  - nothing goes while a Media path of its files is not loaded, a folder of them is read-only, a download of that film or season is moving in, or one of the files is not its recorded size;
  - then the Guard: a refused file stays on disk and is counted in the Event;
  - a delete cut short by a restart is ended, never made again;
  - in Shadow the look queues and writes nothing, and a Task queued before is refused.
- **Tests:** `cleaning_up.rs`, the whole file: each test compares every file before and after.

**Keep this on a duplicate:** `Engine::keep_file` → `doctor::keep` → `guard::clear` for a held file, `guard::clear_unrecorded` for a second video; `guard::delete` after the commit
- **Starts from:** a `file.keep` Task. With `storage.delete_files_of_removed_titles` off, the dropped file stays and its path is ignored.
- **Can touch:** the dropped files, which are the other files of the same film or episode.
- **Held by:**
  - refused in Shadow while deleting;
  - the Task carries its plan's `deletes_files` and fails, changing nothing, when deleting changed since;
  - the kept file must be on disk, not empty, and not one of the dropped files by device and inode;
  - every dropped held file must be at the kept file's film or episode, of its Title or a known duplicate Title;
  - a second video must be listed beside it, and is deleted only while no live row holds that file;
  - a refused file refuses the whole keep, changing nothing.
- **Tests:** `library_doctor.rs`: `keeping_one_of_two_videos_makes_it_the_films_file_and_drops_the_other`, `a_not_merged_pair_reads_duplicate_until_one_side_is_kept`, `a_keep_that_could_lose_the_film_is_refused_and_changes_nothing`, `a_keep_fails_when_deleting_changed_since_its_plan`

### Downloads and unpacking

**The download client deletes a Download with its data:** `Engine::remove_download` → `DownloadClient::remove`
- **Starts from:** a cancel, a refused Release (a stalled or failed Download too), or a placed one that its Tracker's `seeding` removes. `Engine::leave_client` removes one in progress from the client left for another.
- **Can touch:** the Download's files, wherever the client saved them.
- **Held by:** Fetch claims only Downloads in Bowerbird's category. It asks for `Delete` only when `guard::keep_files` passes, else for `Keep`, and the step says why. In a client left for another it then removes nothing. A finished Download there is never removed. On every route it then asks the client if another torrent, in any category, uses one of the files (`DownloadClient::shares_files`): a yes means `Keep`, and so does a failed call. The client's file names may not hold `..` or be absolute. Process places nothing from a Download inside a Media path.
- **Tests:** `a_download_inside_the_library_out_of_sight_or_shared_keeps_its_files`, `a_download_in_progress_is_removed_from_the_client_left_and_queued_again_in_the_new_one`; `cross_seeds.rs`: `files_stay_until_the_last_download_that_seeds_them_is_removed`; `another_torrent_over_the_same_file_is_found` in each client's `*_flow.rs`; unit tests of `guard` and `qbittorrent`

**The download client gets a torrent over files already there:** `Engine::cross_seed` → `DownloadClient::add_over_files`, `DownloadClient::start`
- **Starts from:** a placed Download whose Release another Tracker has, with that Tracker's `cross_seeding.enabled` on.
- **Can touch:** the Download's files, if the client wrote to them. A library file can be a hard link to one.
- **Held by:** a Partial one goes by the entry below. Else the torrent must list the same names and sizes, in a way no client reads otherwise (`unambiguous_torrent_files`), and its every piece is read from the files first. The client gets it stopped and is told to start only once its own check says 100%. Short of that twice, it is removed with `Keep`. Deluge starts it for the check, so there it may fetch one byte a second until then ([deluge.md](deluge.md)).
- **Tests:** `cross_seeds.rs`: `a_release_with_other_files_is_never_added`, `a_cross_seed_short_of_a_piece_is_removed_and_its_files_kept`, `a_cross_seed_whole_at_its_second_check_seeds`; `a_torrent_another_reader_could_read_otherwise_is_ambiguous`; `a_torrent_goes_over_files_paused_held_back_and_checked` in `deluge_flow.rs`; each client's `*_live.rs`

**The client downloads into a Partial cross-seed's own folder:** `Engine::make_seed_folder` → `Placer::place` with `Hardlink` alone, `DownloadClient::add_over_files`, `DownloadClient::start`
- **Starts from:** the same, with `match` on Partial and files that are not all the same ([Partial cross-seeding](downloads.md#partial-cross-seeding)).
- **Can touch:** the bytes of a held file that lie in an edge piece, a piece that also touches a file not held. This is the one place the client writes into a held file, and a library file can be a hard link to it. A client stopped in the middle of that piece leaves what it wrote. The write changes the modified time of the held file, and of the library file linked to it.
- **Held by:** every other piece is read from the held files first, and one wrong piece refuses the torrent. A client that would save it elsewhere is not asked (`DownloadClient::refuses_partial`). The client is pointed at the own folder, which holds links and nothing else, so what it renames or deletes there is a second name. It is started only when its check lacks no more than was counted and every file it names is in that folder. Until then it writes nothing, but for Deluge's one byte a second.
- **Tests:** `partial_cross_seeds.rs`, where each test ends with the held files' path, inode, size and bytes as before; `every_video_and_archive_is_held_and_the_rest_is_small_enough_to_download`; `only_the_pieces_that_touch_a_missing_file_are_left_to_fetch`

**Bowerbird deletes a Partial cross-seed's own folder:** `Engine::clear_seed_folders` → `confined::remove_dir_all`, `confined::remove_empty_dirs`
- **Starts from:** a folder on a Job's record (`JobRecord::seed_folders`) whose torrent no Job has in the client, looked for each round.
- **Can touch:** `.bowerbird-seed/<info hash>` in the download folder, and `.bowerbird-seed` when that leaves it empty. Where the client moved the files out of it, those the client names, by the entry above with `Delete`. Where that move failed, the empty files the client began at the paths it names (`Leaving::delete_begun` → `confined::remove_file`).
- **Held by:** the folder is recorded before it is made, and only where nothing is there yet. The client removes the torrent with `Keep`, and must no longer list it. The folder stays while another torrent shares a file, the client does not answer, a Media path holds it or is not loaded, `.bowerbird-seed` is a link, or another client was chosen. The held files keep their bytes, since each link in it is a second name. Files elsewhere are deleted only when none is a file of the first Download, whose paths are on the record too, none is in a Media path and no other torrent uses one. An empty one goes only when its name is in the own folder too.
- **Tests:** `partial_cross_seeds.rs`: `only_the_cross_seeds_own_folder_is_ever_deleted`, `a_folder_something_else_uses_stays`, `a_restart_at_any_step_leaves_one_folder`, `no_folder_is_made_in_a_media_path`, `a_cross_seed_the_client_moved_goes_from_where_it_is`, `a_failed_move_leaves_nothing_in_the_first_downloads_folder`, `another_client_leaves_the_folder_to_the_old_one`

**Bowerbird deletes a Download's files for rTorrent:** `RTorrent::remove` → `confined::remove_file`, `confined::remove_empty_dirs`
- **Starts from:** the entry above, with `Delete`, when rTorrent is the client. It deletes no files itself ([rtorrent.md](rtorrent.md)).
- **Can touch:** the files rTorrent names for that torrent, and the folders in the torrent's own folder that have nothing left in them.
- **Held by:** all of the entry above. Then the torrent's label, asked again right before. A path that leaves the download folder, by its name or through a symlink, deletes nothing at all. `confined` checks each file again and removes a symlink as a link. A folder goes only by `remove_dir`, which fails while anything is in it, and never the download folder. Only names go: a hard link in the Library keeps the data.
- **Tests:** `crates/bowerbird-indexers/tests/rtorrent_flow.rs`: `a_removal_with_files_deletes_what_the_torrent_names_and_nothing_else`, `a_removal_leaves_a_foreign_torrent_and_a_path_out_of_the_download`, `a_removal_that_cannot_delete_keeps_the_torrent`; `confined.rs`: `only_folders_with_nothing_in_them_go_and_never_the_root`

**Remove a Job's Unpack folder:** `remove_unpack_folder`, `Engine::remove_unpack_folders` → `confined::remove_dir_all`
- **Starts from:** before a Processor runs (what a cut-short run left), the end of Process and Place, and the Job worker's start.
- **Can touch:** `.bowerbird-unpack-<job id>` at a Media path's root.
- **Held by:** `confined`: strictly inside the Media path once resolved, and a symlink is removed as a link. Only that exact name, which holds a Job id. Nothing in it is a media file until Place moves it out.
- **Tests:** `a_failed_unpack_refuses_the_release_and_leaves_nothing_behind`, `an_unpack_cut_short_is_cleared_and_the_next_run_places`; `src/engine.rs`: `an_unpack_folder_is_known_by_its_name`

**Unpack:** `confined::remove_file` of a nested archive, `File::create` of each member
- **Starts from:** the Unpack Processor.
- **Can touch:** files in the Unpack folder.
- **Held by:** member names are checked to stay below the folder. The Download's files are only opened for reading.
- **Tests:** those in `crates/bowerbird-files/src/process/unpack.rs`; `an_unpacked_video_is_moved_into_the_library_and_the_download_is_untouched`

**Move an unpacked file:** `PlacementMethod::Move`, a rename onto the placing file
- **Starts from:** Place of a file made in the Unpack folder, never a Download's.
- **Can touch:** that file.
- **Held by:** the engine offers `move` only for a path below the Job's Unpack folder. No probe has it.
- **Tests:** `placer`: `a_move_is_a_rename_onto_the_destination`; `an_unpacked_video_is_moved_into_the_library_and_the_download_is_untouched`

### Move to

**On one filesystem:** `Engine::move_file` → `guard::move_file`
- **Starts from:** a move Task, one per file, queued by `title_move` or `task_add`. Never in Shadow.
- **Can touch:** that one file, renamed.
- **Held by:**
  - the Guard finds both ends;
  - the rename refuses to replace (`RENAME_NOREPLACE`), so hard links and inodes stay. Where the filesystem has no such rename, nothing moves ([why](#move-to-has-no-fallback-where-the-filesystem-has-no-rename-that-refuses-to-replace));
  - the Task fails when the destination holds a file it did not put there, or when the file's identity changed since it was queued;
  - queuing is refused when the folder holds another Title's file, or when the destination already has that folder name and this move did not fill it.
- **Tests:**
  - `tests/moving.rs`: `a_move_on_one_filesystem_renames_the_folder_and_keeps_its_hard_links`, `a_move_that_cannot_be_made_is_refused_with_its_cause_and_changes_no_file`
  - `tasks.rs`: `a_file_that_cannot_move_stays_whole_and_the_move_queued_again_lands_the_title`
  - `src/moving.rs`: `a_start_that_finds_a_strangers_file_ends_the_move_failed`
  - `guard.rs`: `a_disk_without_a_noreplace_rename_moves_nothing`

**Across filesystems:** the Placer copies the file into `.bowerbird-move-<task id>` at the destination's root, then `guard::move_file` out of it
- **Starts from:** a move Task.
- **Can touch:** that move folder. It is removed through `confined` on any failure, a byte that differs, a copy that wrote nothing for 10 minutes, or the start after a crash.
- **Held by:** the copy is read back byte for byte before anything old is touched. Only that exact name, which holds a Task id.
- **Tests:**
  - `tests/moving.rs`: `a_copy_that_differs_deletes_nothing_and_removes_the_copy`, `a_copy_cut_short_by_a_restart_deletes_nothing_and_the_title_stays`
  - `tasks.rs`: `a_restart_during_the_third_files_copy_leaves_it_whole_and_the_queue_finishes`, `a_move_whose_copy_moves_no_byte_for_10_minutes_fails_and_then_the_next_runs`

**Delete a moved file's old copy:** `guard::clear_copied`, `guard::delete`
- **Starts from:** the end of a copying file Task, or that Task run again after a restart.
- **Can touch:** the old file.
- **Held by:** it still has the identity recorded when it was queued, and no live row holds it.
- **Tests:** `tests/moving.rs`: `a_move_to_another_filesystem_copies_checks_deletes_and_is_no_arrival`; `src/moving.rs`: `a_start_after_a_copy_was_renamed_into_place_deletes_the_old_file`

**Remove the folders a failed move made:** `guard::move_file`
- **Starts from:** a rename into place that fails, or a folder for it that cannot be made.
- **Can touch:** the folders this call made for the file at the destination, deepest first.
- **Held by:** only a folder whose `create_dir` succeeded in this call is on the list, so one that was there before never is. `remove_dir` removes only an empty folder. The first that is not empty stops it.
- **Tests:** `guard.rs`: `a_failed_move_removes_only_the_folders_it_made`

**Remove a moved Title's emptied folders:** `guard::remove_emptied_folder`
- **Starts from:** the end of each file Task, renamed or copied.
- **Can touch:** the moved file's old folders, deepest first.
- **Held by:** `remove_dir` removes only an empty folder. The first that is not empty stops it.
- **Tests:** `tasks.rs`: `a_restart_during_the_third_files_copy_leaves_it_whole_and_the_queue_finishes`, `a_file_that_cannot_move_stays_whole_and_the_move_queued_again_lands_the_title`

### Bowerbird's temporary files in a Media path

**Probe:** `placement::probe`
- **Starts from:** `serve` in Active at startup, on a Library Config change, and every ten minutes while a Media path fails or is read-only. Never in Shadow.
- **Can touch:** `.bowerbird-probe-<process start>-<n>` in the Media path.
- **Held by:** created with `create_new`, removed through `confined`. A crash's leftovers are removed only by that exact shape, and never one of this process's own. Nothing is written on a read-only mount.
- **Tests:** `placer`: `a_probe_leaves_nothing_and_always_copies`, `a_probe_says_a_disk_cannot_move_files_only_without_a_noreplace_rename`, `a_probe_removes_only_its_own_leftovers`; `shadow_read_only.rs`: `in_shadow_a_read_only_media_path_is_decided_and_nothing_is_written_under_it`

**A placing file:** `DestinationPath::placing_path`, `.<name>.bowerbird-<job id>`, and `Engine::remove_placing_leftovers`
- **Starts from:** each Placement, which first removes one the same Job left there. Also the Job worker's start, before it places anything, for what a crash left.
- **Can touch:** that file, or the paths in table `placing`.
- **Held by:** `confined` to the file's folder. Only a file, not a folder, whose name is exactly the recorded id's placing name ([why it is recorded first](#a-placing-file-is-named-for-its-job-and-recorded-before-it-is-written)).
- **Tests:** `placer`: `placing_again_replaces_only_its_own_leftover`; `a_restart_removes_what_a_crash_left_while_placing_and_nothing_else`

### Bowerbird's own folders

| Path | Starts from | Can touch | Held by | Tests |
|---|---|---|---|---|
| **Caches:** `FileCache` `put`, `remove`, `sweep`, `clear` | every cached fetch, and the worker's sweep | files in the cache folder | `confined`; only names the cache gives (64 hex digits, `.tmp-`), so a cache set to any other folder deletes nothing there | `crates/bowerbird-http/src/cache/file_cache.rs` |
| **Config writes:** `write_atomically`, item removal | `settings_save` | `<config>/<kind>/<id>.yaml` | `confined`; ids are validated names | `crates/bowerbird-settings/src/config.rs` |
| **Secrets:** `Secrets::set`, `set_blocking`, `delete` | `settings_save` (it deletes those it leaves unnamed), `secret_remove`, `bowerbird secret`, the signing key's first start | `<secrets>/<name>.sealed` | names in `[a-z0-9._-]`; a temporary `.<name>.sealed.<random>.tmp`, `create_new`, mode 600, synced, renamed | `bowerbird-secrets` |
| **The key:** `Secrets::open` | any start with no key, an empty key folder and no `.sealed` file | `<key>/key` | `create_new`, mode 600; never while a Secret exists | `crates/bowerbird/tests/start.rs` |

## Deleting the old file

### Retire checks in the transaction, deletes after the commit
**Chose:** `guard::clear` runs in the transaction that records the new file, before the old row is marked. The file is deleted once that commits, before the store's lock is let go, and only if its inode and resolved folder are unchanged.
**Over:** deleting inside the transaction.
**Because:** a crash after the commit leaves the old file on disk with its row replaced, so at least one file is always there. The next scan adopts it as a new file beside the upgrade's, as it does a file the Guard keeps because another row of the Title shares it. A crash before the commit runs Place again, which finds its own file at the destination.
**Revisit if:** old files are seen left behind in practice.

### The same file is found by inode, among rows of the same name
**Chose:** before deleting, every live row whose file name matches, ignoring ASCII case, is stat'ed. One with the same inode of another Title refuses the delete; one of the same Title keeps the file.
**Over:** comparing paths; stat'ing every row.
**Because:** a path misses a Media path inside another, a symlinked folder, and a case-insensitive filesystem, where the old row's name can be the new file. Every row would cost a stat per media file per upgrade. A hardlink under another name is missed, which is harmless: deleting one link keeps the data.
**Revisit if:** non-ASCII names differing only by case turn up.

### A refusal keeps both files
**Chose:** the refused row stays live beside the new one, and a `guard` Step says why.
**Over:** skipping the deletion quietly; failing the Job.
**Because:** nobody sees a skipped check, and failing would throw away a good placement. Two live rows are what a person sees and settles.
**Revisit if:** refusals are common enough to want an answer on a Warning.

### Only a file itself is deleted or replaced
**Chose:** a symlink, a folder or anything not a regular file is refused. So is a path with `..`, or one that resolves outside its Media path.
**Over:** removing a symlink as a link.
**Because:** a link in the Library is a person's arrangement; Bowerbird did not make it.
**Revisit if:** people keep Libraries of links on purpose.

## Removing a Title

### The apply of a removal or a Keep this carries what its plan showed
**Chose:** the apply passes back the plan's `deletes_files` and refuses, removing nothing, when deleting changed since.
**Over:** reading the setting again at apply and trusting it.
**Because:** a setting saved between the two would delete what the person was told stays.
**Revisit if:** a file recorded between plan and apply gets deleted unseen.

### Removing a Title deletes its media files and nothing else
**Chose:** subtitles, artwork, `.nfo` files, other videos and the folder stay.
**Over:** deleting the folder, or what sits beside the film by name.
**Because:** Bowerbird places only videos and cannot prove the rest belongs to the film. A person clears a folder in a second, but nobody gets a deleted one back.
**Revisit if:** Bowerbird starts placing subtitles or artwork itself.

## Placing without losing a file

### Placing never replaces, except the old file under the same name, in one rename
**Chose:** a rename that fails on an existing name (`RENAME_NOREPLACE`, macOS `RENAME_EXCL`), else a hard link then an unlink. Where the filesystem has neither, as exFAT on macOS, an empty file takes the name first, which fails on an existing one, and the new file is renamed over it while it is still empty. An upgrade under the old file's name writes and syncs the placing file. Then the Guard checks the old file's inode and renames the new one over it.
**Over:** deleting the old file, then naming the new one; renaming the old one aside first.
**Because:** a rename replaces in one step, so the name holds the old file or the whole new one. A failed copy, sync or rename, or a crash at any point, keeps the old file. Deleting first lost both files when the rename after it failed. A file a person put there after the check is a different inode and is kept. Between the inode check and the rename a person's file could still be replaced; `guard::delete` has the same short gap, and so has the empty file. A crash between making it and the rename leaves it there: it is kept, and the next placement says the name is taken.
**Revisit if:** that gap matters: an exchange rename (`RENAME_EXCHANGE`, macOS `RENAME_SWAP`), then a check of what came out, closes it.

### Move to has no fallback where the filesystem has no rename that refuses to replace
**Chose:** the Task fails with one fixed line (`NO_SAFE_MOVE`), and the file stays whole where it was. The probe tries the same rename on its own file, so a Media path's check says it before a move is asked for.
**Over:** the two ways placing has: a hard link then an unlink, or an empty file that takes the name first.
**Because:** a move renames the only copy, and placing has the Download to place from again. A crash between a link and its unlink leaves the file in both Media paths. A crash after the empty file leaves the name taken in the new one, and a person's file written there at that moment is replaced. A move is a choice and can be made by hand; a placement cannot wait for one.
**Revisit if:** people keep Media paths on such disks, as exFAT on macOS, and ask for Move to there.

### A film's pieces replace the old pieces all or none
**Chose:** each new piece under an old piece's name waits under its placing name. Once every piece is placed, every old piece is checked, then each is renamed over. When an old piece is missing or changed, none is renamed and the waiting files are removed.
**Over:** replacing each piece as it is placed; placing into a folder aside and swapping folders.
**Because:** a piece that failed after the first was renamed over left half the new film over half the old one, with no copy of the old first piece. The placing name is recorded before it is written, so a crash's waiting pieces are removed at start like any placing file. The folder holds subtitles and a person's other files, so it is never swapped.
**Revisit if:** a rename after the checks fails in practice: the pieces before it are already replaced.

### A placing file is named for its Job and recorded before it is written
**Chose:** `.<name>.bowerbird-<job id>` beside the destination, with its path in table `placing` before a byte is written. The worker removes recorded ones at start, and a Job placing again removes its own.
**Over:** the process id in the name, removed when the pid is not this process's.
**Because:** in a container Bowerbird is always pid 1, so a pid proves nothing. A Job id is unique to this database, and the record says where to look without walking every Media path.
**Revisit if:** two Bowerbird processes ever share one database.

### A leftover at the destination is ours by inode, or by size and its first and last MiB
**Chose:** that check, before anything else at the destination. Such a file is taken as placed, and nothing is copied again.
**Over:** hashing every byte; refusing any file there.
**Because:** a hash reads a whole film for a case only a restart leaves. Refusing would leave a cut-short placement needing help forever.
**Revisit if:** two different files ever match that way.

## Files outside, links and mounts

### A symlink is never followed out of its root
**Chose:** a Download's files, a scan, an adopt, an Import and Library Doctor refuse a path that `confined::leads_outside` its root once both are resolved.
- A Download's root is its own top folder or file, not the save path. The Placer asks again right before each link, copy or move, since a Download is listed long before.
- The scan lists such an entry as `leads_outside`. A recorded file behind one is still there, never gone.

**Over:** refusing every symlink; following them all.
**Because:** a root is often a link a person set up, and links inside it are harmless. One leading out would bring in files nobody put there.
**Revisit if:** people keep Libraries of links to other disks on purpose.

### A Download's files are deleted only when provably outside the Library
**Chose:** `Delete` only when every Media path and every file resolves here, and no file's resolved folders are a Media path's folder by device and inode. Anything else keeps the files. A file hardlinked into the Library is deleted all the same. An unfinished file counts under the name the client gives it, `.part` or `.!qB` added. A file not there is passed over when another of the Download's is: the client has not begun it.
**Over:** comparing resolved paths as text and passing over what does not resolve.
**Because:** an unmapped save path, an unmounted Media path or a bind mount made the old check say "not in the Library" about Library files. A kept Download costs disk that a person clears; a hardlink's other link keeps the data.
**Revisit if:** a client names unfinished files another way. Or someone mounts a subfolder of a Media path a second time as the downloads folder: its files share no folder inode with the Media path, so this check misses it, as `OwnFolders` does.

### Which overlaps are refused
**Chose:**

| Pair | Decision | Why |
|---|---|---|
| A Media path and the Config, secrets, cache or key folder, or the database, either inside the other | refused | a scan would adopt their files, and clearing a cache would delete Library files |
| A Media path that holds the state folder | refused | it holds most of the above |
| A Media path inside the state folder, beside those folders | allowed | nothing removes anything in the state folder itself, only in the folders above |
| A Media path inside or equal to another Media path | refused | the outer one's scan adopts the inner's files a second time, under another path |
| a Media path's `download_folder` and a Media path, either inside the other | refused at `settings_save` | a person learns at the save, not when a download fails |

- **A download folder before and after the save:** `media_path_check` says it before the save. One already in the files raises a `save_path_overlap` Warning. Each Download is still refused at Process.
- **How paths are compared:** after resolving symlinks, by device and inode where the outer folder exists, so another spelling on a case-insensitive filesystem or a bind mount counts. A folder not created yet is compared by name, ignoring ASCII case.

**Over:** checking only at load; comparing paths as text; refusing the save path at load, which would stop a start over a folder the disk moved.
**Because:** Config is checked when it changes, but a symlink can be repointed any time, and text misses a case-insensitive spelling of the same folder.
**Revisit if:** people need nested Media paths, such as one per Kind under a whole-disk Media path.

### One rule, read from the disk, says a Media path is loaded: for the scan, the Guard and starting a download
**Chose:** a Media path is loaded when its folder lists and one media file recorded there is on disk (`absent.rs`). With nothing recorded, the folder alone decides. The file found last is tried first, so a healthy Media path costs one existence check. The answer (`Looks`) stands 30 seconds, and an hour for starting a download. The Placer asks again right before the final name, whatever the last answer was.
**Over:** an empty folder as the only sign; a share of files that may be missing; a marker file in the Media path; the filesystem's id.
**Because:** one stray file in a bare mount point made the folder read as not empty, and a new file was then written under the mount. A share refuses deletions a person meant. A person may delete a marker file, and a network or union mount gives no steady id. The recorded files are facts Bowerbird already has. Every new Media path starts empty and has nothing to lose.
**Revisit if:** a union filesystem loses one branch and its files read gone while another branch still holds one.

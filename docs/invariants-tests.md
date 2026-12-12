# Invariants and #159 against their tests

Each invariant in [`INVARIANTS.md`](../INVARIANTS.md) and each statement in [#159](https://github.com/delicatematter/bowerbird/issues/159), with the code that makes it true and the test that fails when it breaks. **Mutated** names the change made to that code to watch the test fail; a test that still passes with the behaviour removed proves nothing. Rows without one were checked by reading the test; "invariant N" means that invariant's mutation also broke this statement's test. Audited on main at 5ae283e (#307).

A change that moves one of these behaviours updates its row.

## Invariants

| # | Code | Test | Mutated |
|---|---|---|---|
| 1 One Library | `Library::of` (`bowerbird-core/src/library.rs`) reads the one item `library`; `Library::refuse_id` refuses any other at load and plan | `a_library_under_another_id_is_refused_at_plan_and_load` | another id accepted |
| 2 Tagged automatically | `tag::classify` (`bowerbird-core/src/tag.rs`), run at match and refresh (`bowerbird-store/src/tag.rs`) | `the_classifier_reads_everything_the_metadata_says`; `one_fit_by_name_and_year_gets_its_ids_poster_and_tags` | genres dropped |
| 3 Disk location is scriptable | `placement_script::choose` (`bowerbird-library`) | `the_script_picks_a_root_and_anything_else_is_the_default`; `the_placement_script_puts_a_standup_special_and_a_drama_in_different_roots` | a named Root ignored; the Root a Title is already in ignored |
| 4 Profile is a script over quality | `CompiledProfile::tier` (`bowerbird-rules/src/compiled_profile.rs`) | `a_release_falls_in_the_first_tier_it_matches` | last matching Tier taken |
| 5 One Profile per Want; near-identical not fetched | `CompiledProfile::upgrade`; the Profile lives on the Title (`want_set`) | `a_near_identical_release_never_replaces_the_file`; `nothing_placed_under_any_is_replaced_but_a_cam`; `a_4k_release_replaces_1080p_and_a_near_identical_one_does_not`; `a_film_held_in_1080p_is_replaced_by_4k_once_its_profile_prefers_it` | same Tier counted as an upgrade |
| 6 A Want is a pending request | `want::fulfil` (`bowerbird-store/src/want.rs`) | `a_want_goes_once_fulfilled_and_the_log_keeps_it`; `a_film_is_in_the_library_wanted_or_absent` | fulfilled Want kept |
| 7 In the Library, wanted or absent; delete only if settings permit | `Engine::remove_title` (`delete_removed_files`), `want::cancel_in` | `removing_a_title_keeps_its_files_unless_settings_permit` (new); `removing_a_title_deletes_its_videos_and_nothing_else`; `cancelling_leaves_the_library_alone` | setting ignored, always delete (no test failed before the new one) |
| 8 Releases are followed | `feed::Read::page` (`bowerbird-engine/src/feed.rs`), `schedule.rs` comb | `pages_back_to_the_cursor`; `a_wanted_film_comes_from_the_feed_with_no_search`; `without_a_feed_missing_parts_are_searched_daily`; `with_a_feed_the_comb_searches_slowly_oldest_first` | cursor never reached |
| 9 Season packs first | `Rank` Parts rung (`bowerbird-rules/src/rank.rs`), `schedule.rs` season grouping | `a_pack_beats_singles_only_when_the_profile_takes_it`; `a_whole_missing_season_is_one_search` | Parts rung made equal |
| 10 Everything has an id | `id::check` (`bowerbird-core/src/id.rs`); `ReleaseId::of` | `parse_refuses_another_entity_or_a_bad_body`; `release_id_is_deterministic`; `no_operation_carries_an_integer_id` | body length unchecked |
| 12 Nothing enters unchecked | `verify::verify` (`bowerbird-engine/src/verify.rs`), `Unpack` | `verify_table`; `an_avi_sample_is_refused_like_a_matroska_one`; `a_stored_rar_set_is_unpacked_verified_and_placed` | sample length check removed |
| 13 Existing library kept; `Title (Year)` | `naming::placed_path` (`bowerbird-library/src/naming.rs`) | `existing_folders_are_kept_and_new_ones_have_the_year` | year not required; existing folder not kept |
| 14 A gone file is a warning | `library_scan` marks the Part skipped and raises `file_gone` | `a_deleted_file_raises_a_warning_and_is_not_wanted_again`; `a_film_deleted_from_disk_raises_a_warning_and_is_not_downloaded`; `a_removed_title_stays_removed` | gone Part set missing |
| 15 Polite client | `HttpClient::send_limited` (`bowerbird-http`), `RateLimiter` | `a_hundred_searches_at_once_leave_at_the_configured_rate`; `an_indexer_answering_429_is_left_alone_for_its_retry_after` | `wait_turn` skipped. Partly: the rate itself is tested on the limiter alone, the 429 pause end to end |
| 16 A request stays alive; asks after six months | `warning::ask_still_wanted` (`bowerbird-store/src/warning.rs`); Decide sends the Part back to missing | `a_want_long_out_with_nothing_found_asks_if_still_wanted` (case added); `nothing_acceptable_sends_the_part_back_to_missing`; `a_month_of_finding_nothing_keeps_one_job_per_part` | out-date compared to today, not the cutoff (survived before the added case) |
| 17 Nobody is anonymous | `routes::authenticate` (`bowerbird-auth`) | `no_operation_is_reachable_without_signing_in`; `setup_first_then_sign_in` | no credential after setup let through |
| 18 The UI is live | `live::run` (`bowerbird-events/src/live.rs`) | `a_fresh_stream_says_reload_at_the_newest_event_then_follows_the_log`; `a_reconnect_resumes_after_the_last_event_seen_in_order` | Events no longer wake the stream |
| 19 Config through the API | `Config::apply` (`bowerbird-config/src/config.rs`) | `apply_writes_records_and_notifies`; `an_agent_changes_config_through_operations_alone` | files not written |

## #159

| # | Test | Mutated or note |
|---|---|---|
| 1.1 | `an_agent_picks_adds_and_removes_a_film_over_mcp` (`title_lookup` answers `placement`) | |
| 1.2 | `an_ambiguous_name_waits_for_a_pick`; `several_fits_wait_for_a_pick_and_take_one` | No search before the match holds by shape: an unmatched Want has no Parts |
| 1.3 | `all_takes_known_parts_and_future_decides_later_ones`; `specials_join_a_whole_show_only_when_asked_or_chosen` | |
| 1.4 | `asking_again_changes_the_open_want`; `a_want_reuses_the_title_a_scan_adopted` | `refuse_held` let a second Want through |
| 1.5 | `cancelling_leaves_the_library_alone` | No pause: no operation offers one |
| 1.6 | `a_want_goes_once_fulfilled_and_the_log_keeps_it`; `a_film_held_in_1080p_is_replaced_by_4k_once_its_profile_prefers_it` | invariant 6 |
| 1.7 | `a_removed_title_is_hidden_and_not_adopted`; `a_removed_title_stays_removed` | |
| 2.1 | `film_cases`; `show_cases`; `codecs`; `hdr_and_audio` | |
| 2.2 | `tiers_need_a_unique_name_and_an_expression`; `upgrading_stops_at_the_cutoff_or_else_the_top_tier` | |
| 2.3 | `only_a_higher_tier_is_better`; `a_tier_that_fails_matches_nothing` | invariants 4, 5 |
| 2.4 | `a_release_falls_in_the_first_tier_it_matches`; `sizes_are_rewritten_outside_strings` | |
| 2.5 | `a_near_identical_release_never_replaces_the_file` | invariant 5 |
| 2.6 | `upgrading_stops_at_the_cutoff_or_else_the_top_tier` (case added) | unknown-quality guard in `upgrade` removed; survived before the added case |
| 2.7 | `builtin_profiles_compile` | |
| 3.1 | `pages_back_to_the_cursor`; `a_poll_pages_back_to_its_cursor_and_a_gap_opens_past_the_bound`; `without_a_feed_missing_parts_are_searched_daily` | invariant 8 |
| 3.2 | `never_searched_is_due_at_once_and_running_is_not_due`; `the_comb_runs_at_its_rate_and_hurries_after_a_gap` | |
| 3.3 | `upgrades_climb_the_tiers_and_retire_the_old_file`; `a_film_held_in_1080p_is_replaced_by_4k_once_its_profile_prefers_it` | Partly: no test that the comb takes upgrades in turn |
| 3.4 | `a_whole_missing_season_is_one_search` | season grouping off |
| 3.5 | `a_want_goes_from_pending_to_fulfilled` (`Engine::search`, what `want_search` runs) | |
| 4.1 | `one_reject_rejects_and_every_rule_runs`; `ranks_by_tier_and_says_why_each_lost` | |
| 4.2 | `a_release_matches_by_name_alias_or_id` | |
| 4.3 | `each_rung_decides_only_when_those_above_are_equal`; `among_equals_seeders_then_the_indexer_then_the_smaller_file_decide` | invariant 9 |
| 4.4 | `a_release_holds_the_parts_it_names` | skipped Parts allowed in a pack |
| 5.1 | `a_torrent_held_outside_the_category_is_not_claimed` | category check removed |
| 5.2 | `a_failed_download_is_refused_and_the_next_release_placed`; `a_download_stalls_after_its_limit_without_progress`; `a_link_that_answers_4xx_refuses_the_release` | |
| 5.3 | `a_running_download_reports_progress_and_each_step_an_event`; live tests | invariant 18 |
| 5.4 | `verify_table`; `a_disc_image_is_placed_only_when_the_setting_allows`; `an_encrypted_release_is_refused_with_its_reason` | invariant 12 |
| 5.5 | `default_scheme_writes_what_radarr_writes`; `an_episode_goes_in_its_season_folder` | invariant 13 |
| 5.6 | `a_probe_leaves_nothing_and_always_copies`; `a_root_it_may_not_write_is_read_only_and_untouched`; `zfs_is_the_default` | Partly: block sharing on real ZFS is checked by hand with `place_file` |
| 5.7 | classifier and placement tests | invariants 2, 3 |
| 5.8 | `kept_by_default_however_long_it_seeds`; `a_placed_download_is_kept_to_seed_by_default` | |
| 5.9 | `jellyfin_is_told_once_per_film_and_once_per_season_pack`; `a_failure_keeps_the_changes_and_waits_longer_each_time` | |
| 6.1 | `out_at_the_digital_or_physical_date`; `cinema_only_is_out_after_ninety_days` | |
| 6.2 | `an_episode_is_out_the_day_after_it_airs` | the day added dropped |
| 6.3 | `shows_refresh_once_per_interval_never_refreshed_first` | |
| 6.4 | `a_followed_show_gets_a_want_for_a_new_episode`; `a_show_becomes_a_part_per_episode_and_refresh_adds_new_ones` | |
| 7.1 | `a_part_needs_help_after_max_failures_in_a_row` | needs help at once |
| 7.2 | `an_upgrade_under_the_same_name_finishes_after_a_crash_at_each_point`; `upgrades_climb_the_tiers_and_retire_the_old_file` | |
| 7.3 | `nothing_acceptable_sends_the_part_back_to_missing` | |
| 7.4 | rate limiter tests; `an_indexer_answering_429_is_left_alone_for_its_retry_after`; `a_restart_resumes_a_download` | invariant 15 |
| 7.5 | `a_want_long_out_with_nothing_found_asks_if_still_wanted`; `a_still_wanted_warning_closes_when_it_no_longer_applies` | invariant 16 |
| 8.1 | `adopts_film_folders_and_lists_the_rest`; `a_want_reuses_the_title_a_scan_adopted` | |
| 8.2 | `auto_import_off_lists_new_files_and_keeps_known_ones`; `root_list_says_when_a_quiet_scan_ran`; `in_shadow_mode_with_no_live_want_nothing_under_a_root_changes` | |
| 8.3 | `identifies_films_on_disk`; `reads_an_nfo`; `identifies_films_by_what_they_carry`; `a_misnamed_file_is_identified_and_junk_ignored` | |
| 8.4 | `a_deleted_file_raises_a_warning_and_is_not_wanted_again`; `marking_gone_stops_at_an_empty_root_or_too_many`; `a_refused_root_raises_one_warning_until_a_scan_succeeds` | invariant 14 |
| 8.5 | `bowerbird-engine/tests/file_safety.rs` | |
| 8.6 | `bowerbird-engine/tests/adopted.rs` | |
| 8.7 | `bowerbird-takeover` tests; `a_takeover_profiles_what_is_on_disk_and_fetches_what_is_missing` | |
| 8.8 | `the_adopted_profile_goes_to_titles_without_one_and_no_other` | |
| 8.9 | `a_numbered_set_is_one_film_only_when_certain`; `an_adopted_film_in_pieces_is_upgraded_whole_once_the_library_names_a_profile`; `an_upgrade_beside_a_second_film_leaves_it_and_warns` | |
| 8.10 | `a_root_overlapping_an_own_folder_or_another_root_is_refused`; `nothing_is_placed_in_a_root_that_now_overlaps_the_workspaces` | |
| 9.1 | `shadow_mode_stops_after_the_decision`; `in_shadow_mode_a_live_want_is_placed_and_the_rest_only_decide` | Decide grabbed in shadow mode |
| 9.2 | `setup_first_then_sign_in`; `oidc_sign_in_adds_its_user_and_needs_no_setup`; `tokens_verify_until_removed` | invariant 17 |
| 9.3 | none | No role exists to test |
| 9.4 | `an_agent_changes_config_through_operations_alone` | invariant 19 |
| 9.5 | `backups_follow_the_interval_and_the_oldest_go_past_keep`; `events_before_the_cutoff_go_unless_something_still_needs_them` | |
| 10.1 | `a_release_holds_the_parts_it_names` (case added) | unreleased Parts allowed in a pack |
| 10.3 | none | Only Torznab and qBittorrent plugins exist |
| 10.6 | none | The operator's state, not code |

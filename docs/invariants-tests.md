# Invariants and #159 against their tests

Each invariant in [`INVARIANTS.md`](../INVARIANTS.md) and each statement in [#159](https://github.com/delicatematter/bowerbird/issues/159), with the code that makes it true and the test that fails when it breaks. **Mutated** names the change made to that code to watch the test fail; a test that still passes with the behaviour removed proves nothing. Rows without one were checked by reading the test; "also N" means statement N's mutation also broke this statement's test. Audited on main at 5ae283e (#307).

A change that moves one of these behaviours updates its row.

## Invariants

| # | Code | Test | Mutated |
|---|---|---|---|
| 1 One Library | `Library::of` (`bowerbird-core/src/library.rs`) reads the one item `library`; `Library::refuse_id` refuses any other at load and plan | `a_library_under_another_id_is_refused_at_plan_and_load` | another id accepted |
| 2 Everything has an id | `id::check` (`bowerbird-core/src/id.rs`); `ReleaseId::of` | `parse_refuses_another_entity_or_a_bad_body`; `release_id_is_deterministic`; `no_operation_carries_an_integer_id` | body length unchecked |
| 3 Nobody is anonymous | `routes::authenticate` (`bowerbird-auth`) | `no_operation_is_reachable_without_signing_in`; `anonymous_paths_are_fixed`; `setup_first_then_sign_in`; `forged_expired_and_revoked_sessions_get_the_same_answer`; `a_session_outlives_a_restart_and_ends_at_sign_out_or_a_new_password` | no credential after setup let through |
| 4 Every indexer call is rate limited | `HttpClient::send_limited` (`bowerbird-http`), `RateLimiter` | `a_hundred_searches_at_once_leave_at_the_configured_rate`; `an_indexer_answering_429_is_left_alone_for_its_retry_after`; `a_restart_mid_burst_sends_no_extra_request`; `a_spent_daily_quota_stops_every_call_until_the_next_day` | `wait_turn` skipped; the Store not kept (`keep_rate_limits`). Partly: the rate itself is tested on the limiter alone, the 429 pause, a restart and the daily quota end to end |

## #159

| # | Code | Test | Mutated or note |
|---|---|---|---|
| 1.1 | | `an_agent_picks_adds_and_removes_a_film_over_mcp` (`title_lookup` answers `placement`) | |
| 1.2 | | `an_ambiguous_name_waits_for_a_pick`; `several_fits_wait_for_a_pick_and_take_one` | No search before the match holds by shape: an unmatched Want has no Parts |
| 1.3 | | `all_takes_known_parts_and_future_decides_later_ones`; `specials_join_a_whole_show_only_when_asked_or_chosen` | |
| 1.4 | | `asking_again_changes_the_open_want`; `a_want_reuses_the_title_a_scan_adopted` | `refuse_held` let a second Want through |
| 1.5 | | `cancelling_leaves_the_library_alone` | No pause: no operation offers one |
| 1.6 | `want::fulfil` (`bowerbird-store/src/want.rs`) | `a_want_goes_once_fulfilled_and_the_log_keeps_it`; `a_film_held_in_1080p_is_replaced_by_4k_once_its_profile_prefers_it` | fulfilled Want kept |
| 1.7 | | `a_removed_title_is_hidden_and_not_adopted`; `a_removed_title_stays_removed` | |
| 1.8 | `want::fulfil`; Held in `want::titles` (#340) | `a_film_is_in_the_library_wanted_or_absent`; `titles_filter_page_and_count`; `title_list_finds_a_wanted_title_by_part_of_its_name` | audited with 1.6: fulfilled Want kept |
| 1.9 | `SearchBar` (`ui/src/search.tsx`), `title_search` `local` | `a_local_title_search_answers_from_what_bowerbird_knows`; `ui/scripts/flows.mjs` (playground, not CI) | Partly: CI does not run the UI |
| 1.10 | `want::IN_LIBRARY` in `want::titles` (#340) | `titles_filter_page_and_count`; `a_film_deleted_from_disk_raises_a_warning_and_is_not_downloaded`; `ui/scripts/flows.mjs` (playground, not CI) | Partly: CI does not run the UI |
| 1.11 | `TitleFilter` in `want::titles`; `Library` (`ui/src/pages/Library.tsx`) | `the_library_narrows_by_tag_root_and_resolution`; `ui/scripts/flows.mjs` (playground, not CI) | Partly: CI does not run the UI |
| 2.1 | | `film_cases`; `show_cases`; `codecs`; `hdr_and_audio` | |
| 2.2 | `CompiledProfile::fit` (`bowerbird-rules/src/compiled_profile.rs`); `Profile::validate` (`bowerbird-core/src/profile.rs`) | `a_release_meets_the_first_level_of_its_resolution_and_size`; `sizes_are_per_hour_of_running_time`; `levels_need_sane_numbers`; `the_old_form_is_refused_with_a_way_out` | last meeting Level taken |
| 2.3 | `CompiledProfile::upgrade` | `better_is_a_higher_level_or_on_target_where_the_file_is_not`; `better_is_a_higher_level_or_on_target_once`; `a_higher_level_replaces_a_lower_once_choosing_time_passed` (`bowerbird-engine/tests/choosing.rs`) | lower Level better; same Level better when the file is on target |
| 2.4 | `CompiledProfile::fit`, the on-target test | `nothing_outside_every_levels_range_meets_one`; `on_target_is_within_the_tolerance`; `the_edge_of_the_tolerance_is_on_target` and every examples row of choosing.md (`bowerbird-engine/tests/choosing.rs`) | tolerance `<=` made `<` |
| 2.5 | | `a_file_on_target_is_never_replaced_within_its_level`; `closer_but_still_off_target_replaces_nothing`; `a_proper_of_what_is_held_is_not_better` | also 2.3 |
| 2.6 | `CompiledProfile::upgrade`, `wants_better`; the Profile lives on the Title (`want_set`) | `a_file_on_target_is_never_replaced_within_its_level`; `a_level_without_a_target_has_no_on_target_zone`; `upgrades_climb_the_levels_to_the_target_and_retire_the_old_file`; `a_film_held_in_1080p_is_replaced_by_4k_once_its_profile_prefers_it` | also 2.3 |
| 2.7 | | `builtin_profiles_compile` | |
| 2.8 | `Engine::set_profile` (`bowerbird-engine/src/engine.rs`) | `a_profile_change_while_collecting_judges_again_and_moves_the_choice`; `a_profile_change_while_missing_searches_at_once`; `a_profile_picked_just_after_placing_goes_to_the_title` (`bowerbird-engine/tests/choosing.rs`) | |
| 3.1 | `feed::Read::page` (`bowerbird-engine/src/feed.rs`), `pacing.rs` comb | `pages_back_to_the_cursor`; `a_poll_pages_back_to_its_cursor_and_a_gap_opens_past_the_bound`; `a_wanted_film_comes_from_the_feed_with_no_search`; `without_a_feed_missing_parts_are_searched_daily`; `with_a_feed_the_comb_searches_slowly_oldest_first` | cursor never reached |
| 3.2 | | `never_searched_is_due_at_once_and_running_is_not_due`; `the_comb_runs_at_its_rate_and_hurries_after_a_gap` | |
| 3.3 | | `upgrades_climb_the_levels_to_the_target_and_retire_the_old_file`; `a_film_held_in_1080p_is_replaced_by_4k_once_its_profile_prefers_it` | Partly: no test that the comb takes upgrades in turn |
| 3.4 | | `a_season_s_missing_episodes_are_one_search` | season grouping off |
| 3.5 | | `a_want_goes_from_pending_to_fulfilled` (`Engine::search`, what `want_search` runs) | |
| 4.1 | | `one_reject_rejects_and_every_rule_runs`; `ranks_by_level_and_says_why_each_lost` | |
| 4.2 | | `a_release_matches_by_name_alias_or_id` | |
| 4.3 | `Rank` Parts rung (`bowerbird-rules/src/rank.rs`), `pacing.rs` season grouping | `each_rung_decides_only_when_those_above_are_equal`; `among_equals_a_proper_then_seeders_then_the_indexer_decide`; `a_pack_beats_singles_of_a_higher_level`; `a_season_s_missing_episodes_are_one_search` | Parts rung made equal |
| 4.4 | | `a_release_holds_the_parts_it_names` | skipped Parts allowed in a pack |
| 4.5 | `decide::fill`, `PackParts` (`bowerbird-engine/src/decide.rs`) | `five_singles_beat_the_pack`; `a_pack_with_two_missing_fills_them_and_keeps_the_rest`; `a_pack_while_a_single_downloads_leaves_it_and_fills_the_rest`; `a_season_pack_is_not_taken_for_one_missing_episode` | more than one missing made one or more |
| 4.6 | `job::collect`, `CompiledProfile::choose_after_seconds` | `it_collects_until_choose_after_hours_from_the_first_better_release`; `a_want_added_after_the_release_chooses_at_once`; `a_restart_while_collecting_chooses_on_time` (`bowerbird-engine/tests/choosing.rs`) | |
| 5.1 | | `a_torrent_held_outside_the_category_is_not_claimed` | category check removed |
| 5.2 | | `a_failed_download_is_refused_and_the_next_release_placed`; `a_download_stalls_after_its_limit_without_progress`; `a_link_that_answers_4xx_refuses_the_release` | |
| 5.3 | `live::run` (`bowerbird-events/src/live.rs`) | `a_running_download_reports_progress_and_each_step_an_event`; `a_fresh_stream_says_reload_at_the_newest_event_then_follows_the_log`; `a_reconnect_resumes_after_the_last_event_seen_in_order` | Events no longer wake the stream |
| 5.4 | `verify::verify` (`bowerbird-engine/src/verify.rs`), `Unpack` | `verify_table`; `an_avi_sample_is_refused_like_a_matroska_one`; `a_stored_rar_set_is_unpacked_verified_and_placed`; `a_disc_image_is_placed_only_when_the_setting_allows`; `an_encrypted_release_is_refused_with_its_reason` | sample length check removed |
| 5.5 | | `default_scheme_writes_what_radarr_writes`; `an_episode_goes_in_its_season_folder` | also 8.11 |
| 5.6 | | `a_probe_leaves_nothing_and_always_copies`; `a_root_it_may_not_write_is_read_only_and_untouched`; `zfs_is_the_default` | Partly: block sharing on real ZFS is checked by hand with `place_file` |
| 5.7 | `tag::classify` (`bowerbird-core/src/tag.rs`), run at match and refresh (`bowerbird-store/src/tag.rs`); `placement_script::choose` (`bowerbird-library`) | `the_classifier_reads_everything_the_metadata_says`; `one_fit_by_name_and_year_gets_its_ids_poster_and_tags`; `the_script_picks_a_root_and_anything_else_is_the_default`; `the_placement_script_puts_a_standup_special_and_a_drama_in_different_roots` | genres dropped; a named Root ignored; the Root a Title is already in ignored |
| 5.8 | | `kept_by_default_however_long_it_seeds`; `a_placed_download_is_kept_to_seed_by_default` | |
| 5.9 | | `jellyfin_is_told_once_per_film_and_once_per_season_pack`; `a_failure_keeps_the_changes_and_waits_longer_each_time` | |
| 6.1 | | `out_at_the_digital_or_physical_date`; `cinema_only_is_out_after_ninety_days` | |
| 6.2 | | `an_episode_is_out_the_day_after_it_airs` | the day added dropped |
| 6.3 | | `shows_refresh_once_per_interval_never_refreshed_first` | |
| 6.4 | | `a_followed_show_gets_a_want_for_a_new_episode`; `a_show_becomes_a_part_per_episode_and_refresh_adds_new_ones` | |
| 7.1 | `refusal::untried`, `refusal_clear { keep }` | `a_part_needs_help_after_max_failures_in_a_row`; `a_part_that_stops_with_releases_left_says_so_and_tries_them_when_asked` (`stubs_flow.rs`) | needs help at once |
| 7.2 | | `an_upgrade_under_the_same_name_finishes_after_a_crash_at_each_point`; `upgrades_climb_the_levels_to_the_target_and_retire_the_old_file`; `a_restart_while_collecting_chooses_on_time` | |
| 7.3 | | `nothing_acceptable_sends_the_part_back_to_missing` | |
| 7.4 | | rate limiter tests; `an_indexer_answering_429_is_left_alone_for_its_retry_after`; `a_restart_resumes_a_download` | also invariant 4 |
| 7.5 | `warning::ask_still_wanted` (`bowerbird-store/src/warning.rs`); Decide sends the Part back to missing | `a_want_long_out_with_nothing_found_asks_if_still_wanted` (case added); `a_still_wanted_warning_closes_when_it_no_longer_applies`; `nothing_acceptable_sends_the_part_back_to_missing`; `a_month_of_finding_nothing_keeps_one_job_per_part` | out-date compared to today, not the cutoff (survived before the added case) |
| 7.6 | `warning::dismiss`, `warning::raise`, `warning::again` (`bowerbird-store/src/warning.rs`) | `a_dismissed_warning_stays_open_and_shows_again_when_raised_again` | |
| 8.1 | | `adopts_film_folders_and_lists_the_rest`; `a_want_reuses_the_title_a_scan_adopted` | |
| 8.2 | | `auto_import_off_lists_new_files_and_keeps_known_ones`; `root_list_says_when_a_quiet_scan_ran`; `in_shadow_mode_with_no_live_want_nothing_under_a_root_changes` | |
| 8.3 | | `identifies_films_on_disk`; `reads_an_nfo`; `identifies_films_by_what_they_carry`; `a_misnamed_file_is_identified_and_junk_ignored` | |
| 8.4 | `library_scan` marks the Part skipped and raises `file_gone` | `a_deleted_file_raises_a_warning_and_is_not_wanted_again`; `a_film_deleted_from_disk_raises_a_warning_and_is_not_downloaded`; `a_removed_title_stays_removed`; `marking_gone_stops_at_an_empty_root_or_too_many`; `a_refused_root_raises_one_warning_until_a_scan_succeeds` | gone Part set missing |
| 8.5 | `Engine::remove_title` (`delete_removed_files`), `want::cancel_in` | `bowerbird-engine/tests/file_safety.rs`; `removing_a_title_keeps_its_files_unless_settings_permit` (new); `removing_a_title_deletes_its_videos_and_nothing_else`; `cancelling_leaves_the_library_alone` | setting ignored, always delete (no test failed before the new one) |
| 8.6 | | `bowerbird-engine/tests/adopted.rs` | |
| 8.7 | | `bowerbird-import` tests; `setup_imports_what_radarr_and_sonarr_hold` | |
| 8.8 | | `the_adopted_profile_goes_to_titles_without_one_and_no_other` | |
| 8.9 | | `a_numbered_set_is_one_film_only_when_certain`; `an_adopted_film_in_pieces_is_upgraded_whole_once_the_library_names_a_profile`; `an_upgrade_beside_a_second_film_leaves_it_and_warns` | |
| 8.10 | | `a_root_overlapping_an_own_folder_or_another_root_is_refused`; `nothing_is_placed_in_a_root_that_now_overlaps_the_workspaces` | |
| 8.11 | `naming::placed_path` (`bowerbird-library/src/naming.rs`) | `existing_folders_are_kept_and_new_ones_have_the_year` | year not required; existing folder not kept |
| 9.1 | | `shadow_mode_stops_after_the_decision`; `in_shadow_mode_a_live_want_is_placed_and_the_rest_only_decide` | Decide grabbed in shadow mode |
| 9.2 | | `setup_first_then_sign_in`; `a_first_oidc_sign_in_adds_its_user_and_ends_setup`; `tokens_verify_until_removed` | also invariant 3 |
| 9.3 | | none | No role exists to test |
| 9.4 | | `an_agent_changes_config_through_operations_alone` | also 9.6 |
| 9.5 | | `events_before_the_cutoff_go_unless_something_still_needs_them` | |
| 9.6 | `Config::apply` (`bowerbird-config/src/config.rs`) | `apply_writes_records_and_notifies`; `an_agent_changes_config_through_operations_alone` | files not written |
| 9.7 | `DownloadLink::marked`, `IndexerProtocol::fetch_link`, `bowerbird_http::redact` | `an_indexer_key_in_a_link_query_stays_in_the_requests`; `an_indexer_passkey_in_a_link_path_stays_in_the_requests` | links left unmarked (#334) |
| 10.1 | | `a_release_holds_the_parts_it_names` (case added) | unreleased Parts allowed in a pack |
| 10.3 | | none | Only Torznab and qBittorrent plugins exist |
| 10.6 | | none | Not code |

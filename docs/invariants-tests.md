# Invariants and #159 against their tests

Each invariant in [`INVARIANTS.md`](../INVARIANTS.md) and each statement in [#159](https://github.com/delicatematter/bowerbird/issues/159), and the Aims, with the code that makes it true and the test that fails when it breaks. **Mutated** names the change made to that code to watch the test fail; a test that still passes with the behaviour removed proves nothing. Rows without one were checked by reading the test; "also N" means statement N's mutation also broke this statement's test. Audited on main at 5ae283e (#307).

A change that moves one of these behaviours updates its row.

## Invariants

| # | Code | Test | Mutated |
|---|---|---|---|
| 1 One Library | `Library::of` (`bowerbird-core/src/library.rs`) reads the one item `library`; `Library::refuse_id` refuses any other at load and save | `a_library_under_another_id_is_refused_at_check_and_load` | another id accepted |
| 2 Everything has an id | `id::check` (`bowerbird-core/src/id.rs`); `ReleaseId::of` | `parse_refuses_another_entity_or_a_bad_body`; `release_id_is_deterministic`; `no_operation_carries_an_integer_id` | body length unchecked |
| 3 Nobody is anonymous | `routes::authenticate` (`bowerbird-auth`); `live::still_valid` (`bowerbird-events`) re-checks an open Live stream | `no_operation_is_reachable_without_signing_in`; `anonymous_paths_are_fixed`; `setup_first_then_sign_in`; `forged_expired_and_revoked_sessions_get_the_same_answer`; `a_session_outlives_a_restart_and_ends_at_sign_out_or_a_new_password`; `a_new_password_ends_every_session_of_its_user_at_once`; `removing_a_user_ends_their_sessions_and_tokens_at_once`; `a_live_stream_ends_within_a_tick_of_its_credential` | no credential after setup let through |
| 4 Every indexer call is rate limited | `HttpClient::send_limited` (`bowerbird-http`), or `send_in_turn` with the `Turn` only `HttpClient::turn` gives; `RateLimiter` | `a_hundred_searches_at_once_leave_at_the_configured_rate`; `a_pause_is_honoured_until_it_ends_and_spares_other_services`; `a_restart_mid_burst_grants_no_fresh_burst`; `a_spent_daily_quota_waits_for_the_next_day_across_a_restart`; `every_request_to_an_indexer_waits_its_turn`; `a_paused_indexer_sends_nothing_by_any_path`; `indexer_requests_go_through_the_rate_limit` | `wait_turn` skipped; the Store not kept (`keep_rate_limits`); `send_raw` or `follow_link` sending with `HttpClient::send` |
| 5 One Rust binary: no temporary folder | `temp_store = MEMORY` in `store::open` (`bowerbird-store/src/store.rs`) | `a_store_creates_no_temporary_file` (`bowerbird-store/tests/temp_files.rs`) | `temp_store` left at its default |
| 6 No plaintext secrets: a Release link | `mark_unlisted` (`bowerbird-core/src/access.rs`) in the Contract check (`bowerbird-indexers/src/listing.rs`) against the script's `plain_params` | `a_key_under_an_unlisted_name_is_never_stored_and_a_path_key_is_marked`; `a_link_with_an_unlisted_key_is_dropped_naming_it`; `every_place_a_key_may_sit_is_marked_unless_listed` | the Contract's `mark_unlisted` check removed |
| 6 No plaintext secrets: a value typed into a Secret name field at load | `drop_secret_values` (`bowerbird-settings/src/field.rs`), run by `Settings::claim` and by `AnyKind::drop_secret_values` (`bowerbird-config/src/config.rs`); a save writes it out of `settings.yaml` (`SavedSettings::prepare`) | `a_value_in_a_secret_field_of_settings_yaml_is_left_out_at_load` (every Secret field from `settings_get`'s Fields); `a_secret_name_under_its_section_loads`; `a_value_in_a_config_items_secret_field_is_never_answered_or_logged` | the settings check let any value through; the Config check let any value through; the save kept the left-out key |
| 6 No plaintext secrets: a refused Config item is not shown back | `item`, `hide` and `check_loaded` (`bowerbird-config/src/config.rs`) | `a_refused_items_secret_field_is_not_answered` (`bowerbird-config/tests/refused_item.rs`) | `hide` made a no-op; the load's Secret-not-its-own refusal kept for an unset name |
| 6 No plaintext secrets: URL fields | `url_field::check` (`bowerbird-core/src/url_field.rs`) in each URL field's `validate` | `a_url_carrying_a_credential_is_refused_unechoed` | userinfo let through |

## Aims

| Aim | Code | Test | Mutated |
|---|---|---|---|
| Few dependencies, patched automatically: known vulnerabilities watched for | `advisories.yml` daily on main, opening or updating one `security` issue (`.github/report-advisories.sh`); ci.yml's `cargo deny` and `UI advisories` on every PR | none: CI run | slab 0.4.10 and lodash 4.17.20 pinned (#953): both checks failed in CI and in `advisories.yml`, which opened #965 and updated it on the next run instead of opening a second |

## #159

| # | Code | Test | Mutated or note |
|---|---|---|---|
| 1.1 | | none: local run (#456) | |
| 1.2 | | `a_film_with_no_year_waits_for_a_pick_and_takes_one`, `an_exact_tie_takes_the_sources_first`; the rest: local run (#456) | No search before the match holds by shape: an unmatched Want has no Parts |
| 1.3 | | `all_takes_known_parts_and_future_decides_later_ones`; `specials_join_a_whole_show_only_when_asked_or_chosen` | |
| 1.4 | | `asking_again_changes_the_open_want`; `a_want_reuses_the_title_a_scan_adopted` | `refuse_held` let a second Want through |
| 1.5 | | `cancelling_leaves_the_library_alone` | No pause: no operation offers one |
| 1.6 | `want::fulfil` (`bowerbird-store/src/want.rs`) | `a_fulfilled_want_stays_done_and_is_logged_once`; `a_show_is_done_once_it_ends_and_reopens_when_it_returns` | refresh not calling `fulfil` |
| 1.7 | | `a_removed_title_is_hidden_and_not_adopted`; `a_removed_title_stays_removed` | |
| 1.8 | `want::fulfil`; Held in `want::titles` (#340) | `a_film_is_in_the_library_wanted_or_absent`; `titles_filter_page_and_count` | audited with 1.6 |
| 1.9 | `SearchBar` (`ui/src/search.tsx`), `title_search` `local` | none: local run (#456) | None |
| 1.10 | `want::IN_LIBRARY` in `want::titles` (#340) | `titles_filter_page_and_count` | Partly: CI does not run the UI |
| 1.11 | `title_list` (`crates/bowerbird-engine/src/operations.rs`); `Library` (`ui/src/pages/Library.tsx`) | `a_title_is_under_the_media_path_it_belongs_to` (`crates/bowerbird-engine/tests/library_tabs.rs`); the rest: local run (#456) | None |
| 2.1 | | `film_cases`; `show_cases`; `codecs`; `hdr_and_audio` | |
| 2.2 | `CompiledProfile::fit` (`bowerbird-rules/src/compiled_profile.rs`); `Profile::validate` (`bowerbird-core/src/profile.rs`) | `a_release_meets_the_first_level_of_its_resolution_and_size`; `sizes_are_per_hour_of_running_time`; `levels_need_sane_numbers` | last meeting Level taken |
| 2.3 | `CompiledProfile::upgrade` | `better_is_a_higher_level_or_on_target_where_the_file_is_not`; `better_is_a_higher_level_or_on_target_once`; `a_higher_level_replaces_a_lower_once_choosing_time_passed` (`bowerbird-engine/tests/choosing.rs`); `without_a_target_a_higher_level_still_replaces` | lower Level better; same Level better when the file is on target |
| 2.4 | `CompiledProfile::fit`, the on-target test | `nothing_outside_every_levels_range_meets_one`; `on_target_is_within_the_tolerance`; `the_edge_of_the_tolerance_is_on_target` and every examples row of choosing.md (`bowerbird-engine/tests/choosing.rs`) | tolerance `<=` made `<` |
| 2.5 | | `a_file_on_target_is_never_replaced_within_its_level`; `closer_but_still_off_target_replaces_nothing`; `a_proper_of_what_is_held_is_not_better`; `without_a_target_a_file_in_range_is_kept` (`compiled_profile.rs` and `choosing.rs`) | also 2.3 |
| 2.6 | `CompiledProfile::upgrade`, `wants_better`; the Profile lives on the Title (`want_set`) | `a_file_on_target_is_never_replaced_within_its_level`; `a_level_without_a_target_has_no_on_target_zone`; `without_a_target_a_file_outside_its_levels_range_is_kept`; `a_target_cleared_while_collecting_an_upgrade_takes_nothing`; `upgrades_climb_the_levels_to_the_target_and_retire_the_old_file`; `a_done_film_takes_a_higher_level_from_a_feed_and_is_never_searched`; `a_cancelled_wants_file_is_never_upgraded`; `an_open_wants_file_is_searched_and_taken_on_target`; `an_adopted_film_gets_a_done_want_that_a_feed_still_upgrades` (`bowerbird-engine/tests/better_copies.rs`) | also 2.3 |
| 2.7 | | `builtin_profiles_compile` | |
| 2.8 | `Engine::set_profile`, `Engine::set_title` (`bowerbird-engine/src/engine.rs`) | `a_profile_change_while_collecting_judges_again_and_moves_the_choice`; `a_profile_change_while_missing_searches_at_once`; `a_profile_picked_just_after_placing_goes_to_the_title`; `a_new_profile_wanting_better_searches_a_held_episode_at_once`; `a_new_profile_met_by_the_held_file_searches_nothing`; `a_held_titles_collecting_upgrade_is_judged_again_under_a_new_profile`; `title_set_on_a_wanted_title_is_want_set` (`bowerbird-engine/tests/choosing.rs`) | |
| 3.1 | `feed::Read::page` (`bowerbird-engine/src/feed.rs`), `pacing.rs` comb | `pages_back_to_the_cursor`; `a_poll_pages_back_to_its_cursor_and_a_gap_opens_past_the_bound`; `a_wanted_film_comes_from_the_feed_with_no_search`; `without_a_feed_missing_parts_are_searched_daily`; `with_a_feed_the_comb_searches_slowly_oldest_first`; `two_hundred_episodes_wanting_better_keep_the_combs_pace` | cursor never reached |
| 3.2 | | `never_searched_is_due_at_once_and_running_is_not_due`; `the_comb_runs_at_its_rate_and_hurries_after_a_gap` | |
| 3.3 | | `upgrades_climb_the_levels_to_the_target_and_retire_the_old_file`; the rest: local run (#456) | Partly: no test that the comb takes upgrades in turn |
| 3.4 | `search_query`, `episode_matcher::match_files` | `a_season_s_missing_episodes_are_one_search`; `a_season_of_an_anime_is_found_by_name_and_placed_by_absolute_number` | season grouping off; Absolute numbers not matched |
| 3.5 | | `a_want_goes_from_pending_to_fulfilled` (`Engine::search`, what `want_search` runs); `want_search_for_a_title_searches_a_held_episode_its_profile_wants_better_than` | |
| 3.6 | `indexer_script_contract` (`bowerbird-indexers/src/indexer_script_contract.rs`); `indexer_test` and `run_recorded` (`operations.rs`, `recorded.rs`); `Indexers::unsaved`; `script_failure`; `indexer_list`'s `origin` | `the_page_adds_a_working_indexer`, `the_pages_login_throws_challenge_on_a_captcha` (`crates/bowerbird/src/adding_an_indexer_script.rs`, every block of [indexer-scripts.md](indexer-scripts.md)); #925: `an_unsaved_script_yields_every_built_in_fixture`, `a_script_s_own_error_comes_back_with_its_line`, `an_unsaved_script_stops_at_the_operation_limit`, `a_login_request_off_the_hosts_is_an_error`; #918: `an_unsaved_indexer_sends_one_page_under_its_rate_limit`, `an_unsaved_indexer_calls_a_saved_indexers_quota`, `an_unsaved_script_whose_hosts_omit_the_site_fails_before_sending`, `an_unsaved_indexer_names_only_secrets_under_its_own_id`; #919: `an_unsaved_indexers_feed_page_comes_back`; #920: `the_contract_names_every_host_function`, `the_contract_schemas_are_the_types`; #921: `the_contract_only_grows`, `removed_and_retyped_are_lost_added_is_gained`; #922: `a_script_error_is_failing`, `a_site_down_is_not_failing`; #923: `an_added_script_names_its_saver_and_a_removed_replacement_restores_the_built_in` | the page's Feed answer `seen` changed, and its `login` throwing `signed_out` for `challenge`: each failed the page test |
| 4.1 | | `one_reject_rejects_and_every_rule_runs`; `ranks_by_level_and_says_why_each_lost` | |
| 4.2 | | `a_release_matches_by_name_alias_or_id` | |
| 4.3 | `Rank` Parts rung (`bowerbird-rules/src/rank.rs`), `pacing.rs` season grouping | `each_rung_decides_only_when_those_above_are_equal`; `without_a_target_the_larger_wins`; `without_a_target_the_largest_in_range_wins`; `with_a_target_the_closest_still_wins`; `without_a_target_the_largest_in_range_is_taken`; `among_equals_a_proper_then_seeders_then_the_indexer_decide`; `a_pack_beats_singles_of_a_higher_level`; `a_season_s_missing_episodes_are_one_search` | Parts rung made equal; size rung counted only with a target |
| 4.4 | | `a_release_holds_the_parts_it_names` | skipped Parts allowed in a pack |
| 4.5 | `decide::fill`, `PackParts` (`bowerbird-engine/src/decide.rs`) | `five_singles_beat_the_pack`; `a_pack_with_two_missing_fills_them_and_keeps_the_rest`; `a_pack_while_a_single_downloads_leaves_it_and_fills_the_rest` | more than one missing made one or more |
| 4.6 | `job::collect`, `CompiledProfile::choose_after_seconds` | `it_collects_until_choose_after_hours_from_the_first_better_release`; `a_want_added_after_the_release_chooses_at_once`; `a_restart_while_collecting_chooses_on_time` (`bowerbird-engine/tests/choosing.rs`) | |
| 5.1 | | `a_torrent_already_held_is_claimed_only_in_the_category` | category check removed |
| 5.2 | | `a_download_stalls_after_its_limit_without_progress`; `a_link_that_answers_4xx_refuses_the_release`; the rest: local run (#456) | |
| 5.3 | `live::run` (`bowerbird-events/src/live.rs`); `Engine::read_live_progress` (`bowerbird-engine/src/live_progress.rs`) | `a_fresh_stream_says_reload_at_the_newest_event_then_follows_the_log`; `a_reconnect_resumes_after_the_last_event_seen_in_order`; `running_downloads_are_read_every_two_seconds_only_while_a_live_stream_is_open` | Events no longer wake the stream; reads with no stream open, every 1 s, one Nudge per Download |
| 5.4 | `verify::verify` (`bowerbird-engine/src/verify.rs`), `Unpack` | `verify_table`; `an_avi_sample_is_refused_like_a_matroska_one`; `a_disc_image_is_placed_only_when_the_setting_allows` | sample length check removed |
| 5.5 | | `films_are_named_as_radarr_names_them`; `an_episode_goes_in_its_season_folder`; `a_multi_episode_file_names_them_all_and_reads_back` | also 8.11 |
| 5.6 | | `a_probe_leaves_nothing_and_always_copies`; `a_media_path_it_may_not_write_is_read_only_and_untouched`; `zfs_is_the_default` | Partly: block sharing on real ZFS cannot be told from a copy by trying it; `media_path_list` assumes it on ZFS |
| 5.7 | `tag::classify` (`bowerbird-core/src/tag.rs`), run at match and refresh (`bowerbird-store/src/tag.rs`); `media_path_choice::choose` (`bowerbird-library`) | `the_classifier_reads_everything_the_metadata_says`; `one_fit_by_name_and_year_gets_its_ids_poster_and_tags`; `a_title_goes_to_the_first_media_path_with_a_rule_it_matches`; `a_library_with_rules_places_as_before` | genres dropped; a placement rule or the Media paths' order ignored; the Media path a Title is already in ignored |
| 5.8 | | `kept_by_default_however_long_it_seeds`; the rest: local run (#456) | |
| 5.9 | | `a_failure_keeps_the_changes_and_waits_longer_each_time`; the rest: local run (#456) | |
| 6.1 | | `out_at_the_digital_or_physical_date`; `cinema_only_is_out_after_ninety_days` | |
| 6.2 | | `an_episode_is_out_the_day_after_it_airs` | the day added dropped |
| 6.3 | | none: local run (#456) | |
| 6.4 | | `a_new_episode_joins_the_one_want_and_without_one_is_skipped`; `a_show_becomes_a_part_per_episode_and_refresh_adds_new_ones` | |
| 7.1 | `refusal::back_to_work`, `refusal_clear { keep }` | `ten_refusals_in_a_row_and_the_eleventh_is_taken`; `a_part_an_old_build_stopped_after_refusals_goes_back_to_work` | no limit: an eleventh refused too |
| 7.2 | | `an_upgrade_under_the_same_name_finishes_after_a_crash_at_each_point`; `an_upgrade_under_the_same_name_whose_rename_fails_keeps_the_old_file`; `placer` `a_failed_upgrade_under_the_same_name_keeps_the_held_file`; `upgrades_climb_the_levels_to_the_target_and_retire_the_old_file`; `a_restart_while_collecting_chooses_on_time` | |
| 7.3 | | `nothing_acceptable_sends_the_part_back_to_missing` | |
| 7.4 | `Engine::indexer_failed`, `Engine::indexer_worked`; Fetch's `Unavailable` arm waits | rate limiter tests; `a_restart_resumes_a_download`; `a_script_error_is_failing`; `a_failing_indexer_leaves_the_others_working`; `a_page_failing_the_contract_fails_closed_with_its_reason`; `an_unavailable_client_raises_one_warning_its_next_answer_closes`; `a_release_waits_out_a_client_that_does_not_answer` | also invariant 4; a failed poll dropping the round's other Feeds; an unanswered add refusing the Release; `mostly_dropped` read as `changed` |
| 7.5 | `warning::ask_still_wanted` (`bowerbird-store/src/warning.rs`); Decide sends the Part back to missing | `a_want_long_out_with_nothing_found_asks_if_still_wanted` (case added); `a_still_wanted_warning_closes_when_it_no_longer_applies`; `nothing_acceptable_sends_the_part_back_to_missing`; `a_month_of_finding_nothing_keeps_one_job_per_part` | out-date compared to today, not the cutoff (survived before the added case) |
| 7.6 | `warning::dismiss`, `warning::raise`, `warning::again` (`bowerbird-store/src/warning.rs`) | none: local run (#456) | |
| 8.1 | | `adopts_film_folders_and_lists_the_rest`; `a_want_reuses_the_title_a_scan_adopted` | |
| 8.2 | | `auto_adopt_off_lists_new_files_and_keeps_known_ones`; the rest: local run (#456) | |
| 8.3 | | `identifies_films_on_disk`; `reads_an_nfo`; `identifies_films_by_what_they_carry`; `an_id_in_a_folder_name_is_its_own_title`; `a_plain_folder_never_joins_the_title_of_an_id_folder`; the rest: local run (#456) | |
| 8.4 | `library_scan` marks the Part skipped and raises `file_gone` | `a_deleted_file_raises_a_warning_and_is_not_wanted_again`; `a_removed_title_stays_removed`; `marking_gone_stops_at_an_empty_media_path_or_too_many`; `a_refused_media_path_raises_one_warning_until_a_scan_succeeds` | gone Part set missing |
| 8.5 | `Engine::remove_title` (`delete_removed_files`), `want::cancel_in` | `bowerbird-engine/tests/file_safety.rs`; `removing_a_title_keeps_its_files_unless_settings_permit` (new); `removing_a_title_deletes_its_videos_and_nothing_else`; `cancelling_leaves_the_library_alone` | setting ignored, always delete (no test failed before the new one) |
| 8.6 | | `bowerbird-engine/tests/adopted.rs` | |
| 8.7 | | `bowerbird-import` tests; the rest: local run (#456) | |
| 8.8 | | `the_adopted_profile_goes_to_titles_without_one_and_no_other` | |
| 8.9 | | `a_numbered_set_is_one_film_only_when_certain`; `an_upgrade_beside_a_second_film_leaves_it_and_warns`; the rest: local run (#456) | |
| 8.10 | | `a_media_path_overlapping_an_own_folder_or_another_media_path_is_refused`; `nothing_is_placed_in_a_media_path_that_now_overlaps_an_own_folder` | |
| 8.11 | `naming::placed_path` (`bowerbird-library/src/naming.rs`) | `existing_folders_are_kept_and_new_ones_have_the_year`, `only_a_later_namesake_gets_an_id_and_it_reads_back` | year not required; existing folder not kept |
| 9.2 | | `setup_first_then_sign_in`; `an_oidc_sign_in_adds_its_user_once_and_checks_the_id_token`; `an_agent_logs_in_calls_and_is_refused_after_revoke_or_its_days`; `a_token_from_mcp_login_outlives_a_restart_and_ends_at_revoke`; `nobody_resets_another_users_password` | also invariant 3 |
| 9.3 | | none | No role exists to test |
| 9.4 | | none: local run (#456) | |
| 9.5 | | `events_before_the_cutoff_go_unless_something_still_needs_them` | |
| 9.6 | `Config::save` (`bowerbird-config/src/config.rs`) | `a_save_writes_records_and_notifies` | files not written |
| 9.7 | `DownloadLink::marked`, `IndexerProtocol::fetch_link`, `bowerbird_http::redact` | `every_spelling_is_marked_and_filled_back`; `a_marked_link_is_filled_and_its_redirect_to_a_magnet_followed`; `the_indexers_own_values_are_marked_wherever_they_sit` | not mutated against these tests |
| 10.1 | | `a_release_holds_the_parts_it_names` (case added) | unreleased Parts allowed in a pack |
| 10.3 | | none | Only Indexer scripts and qBittorrent plugins exist |
| 10.6 | | none | Not code |

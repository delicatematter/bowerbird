# Behaviors

How Bowerbird behaves today, in plain terms. Behaviour can change; what never changes is in [`INVARIANTS.md`](INVARIANTS.md).

A pull request that changes a behaviour edits its statement here. Under each statement, **Tests** names the tests that fail when it breaks, and **Waits on** names the open issue for what no test holds yet. `every_behavior_names_tests_that_exist` checks both. A Tests line never wraps: the check reads only its first line. **Mutated** is the change made to the code to watch a test fail; "also N" means statement N's mutation broke this one's test too. A statement that goes is struck through, never renumbered, with a `Struck (#<issue>):` line saying why.

## 1. What you ask for

- **1.1** You ask for a film or a show and choose a profile for how good it should be; you see where it would go before you ask, and may pick another place that could hold it.
  - Tests: `a_person_is_offered_the_choice_its_matches_then_the_rest`; `ui/scripts/media-path-pick.test.ts`
  - Waits on #456: asking from the web UI and through an agent, end to end
- **1.2** Bowerbird first confirms which film or show you mean, by default on Radarr's metadata service for films and Sonarr's Skyhook for shows, which need no key, or on TMDB, and searches nothing until it has; when several share the exact name and year, it takes the one the metadata service lists first; one with exactly the name and year wins over one that only shares an alternative title or a name with a year or country added; and when the name is otherwise ambiguous, it waits for you or an agent to pick.
  - Tests: `a_film_with_no_year_waits_for_a_pick_and_takes_one`; `an_exact_tie_takes_the_sources_first`; `an_exact_name_and_year_wins_over_an_alias_or_a_suffix`
  - Waits on #456: the rest
  - Mutated: no search before the match holds by shape: an unmatched Want has no Parts
- **1.3** For a show you choose which seasons or episodes you want, and separately whether episodes announced later should come too; by default you get everything but the specials, now and later; on the show's page each season switches on or off, which adds it to the request or takes out that season alone, and switching off the newest season also stops later episodes.
  - Tests: `all_takes_known_parts_and_future_decides_later_ones`; `specials_join_a_whole_show_only_when_asked_or_chosen`; `a_chosen_season_fetches_its_episode_announced_later`; `a_season_clicked_on_a_done_shows_page_reopens_it_and_off_closes_it`; `ui/scripts/scope-adding.test.ts`
  - Code: `seasonClick` (`ui/src/scope-adding.ts`)
- **1.4** A film or show has one request for its whole life, and asking again for one already on disk or cancelled earlier reuses it, so nothing is downloaded twice; asking again for one already asked for adds the seasons and episodes it names to what was asked before, never takes any away, opens a cancelled one again and a done one when it adds something, and changes the profile only when it names another.
  - Tests: `asking_again_changes_the_open_want`; `a_want_reuses_the_title_a_scan_adopted`; `widening_takes_the_union`; `asking_for_another_season_widens_the_done_want_and_reopens_it`; `asking_after_a_cancel_widens_the_same_want_back`; `a_cancelled_film_asked_again_takes_the_default_scope`; `asking_again_for_a_removed_title_brings_it_back`; `the_first_start_gives_each_title_one_want_or_none` (`crates/bowerbird/tests/kept_state.rs`); `the_first_start_moves_follow_onto_the_want_once`
  - Code: `want::widen`, `Scope::widened`; `first_start` (`bowerbird-store/src/first_start.rs`) for an older store
- **1.5** There is no pause; cancelling stops new downloads and keeps the files already there, and the request stays, reading cancelled, until it is asked for again.
  - Tests: `cancelling_leaves_the_library_alone`; `a_cancel_stops_the_download_and_keeps_the_held_files`; `a_scope_narrowed_to_nothing_reads_cancelled`
  - Code: `want::cancel_in`, `Scope::nothing`
  - Mutated: no pause: no operation offers one
- **1.6** A request stays once everything it asked for is in the library and then reads as done, except a show's while episodes announced later may still come; a done show's request opens again when new episodes join it; an episode the source no longer lists, or one of an ended show with no air date, does not hold a request open, and how good the files are plays no part in it; the profile stays with the film or show.
  - Tests: `a_fulfilled_want_stays_done_and_is_logged_once`; `a_show_is_done_once_it_ends_and_reopens_when_it_returns`; `an_ended_show_is_done_without_a_dropped_or_undated_episode`; `a_dropped_part_lets_its_want_be_done_and_a_relisted_one_reopens_it`; `a_dropped_part_raises_no_still_wanted_and_settles_an_open_one`; `want_get_of_a_deleted_want_answers_its_last_snapshot`; `a_done_wants_old_events_and_jobs_go_and_an_open_ones_stay`; one core test per row of #1057's done table, `a_film_held_is_done_at_once_whatever_its_quality` to `a_dropped_part_counts_only_with_a_file`
  - Code: `want::fulfil` (`bowerbird-store/src/want.rs`); `WantProgress::done`, `Scope::closed`, `counts_toward_done` (`bowerbird-core/src/want.rs`)
  - Mutated: refresh not calling `fulfil`
- **1.7** Removing a film or show from the library hides it and neither a scan nor an import will take it in again; asking for it again, or matching a request to it, brings it back, with the files it left on disk.
  - Tests: `a_removed_title_is_hidden_and_not_adopted`; `a_removed_title_stays_removed`; `an_import_leaves_a_removed_title_removed`; `a_removed_title_asked_again_adopts_its_kept_file_at_once`; `a_want_matched_to_a_removed_title_adopts_its_kept_file`; `a_strangers_file_at_the_kept_files_path_is_neither_adopted_nor_replaced`
  - Code: `want::bring_back`
  - Mutated: `adopts_nothing` passed to `want_match`; the import's two `SkipReason::Removed` checks off
- **1.8** A film is always exactly one of these: in the library, asked for, or neither.
  - Tests: `a_film_is_in_the_library_wanted_or_absent`; `titles_filter_page_and_count`
  - Code: `want::fulfil`; Held in `want::titles` (#340)
  - Mutated: audited with 1.6
- **1.9** One search field on every page finds a film or show by name as you type, first among what Bowerbird already knows and then on the metadata source; one you have or asked for opens its page, and asking for another starts on the profile you last asked with, 4k-preferred until then; changing the profile of something you already have does not move that.
  - Tests: `each_user_starts_on_4k_then_their_own_last_pick`
  - Waits on #456: the search field
  - Code: `SearchBar` (`ui/src/search.tsx`), `title_search` `local`
- **1.10** The library shows only films and shows with a file on disk: one asked for with nothing arrived yet is listed only among your requests, joins the library when its first file arrives, and leaves it when its last file is gone.
  - Tests: `titles_filter_page_and_count`
  - Code: `want::IN_LIBRARY` in `want::titles` (#340)
  - Mutated: partly: CI does not run the UI
- **1.11** The library can be narrowed by name, by library place, tag and the quality held, and sorted by name, year, when it arrived or size, and a reload keeps that view.
  - Tests: `a_title_is_under_the_media_path_it_belongs_to` (`crates/bowerbird-engine/tests/library_tabs.rs`)
  - Waits on #456: the rest
  - Code: `title_list` (`crates/bowerbird-engine/src/operations.rs`); `Library` (`ui/src/pages/Library.tsx`)
- **1.12** Each request reads as one word for where it stands, such as needs help, downloading, choosing or missing, the same on every page, and the list of requests shows the most urgent first, or what comes out soonest, and leaves out done and cancelled ones unless you ask for them.
  - Tests: `no_tracker_and_no_place_apply_only_with_something_to_search`; `every_operation_serving_a_want_gives_it_the_same_word`; `want_list_hides_done_and_cancelled_unless_named`; `with_its_only_tracker_removed_a_want_reads_no_tracker_until_nothing_is_to_search`; `a_want_whose_download_has_no_byte_reads_not_started`; `ui/scripts/words.test.ts`; `ui/scripts/wants-filter.test.ts`
  - Code: `WantState::of`, `WantState::rank` (`bowerbird-core/src/want.rs`); `want_list`'s `states`; `WANT_STATE_LABEL`, `wantLine` (`ui/src/words.ts`)

## 2. Quality and profiles

- **2.1** A release's quality is what it has: source (TV, web, Blu-ray, remux), resolution, video codec, HDR, audio and size per film or episode, read from the release name and the size the indexer reports.
  - Tests: `film_cases`; `show_cases`; `codecs`; `hdr_and_audio`
- **2.2** A profile is a short list of levels, best first, each a resolution and a size range, with an optional target size.
  - Tests: `a_release_meets_the_first_level_of_its_resolution_and_size`; `sizes_are_per_hour_of_running_time`; `levels_need_sane_numbers`
  - Code: `CompiledProfile::fit` (`bowerbird-rules/src/compiled_profile.rs`); `Profile::validate` (`bowerbird-core/src/profile.rs`)
  - Mutated: last meeting Level taken
- **2.3** A release that meets none of the profile's levels is not taken, however long nothing else appears, and a release is better only when it meets a higher level, or the same level and is close to its target size where the file held is not.
  - Tests: `better_is_a_higher_level_or_on_target_where_the_file_is_not`; `better_is_a_higher_level_or_on_target_once`; `a_higher_level_replaces_a_lower_once_choosing_time_passed` (`crates/bowerbird-engine/tests/choosing.rs`); `without_a_target_a_higher_level_still_replaces`
  - Code: `CompiledProfile::upgrade`
  - Mutated: lower Level better; same Level better when the file is on target
- **2.4** Sizes are per hour of running time, so one level fits an episode and a long film alike.
  - Tests: `nothing_outside_every_levels_range_meets_one`; `on_target_is_within_the_tolerance`; `the_edge_of_the_tolerance_is_on_target` and every examples row of choosing.md (`crates/bowerbird-engine/tests/choosing.rs`)
  - Code: `CompiledProfile::fit`, the on-target test
  - Mutated: tolerance `<=` made `<`
- **2.5** Within a level, a file close to its target size is never replaced, so a 23 GB 4K copy never replaces a 22 GB one; in a level with no target size, any file in its range is kept.
  - Tests: `a_file_on_target_is_never_replaced_within_its_level`; `closer_but_still_off_target_replaces_nothing`; `a_proper_of_what_is_held_is_not_better`; `without_a_target_a_file_in_range_is_kept` (`crates/bowerbird-rules/src/compiled_profile.rs` and `crates/bowerbird-engine/tests/choosing.rs`)
  - Mutated: also 2.3
- **2.6** A copy is replaced only by a better one, judged on what the file measures, not on what its release said. A file whose quality is unknown or meets no level counts as below every level: while the request is open it is searched for and any level replaces it; once it is done, any level from a feed replaces it. A release whose file measures below the level it claimed, or no better than the file it would replace, is turned down and never taken again.
  - Tests: `a_file_is_held_at_the_level_it_measured_not_the_one_claimed`; `a_file_below_the_level_its_release_claimed_is_refused_and_never_taken_again`; `a_replacement_that_measures_no_better_than_the_file_held_is_refused`; `a_replacement_is_judged_over_the_running_time_of_the_file_held` (`crates/bowerbird-engine/tests/choosing.rs`); `a_file_on_target_is_never_replaced_within_its_level`; `a_level_without_a_target_has_no_on_target_zone`; `a_file_outside_every_level_is_replaced_by_any_level`; `a_target_cleared_while_collecting_an_upgrade_takes_nothing`; `upgrades_climb_the_levels_to_the_target_and_retire_the_old_file`; `a_done_film_takes_a_higher_level_from_a_feed_and_is_never_searched`; `a_cancelled_wants_file_is_never_upgraded`; `an_open_wants_file_is_searched_and_taken_on_target`; `an_open_wants_file_meeting_no_level_is_searched_and_replaced`; `a_done_wants_file_meeting_no_level_takes_any_level_from_a_feed_only`; `a_cancelled_wants_file_meeting_no_level_is_never_replaced` (`crates/bowerbird-engine/tests/better_copies.rs`)
  - Code: `CompiledProfile::upgrade`, `wants_better`; the Profile lives on the Title (`want_set`); `falls_short`, `held_file` (`bowerbird-engine/src/engine.rs`)
  - Mutated: also 2.3; a held file measured over the metadata running time; the level check removed; the held-file check removed
- **2.7** Common profiles come built in, among them one that takes only 4K; the one a first request starts on, 4k-preferred, takes 4K near web size and 1080p until 4K is out, and a 4K copy replaces a 1080p one.
  - Tests: `builtin_profiles_compile`
- **2.8** Changing the profile of a film or show takes effect at once: what is being chosen among is judged again under the new one, and anything missing, or, while the request is open, held below what the new one wants, is searched for at once.
  - Tests: `a_profile_change_while_collecting_judges_again_and_moves_the_choice`; `a_profile_change_while_missing_searches_at_once`; `a_profile_picked_just_after_placing_goes_to_the_title`; `a_new_profile_wanting_better_searches_a_held_episode_at_once`; `a_new_profile_met_by_the_held_file_searches_nothing`; `a_held_titles_collecting_upgrade_is_judged_again_under_a_new_profile`; `title_set_on_a_wanted_title_is_want_set` (`crates/bowerbird-engine/tests/choosing.rs`); `asking_with_another_profile_keeps_a_done_want_done`; `title_set_refuses_a_profile_for_a_title_with_no_want` (`crates/bowerbird-engine/tests/asked_again.rs`)
  - Code: `Engine::set_profile`, `Engine::set_title` (`bowerbird-engine/src/engine.rs`)

## 3. Finding releases

- **3.1** Bowerbird follows each indexer's feed of new releases and remembers where it left off; an indexer without a working feed is searched instead, about daily.
  - Tests: `pages_back_to_the_cursor`; `a_poll_pages_back_to_its_cursor_and_a_gap_opens_past_the_bound`; `a_wanted_film_comes_from_the_feed_with_no_search`; `without_a_feed_missing_parts_are_searched_daily`; `with_a_feed_the_comb_searches_slowly_oldest_first`; `two_hundred_episodes_wanting_better_keep_the_combs_pace`
  - Code: `feed::Read::page` (`bowerbird-engine/src/feed.rs`), `pacing.rs` comb
  - Mutated: cursor never reached
- **3.2** Something missing is searched once when it is out or asked for; after that a slow, steady comb works through everything missing, hurrying for a while when a feed may have skipped releases.
  - Tests: `never_searched_is_due_at_once_and_running_is_not_due`; `the_comb_runs_at_its_rate_and_hurries_after_a_gap`; `a_cancelled_want_asked_again_is_searched_at_once`; `a_season_added_to_a_want_is_searched_at_once_and_the_rest_waits`
- **3.3** While a request is open, better copies of what you have are found the same way, from the feeds and the comb, and are also searched for at once when the profile changes or you ask from the film or show page; once it is done nothing is searched for it, and only a release from a feed in a higher level replaces its file.
  - Tests: `upgrades_climb_the_levels_to_the_target_and_retire_the_old_file`; `a_done_film_takes_a_higher_level_from_a_feed_and_is_never_searched`; `an_open_wants_file_is_searched_and_taken_on_target`; `title_get_says_a_done_film_below_the_top_wants_better_and_a_cancelled_one_does_not` (`crates/bowerbird-engine/tests/better_copies.rs`)
  - Waits on #456: the rest
  - Code: `want::available`, `want::available_done`, `CompiledProfile::upgrade_level`
  - Mutated: partly: no test that the comb takes upgrades in turn
- **3.4** When more than one episode of a season is missing, the season is searched as a whole, so a season pack can be taken; a show tagged daily is searched one episode at a time by air date; a show tagged anime is searched by its absolute episode number as well, and a season of it by the show's name alone, so a batch numbered across seasons can be taken.
  - Tests: `a_season_s_missing_episodes_are_one_search`; `a_season_of_an_anime_is_found_by_name_and_placed_by_absolute_number`
  - Code: `search_query`, `episode_matcher::match_files`
  - Mutated: season grouping off; Absolute numbers not matched
- **3.5** A search asked for in the web UI or through an agent runs at once, whatever the schedule.
  - Tests: `a_want_goes_from_pending_to_fulfilled`; `want_search_for_a_title_searches_a_held_episode_its_profile_wants_better_than`
  - Code: `Engine::search`, what `want_search` runs
- **3.6** An indexer is a site Bowerbird reads through a short script; the script only reaches that site, never sees its key, and a release it describes wrongly is dropped and counted; for a site you sign in to, Bowerbird posts its sign-in form with your user name and password and keeps the session cookie the site answers with; it tries a password only once when the site refused it or its answer never came back, and not again, even after a restart, until you change it or clear the hold, and never answers a second factor or CAPTCHA: the indexer shows as a problem. An agent can add a script for a site Bowerbird does not know, test it and save it, with no new version of Bowerbird; it runs under the same limits as a built-in one.
  - Tests: `the_page_adds_a_working_indexer`, `the_pages_login_throws_challenge_on_a_captcha` (`crates/bowerbird/src/adding_an_indexer_script.rs`, every block of [indexer-scripts.md](docs/indexer-scripts.md)); #925: `an_unsaved_script_yields_every_built_in_fixture`, `a_script_s_own_error_comes_back_with_its_line`, `an_unsaved_script_stops_at_the_operation_limit`, `a_login_request_off_the_hosts_is_an_error`; #918: `an_unsaved_indexer_sends_one_page_under_its_rate_limit`, `an_unsaved_indexer_calls_a_saved_indexers_quota`, `an_unsaved_script_whose_hosts_omit_the_site_fails_before_sending`, `an_unsaved_indexer_names_only_secrets_under_its_own_id`; #919: `an_unsaved_indexers_feed_page_comes_back`; #920: `the_contract_names_every_host_function`, `the_contract_schemas_are_the_types`; #921: `the_contract_only_grows`, `removed_and_retyped_are_lost_added_is_gained`; #922: `a_script_error_is_failing`, `a_site_down_is_not_failing`; #923: `an_added_script_names_its_saver_and_a_removed_replacement_restores_the_built_in`
  - Code: `tracker_script_contract` (`bowerbird-indexers/src/tracker_script_contract.rs`); `indexer_test` and `run_recorded` (`operations.rs`, `recorded.rs`); `Indexers::unsaved`; `script_failure`; `tracker_list`'s `origin`
  - Mutated: the page's Feed answer `seen` changed, and its `login` throwing `signed_out` for `challenge`: each failed the page test
- **3.7** Following feeds, searching for what is missing, library scans, looking shows up again and deleting old history each run on a schedule that you can switch off, retime to any length of time from a minute up (`15m`, `6h`, `1d`), or run now from one page, without a restart.
  - Tests: `an_off_schedule_never_runs_but_run_now_still_does`; `retiming_moves_the_next_run_and_it_runs_at_its_new_time`; `reads_a_span_or_the_every_and_unit_older_builds_wrote`; `less_than_a_minute_is_refused`; `run_now_does_the_work_each_schedule_names`; `ui/scripts/schedule-every.test.ts`
  - Mutated: the page's minimum made 1s
- **3.8** Tracker One, Tracker Two and Tracker Three come built in: adding one is picking it by name on the settings page and giving its key or password, and one whose key is missing shows as off while Bowerbird starts without it. Tracker Two and Tracker Three count a sign-in only when the site sets its `pass` cookie; one without it is held like a refused password.
  - Tests: `every_built_in_script_yields_its_fixtures_listings`; `an_indexer_without_its_secret_is_off_and_with_it_ready`; #1056: `a_sign_in_that_sets_pass_reads_the_feed`, `a_sign_in_that_sets_no_pass_is_held_and_never_posted_again`, `a_sign_in_that_sets_no_pass_cookie_is_held_and_never_posted_again`; `ui/scripts/tracker-add.test.ts`; `ui/scripts/words.test.ts`
  - Code: `offeredScripts`, `newTracker` (`ui/src/tracker-add.ts`); `trackerState` (`ui/src/words.ts`) reads one missing from `tracker_list` as off
  - Mutated: a script taken by a Tracker's `script` still offered

## 4. Choosing a release

- **4.1** Every release is checked against a fixed set of rules (right film or show, seeders, dubs, burned-in subtitles) and against the profile's levels, and the record keeps why each one lost.
  - Tests: `one_reject_rejects_and_every_rule_runs`; `ranks_by_level_and_says_why_each_lost`
- **4.2** A release must name the film or show, under its main title, one of its alternative titles, or a name it had before the metadata service renamed it, with the right year for a film; a year or country the metadata service adds in brackets may be left out, but one the release gives must match; where the indexer gives an id, the id decides instead.
  - Tests: `a_release_matches_by_name_alias_or_id`
- **4.3** Among acceptable releases, the one covering the most wanted episodes wins, then the one in the highest level, then one close to its target size, then the closest to it and at equal distance, or in a level with no target size, the larger, then a corrected re-release (proper or repack), then the clearly better seeded, then the one from the indexer you prefer.
  - Tests: `each_rung_decides_only_when_those_above_are_equal`; `without_a_target_the_larger_wins`; `without_a_target_the_largest_in_range_wins`; `with_a_target_the_closest_still_wins`; `without_a_target_the_largest_in_range_is_taken`; `among_equals_a_proper_then_seeders_then_the_indexer_decide`; `a_pack_beats_singles_of_a_higher_level`; `a_season_s_missing_episodes_are_one_search`
  - Code: `Rank` Parts rung (`bowerbird-rules/src/rank.rs`), `pacing.rs` season grouping
  - Mutated: Parts rung made equal; size rung counted only with a target
- **4.4** A season pack that holds an episode you left out is passed over, and single episodes are fetched instead.
  - Tests: `a_release_holds_the_parts_it_names`
  - Mutated: skipped Parts allowed in a pack
- **4.5** A full season wins over single episodes whatever their quality, as long as the profile accepts it, but a season pack is not taken to fill just one missing episode: Bowerbird waits for that episode's own release, and you can take the pack by hand.
  - Tests: `five_singles_beat_the_pack`; `a_pack_with_two_missing_fills_them_and_keeps_the_rest`; `a_pack_while_a_single_downloads_leaves_it_and_fills_the_rest`
  - Code: `decide::fill`, `PackParts` (`bowerbird-engine/src/decide.rs`)
  - Mutated: more than one missing made one or more
- **4.6** When something better than what you have turns up, Bowerbird waits a short while from when it was published, collecting what else appears, and then chooses among them; one published long ago is chosen at once, and a wait survives a restart.
  - Tests: `it_collects_until_choose_after_from_the_first_better_release`; `a_want_added_after_the_release_chooses_at_once`; `a_restart_while_collecting_chooses_on_time` (`crates/bowerbird-engine/tests/choosing.rs`)
  - Code: `job::collect`, `CompiledProfile::choose_after_seconds`

## 5. Downloading and placing files

- **5.1** Downloads go to qBittorrent under Bowerbird's own category, and Bowerbird never touches a torrent outside it.
  - Tests: `a_torrent_already_held_is_claimed_only_in_the_category`
  - Mutated: category check removed
- **5.2** A release whose torrent file is not the one the indexer listed or that qBittorrent cannot read, or a download that disappears or arrives far smaller than promised, is given up on, that release is not chosen again, and the next best one is tried straight away, however many were given up on before; a download that never starts or stalls keeps going until another acceptable release is found, and only then is it removed and replaced; a fault on qBittorrent's side, such as a full disk, gives up on no release: the download waits until it is fixed.
  - Tests: `a_torrent_file_other_than_the_listed_one_tries_the_next`; `an_add_the_client_refuses_tries_the_next`; `a_download_vanished_from_the_client_tries_the_next`; `a_download_far_smaller_than_promised_tries_the_next`; `a_link_that_answers_4xx_refuses_the_release`; `ten_refusals_in_a_row_and_the_eleventh_is_taken`; `a_download_stuck_with_nothing_else_stays_until_a_search_finds_one`; `a_download_stalled_part_way_is_replaced_after_seven_days`; `a_download_the_client_stops_on_its_own_error_waits` (`crates/bowerbird-engine/tests/download_faults.rs`); `a_refusal_after_collecting_searches_afresh_and_takes_the_next` (`crates/bowerbird-engine/tests/choosing.rs`)
  - Waits on #456: the rest
- **5.3** Progress, speed and time left show in the web UI as qBittorrent last reported them, with how long ago, asked for again every few seconds while a page is open and only then, and every page updates itself as things happen, without reloading.
  - Tests: `a_fresh_stream_says_reload_at_the_newest_event_then_follows_the_log`; `a_reconnect_resumes_after_the_last_event_seen_in_order`; `running_downloads_are_read_every_two_seconds_only_while_a_live_stream_is_open`
  - Code: `live::run` (`bowerbird-events/src/live.rs`); `Engine::read_live_progress` (`bowerbird-engine/src/live_progress.rs`)
  - Mutated: Events no longer wake the stream; reads with no stream open, every 1 s, one Nudge per Download
- **5.4** Archives are unpacked where they seed, never copied or changed, and the video is written once and moved into the library; videos are checked before they go in the library, so samples, unreadable files, a video under half the film or episode's listed running time or shorter than its own file says, and one whose name says another episode or show are refused; anything between half and the full time is placed, as cuts and editions differ; an empty video after unpacking is refused as a failed unpack; a refused short or empty video is named in a warning with what was expected, what was found and the release, until a good file is placed; a video in a format Bowerbird cannot check, such as a disc image, is refused unless you allow it.
  - Tests: `verify_table`; `an_avi_sample_is_refused_like_a_matroska_one`; `a_disc_image_is_placed_only_when_the_setting_allows`; `only_under_half_is_short`; `under_half_the_listed_time_is_refused_with_a_warning_and_most_of_it_is_placed`; `a_longer_edition_and_an_unlisted_whole_film_are_placed`; `a_truncated_file_is_refused_with_a_warning`; `an_empty_video_out_of_an_unpack_is_a_failed_unpack`
  - Code: `verify::verify` (`bowerbird-engine/src/verify.rs`), `Unpack`
  - Mutated: sample length check removed
- **5.5** Films are named and foldered the way Radarr does it and episodes go in season folders under the show, with the quality in every name, so new files sit beside the ones already there.
  - Tests: `films_are_named_as_radarr_names_them`; `an_episode_goes_in_its_season_folder`; `a_multi_episode_file_names_them_all_and_reads_back`
  - Mutated: also 8.11
- **5.6** Bowerbird tries out each library drive to learn the cheapest way to put files there, and writes nothing to a drive mounted read-only: a film or show that would go to one is refused when asked for, nothing is downloaded for it and its request reads read-only, and you are warned once, until you accept it or the drive can be written; on ZFS the library copy shares disk blocks with the download when both are on one pool, so it costs no extra space and the download keeps seeding untouched, and between two pools it is an ordinary copy. In Shadow it tries out no drive and counts none as read-only, so a film or show on a read-only drive is searched and decided like any other.
  - Tests: `a_probe_leaves_nothing_and_always_copies`; `a_media_path_it_may_not_write_is_read_only_and_untouched`; `zfs_is_the_default`; `in_shadow_a_read_only_media_path_is_decided_and_nothing_is_written_under_it`; `in_shadow_a_want_on_a_read_only_media_path_is_added`
  - Mutated: partly: block sharing on real ZFS cannot be told from a copy by trying it; `media_path_list` assumes it on ZFS
- **5.7** Every film and show is tagged automatically (kind, genres, studio or network, language, decade, and for a show whether it is a miniseries, talk show, news, reality or documentary); each place on disk has rules naming a kind and tags, and a new film or show goes to the first place, top to bottom, with a rule it matches; one already on disk keeps getting files there; one that no rule takes and no one picked a place for is refused when asked for, nothing is downloaded for it, and you are warned.
  - Tests: `the_classifier_reads_everything_the_metadata_says`; `one_fit_by_name_and_year_gets_its_ids_poster_and_tags`; `a_title_goes_to_the_first_media_path_with_a_rule_it_matches`; `a_library_with_rules_places_as_before`
  - Code: `tag::classify` (`bowerbird-core/src/tag.rs`), run at match and refresh (`bowerbird-store/src/tag.rs`); `media_path_choice::choose` (`bowerbird-library`)
  - Mutated: genres dropped; a placement rule or the Media paths' order ignored; the Media path a Title is already in ignored
- **5.8** A finished download stays in qBittorrent to seed unless you set its tracker to Managed, until a share ratio or a seed time you choose for that tracker (either one, or both); this holds for one refused or cancelled after it finished just as for one placed, so under Unmanaged Bowerbird never removes it, and a download that never finished is removed at once.
  - Tests: `unmanaged_is_still_there_after_365_days_at_ratio_50`; `any_goes_at_its_ratio_or_its_seed_time_whichever_first`; `all_goes_only_once_both_hold`; `a_saved_rule_applies_at_the_next_round` (`crates/bowerbird-engine/tests/downloads.rs`); `a_refused_sample_under_unmanaged_is_still_seeding_out_after_30_days`; `only_a_sample_seeds_out_its_tracker_s_seed_time`; `cancelled_after_completing_seeds_out_its_tracker_s_seed_time`; `stalled_part_way_is_removed_at_once_under_every_rule` (`crates/bowerbird-engine/tests/seeding_out.rs`)
  - Waits on #456: the rest
- **5.9** After files are placed or deleted, Jellyfin is told which folders changed, so it rescans only those; if it cannot be reached it is told later.
  - Tests: `a_failure_keeps_the_changes_and_waits_longer_each_time`
  - Waits on #456: the rest
- **5.10** In Shadow, Bowerbird chooses a release exactly as it would otherwise and records the pick, but fetches nothing from the indexer and adds nothing to qBittorrent: the request reads Shadowed, the pick is recorded once, and nothing else is searched for it; a held file stays. A better release found later is recorded as a new pick in its place. Once a new file is on disk for everything the pick was for, the pick is dropped and the film or show is treated like any other with that file, upgrades included. Started again in Active, it drops each pick and chooses afresh, then downloads.
  - Tests: `a_feed_pick_is_recorded_once_and_nothing_is_fetched_or_added`; `an_upgrade_pick_is_recorded_and_the_held_file_stays`; `a_restart_in_active_decides_afresh_and_adds`; `a_shadow_pick_is_not_asked_about_as_still_wanted`; `a_pack_counts_a_shadow_pick_elsewhere_as_found`; `a_better_release_is_a_new_pick_and_a_worse_one_is_not`; `a_file_on_disk_ends_the_wait_and_a_later_upgrade_is_a_pick`; `an_upgrade_pick_waits_beside_the_file_it_would_replace`; `a_season_pick_waits_for_the_episodes_still_without_a_file`; `a_file_replaced_at_the_same_path_ends_the_wait`
  - Code: the Fetch arm of `Engine::advance` (`bowerbird-engine/src/engine.rs`)
  - Mutated: the Fetch arm's Shadow check made false; a Shadow pick counted as still searched; an alternative taken without the upgrade check; the file there at the pick counted as new

## 6. When things come out

- **6.1** A film counts as out once it is released digitally or on disc anywhere, or some months after its cinema release when no such date is known.
  - Tests: `out_at_the_digital_or_physical_date`; `cinema_only_is_out_after_ninety_days`
- **6.2** An episode counts as out the day after it airs.
  - Tests: `an_episode_is_out_the_day_after_it_airs`
  - Mutated: the day added dropped
- **6.3** Shows are looked up again regularly for new episodes and changed air dates, and ended shows less often; an episode the source stops listing is no longer searched for, and an answer that lists none of a show's episodes changes nothing.
  - Tests: `a_closed_want_waiting_on_an_unreleased_episode_is_still_refreshed`; `a_show_is_done_once_it_ends_and_reopens_when_it_returns`
  - Waits on #456: the rest
  - Code: `want::refreshed_shows`
- **6.4** Newly announced episodes are taken or left according to your choice about future episodes.
  - Tests: `a_new_episode_joins_the_one_want_and_without_one_is_skipped`; `a_show_becomes_a_part_per_episode_and_refresh_adds_new_ones`; `the_first_start_gives_a_followed_show_its_want_and_new_episodes_join_it`
- **6.5** Switching to another metadata source keeps each film and show and its files; an episode on disk that the new source does not list stays, and you are asked about it once.
  - Tests: `switching_friends_between_sources_keeps_its_title_and_says_what_it_cannot_keep`

## 7. When things go wrong

- **7.1** Bad releases alone never stop Bowerbird: it asks for help only for what a person must fix, such as a file it cannot name or place, says what failed, and searches again once you tell it to try again; the film or show page lists every release given up on and why.
  - Tests: `ten_refusals_in_a_row_and_the_eleventh_is_taken`; `a_part_an_old_build_stopped_after_refusals_goes_back_to_work`
  - Code: `refusal::back_to_work`, `refusal_clear { keep }`
  - Mutated: no limit: an eleventh refused too
- **7.2** A failed upgrade never costs you the file you already have.
  - Tests: `an_upgrade_under_the_same_name_finishes_after_a_crash_at_each_point`; `an_upgrade_under_the_same_name_whose_rename_fails_keeps_the_old_file`; `a_failed_upgrade_under_the_same_name_keeps_the_held_file` (`crates/bowerbird-placer/src/placement.rs`); `upgrades_climb_the_levels_to_the_target_and_retire_the_old_file`; `a_restart_while_collecting_chooses_on_time`
- **7.3** A request for which nothing acceptable is ever found stays active and keeps being looked for, and says why its last search took nothing: how many releases there were, why they were turned down, and the best of them with what it lacked.
  - Tests: `nothing_acceptable_sends_the_part_back_to_missing`
- **7.4** Bowerbird calls each indexer and metadata source at a limited pace, and an indexer no more often a day than you allow, which a restart does not reset; when qBittorrent, an indexer or a metadata source is down, refuses its key or asks it to slow down, it waits and tries again later; an indexer that refuses its key, or whose script no longer understands its site, and qBittorrent when it is not set up, stops answering, refuses its login or fails at its own work, such as a full disk, are shown to you as a problem, saying which, until they work again; and after a restart, work in progress picks up where it stopped.
  - Tests: the rate limiter's, as for invariant 4 in [docs/invariants-tests.md](docs/invariants-tests.md); `a_restart_resumes_a_download`; `a_script_error_is_failing`; `a_failing_indexer_leaves_the_others_working`; `a_page_failing_the_contract_fails_closed_with_its_reason`; `an_unavailable_client_raises_one_warning_its_next_answer_closes`; `a_release_waits_out_a_client_that_does_not_answer`
  - Code: `Engine::indexer_failed`, `Engine::indexer_worked`; Fetch's `Unavailable` arm waits
  - Mutated: also invariant 4; a failed poll dropping the round's other Feeds; an unanswered add refusing the Release; `mostly_dropped` read as `changed`
- **7.5** When nothing has been found long after a film or episode came out, Bowerbird asks whether it is still wanted, and keeps looking until you answer; the question goes away by itself if it turns up.
  - Tests: `a_want_long_out_with_nothing_found_asks_if_still_wanted`; `a_still_wanted_warning_closes_when_it_no_longer_applies`; `nothing_acceptable_sends_the_part_back_to_missing`; `a_month_of_finding_nothing_keeps_one_job_per_part`
  - Code: `warning::ask_still_wanted` (`bowerbird-store/src/warning.rs`); Decide sends the Part back to missing
  - Mutated: out-date compared to today, not the cutoff: survived until a case was added
- **7.6** Open questions show at the top of the library; you can set one aside without answering it, and it shows again when its problem comes back or grows.
  - Tests: `a_restart_keeps_the_open_warning_until_the_client_answers`
  - Waits on #456: a question set aside shows again
  - Code: `warning::dismiss`, `warning::raise`, `warning::again` (`bowerbird-store/src/warning.rs`)

## 8. Your existing library

- **8.1** A scan reads what is already on disk and records every film and show it can recognise, each file with the quality its name gives, or the resolution of its picture when the name gives none, so asking for one later does not download it again; a file that is empty, a download that never finished, or one under half its listed running time is shown as such and named in a warning; while the film or show is wanted, that episode or film is searched for again and the file is replaced only once the new one is in place; a file Bowerbird is placing as the scan runs is left to the placement, which records it once.
  - Tests: `adopts_film_folders_and_lists_the_rest`; `a_want_reuses_the_title_a_scan_adopted`; `an_incomplete_file_raises_one_warning_until_it_is_gone`; `a_short_file_in_the_library_is_wanted_again_and_replaced_once_placed`; `a_scan_while_a_file_is_placed_leaves_it_to_the_placement`
  - Mutated: a covered Part left available (the Part reads Available); closing on placement removed (also 5.4: both Warnings stay open); the scan's commit not leaving out what is in flight (the scan between rename and record adopts the placed file)
- **8.2** Scans run on their schedule, when asked for, and on a library folder as soon as it is added after setup; they take in new files unless that is turned off, and never write to the library.
  - Tests: `auto_adopt_off_lists_new_files_and_keeps_known_ones`
  - Waits on #456: the rest
- **8.3** Films are recognised from their folder and file names, else from the tags inside the file or a .nfo beside it, and need a year from one of them; a metadata service's id in a folder's name names that film or show outright; a film in a library place whose rules take only shows is not taken in; anything a scan cannot recognise is listed with the reason, and in the web UI you can identify it by picking the film or show, or say it is not media so no scan lists it again, which an agent can take back.
  - Tests: `identifies_films_on_disk`; `reads_an_nfo`; `identifies_films_by_what_they_carry`; `an_id_in_a_folder_name_is_its_own_title`; `a_plain_folder_never_joins_the_title_of_an_id_folder`
  - Waits on #456: the rest
- **8.4** A scan notices deleted files and asks whether to get them again or remove the film or show, downloading nothing until you answer, and a request that covers them reads Needs help instead of Done until then; a file moved or renamed keeps its record, a file of another size put in place of one under the same name is taken in as the new file, and one moved out of a drive left empty is not taken in twice: it keeps its record once you confirm the drive is not just unmounted; while a scan of its drive is left alone, a file missing from where it was reads not found beside its film or show, and nothing else changes until a scan finds it or marks it gone; a drive where a large part seems gone is left alone, in case it is not mounted, and you are warned once until a scan of it succeeds; the others are scanned.
  - Tests: `a_deleted_file_raises_a_warning_and_is_not_wanted_again`; `a_removed_title_stays_removed`; `marking_gone_stops_at_too_many`; `an_absent_media_path_is_refused_and_an_empty_one_with_nothing_recorded_is_not`; `a_refused_media_path_raises_one_warning_until_a_scan_succeeds`; `a_done_films_deleted_file_is_fetched_only_once_wanted_again`; `an_open_wants_deleted_episode_is_fetched_only_once_wanted_again`; `a_film_with_no_want_is_never_searched_before_or_after_its_file_goes` (`crates/bowerbird-engine/tests/gone_files.rs`); `a_done_shows_deleted_episode_reads_needs_help_until_removed`; `a_done_films_file_put_back_reads_done_again`; `a_gone_part_counts_as_needs_help_and_keeps_its_want_from_done`; `a_moved_or_renamed_file_keeps_its_record`; `what_is_not_the_same_file_is_gone_and_a_gone_one_found_comes_back`; `a_file_moved_out_of_an_emptied_media_path_is_not_recorded_twice`; `a_refused_scan_counts_missing_files_not_found_until_a_scan_settles_them`; `a_missing_media_path_counts_its_files_not_found`; `a_file_replaced_at_its_path_is_a_new_file`
  - Code: `moved::follow` follows moved files first; `library_scan` marks the rest gone, the Part skipped, and raises `file_gone`; `PartActivity::gone` reads Needs help
  - Mutated: gone Part set missing (the done and open Want tests then see 2 searches and an add); a gone Part not counted as Needs help (four gone_files tests read Done or May return); upgrades not held while `file_gone` is open (the done show takes a 2160p episode); the scan not calling `fulfil` (the put-back film logs no second `want_fulfilled`); the answer not calling `fulfil` (the show answered `remove` is searched for better); the header check dropped (a same-size file of another running time follows); the other-Media-path step dropped (a file moved to another Media path is gone); the clear dropped from a scan not refused (a file back at its path still reads not found); the size check made false (a file replaced at its path keeps its record and id, and a waiting Shadow pick waits on)
- **8.5** Bowerbird changes or deletes a library file only when an upgrade replaces it, once the new file is in place, or when you remove the film or show and a setting allows deleting its videos, and then not at all while its drive looks empty or unreadable, in case it is not mounted; a file it cannot prove is that film or episode's own, or that another film or show also uses, is kept and pointed out instead. In Shadow a removal that would delete videos is refused, and one that keeps them goes ahead.
  - Tests: every test in `crates/bowerbird-engine/tests/file_safety.rs`; `removing_a_title_keeps_its_files_unless_settings_permit`; `removing_a_title_deletes_its_videos_and_nothing_else`; `cancelling_leaves_the_library_alone`; `in_shadow_a_removal_that_deletes_files_is_refused`; `in_shadow_a_removal_that_keeps_files_removes_the_title`
  - Code: `Engine::remove_title` (`delete_removed_files`), `want::cancel_in`
  - Mutated: setting ignored, always delete: no test failed until `removing_a_title_keeps_its_files_unless_settings_permit`
- **8.6** Films and shows found on disk are then looked up on the metadata source in the background, by their folder's name and, when that finds nothing or only a loose match, by the name their files give, which wins over it, leaving room for requests, so they get tags and a poster without anyone asking; one whose name fits several, or whose loose match lacks episodes on disk (other than a few from a season after the last it lists, which are flagged) or differs from the files' own loose match, waits for you to pick in the web UI, unless they share the exact name and year and the files on disk do not decide, when it takes the one listed first.
  - Tests: every test in `crates/bowerbird-engine/tests/adopted.rs`
- **8.7** At setup, or whenever asked, Bowerbird can read once what a Radarr and a Sonarr hold: the same films and shows come in with their files where they lie, and what they say a file is wins over what a scan guessed, each film or show they monitor is asked for, held or not, covering what they monitor, under the built-in profile nearest the quality it was kept at there, and goes to the library place matching the folder they kept it in; one already asked for here takes in what they monitor, unless you cancelled it; one they hold but do not monitor is never upgraded; a file outside the library's places is counted and listed, never moved and never asked for again; it never changes anything in Radarr or Sonarr, never keeps the key typed for the read unless setup starts in Shadow, and a film or show you removed stays removed.
  - Tests: the tests of crates/bowerbird-import, among them `each_monitored_item_gets_its_one_want` and `an_import_widens_a_done_want_and_leaves_a_cancelled_one`; `an_imported_ended_complete_show_reads_done_after_its_match`
  - Waits on #456: the rest
  - Code: `import_item::want_scope` (`bowerbird-import`), `want::widen_in`
- **8.8** Films and shows found on disk are not asked for, so they are never upgraded, unless you choose one profile for all of them: each is then asked for under it, only what is on disk and, if you choose, a show's later episodes, and a film is done at once; one already asked for, or set never to be upgraded, is left as it is.
  - Tests: `the_adopted_profile_goes_to_titles_without_one_and_no_other`; `a_film_with_no_want_is_never_searched_before_or_after_its_file_goes`; `a_film_set_never_to_upgrade_gets_no_want_from_adopted_profile`; `adopted_profile_gives_a_done_want_from_a_scan_that_a_feed_upgrades` (`crates/bowerbird-engine/tests/gone_files.rs`)
  - Code: `want::give_adopted_profile`; `want::available` takes only an open Want's files
  - Mutated: `available` without its Want condition (a Title with a Profile and no Want is searched); `give_adopted_profile` without its `never_upgrade` filter (the scan fails: a Profile and never upgrade)
- **8.9** A film stored as several numbered files (cd1, cd2) counts as one copy only when it is clearly one film cut in pieces, and an upgrade replaces all of them; otherwise the largest file is the film, and an upgrade never deletes the others: it points them out for you to decide.
  - Tests: `a_numbered_set_is_one_film_only_when_certain`; `an_upgrade_beside_a_second_film_leaves_it_and_warns`
  - Waits on #456: the rest
- **8.10** A library folder must exist and be readable when it is added or moved, and may not lie inside another library folder or overlap Bowerbird's own folders; such a setup is refused, and a drive that comes to overlap later is not scanned, and nothing on it is written or deleted.
  - Tests: `a_media_path_overlapping_an_own_folder_or_another_media_path_is_refused`; `nothing_is_placed_in_a_media_path_that_now_overlaps_an_own_folder`
- **8.11** Bowerbird never renames or moves what is already in your library: a new file joins the folder its film or show already has, and a folder Bowerbird creates always carries the year, as in `Title (Year)`, and also the film or show's id when another shares its name and year and is listed before it. An upgrade or removal of a file that was moved acts on it where it now is.
  - Tests: `existing_folders_are_kept_and_new_ones_have_the_year`; `only_a_later_namesake_gets_an_id_and_it_reads_back`; `an_upgrade_replaces_a_moved_file_where_it_is_now`; `a_removal_deletes_a_moved_file_where_it_is_now`; `a_deleted_file_is_upgraded_as_none_and_a_removal_names_it_files_not_found`; `an_upgrade_whose_scan_is_refused_goes_on_as_for_a_gone_file`
  - Code: `naming::placed_path` (`bowerbird-library/src/naming.rs`); `Engine::find_moved` (`bowerbird-engine/src/engine.rs`)
  - Mutated: year not required; existing folder not kept; no scan before placing (the old folder is made again and the moved copy stays); no scan before a removal (the moved file stays, named not found); a folder no longer on disk still joined
- **8.12** After the first account is made, Bowerbird asks where the media is and when to first look at it, and the library fills at that time; this step can be skipped and found again later. Its import step can start Bowerbird in Shadow, which keeps the Radarr and Sonarr given there; a setup that does not choose runs Active.
  - Tests: `the_library_fills_when_onboarding_timed_the_first_scan`; `a_skipped_onboarding_asks_no_more_and_its_step_still_adds_a_media_path`; `ui/scripts/onboarding.test.ts`; `setup_started_in_shadow_keeps_its_mode_and_connection_after_the_restart`; `ui/scripts/compare-connection.test.ts`
  - Mutated: `schedule_set` timing the next run now; `onboarding_get` ignoring the skip; the redirect on every page
- **8.13** Removing a library folder first says how many films and shows it holds, counted together, and how many files; they stay on disk and in the library, but are no longer scanned.
  - Tests: `media_path_list_counts_what_each_media_path_holds`; `a_removed_media_path_keeps_its_titles_and_files_and_is_not_scanned`
  - Mutated: a scan marking a removed folder's files gone
- **8.14** A film or show matched to the wrong one can be matched to the right one in the web UI; its files, profile, request and folder stay, a file the new match does not list is pointed out, nothing is deleted, and this is refused while it is downloading.
  - Tests: `a_matched_show_is_matched_again_and_keeps_its_files_and_want`; `ui/scripts/rematch.test.ts`
  - Code: `offersRematch`, `rematchInput` (`ui/src/rematch.ts`)
  - Mutated: Change match offered while a Want is still matching
- **8.15** In Shadow, Bowerbird reads the stored Sonarr's and Radarr's history every 15 minutes and keeps what each grabbed, imported, failed and deleted for an upgrade, each record once, going on after a restart or a new build from where it was; every hour, and as soon as each first answers, it imports from them again, so a film or show they start monitoring is asked for, and a profile you changed or a request you cancelled stays. A source that stops answering is logged once, without its address or key. In Active it asks them nothing.
  - Tests: `a_first_poll_keeps_every_record_once_and_a_second_keeps_no_duplicate`; `a_restart_mid_read_goes_on_from_where_each_source_was`; `the_hourly_import_gives_a_new_film_its_want_and_keeps_a_persons_changes`; `a_source_that_answers_late_is_imported_at_once`; `a_refused_key_warns_once_and_the_next_poll_that_works_logs_nothing`; `the_compare_poller_runs_only_in_shadow`; `every_kept_compare_record_decodes`
  - Mutated: no overlap before the newest record (the read point tests fail); a WARN on every failing poll (the refused test fails)

## 9. Safety and access

- **9.2** Nobody is anonymous: everyone signs in by email, with a password or through single sign-on, and a Bowerbird with no account yet, fresh or emptied, first asks for one. An agent signs in once a signed-in person allows it, and gets a token that lasts 90 days unless you change that, after which it asks again; changing your password ends your agents' tokens too. A forgotten password is never reset: Bowerbird is wiped and set up again.
  - Tests: `setup_first_then_sign_in`; `an_oidc_sign_in_adds_its_user_once_and_checks_the_id_token`; `an_agent_logs_in_calls_and_is_refused_after_revoke_or_its_days`; `a_token_from_mcp_login_outlives_a_restart_and_ends_at_revoke`; `nobody_resets_another_users_password`
  - Mutated: also invariant 3
- **9.3** Every signed-in person or agent can do everything except change someone else's password, and an agent cannot add or remove people or change a password; there are no roles.
  - Tests: `nobody_resets_another_users_password`; `a_token_does_not_manage_users`
  - Mutated: no role exists to test
- **9.4** The library, profiles and indexers are files that agents change through one save that checks every change first, and that you change on the settings pages, where adding or editing one opens its own form, and every change there waits until you save it. A removal you confirmed, and moving a library folder up or down, save at once.
  - Tests: `a_save_writes_records_and_notifies`; `a_refused_save_sets_none_of_its_secrets`
  - Waits on #456: the settings pages and `config_apply` by an agent
- **9.5** Bowerbird makes no backups of its own: whatever backs up the machine copies its state and secrets folders, with Bowerbird stopped or from a filesystem snapshot, and the key that opens the secrets is backed up apart from them. Old history is deleted after a while, never what an open request or question still needs.
  - Tests: `events_before_the_cutoff_go_unless_something_still_needs_them`
- **9.6** Configuration changes go through Bowerbird's API, which writes the files; agents never edit them on disk.
  - Tests: `a_save_writes_records_and_notifies`
  - Code: `Config::save` (`bowerbird-config/src/config.rs`)
  - Mutated: files not written
- **9.7** An indexer's key, passkey or password, like every other secret, is stored only encrypted and never shown: a release's link keeps a placeholder in its place, and only that indexer's own download request carries the key; each secret belongs to the one indexer or setting it was saved for, and goes only to that one's address, never on to where it redirects.
  - Tests: `every_spelling_is_marked_and_filled_back`; `a_marked_link_is_filled_and_its_redirect_to_a_magnet_followed`; `the_indexers_own_values_are_marked_wherever_they_sit`
  - Code: `DownloadLink::marked`, `IndexerProtocol::fetch_link`, `bowerbird_http::redact`
  - Mutated: not mutated against these tests
- **9.8** Every setting can be changed on the settings pages too and takes effect as soon as it is saved, Bowerbird restarting itself to apply it 3 seconds later; the few that could lock you out change only in its settings file, and where Bowerbird keeps its data is set only when it is started.
  - Tests: `a_saved_setting_restarts_serve_and_is_in_force_after`; `a_restart_waits_three_seconds_counting_down_on_the_live_stream`; `a_saved_setting_restarts_the_binary_in_place`; `one_refused_value_saves_nothing_and_a_good_save_outlasts_a_restart`; `locked_keys_are_refused`; `every_setting_and_config_kind_has_one_settings_subpage`
  - Code: `ui/src/settings-homes.json` puts each setting on its page
  - Mutated: a save during the hold moving the restart: `a_restart_waits_three_seconds_counting_down_on_the_live_stream` failed
- **9.9** The history names who did each thing: a person by name, an agent by its token's name, or Bowerbird itself.
  - Tests: `each_write_names_its_caller_by_session_and_by_token`; `adding_or_changing_a_user_logs_who_did_it`; `a_removed_user_and_their_token_keep_their_names`
- **9.10** One key opens every secret: whoever installs Bowerbird provides it, or gives an empty folder where the first start makes it; Bowerbird refuses to start when the key its secrets need is missing, and never makes a new one over existing secrets.
  - Tests: `a_fresh_start_makes_the_key_once_and_a_restart_loads_it`; `secrets_without_their_key_refuse_naming_both_and_make_no_key`; `no_key_and_no_usable_key_folder_refuses_naming_it`
- **9.11** Bowerbird refuses to start on stored state whose shape it does not know, and says to wipe it, rather than run on it or rewrite it.
  - Tests: `a_table_of_an_older_shape_refuses_to_start_and_says_wipe`; `a_body_it_cannot_read_names_table_and_id_and_says_wipe`
- **9.12** A setting, or a key in a library, profile or indexer file, that this version no longer knows, as after an upgrade removed it, neither stops Bowerbird starting nor turns anything off: Bowerbird logs it by name and leaves it out, and a file Bowerbird writes drops it at the next save; one an upgrade renamed is carried over under its new name at the first start.
  - Tests: `an_unknown_key_is_left_out_and_a_save_drops_it`; `a_config_key_left_out_at_start_is_logged`; `an_old_file_naming_removed_settings_starts`; `the_first_start_renames_indexers_to_trackers_once`; `an_old_profile_and_library_load_meaning_the_same`; `a_profile_saved_before_judges_as_it_did`

## 10. Not yet

- **10.1** A season pack is never taken while the season is still airing, so those episodes arrive one by one.
  - Tests: `a_release_holds_the_parts_it_names`
  - Mutated: unreleased Parts allowed in a pack
- **10.3** There is no usenet; downloads are torrents through qBittorrent only.
  - Tests: `qbittorrent_is_the_only_download_client`
  - Mutated: a second `impl DownloadClient` beside qBittorrent's
- **10.7** The web UI asks for every show as an ordinary one: numbering a talk or news show by air date, or an anime by absolute episode number, is not offered until it works on a real one.
  - Waits on #466: a real daily show; #465: a real anime

# Behaviors

How Bowerbird behaves today, in plain words. Behavior can change. What never changes is in [`INVARIANTS.md`](INVARIANTS.md).

A pull request that changes a behavior edits its statement here. Under each statement, **Tests** names the tests that fail when it breaks. **Waits on** names the open issue for what no test holds yet. `every_behavior_names_tests_that_exist` checks both. A Tests line never wraps, because the check reads only its first line. **Mutated** is the code change made to watch a test fail. "also N" means statement N's mutation broke this test too. A statement that goes is struck through and keeps its number, with a `Struck (#<issue>):` line that says why.

## 1. What you ask for

- **1.1** You ask for a film or a show and pick a profile for how good it should be. Before you ask, you see where it would go. You can pick another place that could hold it.
  - Tests: `a_person_is_offered_the_choice_its_matches_then_the_rest`; `ui/scripts/media-path-pick.test.ts`
  - Waits on #456: asking from the web UI and through an agent, end to end
- **1.2** Bowerbird first confirms which film or show you mean, and searches nothing until it has. By default it asks Radarr's metadata service for films and Sonarr's Skyhook for shows, which need no key. It can ask TMDB instead. When several share the exact name and year, it takes the one the metadata service lists first. One with exactly the name and year wins over one that only shares an alternative title, or a name with a year or country added. When the name is unclear in any other way, it waits for you or an agent to pick.
  - Tests: `a_film_with_no_year_waits_for_a_pick_and_takes_one`; `an_exact_tie_takes_the_sources_first`; `an_exact_name_and_year_wins_over_an_alias_or_a_suffix`
  - Waits on #456: the rest
  - Mutated: no search before the match holds by shape: an unmatched Want has no Parts
- **1.3** For a show, you choose which seasons or episodes you want. Separately, you choose if episodes announced later come too. By default you get everything except the specials, now and later. On the show's page, each season switches on or off. Switching a season on adds it to the request. Switching it off takes out that season and nothing else. Switching off the newest season also stops later episodes.
  - Tests: `all_takes_known_parts_and_future_decides_later_ones`; `specials_join_a_whole_show_only_when_asked_or_chosen`; `a_chosen_season_fetches_its_episode_announced_later`; `a_season_clicked_on_a_done_shows_page_reopens_it_and_off_closes_it`; `ui/scripts/scope-adding.test.ts`
  - Code: `seasonClick` (`ui/src/scope-adding.ts`)
- **1.4** A film or show has one request for its whole life. Asking again for one already on disk, or cancelled earlier, reuses that request, so nothing downloads twice. Asking again adds the seasons and episodes you name to what you asked for before. It never takes any away. It reopens a cancelled request. It reopens a done one only when it adds something. It changes the profile only when you name another.
  - Tests: `asking_again_changes_the_open_want`; `a_want_reuses_the_title_a_scan_adopted`; `widening_takes_the_union`; `asking_for_another_season_widens_the_done_want_and_reopens_it`; `asking_after_a_cancel_widens_the_same_want_back`; `a_cancelled_film_asked_again_takes_the_default_scope`; `asking_again_for_a_removed_title_brings_it_back`; `the_first_start_gives_each_title_one_want_or_none` (`crates/bowerbird/tests/kept_state.rs`); `the_first_start_moves_follow_onto_the_want_once`
  - Code: `want::widen`, `Scope::widened`; `first_start` (`bowerbird-wants/src/first_start.rs`) for an older store
- **1.5** There is no pause. Cancelling stops new downloads and keeps the files already there. The request stays and reads cancelled until you ask for it again.
  - Tests: `cancelling_leaves_the_library_alone`; `a_cancel_stops_the_download_and_keeps_the_held_files`; `a_scope_narrowed_to_nothing_reads_cancelled`
  - Code: `want::cancel_in`, `Scope::nothing`
  - Mutated: no pause: no operation offers one
- **1.6** A request stays after everything it asked for is in the library, and then reads done. A show's request is not done while episodes announced later may still come. A done show's request opens again when new episodes join it. An episode the source no longer lists does not keep a request open. Neither does an episode of an ended show with no air date. How good the files are plays no part in done. The profile stays with the film or show.
  - Tests: `a_fulfilled_want_stays_done_and_is_logged_once`; `a_show_is_done_once_it_ends_and_reopens_when_it_returns`; `an_ended_show_is_done_without_a_dropped_or_undated_episode`; `a_dropped_part_lets_its_want_be_done_and_a_relisted_one_reopens_it`; `a_dropped_part_raises_no_still_wanted_and_settles_an_open_one`; `want_get_of_a_deleted_want_answers_its_last_snapshot`; `a_done_wants_old_events_and_jobs_go_and_an_open_ones_stay`; one core test per row of #1057's done table, `a_film_held_is_done_at_once_whatever_its_quality` to `a_dropped_part_counts_only_with_a_file`
  - Code: `want::fulfill` (`bowerbird-wants/src/want.rs`); `WantProgress::done`, `Scope::closed`, `counts_toward_done` (`bowerbird-core/src/want.rs`)
  - Mutated: refresh not calling `fulfill`
- **1.7** Removing a film or show from the library hides it, and neither a scan nor an import will take it in again. Asking for it again, or matching a request to it, brings it back with the files it left on disk.
  - Tests: `a_removed_title_is_hidden_and_not_adopted`; `a_removed_title_stays_removed`; `an_import_leaves_a_removed_title_removed`; `a_removed_title_asked_again_adopts_its_kept_file_at_once`; `a_want_matched_to_a_removed_title_adopts_its_kept_file`; `a_strangers_file_at_the_kept_files_path_is_neither_adopted_nor_replaced`
  - Code: `want::bring_back`
  - Mutated: `adopts_nothing` passed to `want_match`; the import's two `SkipReason::Removed` checks off
- **1.8** A film is always exactly one of these: in the library, asked for, or neither.
  - Tests: `a_film_is_in_the_library_wanted_or_absent`; `titles_filter_page_and_count`
  - Code: `want::fulfill`; Held in `want::titles` (#340)
  - Mutated: audited with 1.6
- **1.9** One search field on every page finds a film or show by name as you type. It looks first among what Bowerbird already knows, then on the metadata source. One you have or asked for opens its page. Asking for a new one starts on the profile you last asked with, or 4k-preferred if you never asked. Changing the profile of something you already have does not change that starting profile. A film or show shows its year once, on every page, even when the metadata source's name already ends in it.
  - Tests: `each_user_starts_on_4k_then_their_own_last_pick`; `a_name_and_year_shows_the_year_once`; `ui/scripts/words.test.ts`
  - Waits on #456: the search field
  - Code: `SearchBar` (`ui/src/search.tsx`), `title_search` `local`; `withoutYear`, `nameAndYear` (`ui/src/words.ts`)
- **1.10** The library shows only films and shows with a file on disk. One you asked for with nothing arrived yet shows only among your requests. It joins the library when its first file arrives, and leaves when its last file is gone.
  - Tests: `titles_filter_page_and_count`
  - Code: `want::IN_LIBRARY` in `want::titles` (#340)
  - Mutated: partly: CI does not run the UI
- **1.11** You can narrow the library by name, library place, tag and the quality held. You can sort it by name, year, when it arrived or size. A reload keeps that view.
  - Tests: `a_title_is_under_the_media_path_it_belongs_to` (`crates/bowerbird-engine/tests/library_tabs.rs`)
  - Waits on #456: the rest
  - Code: `title_list` (`crates/bowerbird-engine/src/operations.rs`); `Library` (`ui/src/pages/Library.tsx`)
- **1.12** Each request shows one word for where it stands, like needs help, downloading, choosing or missing. The word is the same on every page. The list of requests shows the most urgent first, or what comes out soonest. It leaves out done and cancelled requests unless you ask for them.
  - Tests: `no_tracker_and_no_place_apply_only_with_something_to_search`; `every_operation_serving_a_want_gives_it_the_same_word`; `want_list_hides_done_and_cancelled_unless_named`; `with_its_only_tracker_removed_a_want_reads_no_tracker_until_nothing_is_to_search`; `a_want_whose_download_has_no_byte_reads_not_started`; `ui/scripts/words.test.ts`; `ui/scripts/wants-filter.test.ts`
  - Code: `WantState::of`, `WantState::rank` (`bowerbird-core/src/want.rs`); `want_list`'s `states`; `WANT_STATE_LABEL`, `wantLine` (`ui/src/words.ts`)

## 2. Quality and profiles

- **2.1** A release's quality is what it has: source (TV, web, Blu-ray, remux), resolution, video codec, HDR, audio, and size per film or episode. Bowerbird reads these from the release name and the size the tracker reports.
  - Tests: `film_cases`; `show_cases`; `codecs`; `hdr_and_audio`
- **2.2** A profile is a short list of levels, best first. Each level is a resolution and a size range, with an optional target size.
  - Tests: `a_release_meets_the_first_level_of_its_resolution_and_size`; `sizes_are_per_hour_of_running_time`; `levels_need_sane_numbers`
  - Code: `CompiledProfile::fit` (`bowerbird-rules/src/compiled_profile.rs`); `Profile::validate` (`bowerbird-core/src/profile.rs`)
  - Mutated: last meeting Level taken
- **2.3** A release that meets none of the profile's levels is not taken, however long nothing else appears. A release is better only when it meets a higher level. It is also better when it meets the same level and is close to the target size, and the file held is not.
  - Tests: `better_is_a_higher_level_or_on_target_where_the_file_is_not`; `better_is_a_higher_level_or_on_target_once`; `a_higher_level_replaces_a_lower_once_choosing_time_passed` (`crates/bowerbird-engine/tests/choosing.rs`); `without_a_target_a_higher_level_still_replaces`
  - Code: `CompiledProfile::upgrade`
  - Mutated: lower Level better; same Level better when the file is on target
- **2.4** Sizes are per hour of running time, so one level fits an episode and a long film alike.
  - Tests: `nothing_outside_every_levels_range_meets_one`; `on_target_is_within_the_tolerance`; `the_edge_of_the_tolerance_is_on_target` and every examples row of choosing.md (`crates/bowerbird-engine/tests/choosing.rs`)
  - Code: `CompiledProfile::fit`, the on-target test
  - Mutated: tolerance `<=` made `<`
- **2.5** Within a level, a file close to its target size is never replaced. So a 23 GB 4K copy never replaces a 22 GB one. In a level with no target size, any file in the range is kept.
  - Tests: `a_file_on_target_is_never_replaced_within_its_level`; `closer_but_still_off_target_replaces_nothing`; `a_proper_of_what_is_held_is_not_better`; `without_a_target_a_file_in_range_is_kept` (`crates/bowerbird-rules/src/compiled_profile.rs` and `crates/bowerbird-engine/tests/choosing.rs`)
  - Mutated: also 2.3
- **2.6** A copy is replaced only by a better one. Bowerbird judges what the file measures, not what its release said. A file of unknown quality, or one that meets no level, counts as below every level. While its request is open, Bowerbird searches for a better one, and any level replaces it. Once the request is done, the schedule searches nothing for it, but any level from a feed or your own ask replaces it. A release is turned down and never taken again when its file measures below the level it claimed. The same goes when its file measures no better than the file it would replace.
  - Tests: `a_file_is_held_at_the_level_it_measured_not_the_one_claimed`; `a_file_below_the_level_its_release_claimed_is_refused_and_never_taken_again`; `a_replacement_that_measures_no_better_than_the_file_held_is_refused`; `a_replacement_is_judged_over_the_running_time_of_the_file_held` (`crates/bowerbird-engine/tests/choosing.rs`); `a_file_on_target_is_never_replaced_within_its_level`; `a_level_without_a_target_has_no_on_target_zone`; `a_file_outside_every_level_is_replaced_by_any_level`; `a_target_cleared_while_collecting_an_upgrade_takes_nothing`; `upgrades_climb_the_levels_to_the_target_and_retire_the_old_file`; `a_done_film_takes_a_higher_level_from_a_feed_and_is_never_searched`; `a_cancelled_wants_file_is_never_upgraded`; `an_open_wants_file_is_searched_and_taken_on_target`; `an_open_wants_file_meeting_no_level_is_searched_and_replaced`; `a_done_wants_file_meeting_no_level_takes_any_level_from_a_feed_only`; `a_cancelled_wants_file_meeting_no_level_is_never_replaced` (`crates/bowerbird-engine/tests/better_copies.rs`)
  - Code: `CompiledProfile::upgrade`, `wants_better`; the Profile lives on the Title (`want_set`); `falls_short`, `held_file` (`bowerbird-engine/src/engine.rs`)
  - Mutated: also 2.3; a held file measured over the metadata running time; the level check removed; the held-file check removed
- **2.7** Common profiles come built in. One of them takes only 4K. A first request starts on 4k-preferred. It takes 4K near web size, and 1080p until 4K is out. A 4K copy then replaces the 1080p one.
  - Tests: `builtin_profiles_compile`
- **2.8** Changing the profile of a film or show takes effect at once. Releases being chosen among are judged again under the new profile, and the best is taken at once. Anything missing is searched for at once. So is anything held below what the new profile wants. For a done request, only a higher level counts. When asking again reopens a done request, that searches at once too.
  - Tests: `a_profile_change_while_choosing_takes_the_best_at_once`; `a_new_profile_wanting_a_higher_level_searches_a_done_wants_file_at_once`; `reopening_a_done_want_searches_its_file_at_once`; `a_profile_change_while_missing_searches_at_once`; `a_profile_picked_just_after_placing_goes_to_the_title`; `a_new_profile_wanting_better_searches_a_held_episode_at_once`; `a_new_profile_met_by_the_held_file_searches_nothing`; `a_held_titles_collecting_upgrade_is_judged_again_under_a_new_profile`; `title_set_on_a_wanted_title_is_want_set` (`crates/bowerbird-engine/tests/choosing.rs`); `asking_with_another_profile_keeps_a_done_want_done`; `title_set_refuses_a_profile_for_a_title_with_no_want` (`crates/bowerbird-engine/tests/asked_again.rs`)
  - Code: `Engine::set_profile`, `Engine::set_title` (`bowerbird-engine/src/engine.rs`)

## 3. Finding releases

- **3.1** Bowerbird follows each tracker's feed of new releases and remembers where it left off. A tracker without a working feed is searched instead, about daily.
  - Tests: `pages_back_to_the_cursor`; `a_poll_pages_back_to_its_cursor_and_a_gap_opens_past_the_bound`; `a_wanted_film_comes_from_the_feed_with_no_search`; `without_a_feed_missing_parts_are_searched_daily`; `with_a_feed_the_comb_searches_slowly_oldest_first`; `two_hundred_episodes_wanting_better_keep_the_combs_pace`
  - Code: `feed::Read::page` (`bowerbird-engine/src/feed.rs`), `pacing.rs` comb
  - Mutated: cursor never reached
- **3.2** Something missing is searched once when it comes out or when you ask for it. After that, a slow, steady comb works through everything missing. The comb hurries for a while when a feed may have skipped releases.
  - Tests: `never_searched_is_due_at_once_and_running_is_not_due`; `the_comb_runs_at_its_rate_and_speeds_up_after_a_gap`; `a_cancelled_want_asked_again_is_searched_at_once`; `a_season_added_to_a_want_is_searched_at_once_and_the_rest_waits`
- **3.3** While a request is open, better copies of what you have are found the same way, from the feeds and the comb. They are also searched for at once when the profile changes, or when you ask from the film or show page. Once the request is done, the schedule searches nothing for it. A feed still brings a better copy, and so does your own ask. For a done request, only a higher level replaces its file.
  - Tests: `upgrades_climb_the_levels_to_the_target_and_retire_the_old_file`; `a_done_film_takes_a_higher_level_from_a_feed_and_is_never_searched`; `an_open_wants_file_is_searched_and_taken_on_target`; `title_get_says_a_done_film_below_the_top_wants_better_and_a_cancelled_one_does_not` (`crates/bowerbird-engine/tests/better_copies.rs`)
  - Waits on #456: the rest
  - Code: `want::available`, `want::available_done`, `CompiledProfile::upgrade_level`
  - Mutated: partly: no test that the comb takes upgrades in turn
- **3.4** When more than one episode of a season is missing, the season is searched as one, so a season pack can be taken. A show tagged daily is searched one episode at a time, by air date. It takes the release dated that day. When you ask for a show, the web UI offers daily. It is on already for a talk or news show. A season of a show tagged anime is searched by the show's name alone, so a batch numbered across seasons can be taken. One episode of it is searched by absolute episode number. If no release found holds that episode, the Tracker is searched again as `SxxEyy`. That costs one more call, only on that Tracker. A release named either way is taken.
  - Tests: `a_season_s_missing_episodes_are_one_search`; `a_season_of_an_anime_is_found_by_name_and_placed_by_absolute_number`; `one_episode_named_sxxeyy_is_asked_for_again_as_sxxeyy`; `one_episode_named_by_absolute_number_is_asked_for_once`; `one_episode_is_asked_for_again_when_the_first_answer_holds_only_others`; `several_episodes_are_one_search_by_name_whichever_way_they_are_named`; `a_show_added_tagged_daily_is_searched_by_air_date`; `a_daily_show_takes_the_release_dated_its_air_date`; `title_lookup_shows_a_known_titles_stored_tags`; `ui/scripts/daily-tag.test.ts`
  - Code: `search_query`, `Engine::gather`, `episode_matcher::match_files`, `decide::held`, `dailyBox`
  - Mutated: season grouping off; Absolute numbers not matched; no second search; a second search only when the first found nothing; `decide::held` taking any dated Part for a dated Release; the daily box ignoring `suggested_tags`
- **3.5** A search you ask for in the web UI or through an agent runs at once, whatever the schedule.
  - Tests: `a_want_goes_from_pending_to_fulfilled`; `want_search_for_a_title_searches_a_held_episode_its_profile_wants_better_than`
  - Code: `Engine::search`, what `want_search` runs
- **3.6** A tracker is a site Bowerbird reads through a short script. The script reaches only that site and never sees its key. A release the script describes wrongly is dropped and counted. For a site you sign in to, Bowerbird posts its sign-in form with your user name and password. It keeps the session cookie the site sends back. If the site refuses a password, or never answers, Bowerbird holds that password. It does not try it again, even after a restart, until you change it or clear the hold. When a site asks for a second factor or a CAPTCHA, Bowerbird does not answer, and the tracker shows as a problem. An agent can add a script for a site Bowerbird does not know, test it and save it, with no new version of Bowerbird. That script runs under the same limits as a built-in one.
  - Tests: `the_page_adds_a_working_tracker`, `the_pages_login_throws_challenge_on_a_captcha` (`crates/bowerbird/src/adding_a_tracker_script.rs`, every block of [tracker-scripts.md](docs/tracker-scripts.md)); #925: `an_unsaved_script_yields_every_built_in_fixture`, `a_script_s_own_error_comes_back_with_its_line`, `an_unsaved_script_stops_at_the_operation_limit`, `a_login_request_off_the_hosts_is_an_error`; #918: `an_unsaved_indexer_sends_one_page_under_its_rate_limit`, `an_unsaved_indexer_calls_a_saved_indexers_quota`, `an_unsaved_script_whose_hosts_omit_the_site_fails_before_sending`, `an_unsaved_indexer_names_only_secrets_under_its_own_id`; #919: `an_unsaved_indexers_feed_page_comes_back`; #920: `the_contract_names_every_host_function`, `the_contract_schemas_are_the_types`; #921: `the_contract_only_grows`, `removed_and_retyped_are_lost_added_is_gained`; #922: `a_script_error_is_failing`, `a_site_down_is_not_failing`; #923: `an_added_script_names_its_saver_and_a_removed_replacement_restores_the_built_in`
  - Code: `tracker_script_contract` (`bowerbird-indexers/src/tracker_script_contract.rs`); `indexer_test` and `run_recorded` (`operations.rs`, `recorded.rs`); `Indexers::unsaved`; `script_failure`; `tracker_list`'s `origin`
  - Mutated: the page's Feed answer `seen` changed, and its `login` throwing `signed_out` for `challenge`: each failed the page test
- **3.7** These run on a schedule: following feeds, searching for what is missing, library scans, looking shows up again, and deleting old history. On one page you can switch each off, retime it to any length from a minute up (`15m`, `6h`, `1d`), or run it now. None of this needs a restart.
  - Tests: `an_off_schedule_never_runs_but_run_now_still_does`; `retiming_moves_the_next_run_and_it_runs_at_its_new_time`; `reads_a_span_or_the_every_and_unit_older_builds_wrote`; `less_than_a_minute_is_refused`; `run_now_does_the_work_each_schedule_names`; `ui/scripts/schedule-every.test.ts`
  - Mutated: the page's minimum made 1s
- **3.8** Tracker One, Tracker Two and Tracker Three come built in. To add one, pick it by name on the settings page and give its key or password. One whose key is missing shows as off, and Bowerbird starts without it. Tracker Two and Tracker Three count a sign-in only when the site sets its `pass` cookie. A sign-in without it is held like a refused password.
  - Tests: `every_built_in_script_yields_its_fixtures_listings`; `an_indexer_without_its_secret_is_off_and_with_it_ready`; #1056: `a_sign_in_that_sets_pass_reads_the_feed`, `a_sign_in_that_sets_no_pass_is_held_and_never_posted_again`, `a_sign_in_that_sets_no_pass_cookie_is_held_and_never_posted_again`; `ui/scripts/tracker-add.test.ts`; `ui/scripts/words.test.ts`
  - Code: `offeredScripts`, `newTracker` (`ui/src/tracker-add.ts`); `trackerState` (`ui/src/words.ts`) reads one missing from `tracker_list` as off
  - Mutated: a script taken by a Tracker's `script` still offered
- **3.9** When a feed shows a release for a film or show you asked for and Bowerbird turns it down, Bowerbird keeps that release for 14 days. It keeps at most 200 for each film or show. Its links keep their keys hidden. The Shadow comparison reads them.
  - Tests: `a_feed_release_turned_down_for_a_wanted_title_is_kept`; `a_title_keeps_its_newest_up_to_the_cap`; `feed_rejects_go_after_14_days_even_when_history_is_kept_forever`; `every_kept_feed_reject_decodes`
  - Code: `feed_reject` (`bowerbird-store/src/feed_reject.rs`), `Engine::keep_rejects` (`bowerbird-engine/src/follow.rs`)
  - Mutated: every judged release kept, the taken one too

## 4. Choosing a release

- **4.1** Every release is checked against a fixed set of rules (right film or show, seeders, dubs, burned-in subtitles) and against the profile's levels. The record keeps why each one lost.
  - Tests: `one_reject_rejects_and_every_rule_runs`; `ranks_by_level_and_says_why_each_lost`
- **4.2** A release must name the film or show. It may use the main title, an alternative title, or a name the metadata service has since replaced. A film's release must have the right year. The metadata service may add a year or country in brackets, and a release may leave that out. But a year or country the release gives must match. Where the tracker gives an id, the id decides instead.
  - Tests: `a_release_matches_by_name_alias_or_id`
- **4.3** Among acceptable releases, Bowerbird takes the one that comes first on this list. Each line decides only when all lines above it are tied.
  1. It covers the most wanted episodes.
  2. It is in the highest level.
  3. It is close to its target size.
  4. It is closest to the target size.
  5. It is larger, at equal distance or in a level with no target size.
  6. It is a corrected re-release (proper or repack).
  7. It is clearly better seeded.
  8. It comes from the tracker you prefer.
  - Tests: `each_rung_decides_only_when_those_above_are_equal`; `without_a_target_the_larger_wins`; `without_a_target_the_largest_in_range_wins`; `with_a_target_the_closest_still_wins`; `without_a_target_the_largest_in_range_is_taken`; `among_equals_a_proper_then_seeders_then_the_indexer_decide`; `a_pack_beats_singles_of_a_higher_level`; `a_season_s_missing_episodes_are_one_search`
  - Code: `Rank` Parts rung (`bowerbird-rules/src/rank.rs`), `pacing.rs` season grouping
  - Mutated: Parts rung made equal; size rung counted only with a target
- **4.4** A season pack that holds an episode you left out is passed over, and single episodes are fetched instead.
  - Tests: `a_release_holds_the_parts_it_names`
  - Mutated: skipped Parts allowed in a pack
- **4.5** A full season wins over single episodes whatever their quality, as long as the profile accepts it. But a season pack is not taken to fill just one missing episode. Bowerbird waits for that episode's own release. You can take the pack by hand.
  - Tests: `five_singles_beat_the_pack`; `a_pack_with_two_missing_fills_them_and_keeps_the_rest`; `a_pack_while_a_single_downloads_leaves_it_and_fills_the_rest`
  - Code: `decide::fill`, `PackParts` (`bowerbird-engine/src/decide.rs`)
  - Mutated: more than one missing made one or more
- **4.6** A search chooses at once among what it finds. Only a feed waits. When a feed brings something better for a request, Bowerbird waits a short while from when it was published. It collects what else appears, then chooses among them. One published long ago is chosen at once. A wait survives a restart. A search you ask for ends a wait, and so does a profile change. The schedule never ends a wait.
  - Tests: `a_want_added_takes_a_release_published_a_minute_ago_at_once`; `it_collects_until_choose_after_from_the_first_better_release`; `a_search_by_hand_during_a_wait_chooses_at_once`; `a_scheduled_search_during_a_wait_leaves_it`; `a_restart_while_collecting_chooses_on_time` (`crates/bowerbird-engine/tests/choosing.rs`)
  - Code: `JobRow::fed`, `job::ask`, `job::collect` (`bowerbird-engine/src/job.rs`)
- **4.7** A season search can find single episodes instead of a pack. Bowerbird then takes one for each missing episode it found, from that one search. A single you pick by hand does the same.
  - Tests: `a_season_of_single_episodes_takes_each_from_one_search` (`crates/bowerbird-engine/tests/anime.rs`); `a_double_episode_file_serves_both_parts` (`crates/bowerbird-engine/tests/show_life.rs`)
  - Code: `let_go_starts` (`bowerbird-engine/src/engine.rs`)
  - Mutated: no Jobs started for the episodes the chosen release leaves out

## 5. Downloading and placing files

- **5.1** Downloads go to qBittorrent under Bowerbird's own category, and Bowerbird never touches a torrent outside it.
  - Tests: `a_torrent_already_held_is_claimed_only_in_the_category`
  - Mutated: category check removed
- **5.2** Bowerbird gives up on a release when its torrent file is not the one the tracker listed, or qBittorrent cannot read it. It also gives up when the download disappears, or arrives far smaller than promised. That release is never chosen again. The next best one is tried at once, however many were given up on before. A download that never starts or stalls keeps going until another acceptable release is found. Only then is it removed and replaced. A fault on qBittorrent's side, like a full disk, gives up on no release. The download waits until the fault is fixed.
  - Tests: `a_torrent_file_other_than_the_listed_one_tries_the_next`; `an_add_the_client_refuses_tries_the_next`; `a_download_vanished_from_the_client_tries_the_next`; `a_download_far_smaller_than_promised_tries_the_next`; `a_link_that_answers_4xx_refuses_the_release`; `ten_refusals_in_a_row_and_the_eleventh_is_taken`; `a_download_stuck_with_nothing_else_stays_until_a_search_finds_one`; `a_download_stalled_part_way_is_replaced_after_seven_days`; `a_download_the_client_stops_on_its_own_error_waits` (`crates/bowerbird-engine/tests/download_faults.rs`); `a_refusal_after_collecting_searches_afresh_and_takes_the_next` (`crates/bowerbird-engine/tests/choosing.rs`)
  - Waits on #456: the rest
- **5.3** The web UI shows progress, speed and time left as qBittorrent last reported them, with how long ago. Bowerbird asks qBittorrent again every few seconds, but only while a page is open. Every page updates itself as things happen, without a reload.
  - Tests: `a_fresh_stream_says_reload_at_the_newest_event_then_follows_the_log`; `a_reconnect_resumes_after_the_last_event_seen_in_order`; `running_downloads_are_read_every_two_seconds_only_while_a_live_stream_is_open`
  - Code: `live::run` (`bowerbird-events/src/live.rs`); `Engine::read_live_progress` (`bowerbird-engine/src/live_progress.rs`)
  - Mutated: Events no longer wake the stream; reads with no stream open, every 1 s, one Nudge per Download
- **5.4** Archives are unpacked where they seed, never copied or changed. The video is written once and moved into the library. Every video is checked before it goes into the library. These are refused: samples, unreadable files, a video under half the listed running time, a video shorter than the file itself says, and a video whose name says another episode or show. A video between half and the full running time is placed, because cuts and editions differ. An empty video after unpacking is refused as a failed unpack. A refused short or empty video gets a warning until a good file is placed. The warning names what was expected, what was found, and the release. A video in a format Bowerbird cannot check, like a disc image, is refused unless you allow it.
  - Tests: `verify_table`; `an_avi_sample_is_refused_like_a_matroska_one`; `a_disc_image_is_placed_only_when_the_setting_allows`; `only_under_half_is_short`; `under_half_the_listed_time_is_refused_with_a_warning_and_most_of_it_is_placed`; `a_longer_edition_and_an_unlisted_whole_film_are_placed`; `a_truncated_file_is_refused_with_a_warning`; `an_empty_video_out_of_an_unpack_is_a_failed_unpack`
  - Code: `verify::verify` (`bowerbird-engine/src/verify.rs`), `Unpack`
  - Mutated: sample length check removed
- **5.5** Films are named and put in folders the way Radarr does it. Episodes go in season folders under the show. Every name carries the quality, so new files sit beside the ones already there.
  - Tests: `films_are_named_as_radarr_names_them`; `an_episode_goes_in_its_season_folder`; `a_multi_episode_file_names_them_all_and_reads_back`
  - Mutated: also 8.11
- **5.6** Bowerbird tries out each library drive to learn the cheapest way to put files there. It writes nothing to a drive mounted read-only. A film or show that would go to one is refused when you ask for it. Nothing downloads for it, and its request reads read-only. You are warned once, until you accept it or the drive can be written. On ZFS, when the download and the library are on one pool, the library copy shares disk blocks with the download. So it costs no extra space, and the download keeps seeding untouched. Between two pools it is an ordinary copy. In Shadow, Bowerbird tries out no drive and counts none as read-only. So a film or show on a read-only drive is searched and decided like any other.
  - Tests: `a_probe_leaves_nothing_and_always_copies`; `a_media_path_it_may_not_write_is_read_only_and_untouched`; `zfs_is_the_default`; `in_shadow_a_read_only_media_path_is_decided_and_nothing_is_written_under_it`; `in_shadow_a_want_on_a_read_only_media_path_is_added`
  - Mutated: partly: block sharing on real ZFS cannot be told from a copy by trying it; `media_path_list` assumes it on ZFS
- **5.7** Every film and show is tagged on its own: kind, genres, studio or network, language, decade. A show is also tagged if it is a miniseries, talk show, news, reality or documentary. Each library place has rules that name a kind and tags. A new film or show goes to the first place, top to bottom, with a rule it matches. One already on disk keeps getting files where it is. One that no rule takes, and that no one picked a place for, is refused when asked for. Nothing downloads for it, and you are warned.
  - Tests: `the_classifier_reads_everything_the_metadata_says`; `one_fit_by_name_and_year_gets_its_ids_poster_and_tags`; `a_title_goes_to_the_first_media_path_with_a_rule_it_matches`; `a_library_with_rules_places_as_before`
  - Code: `tag::classify` (`bowerbird-core/src/tag.rs`), run at match and refresh (`bowerbird-wants/src/tag.rs`); `media_path_choice::choose` (`bowerbird-library`)
  - Mutated: genres dropped; a placement rule or the Media paths' order ignored; the Media path a Title is already in ignored
- **5.8** Each tracker has a seeding rule. Under Unmanaged, the default, Bowerbird never removes a finished download: qBittorrent's own limits apply. Under Managed, Bowerbird removes a finished download once it reaches the share ratio or the seed time you set. You choose if one is enough or both are needed. A download refused or cancelled after it finished follows the same rule. A download that never finished is removed at once.
  - Tests: `unmanaged_is_still_there_after_365_days_at_ratio_50`; `any_goes_at_its_ratio_or_its_seed_time_whichever_first`; `all_goes_only_once_both_hold`; `a_saved_rule_applies_at_the_next_round`; `a_seed_time_of_0s_goes_at_the_next_round_after_placing`; `an_unreported_ratio_waits_for_the_seed_time_under_any_and_forever_under_all`; `a_tracker_removed_from_config_leaves_its_downloads` (`crates/bowerbird-engine/tests/downloads.rs`); `a_trackers_seeding_rule_is_refused_beside_its_field` (`crates/bowerbird/src/settings_save.rs`); `the_first_start_moves_the_downloads_seeding_settings_onto_each_tracker` (`crates/bowerbird/tests/kept_state.rs`); `a_refused_sample_under_unmanaged_is_still_seeding_out_after_30_days`; `only_a_sample_seeds_out_its_tracker_s_seed_time`; `cancelled_after_completing_seeds_out_its_tracker_s_seed_time`; `stalled_part_way_is_removed_at_once_under_every_rule` (`crates/bowerbird-engine/tests/seeding_out.rs`)
  - Waits on #456: the rest
- **5.9** After files are placed or deleted, Bowerbird tells Jellyfin which folders changed, so it rescans only those. If Jellyfin cannot be reached, it is told later.
  - Tests: `a_failure_keeps_the_changes_and_waits_longer_each_time`
  - Waits on #456: the rest
- **5.10** In Shadow, Bowerbird chooses a release exactly as it would otherwise and records the pick. But it fetches nothing from the tracker and adds nothing to qBittorrent. The request reads Shadowed. The pick is recorded once, and nothing else is searched for it. A file already held stays. A better release found later is recorded as a new pick in its place. Once a new file is on disk for everything the pick was for, the pick is dropped. The film or show is then treated like any other with that file, upgrades included. Started again in Active, Bowerbird drops each pick, chooses again, then downloads.
  - Tests: `a_feed_pick_is_recorded_once_and_nothing_is_fetched_or_added`; `an_upgrade_pick_is_recorded_and_the_held_file_stays`; `a_restart_in_active_decides_afresh_and_adds`; `a_shadow_pick_is_not_asked_about_as_still_wanted`; `a_pack_counts_a_shadow_pick_elsewhere_as_found`; `a_better_release_is_a_new_pick_and_a_worse_one_is_not`; `a_file_on_disk_ends_the_wait_and_a_later_upgrade_is_a_pick`; `an_upgrade_pick_waits_beside_the_file_it_would_replace`; `a_season_pick_waits_for_the_episodes_still_without_a_file`; `a_file_replaced_at_the_same_path_ends_the_wait`; `a_file_adopted_between_decide_and_the_shadow_round_ends_the_wait`
  - Code: the Fetch arm of `Engine::advance` (`bowerbird-engine/src/engine.rs`)
  - Mutated: the Fetch arm's Shadow check made false; a Shadow pick counted as still searched; an alternative taken without the upgrade check; the file there at the pick counted as new; the files taken at the first Shadow round, not at Decide
- **5.11** What Shadow recorded survives a restart and an upgrade. Every pick still waits. None is recorded twice, even when Bowerbird stops in the middle of choosing. A better release found after the restart is still a new pick. Switching between Shadow and Active is one setting, and saving it restarts Bowerbird. Switching to Active and back to Shadow keeps every pick recorded before. A download added while Active still finishes.
  - Tests: `a_saved_mode_restarts_serve_and_the_next_start_runs_in_it`; `waiting_picks_survive_a_restart_once_each_and_a_better_one_is_still_a_pick`; `a_restart_mid_round_records_the_pick_exactly_once`; `shadow_then_active_then_shadow_leaves_what_the_switch_table_says`; `shadow_picks_wait_across_restarts_and_active_decides_afresh` (`crates/bowerbird/tests/kept_state.rs`); `a_shadow_pick_reads_back_and_an_older_record_has_none`
  - Mutated: a start that forgets each Job's `shadowed_at`; `shadowed_at` stored under another key; also 5.10's Shadow check made false
- **5.12** In Shadow, Bowerbird compares its picks with what Sonarr and Radarr grabbed. Each film or episode gets one word: Same, Different, Missed or Ours. A Missed one also says why Bowerbird took nothing: not wanted, not matched, refused, ruled out, still choosing, or not seen. A release a feed showed and Bowerbird turned down reads ruled out. Its reason is judged again by today's rules. It has no reason when today's rules would take it. Episodes that both sides took from one season pack show as one row.
  - Tests: `each_word_is_counted_newest_first`; `first_says_bowerbird_by_38m_when_its_pick_came_38_minutes_before_the_grab`; `a_season_pick_against_ten_single_grabs_of_the_same_pack_is_one_row`; `missed_says_why_and_each_cause_is_counted`; `a_grab_a_feed_turned_down_reads_ruled_out_with_release_explains_answer`; `a_feed_reject_todays_rules_take_has_no_reason_and_a_pack_is_one_row`; `outcome_and_since_leave_rows_out`; `with_no_connection_stored_every_row_is_ours`
  - Code: `compare_list` (`bowerbird-compare/src/compare_list.rs`)
  - Mutated: the next episode counted two ahead; a Refusal never matched
- **5.13** In Shadow, the web UI's header shows Compare in place of Activity. Compare lists each film or episode with Bowerbird's picks beside theirs. A pick and a grab within an hour sit on one line. Each word is a filter with its count. A Missed row names its cause. Go Active opens the setting that switches the mode. The page follows new picks and new records as they come. In Active, there is no Compare page.
  - Tests: `ui/scripts/compare.test.ts`; `a_poll_that_keeps_records_nudges_and_one_that_keeps_none_does_not`; `the_mode_is_asked_only_where_listed`
  - Code: `ui/src/pages/Compare.tsx`, `ui/src/compare.ts`, `ui/src/nav.ts`
  - Mutated: a pick and a grab paired with no window (the line test fails); the poller's Nudge removed (the Nudge test fails)

## 6. When things come out

- **6.1** A film counts as out once it is released digitally or on disc anywhere. With no such date known, it counts as out some months after its cinema release.
  - Tests: `out_at_the_digital_or_physical_date`; `cinema_only_is_out_after_ninety_days`
- **6.2** An episode counts as out the day after it airs.
  - Tests: `an_episode_is_out_the_day_after_it_airs`
  - Mutated: the day added dropped
- **6.3** Bowerbird looks shows up again regularly for new episodes and changed air dates, and ended shows less often. An episode the source stops listing is no longer searched for. An answer that lists none of a show's episodes changes nothing.
  - Tests: `a_closed_want_waiting_on_an_unreleased_episode_is_still_refreshed`; `a_show_is_done_once_it_ends_and_reopens_when_it_returns`
  - Waits on #456: the rest
  - Code: `want::refreshed_shows`
- **6.4** Newly announced episodes are taken or left, as you chose for future episodes.
  - Tests: `a_new_episode_joins_the_one_want_and_without_one_is_skipped`; `a_show_becomes_a_part_per_episode_and_refresh_adds_new_ones`; `the_first_start_gives_a_followed_show_its_want_and_new_episodes_join_it`
- **6.5** Switching to another metadata source keeps each film and show and its files. An episode on disk that the new source does not list stays, and you are asked about it once.
  - Tests: `switching_friends_between_sources_keeps_its_title_and_says_what_it_cannot_keep`

## 7. When things go wrong

- **7.1** Bad releases alone never stop Bowerbird. It asks for help only for what a person must fix, like a file it cannot name or place. It says what failed, and searches again once you tell it to try again. The film or show page lists every release given up on, and why.
  - Tests: `ten_refusals_in_a_row_and_the_eleventh_is_taken`; `a_part_an_old_build_stopped_after_refusals_goes_back_to_work`
  - Code: `refusal::back_to_work`, `refusal_clear { keep }`
  - Mutated: no limit: an eleventh refused too
- **7.2** A failed upgrade never costs you the file you already have.
  - Tests: `an_upgrade_under_the_same_name_finishes_after_a_crash_at_each_point`; `an_upgrade_under_the_same_name_whose_rename_fails_keeps_the_old_file`; `a_failed_upgrade_under_the_same_name_keeps_the_held_file` (`crates/bowerbird-placer/src/placement.rs`); `upgrades_climb_the_levels_to_the_target_and_retire_the_old_file`; `a_restart_while_collecting_chooses_on_time`
- **7.3** A request for which nothing acceptable is ever found stays active and keeps being looked for. It says why its last search took nothing: how many releases there were, why they were turned down, and the best of them with what it lacked.
  - Tests: `nothing_acceptable_sends_the_part_back_to_missing`
- **7.4** Bowerbird calls each tracker and metadata source at a limited pace. It calls a tracker no more times a day than you allow, and a restart does not reset that count. When qBittorrent, a tracker or a metadata source is down, refuses the key, or asks Bowerbird to slow down, Bowerbird waits and tries again later. A tracker shows as a problem when it refuses its key, or its script no longer understands its site. qBittorrent shows as a problem when it is not set up, stops answering, refuses its login, or fails at its own work, like a full disk. A problem says which it is, and shows until things work again. After a restart, work in progress picks up where it stopped.
  - Tests: the rate limiter's, as for invariant 4 in [docs/invariants-tests.md](docs/invariants-tests.md); `a_restart_resumes_a_download`; `a_script_error_is_failing`; `a_failing_indexer_leaves_the_others_working`; `a_page_failing_the_contract_fails_closed_with_its_reason`; `an_unavailable_client_raises_one_warning_its_next_answer_closes`; `a_release_waits_out_a_client_that_does_not_answer`
  - Code: `Engine::indexer_failed`, `Engine::indexer_worked`; Fetch's `Unavailable` arm waits
  - Mutated: also invariant 4; a failed poll dropping the round's other Feeds; an unanswered add refusing the Release; `mostly_dropped` read as `changed`
- **7.5** When nothing has been found long after a film or episode came out, Bowerbird asks if it is still wanted. It keeps looking until you answer. The question goes away by itself if it turns up.
  - Tests: `a_want_long_out_with_nothing_found_asks_if_still_wanted`; `a_still_wanted_warning_closes_when_it_no_longer_applies`; `nothing_acceptable_sends_the_part_back_to_missing`; `a_month_of_finding_nothing_keeps_one_job_per_part`
  - Code: `warning::ask_still_wanted` (`bowerbird-wants/src/warning.rs`); Decide sends the Part back to missing
  - Mutated: out-date compared to today, not the cutoff: survived until a case was added
- **7.6** Open questions show at the top of the library. You can set one aside without answering it. It shows again when its problem comes back or grows.
  - Tests: `a_restart_keeps_the_open_warning_until_the_client_answers`
  - Waits on #456: a question set aside shows again
  - Code: `warning::dismiss`, `warning::raise`, `warning::again` (`bowerbird-wants/src/warning.rs`)

## 8. Your existing library

- **8.1** A scan reads what is already on disk and records every film and show it can recognize. Each file gets the quality its name gives, or its picture's resolution when the name gives none. So asking for one later does not download it again. An empty file, a download that never finished, and a file under half its listed running time are shown as such and named in a warning. While the film or show is wanted, that film or episode is searched for again. The file is replaced only once the new one is in place. A file Bowerbird is placing while the scan runs is left to the placement, which records it once. So is a file it was placing when it stopped.
  - Tests: `adopts_film_folders_and_lists_the_rest`; `a_want_reuses_the_title_a_scan_adopted`; `an_incomplete_file_raises_one_warning_until_it_is_gone`; `a_short_file_in_the_library_is_wanted_again_and_replaced_once_placed`; `a_scan_while_a_file_is_placed_leaves_it_to_the_placement`; `a_scan_after_a_crash_between_rename_and_record_leaves_the_file_to_its_job`
  - Mutated: a covered Part left available (the Part reads Available); closing on placement removed (also 5.4: both Warnings stay open); the scan's commit not leaving out what is in flight (the scan between rename and record adopts the placed file); `in_flight::record` writing nothing (the scan after a crash there adopts it)
- **8.2** Scans run on their schedule, when you ask, and on a library folder as soon as it is added after setup. They take in new files unless you turn that off. They never write to the library.
  - Tests: `auto_adopt_off_lists_new_files_and_keeps_known_ones`
  - Waits on #456: the rest
- **8.3** Films are recognized from their folder and file names. If those are not enough, Bowerbird reads the tags inside the file or a .nfo file beside it. A film needs a year from one of these. A metadata service's id in a folder's name names that film or show outright. A film in a library place whose rules take only shows is not taken in. Anything a scan cannot recognize is listed with the reason. In the web UI you can identify it by picking the film or show. Or you can say it is not media, so no scan lists it again. An agent can undo that.
  - Tests: `identifies_films_on_disk`; `reads_an_nfo`; `identifies_films_by_what_they_carry`; `an_id_in_a_folder_name_is_its_own_title`; `a_plain_folder_never_joins_the_title_of_an_id_folder`
  - Waits on #456: the rest
- **8.4** A scan notices deleted files. It asks if you want them again or want the film or show removed. Nothing downloads until you answer. Until then, a request that covers them reads Needs help instead of Done. A file that was moved or renamed keeps its record. A file of another size put in place of one under the same name is taken in as a new file. So is a file put back where an upgrade deleted one. A file moved out of a drive that is now empty is not taken in twice. It keeps its record once you confirm the drive is not just unmounted. A scan leaves alone a drive where a large part seems gone, in case it is not mounted. You are warned once, until a scan of it succeeds. The other drives are scanned. While a scan leaves a drive alone, a file missing from where it was reads not found beside its film or show. Nothing else changes until a scan finds the file or marks it gone.
  - Tests: `a_deleted_file_raises_a_warning_and_is_not_wanted_again`; `a_removed_title_stays_removed`; `marking_gone_stops_at_too_many`; `an_absent_media_path_is_refused_and_an_empty_one_with_nothing_recorded_is_not`; `a_refused_media_path_raises_one_warning_until_a_scan_succeeds`; `a_done_films_deleted_file_is_fetched_only_once_wanted_again`; `an_open_wants_deleted_episode_is_fetched_only_once_wanted_again`; `a_film_with_no_want_is_never_searched_before_or_after_its_file_goes` (`crates/bowerbird-engine/tests/gone_files.rs`); `a_done_shows_deleted_episode_reads_needs_help_until_removed`; `a_done_films_file_put_back_reads_done_again`; `a_gone_part_counts_as_needs_help_and_keeps_its_want_from_done`; `a_moved_or_renamed_file_keeps_its_record`; `what_is_not_the_same_file_is_gone_and_a_gone_one_found_comes_back`; `a_file_moved_out_of_an_emptied_media_path_is_not_recorded_twice`; `a_file_paired_during_a_refused_scan_keeps_its_record` (`crates/bowerbird-engine/tests/moved_files.rs`); `a_refused_scan_counts_missing_files_not_found_until_a_scan_settles_them`; `a_missing_media_path_counts_its_files_not_found`; `a_file_replaced_at_its_path_is_a_new_file`; `a_file_renamed_to_a_replaced_files_path_keeps_its_record`; `a_file_put_back_where_an_upgrade_deleted_one_is_new` (`crates/bowerbird-engine/tests/file_safety.rs`)
  - Code: `moved::follow` follows moved files first; `library_scan` marks the rest gone, the Part skipped, and raises `file_gone`; `PartActivity::gone` reads Needs help
  - Mutated: gone Part set missing (the done and open Want tests then see 2 searches and an add); a gone Part not counted as Needs help (four gone_files tests read Done or May return); upgrades not held while `file_gone` is open (the done show takes a 2160p episode); the scan not calling `fulfill` (the put-back film logs no second `want_fulfilled`); the answer not calling `fulfill` (the show answered `remove` is searched for better); the header check dropped (a same-size file of another running time follows); the other-Media-path step dropped (a file moved to another Media path is gone); the clear dropped from a scan not refused (a file back at its path still reads not found); the size check made false (a file replaced at its path keeps its record and id, and a waiting Shadow pick waits on); replaced rows counted as known (a file put back where an upgrade deleted one is not adopted); the replaced row taken over (the file put back keeps the old id); the replaced row left in a move's way (a scan of a file renamed onto its path is refused); the follow's commit dropped (a file paired during a refused scan is not at its new path)
- **8.5** Bowerbird changes or deletes a library file in only two cases. An upgrade replaces it, once the new file is in place. Or you remove the film or show, and a setting allows deleting its videos. Even then, it changes nothing while the drive looks empty or unreadable, in case it is not mounted. A file it cannot prove is that film's or episode's own is kept and pointed out instead. So is a file another film or show also uses. In Shadow, a removal that would delete videos is refused. One that keeps them goes ahead. A removal does only what you were shown. If the setting changes before you confirm, nothing is removed and you are told.
  - Tests: every test in `crates/bowerbird-engine/tests/file_safety.rs`, among them `an_apply_refuses_when_deleting_changed_since_its_plan`; `removing_a_title_keeps_its_files_unless_settings_permit`; `removing_a_title_deletes_its_videos_and_nothing_else`; `cancelling_leaves_the_library_alone`; `in_shadow_a_removal_that_deletes_files_is_refused`; `in_shadow_a_removal_that_keeps_files_removes_the_title`
  - Code: `Engine::remove_title` (`delete_removed_files`), `want::cancel_in`
  - Mutated: setting ignored, always delete: no test failed until `removing_a_title_keeps_its_files_unless_settings_permit`; the apply's check of its plan dropped: `an_apply_refuses_when_deleting_changed_since_its_plan` deletes the file
- **8.6** Films and shows found on disk are then looked up on the metadata source in the background, so they get tags and a poster without anyone asking. Requests go first. The lookup uses the folder's name. When that finds nothing, or only a near match, it also tries the name the files give. An exact match by the files' name wins over a near match by the folder's. Bowerbird waits for you to pick in the web UI when the name fits several. It also waits when a near match lacks episodes that are on disk. A few episodes from seasons after the last one it lists do not count. Those are flagged instead. It also waits when the folder's near match and the files' near match differ. But when several share the exact name and year, and the files on disk do not decide, it takes the one listed first.
  - Tests: every test in `crates/bowerbird-engine/tests/adopted.rs`
- **8.7** At setup, or whenever asked, Bowerbird can read once what a Radarr and a Sonarr hold. In Shadow it reads them again every hour. The same films and shows come in, with their files where they lie. What Radarr or Sonarr says a file is wins over what a scan guessed. Each film or show they monitor is asked for, held or not, covering what they monitor. It gets the built-in profile nearest the quality it was kept at there. It goes to the library place that matches the folder they kept it in. A film or show already asked for here adds what they monitor, unless you cancelled it. One they hold but do not monitor is never upgraded. A file outside the library's places is counted and listed. It is never moved and never asked for again. The read never changes anything in Radarr or Sonarr. It does not keep the key typed for it, unless setup starts in Shadow. A film or show you removed stays removed.
  - Tests: the tests of crates/bowerbird-import, among them `each_monitored_item_gets_its_one_want` and `an_import_widens_a_done_want_and_leaves_a_cancelled_one`; `an_imported_ended_complete_show_reads_done_after_its_match`
  - Waits on #456: the rest
  - Code: `import_item::want_scope` (`bowerbird-import`), `want::widen_in`
- **8.8** Films and shows found on disk are not asked for, so they are never upgraded. The exception is when you choose one profile for all of them. Then each is asked for under that profile, covering only what is on disk. If you choose, a show also gets its later episodes. A film is done at once. One already asked for, or set never to be upgraded, is left as it is.
  - Tests: `the_adopted_profile_goes_to_titles_without_one_and_no_other`; `a_film_with_no_want_is_never_searched_before_or_after_its_file_goes`; `a_film_set_never_to_upgrade_gets_no_want_from_adopted_profile`; `adopted_profile_gives_a_done_want_from_a_scan_that_a_feed_upgrades` (`crates/bowerbird-engine/tests/gone_files.rs`)
  - Code: `want::give_adopted_profile`; `want::available` takes only an open Want's files
  - Mutated: `available` without its Want condition (a Title with a Profile and no Want is searched); `give_adopted_profile` without its `never_upgrade` filter (the scan fails: a Profile and never upgrade)
- **8.9** A film stored as several numbered files (cd1, cd2) counts as one copy only when it is clearly one film cut in pieces. Then an upgrade replaces all of them. Otherwise the largest file is the film. An upgrade never deletes the others. It points them out for you to decide.
  - Tests: `a_numbered_set_is_one_film_only_when_certain`; `an_upgrade_beside_a_second_film_leaves_it_and_warns`
  - Waits on #456: the rest
- **8.10** A library folder must exist and be readable when it is added or moved. It may not lie inside another library folder or overlap Bowerbird's own folders. Such a setup is refused. A drive that comes to overlap later is not scanned, and nothing on it is written or deleted.
  - Tests: `a_media_path_overlapping_an_own_folder_or_another_media_path_is_refused`; `nothing_is_placed_in_a_media_path_that_now_overlaps_an_own_folder`
- **8.11** Bowerbird never renames or moves what is already in your library. A new file joins the folder its film or show already has. A folder Bowerbird creates always carries the year, as in `Title (Year)`. The year is there once, even when the metadata source's name ends in it. It also carries the film or show's id when another shares its name and year and is listed before it. An upgrade or removal of a file that was moved acts on it where it is now.
  - Tests: `existing_folders_are_kept_and_new_ones_have_the_year`; `a_name_that_carries_its_year_gets_it_once`; `only_a_later_namesake_gets_an_id_and_it_reads_back`; `an_upgrade_replaces_a_moved_file_where_it_is_now`; `a_removal_deletes_a_moved_file_where_it_is_now`; `a_deleted_file_is_upgraded_as_none_and_a_removal_names_it_files_not_found`; `an_upgrade_whose_scan_is_refused_goes_on_as_for_a_gone_file`
  - Code: `naming::placed_path` (`bowerbird-library/src/naming.rs`); `Engine::find_moved` (`bowerbird-engine/src/engine.rs`)
  - Mutated: year not required; existing folder not kept; no scan before placing (the old folder is made again and the moved copy stays); no scan before a removal (the moved file stays, named not found); a folder no longer on disk still joined
- **8.12** After the first account is made, Bowerbird asks where the media is and when to first look at it. The library fills at that time. You can skip this step and find it again later. The import step can start Bowerbird in Shadow, which keeps the Radarr and Sonarr given there. A setup that does not choose runs Active.
  - Tests: `the_library_fills_when_onboarding_timed_the_first_scan`; `a_skipped_onboarding_asks_no_more_and_its_step_still_adds_a_media_path`; `ui/scripts/onboarding.test.ts`; `setup_started_in_shadow_keeps_its_mode_and_connection_after_the_restart`; `ui/scripts/compare-connection.test.ts`
  - Mutated: `schedule_set` timing the next run now; `onboarding_get` ignoring the skip; the redirect on every page
- **8.13** Before you remove a library folder, Bowerbird says how many films and shows it holds, counted together, and how many files. They stay on disk and in the library, but are no longer scanned.
  - Tests: `media_path_list_counts_what_each_media_path_holds`; `a_removed_media_path_keeps_its_titles_and_files_and_is_not_scanned`
  - Mutated: a scan marking a removed folder's files gone
- **8.14** A film or show matched to the wrong one can be matched to the right one in the web UI. Its files, profile, request and folder stay. A file the new match does not list is pointed out. Nothing is deleted. This is refused while it is downloading.
  - Tests: `a_matched_show_is_matched_again_and_keeps_its_files_and_want`; `ui/scripts/rematch.test.ts`
  - Code: `offersRematch`, `rematchInput` (`ui/src/rematch.ts`)
  - Mutated: Change match offered while a Want is still matching
- **8.15** In Shadow, Bowerbird reads the stored Sonarr's and Radarr's history every 15 minutes. It keeps what each grabbed, imported, failed and deleted for an upgrade, each record once. After a restart or a new build, it goes on from where it was. Every hour, and as soon as each first answers, it imports from them again. So a film or show they start to monitor is asked for. A profile you changed, or a request you cancelled, stays as you left it. A source that stops answering is logged once, without its address or key. In Active, Bowerbird asks them nothing.
  - Tests: `a_first_poll_keeps_every_record_once_and_a_second_keeps_no_duplicate`; `a_restart_mid_read_goes_on_from_where_each_source_was`; `the_hourly_import_gives_a_new_film_its_want_and_keeps_a_persons_changes`; `a_source_that_answers_late_is_imported_at_once`; `a_refused_key_warns_once_and_the_next_poll_that_works_logs_nothing`; `the_compare_poller_runs_only_in_shadow`; `every_kept_compare_record_decodes`
  - Mutated: no overlap before the newest record (the read point tests fail); a WARN on every failing poll (the refused test fails)
- **8.16** An import may run while a library place looks unmounted: its folder is missing or unreadable, or it lists nothing. Then the files Radarr or Sonarr say are there count as held. Nothing there is asked for because of the import. The import counts those files as not mounted and raises the warning a scan raises. Once the place is back, the next import takes the files in as usual. Films and shows alike.
  - Tests: `an_import_while_a_media_path_is_not_mounted_wants_nothing_held_there`; `once_the_media_path_is_back_the_usual_rules_apply`; `a_mounted_media_path_missing_one_file_is_not_unmounted`
  - Code: `MediaPaths::absent`, `Located::left_out` (`bowerbird-import`)
  - Mutated: `find_files` not setting aside a file under an unmounted Media path (the show wants every season, and no warning is raised)

## 9. Safety and access

- **9.2** Nobody is anonymous. Everyone signs in by email, with a password or through single sign-on. A Bowerbird with no account yet, fresh or emptied, first asks for one. An agent signs in once a signed-in person allows it. It gets a token that lasts 90 days unless you change that, and then it asks again. Changing your password ends your agents' tokens too. A forgotten password is never reset: Bowerbird is wiped and set up again.
  - Tests: `setup_first_then_sign_in`; `an_oidc_sign_in_adds_its_user_once_and_checks_the_id_token`; `an_agent_logs_in_calls_and_is_refused_after_revoke_or_its_days`; `a_token_from_mcp_login_outlives_a_restart_and_ends_at_revoke`; `nobody_resets_another_users_password`
  - Mutated: also invariant 3
- **9.3** Every signed-in person or agent can do everything, except change someone else's password. An agent also cannot add or remove people or change a password. There are no roles.
  - Tests: `nobody_resets_another_users_password`; `a_token_does_not_manage_users`
  - Mutated: no role exists to test
- **9.4** The library, profiles and trackers are files. Agents change them through one save that checks every change first. You change them on the settings pages. There, adding or editing one opens its own form, and every change waits until you save it. A removal you confirmed, and moving a library folder up or down, save at once.
  - Tests: `a_save_writes_records_and_notifies`; `a_refused_save_sets_none_of_its_secrets`
  - Waits on #456: the settings pages and `config_apply` by an agent
- **9.5** Bowerbird makes no backups of its own. Whatever backs up the machine copies its state and secrets folders, with Bowerbird stopped or from a filesystem snapshot. The key that opens the secrets is backed up apart from them. Old history is deleted after a while, but never what an open request or question still needs.
  - Tests: `events_before_the_cutoff_go_unless_something_still_needs_them`
- **9.6** Configuration changes go through Bowerbird's API, which writes the files. Agents never edit them on disk.
  - Tests: `a_save_writes_records_and_notifies`
  - Code: `Config::save` (`bowerbird-config/src/config.rs`)
  - Mutated: files not written
- **9.7** A tracker's key, passkey or password is stored only encrypted and never shown, like every other secret. A release's link keeps a placeholder in its place. Only that tracker's own download request carries the key. Each secret belongs to the one tracker or setting it was saved for. It goes only to that one's address, never on to where that address redirects.
  - Tests: `every_spelling_is_marked_and_filled_back`; `a_marked_link_is_filled_and_its_redirect_to_a_magnet_followed`; `the_indexers_own_values_are_marked_wherever_they_sit`
  - Code: `DownloadLink::marked`, `IndexerProtocol::fetch_link`, `bowerbird_http::redact`
  - Mutated: not mutated against these tests
- **9.8** Every setting can also be changed on the settings pages. It takes effect as soon as it is saved. A setting that needs a restart says Restarts beside it, and its question mark says why. Saving it restarts Bowerbird 3 seconds later; the rest apply at once, with no restart. A call already sent to the download client finishes on its old settings. A Token already given keeps its lifetime. The few settings that could lock you out change only in the settings file. Where Bowerbird keeps its data is set only when it starts. Every open page counts the restart down and says when Bowerbird is back.
  - Tests: `a_saved_setting_restarts_serve_and_is_in_force_after`; `a_restart_waits_three_seconds_counting_down_on_the_live_stream`; `ui/scripts/restart-line.test.ts`; `ui/scripts/field-marks.test.ts`; `a_saved_setting_restarts_the_binary_in_place`; `one_refused_value_saves_nothing_and_a_good_save_outlasts_a_restart`; `locked_keys_are_refused`; `every_setting_and_config_kind_has_one_settings_subpage`; `the_download_client_follows_its_saved_settings`; `a_live_key_saved_restarts_nothing`; `a_saved_jobs_length_applies_at_the_next_run`; `a_saved_address_is_the_one_the_next_test_asks`; `a_saved_address_is_read_at_the_next_round`; `a_saved_token_lifetime_applies_to_the_next_token_only`; `the_source_choice_and_tmdb_apply_at_the_next_call`; `a_saved_level_applies_to_the_next_line`; each test in `crates/bowerbird-engine/tests/saved_settings.rs`
  - Code: `ui/src/settings-homes.json` puts each setting on its page
  - Mutated: no TMDB Rate limit watcher, and the show source fixed at start: each failed `the_source_choice_and_tmdb_apply_at_the_next_call`; a save during the hold moving the restart: `a_restart_waits_three_seconds_counting_down_on_the_live_stream` failed; the old process counting as Back online, and every loss showing at once: each failed `ui/scripts/restart-line.test.ts`; the client never rebuilt after a save, and no Warning for a client turned off: each failed `the_download_client_follows_its_saved_settings`; a key repeating its group's Restarts: failed `ui/scripts/field-marks.test.ts`; retention, Compare's test, the Compare poller and a new Token each reading the value from start: the four `a_saved_*` tests failed; each engine setting read from its default, not the saved value: each test in `saved_settings.rs` failed
- **9.9** The history names who did each thing: a person by name, an agent by its token's name, or Bowerbird itself.
  - Tests: `each_write_names_its_caller_by_session_and_by_token`; `adding_or_changing_a_user_logs_who_did_it`; `a_removed_user_and_their_token_keep_their_names`
- **9.10** One key opens every secret. Whoever installs Bowerbird gives it, or gives an empty folder where the first start makes it. Bowerbird refuses to start when the key its secrets need is missing. It never makes a new key over existing secrets.
  - Tests: `a_fresh_start_makes_the_key_once_and_a_restart_loads_it`; `secrets_without_their_key_refuse_naming_both_and_make_no_key`; `no_key_and_no_usable_key_folder_refuses_naming_it`
- **9.11** Bowerbird refuses to start on stored data whose shape it does not know. It says to wipe it, rather than run on it or rewrite it.
  - Tests: `a_table_of_an_older_shape_refuses_to_start_and_says_wipe`; `a_body_it_cannot_read_names_table_and_id_and_says_wipe`
- **9.12** A setting this version no longer knows, as after an upgrade removed it, does not stop Bowerbird starting or turn anything off. The same holds for such a key in a library, profile or tracker file. Bowerbird logs it by name and leaves it out. A file Bowerbird writes drops it at the next save. A key an upgrade renamed is carried over under its new name at the first start.
  - Tests: `an_unknown_key_is_left_out_and_a_save_drops_it`; `a_config_key_left_out_at_start_is_logged`; `an_old_file_naming_removed_settings_starts`; `the_first_start_renames_indexers_to_trackers_once`; `an_old_profile_and_library_load_meaning_the_same`; `a_profile_saved_before_judges_as_it_did`

## 10. Not yet

- **10.1** A season pack is never taken while the season is still airing, so those episodes arrive one by one.
  - Tests: `a_release_holds_the_parts_it_names`
  - Mutated: unreleased Parts allowed in a pack
- **10.3** There is no usenet. Downloads are torrents through qBittorrent only.
  - Tests: `qbittorrent_is_the_only_download_client`
  - Mutated: a second `impl DownloadClient` beside qBittorrent's
- **10.7** The web UI does not offer numbering an anime by absolute episode number until it works on a real one. Daily, by air date, is offered (3.4).
  - Waits on #465: a real anime
